//! Event-driven game detection. See SPEC.md, "Game detection".
//!
//! - Start: a real-time ETW session on `Microsoft-Windows-Kernel-Process`
//!   delivers every process start within about [`FLUSH_MS`]. The callback
//!   keeps only configured exes.
//! - Exit: each matched game is opened with `SYNCHRONIZE` and one waiter
//!   thread waits on all the handles, so an exit is seen the moment it
//!   happens. A game that refuses the handle (some anti-cheat) is covered by
//!   the provider's process-stop event instead.
//! - Resync: one process-list read when the session (re)starts, when the
//!   configured exes change, and when the session reports lost events. Never
//!   on a timer.
//!
//! [`WinDetector`] is what the runtime holds. It runs the event source when
//! the config asks for events and Windows allows it, and polls otherwise.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_NO_SYSTEM_RESOURCES,
    ERROR_SUCCESS, FILETIME, GetLastError, HANDLE, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL, EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
    PROPERTY_DATA_DESCRIPTOR, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION, TdhGetProperty,
    TdhGetPropertySize, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetProcessTimes, INFINITE, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects,
};
use windows::core::{GUID, PCWSTR, PWSTR, w};

use crate::core::config::DetectionMode;
use crate::core::state::{Detection, Fallback};
use crate::core::watcher::{Detector, RunningGame, Watcher, polling_fresh_window};
use crate::win::event_access::{self, Access};

/// Microsoft-Windows-Kernel-Process.
pub(crate) const PROVIDER: GUID = GUID::from_u128(0x22fb_2cd6_0e7b_422b_a0c7_2fad_1fd0_e716);
/// `WINEVENT_KEYWORD_PROCESS`: process start and stop only.
const KEYWORD_PROCESS: u64 = 0x10;
const EVENT_PROCESS_START: u16 = 1;
const EVENT_PROCESS_STOP: u16 = 2;

/// The session's name and GUID. Fixed, so an orphan from a crash is found
/// and replaced.
const SESSION_NAME: PCWSTR = w!("Latch-Process-Events");
const SESSION_NAME_STR: &str = "Latch-Process-Events";
pub(crate) const SESSION_GUID: GUID = GUID::from_u128(0x6c1e_7a52_3f0d_4b8e_9a61_5d2c_8e4f_b173);
/// Room for the name ETW copies back into the properties.
const NAME_CAP: usize = 64;

/// `EVENT_TRACE_USE_MS_FLUSH_TIMER` (Windows 7 and later; not in the
/// `windows` crate): `FlushTimer` is in milliseconds, not seconds.
const USE_MS_FLUSH_TIMER: u32 = 0x10;
/// How often ETW hands non-empty buffers to Latch. Real-time sessions
/// otherwise flush once a second, which would be no faster than polling.
const FLUSH_MS: u32 = 100;
/// Buffer size in KB, and how many. Process events are a few hundred bytes.
const BUFFER_KB: u32 = 16;
const MIN_BUFFERS: u32 = 4;
const MAX_BUFFERS: u32 = 32;
/// `Wnode.ClientContext` 2: event timestamps are system time (a FILETIME).
const CLOCK_SYSTEM_TIME: u32 = 2;

/// How often the session's lost-event counters are read.
const LOST_CHECK_EVERY: Duration = Duration::from_secs(5);
/// Waits between reconnect attempts after the session ends; the last repeats.
const RECONNECT: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
/// Retry starting a session that failed for a reason other than access.
const RETRY_START_EVERY: Duration = Duration::from_secs(30);
/// A game seen by event is at most this old when the runtime first sees it.
const EVENT_FRESH: Duration = Duration::from_secs(5);
/// `WaitForMultipleObjects` takes 64 handles; one is the wake event.
const MAX_WAITS: usize = 63;
/// Detail lookups per tick, so a burst of starts never stalls the runtime.
const DETAILS_PER_TICK: usize = 4;

/// Called when the set of running games may have changed.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The runtime's [`Detector`] on Windows.
pub struct WinDetector {
    mode: Option<DetectionMode>,
    poll: Watcher,
    events: Option<EventSource>,
    fallback: Option<Fallback>,
    last_start: Option<Instant>,
    waker: Waker,
}

impl WinDetector {
    pub fn new(waker: Waker) -> Self {
        Self {
            mode: None,
            poll: Watcher::new(),
            events: None,
            fallback: None,
            last_start: None,
            waker,
        }
    }

    fn start_events(&mut self) {
        self.last_start = Some(Instant::now());
        match EventSource::start(Arc::clone(&self.waker)) {
            Ok(source) => {
                log::info!("detection: event-driven");
                self.events = Some(source);
                self.fallback = None;
            }
            Err(e) => {
                self.events = None;
                let fallback = e.fallback();
                log::warn!("detection: polling, events unavailable: {fallback:?}");
                self.fallback = Some(fallback);
            }
        }
    }

    /// Notice a source that has given up, and retry a start that failed for
    /// a reason that can pass.
    fn maintain(&mut self) {
        if self.mode != Some(DetectionMode::Events) {
            return;
        }
        if let Some(error) = self.events.as_ref().and_then(EventSource::gave_up) {
            self.events = None;
            self.fallback = Some(error.fallback());
            log::warn!("detection: events stopped for good, polling");
        }
        let retry = matches!(self.fallback, Some(Fallback::Unavailable(_)))
            && self.events.is_none()
            && self
                .last_start
                .is_none_or(|at| at.elapsed() >= RETRY_START_EVERY);
        if retry {
            self.start_events();
        }
    }
}

impl Detector for WinDetector {
    fn running(&mut self, keys: &HashSet<String>) -> Vec<RunningGame> {
        self.maintain();
        match &mut self.events {
            Some(source) if source.is_up() => source.running(keys, &mut self.poll),
            // Not asked for, not allowed, or reconnecting: poll.
            _ => self.poll.poll(keys),
        }
    }

    fn set_mode(&mut self, mode: DetectionMode) {
        if self.mode == Some(mode) {
            return;
        }
        self.mode = Some(mode);
        match mode {
            DetectionMode::Polling => {
                log::info!("detection: polling, as the config asks");
                self.events = None;
                self.fallback = None;
            }
            DetectionMode::Events => self.start_events(),
        }
    }

    fn recheck(&mut self) {
        if self.mode == Some(DetectionMode::Events) && self.events.is_none() {
            self.start_events();
        }
    }

    fn status(&self) -> Detection {
        if self.mode != Some(DetectionMode::Events) {
            return Detection::Polling;
        }
        match (&self.events, &self.fallback) {
            (Some(source), _) if source.is_up() => Detection::Events,
            (Some(_), _) => Detection::Fallback(Fallback::Unavailable(
                "Latch lost the Windows event session and keeps trying to reconnect.".to_owned(),
            )),
            (None, Some(fallback)) => Detection::Fallback(fallback.clone()),
            (None, None) => Detection::Polling,
        }
    }

    fn fresh_window(&self, poll: Duration) -> Duration {
        match self.status() {
            Detection::Events => EVENT_FRESH,
            _ => polling_fresh_window(poll),
        }
    }
}

/// Why the session could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StartError {
    /// Windows refused at this call: `StartTrace`, `EnableTraceEx2` or
    /// `OpenTrace`.
    AccessDenied(&'static str),
    /// Latch is shutting down.
    Stopping,
    Other(String),
}

impl StartError {
    fn from_status(status: WIN32_ERROR, call: &'static str) -> Self {
        if status == ERROR_ACCESS_DENIED {
            log::warn!("events: Windows denied {call}");
            Self::AccessDenied(call)
        } else if status == ERROR_NO_SYSTEM_RESOURCES {
            Self::Other("Windows has no free event sessions right now.".to_owned())
        } else {
            Self::Other(format!(
                "Windows would not start the event session: {}",
                windows::core::Error::from(status.to_hresult()).message()
            ))
        }
    }

    fn fallback(&self) -> Fallback {
        match self {
            Self::AccessDenied(call) => match event_access::check() {
                Access::Missing if event_access::narrow_granted() => {
                    Fallback::NeedsGroup((*call).to_owned())
                }
                Access::Missing => Fallback::NeedsAccess,
                Access::NextSignIn => Fallback::SignOutPending,
                Access::Ready => Fallback::Unavailable(format!(
                    "Windows refused {call} although your account belongs to Performance Log Users."
                )),
            },
            Self::Stopping => Fallback::Unavailable("Latch has begun to quit.".to_owned()),
            Self::Other(message) => Fallback::Unavailable(message.clone()),
        }
    }
}

/// A running ETW session, its consumer thread, and the exit waiter.
struct EventSource {
    shared: Arc<Shared>,
    etw: Option<JoinHandle<()>>,
    waiter: Option<JoinHandle<()>>,
    lost: u64,
    lost_checked: Instant,
}

struct Shared {
    state: Mutex<State>,
    /// Wakes the consumer thread out of a reconnect wait when stopping.
    changed: Condvar,
    /// Wakes the exit waiter to rebuild its handle list.
    wake_waiter: Event,
    waker: Waker,
}

#[derive(Default)]
struct State {
    /// Configured exes, lowercased.
    keys: HashSet<String>,
    games: HashMap<u32, Tracked>,
    /// Handles of games no longer tracked. The waiter may be waiting on
    /// them, so only the waiter closes them.
    retired: Vec<Handle>,
    up: bool,
    stopping: bool,
    resync: bool,
    control: Option<u64>,
    trace: Option<u64>,
    gave_up: Option<StartError>,
}

struct Tracked {
    key: String,
    /// Create time, a FILETIME (100 ns since 1601), when known: tells a
    /// reused pid from the game.
    created: Option<u64>,
    /// Seconds since the Unix epoch.
    started: u64,
    path: Option<PathBuf>,
    /// `None` until looked up.
    args: Option<Vec<OsString>>,
    handle: Option<Handle>,
    /// When Latch started tracking it.
    since: Instant,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn notify(&self) {
        self.wake_waiter.set();
        (self.waker)();
    }

    fn on_start(&self, record: &EVENT_RECORD) {
        let Some(pid) = u32_property(record, w!("ProcessID")).or_else(|| first_u32(record)) else {
            return;
        };
        let image = string_property(record, w!("ImageName"));
        let key = match image.as_deref().map(file_name) {
            Some(name) => name.to_lowercase(),
            // The payload would not parse: ask the process itself.
            None => match image_path(pid) {
                Some(path) => file_name(&path.to_string_lossy()).to_lowercase(),
                None => return,
            },
        };
        if !self.lock().keys.contains(&key) {
            return;
        }
        let created = u64_property(record, w!("CreateTime"))
            .or_else(|| u64::try_from(record.EventHeader.TimeStamp).ok());
        let opened = open_game(pid, created);
        let mut state = self.lock();
        if state.stopping || !state.keys.contains(&key) {
            return;
        }
        log::info!(
            "events: {key} started (pid {pid}){}",
            if opened.handle.is_some() {
                ""
            } else {
                ", no exit handle"
            }
        );
        let old = state.games.insert(
            pid,
            Tracked {
                key,
                created: opened.created.or(created),
                started: created.map_or_else(unix_now, filetime_to_unix),
                path: opened.path,
                args: None,
                handle: opened.handle,
                since: Instant::now(),
            },
        );
        if let Some(handle) = old.and_then(|t| t.handle) {
            state.retired.push(handle);
        }
        drop(state);
        self.notify();
    }

    fn on_stop(&self, record: &EVENT_RECORD) {
        let Some(pid) = u32_property(record, w!("ProcessID")).or_else(|| first_u32(record)) else {
            return;
        };
        let created = u64_property(record, w!("CreateTime"));
        let mut state = self.lock();
        let matches = state
            .games
            .get(&pid)
            .is_some_and(|t| created.is_none() || t.created.is_none() || t.created == created);
        if !matches {
            return;
        }
        if let Some(tracked) = state.games.remove(&pid) {
            log::info!("events: {} ended (pid {pid})", tracked.key);
            state.retired.extend(tracked.handle);
        }
        drop(state);
        self.notify();
    }
}

impl EventSource {
    fn start(waker: Waker) -> Result<Self, StartError> {
        // SAFETY: plain call; an auto-reset event, closed by `Event`'s drop.
        let wake = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|e| StartError::Other(e.message()))?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            wake_waiter: Event(wake),
            waker,
        });
        let trace = connect(&shared)?;
        {
            let mut state = shared.lock();
            state.up = true;
            state.resync = true;
        }
        let mut source = Self {
            shared: Arc::clone(&shared),
            etw: None,
            waiter: None,
            lost: 0,
            lost_checked: Instant::now(),
        };
        let consumer = Arc::clone(&shared);
        source.etw = Some(
            thread::Builder::new()
                .name("latch-etw".into())
                .spawn(move || consume(&consumer, trace))
                .map_err(|e| StartError::Other(e.to_string()))?,
        );
        let waiter = Arc::clone(&shared);
        source.waiter = Some(
            thread::Builder::new()
                .name("latch-exit-wait".into())
                .spawn(move || wait_exits(&waiter))
                .map_err(|e| StartError::Other(e.to_string()))?,
        );
        Ok(source)
    }

    fn is_up(&self) -> bool {
        self.shared.lock().up
    }

    fn gave_up(&self) -> Option<StartError> {
        self.shared.lock().gave_up.clone()
    }

    fn running(&mut self, keys: &HashSet<String>, poll: &mut Watcher) -> Vec<RunningGame> {
        let resync = {
            let mut state = self.shared.lock();
            let changed = state.keys != *keys;
            if changed {
                state.keys.clone_from(keys);
                let dropped: Vec<u32> = state
                    .games
                    .iter()
                    .filter(|(_, t)| !keys.contains(&t.key))
                    .map(|(pid, _)| *pid)
                    .collect();
                for pid in dropped {
                    if let Some(handle) = state.games.remove(&pid).and_then(|t| t.handle) {
                        state.retired.push(handle);
                    }
                }
            }
            std::mem::take(&mut state.resync) || changed
        };
        if resync | self.lost_events() {
            self.resync(keys, poll);
        }
        self.fill_details(poll);
        let state = self.shared.lock();
        let mut games: Vec<RunningGame> = state
            .games
            .iter()
            .map(|(pid, t)| RunningGame {
                key: t.key.clone(),
                pid: *pid,
                started: t.started,
                path: t.path.clone(),
                args: t.args.clone().unwrap_or_default(),
            })
            .collect();
        games.sort_by_key(|g| (g.started, g.pid));
        games
    }

    /// Read the session's lost-event counters, at most every
    /// [`LOST_CHECK_EVERY`]. True when they grew: something may be missed.
    fn lost_events(&mut self) -> bool {
        if self.lost_checked.elapsed() < LOST_CHECK_EVERY {
            return false;
        }
        self.lost_checked = Instant::now();
        let Some(control) = self.shared.lock().control else {
            return false;
        };
        let mut properties = Properties::new();
        let status = control_trace(Some(control), &mut properties, EVENT_TRACE_CONTROL_QUERY);
        if status != ERROR_SUCCESS {
            return false;
        }
        let lost = u64::from(properties.inner.EventsLost)
            + u64::from(properties.inner.RealTimeBuffersLost);
        let grew = lost > self.lost;
        if grew {
            log::warn!("events: the session lost events ({lost} so far); resyncing");
        }
        self.lost = lost;
        grew
    }

    /// One process-list read, reconciled with what events reported.
    fn resync(&self, keys: &HashSet<String>, poll: &mut Watcher) {
        let began = Instant::now();
        let found = poll.poll(keys);
        let known: HashMap<u32, u64> = self
            .shared
            .lock()
            .games
            .iter()
            .map(|(pid, t)| (*pid, t.started))
            .collect();
        // Open handles outside the lock: OpenProcess can take a moment.
        let fresh: Vec<(RunningGame, Opened)> = found
            .iter()
            .filter(|g| {
                // Same pid and start time: already tracked. Otherwise the
                // pid is new or was reused.
                !known
                    .get(&g.pid)
                    .is_some_and(|s| *s == 0 || g.started == 0 || s.abs_diff(g.started) <= 2)
            })
            .map(|g| (g.clone(), open_game(g.pid, None)))
            .collect();
        let found_pids: HashSet<u32> = found.iter().map(|g| g.pid).collect();
        let mut state = self.shared.lock();
        // Tracked before the read began but not in it: gone. Anything newer
        // came from an event after the read and stays.
        let gone: Vec<u32> = state
            .games
            .iter()
            .filter(|(pid, t)| !found_pids.contains(pid) && t.since < began)
            .map(|(pid, _)| *pid)
            .collect();
        for pid in gone {
            if let Some(handle) = state.games.remove(&pid).and_then(|t| t.handle) {
                state.retired.push(handle);
            }
        }
        let added = fresh.len();
        for (game, opened) in fresh {
            if state.games.get(&game.pid).is_some_and(|t| t.since >= began) {
                continue;
            }
            let old = state.games.insert(
                game.pid,
                Tracked {
                    key: game.key,
                    created: opened.created,
                    started: game.started,
                    path: game.path.or(opened.path),
                    args: Some(game.args),
                    handle: opened.handle,
                    since: began,
                },
            );
            if let Some(handle) = old.and_then(|t| t.handle) {
                state.retired.push(handle);
            }
        }
        drop(state);
        if added > 0 {
            log::info!("events: resync found {added} running game(s)");
        }
        self.shared.wake_waiter.set();
    }

    /// Look up arguments (and a missing path) for games seen by event, for a
    /// compatibility restart. One try each.
    fn fill_details(&self, poll: &mut Watcher) {
        let pending: Vec<u32> = self
            .shared
            .lock()
            .games
            .iter()
            .filter(|(_, t)| t.args.is_none())
            .map(|(pid, _)| *pid)
            .take(DETAILS_PER_TICK)
            .collect();
        for pid in pending {
            let details = poll.details(pid);
            let mut state = self.shared.lock();
            let Some(tracked) = state.games.get_mut(&pid) else {
                continue;
            };
            let details = details.unwrap_or_default();
            tracked.args = Some(details.args);
            if tracked.path.is_none() {
                tracked.path = details.path;
            }
            if tracked.started == 0 {
                tracked.started = details.started;
            }
        }
    }
}

impl Drop for EventSource {
    fn drop(&mut self) {
        let (control, trace) = {
            let mut state = self.shared.lock();
            state.stopping = true;
            (state.control.take(), state.trace.take())
        };
        self.shared.changed.notify_all();
        // Stop the session (it would outlive Latch otherwise), then close the
        // consumer so ProcessTrace returns.
        stop_session(control);
        if let Some(trace) = trace {
            // SAFETY: a handle from OpenTraceW, closed exactly once: whoever
            // takes it from the state closes it.
            let _ = unsafe { CloseTrace(PROCESSTRACE_HANDLE { Value: trace }) };
        }
        self.shared.wake_waiter.set();
        for handle in [self.etw.take(), self.waiter.take()].into_iter().flatten() {
            let _ = handle.join();
        }
        let mut state = self.shared.lock();
        state.games.clear();
        state.retired.clear();
        log::info!("events: session stopped");
    }
}

/// Start the session and open a consumer on it. Records both in the state.
fn connect(shared: &Arc<Shared>) -> Result<PROCESSTRACE_HANDLE, StartError> {
    if shared.lock().stopping {
        return Err(StartError::Stopping);
    }
    let control = start_session()?;
    let trace = match open_trace(shared) {
        Ok(trace) => trace,
        Err(e) => {
            stop_session(Some(control));
            return Err(e);
        }
    };
    let mut state = shared.lock();
    if state.stopping {
        drop(state);
        stop_session(Some(control));
        // SAFETY: just opened, closed once.
        let _ = unsafe { CloseTrace(trace) };
        return Err(StartError::Stopping);
    }
    state.control = Some(control);
    state.trace = Some(trace.Value);
    Ok(trace)
}

fn start_session() -> Result<u64, StartError> {
    let mut handle = CONTROLTRACE_HANDLE::default();
    let mut properties = Properties::new();
    // SAFETY: `properties` is sized as its Wnode says, with room for the name.
    let mut status =
        unsafe { StartTraceW(&raw mut handle, SESSION_NAME, &raw mut properties.inner) };
    if status == ERROR_ALREADY_EXISTS {
        // A session from an earlier Latch that did not stop it (a crash):
        // ETW sessions outlive their process. Replace it.
        log::info!("events: stopping a session that an earlier run left");
        stop_session(None);
        properties = Properties::new();
        // SAFETY: as above.
        status = unsafe { StartTraceW(&raw mut handle, SESSION_NAME, &raw mut properties.inner) };
    }
    if status != ERROR_SUCCESS {
        return Err(StartError::from_status(status, "StartTrace"));
    }
    // SAFETY: a session handle from StartTraceW and a GUID that outlives the
    // call.
    let status = unsafe {
        EnableTraceEx2(
            handle,
            &PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            u8::try_from(TRACE_LEVEL_INFORMATION).unwrap_or(4),
            KEYWORD_PROCESS,
            0,
            0,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        stop_session(Some(handle.Value));
        return Err(StartError::from_status(status, "EnableTraceEx2"));
    }
    Ok(handle.Value)
}

fn open_trace(shared: &Arc<Shared>) -> Result<PROCESSTRACE_HANDLE, StartError> {
    let mut name: Vec<u16> = SESSION_NAME_STR
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut logfile = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(name.as_mut_ptr()),
        Context: Arc::as_ptr(shared).cast_mut().cast::<c_void>(),
        ..Default::default()
    };
    logfile.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    logfile.Anonymous2.EventRecordCallback = Some(on_event);
    // SAFETY: `logfile` and `name` outlive the call. The context pointer
    // stays valid while the consumer runs: the consumer thread holds an Arc.
    let trace = unsafe { OpenTraceW(&raw mut logfile) };
    if trace.Value == u64::MAX {
        // SAFETY: plain call, right after the failure.
        return Err(StartError::from_status(
            unsafe { GetLastError() },
            "OpenTrace",
        ));
    }
    Ok(trace)
}

/// Stop Latch's session by handle, or by name when there is none.
fn stop_session(control: Option<u64>) {
    let mut properties = Properties::new();
    let status = control_trace(control, &mut properties, EVENT_TRACE_CONTROL_STOP);
    if status != ERROR_SUCCESS {
        log::debug!("events: stopping the session returned {}", status.0);
    }
}

fn control_trace(
    control: Option<u64>,
    properties: &mut Properties,
    code: EVENT_TRACE_CONTROL,
) -> WIN32_ERROR {
    let (handle, name) = match control {
        Some(value) => (CONTROLTRACE_HANDLE { Value: value }, PCWSTR::null()),
        None => (CONTROLTRACE_HANDLE::default(), SESSION_NAME),
    };
    // SAFETY: `properties` is sized as its Wnode says.
    unsafe { ControlTraceW(handle, name, &raw mut properties.inner, code) }
}

/// The consumer thread: process events until the session ends, then
/// reconnect, until Latch stops or Windows refuses access.
fn consume(shared: &Arc<Shared>, first: PROCESSTRACE_HANDLE) {
    let mut trace = first;
    loop {
        // SAFETY: a handle from OpenTraceW; the callback's context is
        // `shared`, which this thread keeps alive.
        let status = unsafe { ProcessTrace(&[trace], None, None) };
        let mut state = shared.lock();
        state.up = false;
        if let Some(value) = state.trace.take() {
            // SAFETY: closed exactly once, by whoever takes it.
            let _ = unsafe { CloseTrace(PROCESSTRACE_HANDLE { Value: value }) };
        }
        if state.stopping {
            return;
        }
        drop(state);
        log::warn!(
            "events: the session ended ({}); polling until it returns",
            status.0
        );
        (shared.waker)();
        let mut attempt = 0;
        trace = loop {
            let delay = RECONNECT[attempt.min(RECONNECT.len() - 1)];
            attempt += 1;
            let state = shared
                .changed
                .wait_timeout_while(shared.lock(), delay, |s| !s.stopping)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            if state.stopping {
                return;
            }
            drop(state);
            match connect(shared) {
                Ok(trace) => break trace,
                Err(StartError::Stopping) => return,
                Err(denied @ StartError::AccessDenied(_)) => {
                    log::warn!("events: Windows now refuses the session; giving up");
                    shared.lock().gave_up = Some(denied);
                    (shared.waker)();
                    return;
                }
                Err(e) => log::warn!("events: reconnect failed: {e:?}"),
            }
        };
        log::info!("events: reconnected");
        {
            let mut state = shared.lock();
            state.up = true;
            state.resync = true;
        }
        (shared.waker)();
    }
}

/// The exit waiter: wait on every tracked game's handle and the wake event.
fn wait_exits(shared: &Arc<Shared>) {
    let mut over_limit_logged = false;
    loop {
        let (pids, handles) = {
            let mut state = shared.lock();
            if state.stopping {
                return;
            }
            // Not waiting now, so retired handles can close.
            state.retired.clear();
            let with_handle: Vec<(u32, HANDLE)> = state
                .games
                .iter()
                .filter_map(|(pid, t)| t.handle.as_ref().map(|h| (*pid, h.0)))
                .collect();
            if with_handle.len() > MAX_WAITS && !over_limit_logged {
                over_limit_logged = true;
                log::warn!("events: more than {MAX_WAITS} games; the rest end by event only");
            }
            let mut pids = Vec::new();
            let mut handles = vec![shared.wake_waiter.0];
            for (pid, handle) in with_handle.into_iter().take(MAX_WAITS) {
                pids.push(pid);
                handles.push(handle);
            }
            (pids, handles)
        };
        // SAFETY: every handle stays open until this thread closes it: the
        // wake event lives in `shared`, and game handles are only closed
        // here or after they are retired, which this thread clears above.
        let result = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if index == 0 {
            continue;
        }
        if index >= handles.len() {
            log::warn!("events: waiting for exits failed ({})", result.0);
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        let pid = pids[index - 1];
        let signalled = handles[index];
        let mut state = shared.lock();
        let ours = state
            .games
            .get(&pid)
            .and_then(|t| t.handle.as_ref())
            .is_some_and(|h| h.0 == signalled);
        if ours && let Some(tracked) = state.games.remove(&pid) {
            log::info!("events: {} ended (pid {pid})", tracked.key);
        }
        drop(state);
        (shared.waker)();
    }
}

/// The ETW callback, on the consumer thread.
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record for the duration of the callback.
    let Some(record) = (unsafe { record.as_ref() }) else {
        return;
    };
    if record.EventHeader.ProviderId != PROVIDER || record.UserContext.is_null() {
        return;
    }
    // SAFETY: the context is the `Shared` the consumer thread keeps alive.
    let shared = unsafe { &*record.UserContext.cast::<Shared>() };
    match record.EventHeader.EventDescriptor.Id {
        EVENT_PROCESS_START => shared.on_start(record),
        EVENT_PROCESS_STOP => shared.on_stop(record),
        _ => {}
    }
}

/// A game process opened for its exit.
struct Opened {
    handle: Option<Handle>,
    created: Option<u64>,
    path: Option<PathBuf>,
}

/// Open `pid` for waiting (and, if allowed, for its create time and path).
/// When `created` is known and the process's differs, the pid was reused:
/// no handle.
fn open_game(pid: u32, created: Option<u64>) -> Opened {
    let mut opened = Opened {
        handle: None,
        created: None,
        path: None,
    };
    // SAFETY: plain calls with a pid; failures are handled.
    let (handle, can_query) = match unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    } {
        Ok(h) => (Handle(h), true),
        // SAFETY: as above. Some anti-cheat strips query rights but leaves
        // SYNCHRONIZE.
        Err(_) => match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            Ok(h) => (Handle(h), false),
            Err(e) => {
                log::debug!("events: pid {pid} refused a wait handle: {}", e.message());
                return opened;
            }
        },
    };
    if can_query {
        opened.created = process_created(&handle);
        if let (Some(expected), Some(actual)) = (created, opened.created)
            && expected != actual
        {
            log::debug!("events: Windows reused pid {pid} before Latch opened it");
            opened.created = None;
            return opened;
        }
        opened.path = query_image(&handle);
    }
    opened.handle = Some(handle);
    opened
}

fn process_created(handle: &Handle) -> Option<u64> {
    let mut created = FILETIME::default();
    let mut unused = [FILETIME::default(); 3];
    let [exit, kernel, user] = &mut unused;
    // SAFETY: a handle with PROCESS_QUERY_LIMITED_INFORMATION and valid
    // out-pointers.
    unsafe {
        GetProcessTimes(
            handle.0,
            &raw mut created,
            &raw mut *exit,
            &raw mut *kernel,
            &raw mut *user,
        )
    }
    .ok()?;
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn query_image(handle: &Handle) -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let mut len = u32::try_from(buffer.len()).unwrap_or(0);
    // SAFETY: a handle with PROCESS_QUERY_LIMITED_INFORMATION; `buffer`
    // holds `len` characters.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
}

/// The full path of a running process's exe, if Windows will say.
pub fn image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: plain call with a pid.
    let handle =
        Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    query_image(&handle)
}

/// `\Device\HarddiskVolume3\Games\Overwatch.exe` gives `Overwatch.exe`.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

// Payload properties, read by name through TDH so a new event version with
// added fields still parses.

fn property(record: &EVENT_RECORD, name: PCWSTR) -> Option<Vec<u8>> {
    let descriptor = [PROPERTY_DATA_DESCRIPTOR {
        PropertyName: name.as_ptr() as u64,
        ArrayIndex: u32::MAX,
        Reserved: 0,
    }];
    let mut size = 0u32;
    // SAFETY: a valid record and descriptor; the name is a static string.
    if unsafe { TdhGetPropertySize(record, None, &descriptor, &raw mut size) } != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: as above; `buffer` holds `size` bytes.
    if unsafe { TdhGetProperty(record, None, &descriptor, &mut buffer) } != 0 {
        return None;
    }
    Some(buffer)
}

fn u32_property(record: &EVENT_RECORD, name: PCWSTR) -> Option<u32> {
    let bytes: [u8; 4] = property(record, name)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn u64_property(record: &EVENT_RECORD, name: PCWSTR) -> Option<u64> {
    let bytes: [u8; 8] = property(record, name)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn string_property(record: &EVENT_RECORD, name: PCWSTR) -> Option<String> {
    let bytes = property(record, name)?;
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|c| *c != 0)
        .collect();
    (!wide.is_empty()).then(|| String::from_utf16_lossy(&wide))
}

/// The pid is the first field of both events in every version: a fallback
/// when TDH cannot read the schema.
fn first_u32(record: &EVENT_RECORD) -> Option<u32> {
    if record.UserDataLength < 4 || record.UserData.is_null() {
        return None;
    }
    // SAFETY: UserData holds at least UserDataLength bytes.
    Some(unsafe { record.UserData.cast::<u32>().read_unaligned() })
}

/// 100 ns intervals since 1601 to seconds since 1970.
const fn filetime_to_unix(filetime: u64) -> u64 {
    (filetime / 10_000_000).saturating_sub(11_644_473_600)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The session properties with room for the name ETW writes back.
#[repr(C)]
struct Properties {
    inner: EVENT_TRACE_PROPERTIES,
    name: [u16; NAME_CAP],
}

impl Properties {
    fn new() -> Box<Self> {
        let mut properties = Box::new(Self {
            inner: EVENT_TRACE_PROPERTIES::default(),
            name: [0; NAME_CAP],
        });
        let inner = &mut properties.inner;
        inner.Wnode.BufferSize = u32::try_from(size_of::<Self>()).unwrap_or(0);
        inner.Wnode.Guid = SESSION_GUID;
        inner.Wnode.ClientContext = CLOCK_SYSTEM_TIME;
        inner.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        inner.BufferSize = BUFFER_KB;
        inner.MinimumBuffers = MIN_BUFFERS;
        inner.MaximumBuffers = MAX_BUFFERS;
        inner.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | USE_MS_FLUSH_TIMER;
        inner.FlushTimer = FLUSH_MS;
        inner.LoggerNameOffset = u32::try_from(std::mem::offset_of!(Self, name)).unwrap_or(0);
        properties
    }
}

/// A process handle, closed when dropped.
struct Handle(HANDLE);

// SAFETY: a process handle may be used and closed from any thread.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: an open handle, closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// An event handle shared between threads.
struct Event(HANDLE);

// SAFETY: event handles may be signalled and waited on from any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn set(&self) {
        // SAFETY: an open event handle.
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: an open handle, closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
