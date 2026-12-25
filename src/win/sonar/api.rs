//! GG's local Sonar HTTP API: discovery, routes, and the three calls Latch
//! makes. Unofficial and undocumented, so every field is optional and every
//! failure is a plain sentence.
//!
//! Shapes relied on (read December 2026, unverified against a live GG here):
//! - `coreProps.json` → `ggEncryptedAddress`; `/subApps` → `subApps.sonar`
//!   with `isEnabled`, `isReady`, `isRunning`, `metadata.webServerAddress`:
//!   the `steelseries-sonar` crate (src/sonar.rs) and
//!   `DataNext27/SteelSeries-NET-API` (Core/ServerDiscovery.cs).
//! - `/configs` and `/configs/selected` are both bare JSON arrays of entries
//!   with `id`, `name`, `virtualAudioDevice` (`"game"` for the Game channel),
//!   plus EQ payloads we never read: SteelSeries-NET-API
//!   (Sonar/Managers/ConfigManager.cs, Sonar/SonarRoutes.cs) and
//!   `AlperenNyKs/Warden` (Core/SteelSeriesClient.cs).
//! - `PUT /configs/{id}/select` with an empty body: both of the above.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use ureq::Agent;
use ureq::tls::{TlsConfig, TlsProvider};

use crate::core::dimension::DimensionError;

/// Every route Latch calls. GG is moving routes under `/v1/` (chatMix
/// already moved); when these move, this is the only place to change.
mod routes {
    pub const SUB_APPS: &str = "/subApps";
    pub const CONFIGS: &str = "/configs";
    pub const SELECTED: &str = "/configs/selected";

    pub fn select(id: &str) -> String {
        format!("/configs/{}/select", super::encode_segment(id))
    }
}

/// The Sonar channel Latch touches. Never any other.
const GAME_CHANNEL: &str = "game";

/// One preset header: just enough to name and select it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub id: String,
    pub name: String,
}

/// The Game channel's selected config. Its name may be missing in the
/// answer; callers fall back to the cached id→name map.
#[derive(Debug)]
pub struct Selected {
    pub id: String,
    pub name: Option<String>,
}

/// Talks to GG. Caches the Sonar web server address; GG moves it on every
/// restart, so any failed call drops it and resolves fresh once.
pub struct Client {
    agent: Agent,
    base: Option<String>,
}

impl Client {
    pub fn new() -> Self {
        // Verification is off because GG's certificate is self-signed. That
        // is only safe on loopback, so `resolve` refuses any other host
        // before a request is made.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .disable_verification(true)
            .build();
        let config = Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(2)))
            .timeout_global(Some(Duration::from_secs(5)))
            .user_agent(concat!("Latch/", env!("CARGO_PKG_VERSION")))
            .proxy(None)
            .max_redirects(0)
            .tls_config(tls)
            .build();
        Self {
            agent: Agent::new_with_config(config),
            base: None,
        }
    }

    /// Every Game channel preset. Fetches `/configs` (over 1 MB), so call it
    /// only to resolve names, never to poll.
    pub fn game_presets(&mut self) -> Result<Vec<Preset>, DimensionError> {
        let entries: Vec<ConfigHeader> =
            self.call(|agent, base| get_json(agent, base, routes::CONFIGS))??;
        Ok(entries
            .into_iter()
            .filter_map(ConfigHeader::into_game_preset)
            .collect())
    }

    /// The Game channel's selected config, from the cheap `/configs/selected`.
    pub fn selected_game(&mut self) -> Result<Selected, DimensionError> {
        let entries: Vec<ConfigHeader> =
            self.call(|agent, base| get_json(agent, base, routes::SELECTED))??;
        entries
            .into_iter()
            .find(ConfigHeader::is_game)
            .and_then(|entry| {
                Some(Selected {
                    id: entry.id?,
                    name: entry.name,
                })
            })
            .ok_or_else(|| {
                log::warn!("Sonar: /configs/selected has no Game channel entry");
                CallError::Garbled.into()
            })
    }

    /// Select a config by id. No body; GG answers with an empty success.
    pub fn select(&mut self, preset: &Preset) -> Result<(), DimensionError> {
        let path = routes::select(&preset.id);
        log::debug!("Sonar: PUT {path}");
        let result = self.call(|agent, base| {
            agent
                .put(format!("{base}{path}"))
                .send_empty()
                .map(drop)
                .map_err(CallError::from)
        })?;
        result.map_err(|error| match error {
            CallError::Unreachable => error.into(),
            CallError::Status(code) => {
                log::warn!("Sonar: selecting {} answered HTTP {code}", preset.id);
                DimensionError::new(format!("Sonar would not switch to \"{}\".", preset.name))
            }
            CallError::Garbled => {
                DimensionError::new(format!("Sonar would not switch to \"{}\".", preset.name))
            }
        })
    }

    /// Run one call against the Sonar server. With a cached address, any
    /// failure (transport, HTTP status, or garbled JSON) drops the cache and
    /// retries once on a fresh one. Only a success is cached. The outer error
    /// is discovery failing; the inner, the call itself.
    fn call<T>(
        &mut self,
        f: impl Fn(&Agent, &str) -> Result<T, CallError>,
    ) -> Result<Result<T, CallError>, DimensionError> {
        if let Some(base) = self.base.take() {
            match f(&self.agent, &base) {
                Ok(value) => {
                    self.base = Some(base);
                    return Ok(Ok(value));
                }
                Err(error) => {
                    log::debug!("Sonar: {base} failed ({error:?}); resolving again");
                }
            }
        }
        let base = self.resolve()?;
        let result = f(&self.agent, &base);
        if result.is_ok() {
            self.base = Some(base);
        }
        Ok(result)
    }

    /// coreProps.json → `/subApps` → Sonar's web server address.
    fn resolve(&self) -> Result<String, DimensionError> {
        let gg = read_gg_address()?;
        if !is_loopback_authority(&gg) {
            log::warn!("Sonar: refusing GG's address {gg}, which leaves this computer");
            return Err(DimensionError::new(
                "GG gave an address outside this computer, so Latch will not use it.",
            ));
        }

        let response: SubAppsResponse =
            get_json(&self.agent, &format!("https://{gg}"), routes::SUB_APPS).map_err(|error| {
                log::debug!("Sonar: GG /subApps at {gg} failed: {error:?}");
                match error {
                    CallError::Unreachable => {
                        DimensionError::new("SteelSeries GG has not started.")
                    }
                    CallError::Status(_) | CallError::Garbled => DimensionError::new(
                        "SteelSeries GG sent an answer Latch does not understand.",
                    ),
                }
            })?;

        let sonar = response
            .sub_apps
            .and_then(|apps| apps.sonar)
            .ok_or_else(|| DimensionError::new("This version of SteelSeries GG has no Sonar."))?;
        log::debug!(
            "Sonar: enabled {:?}, ready {:?}, running {:?}",
            sonar.is_enabled,
            sonar.is_ready,
            sonar.is_running
        );
        if sonar.is_enabled == Some(false) {
            return Err(DimensionError::new("Turn on Sonar in GG to use it."));
        }
        let address = sonar
            .metadata
            .and_then(|m| m.web_server_address)
            .filter(|_| sonar.is_ready != Some(false) && sonar.is_running != Some(false))
            .map(|a| a.trim_end_matches('/').to_owned())
            .filter(|a| !a.is_empty())
            .ok_or_else(|| DimensionError::new("GG has not started Sonar yet."))?;
        let base = if address.contains("://") {
            address
        } else {
            format!("http://{address}")
        };

        let authority = base.strip_prefix("http://");
        if !authority.is_some_and(is_loopback_authority) {
            log::warn!(
                "Sonar: refusing web server address {base}, which needs plain HTTP on this computer"
            );
            return Err(DimensionError::new(
                "GG gave a Sonar address outside this computer, so Latch will not use it.",
            ));
        }
        log::debug!("Sonar: web server at {base}");
        Ok(base)
    }
}

/// Why one HTTP call failed. Only `Unreachable` is worth a fresh address.
#[derive(Debug)]
enum CallError {
    Unreachable,
    Status(u16),
    Garbled,
}

impl From<ureq::Error> for CallError {
    fn from(error: ureq::Error) -> Self {
        match error {
            ureq::Error::StatusCode(code) => Self::Status(code),
            ureq::Error::Json(e) => {
                log::warn!("Sonar: unexpected JSON from GG: {e}");
                Self::Garbled
            }
            other => {
                log::debug!("Sonar: transport error: {other}");
                Self::Unreachable
            }
        }
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unreachable => "GG's Sonar API did not answer.",
            Self::Status(404) => "GG's Sonar API has changed; Latch needs an update.",
            Self::Status(_) => "GG's Sonar API returned an error.",
            Self::Garbled => "GG's Sonar API sent something Latch does not understand.",
        })
    }
}

impl From<CallError> for DimensionError {
    fn from(error: CallError) -> Self {
        if let CallError::Status(code) = error {
            log::warn!("Sonar: GG answered HTTP {code}");
        }
        Self::new(error.to_string())
    }
}

fn get_json<T: DeserializeOwned>(agent: &Agent, base: &str, path: &str) -> Result<T, CallError> {
    log::debug!("Sonar: GET {base}{path}");
    let mut response = agent.get(format!("{base}{path}")).call()?;
    Ok(response.body_mut().read_json()?)
}

/// `ggEncryptedAddress` from `%PROGRAMDATA%\SteelSeries\GG\coreProps.json`.
fn read_gg_address() -> Result<String, DimensionError> {
    let path = std::env::var_os("PROGRAMDATA")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
        .join(r"SteelSeries\GG\coreProps.json");
    let text = std::fs::read_to_string(&path).map_err(|error| {
        log::debug!("Sonar: cannot read {}: {error}", path.display());
        if error.kind() == std::io::ErrorKind::NotFound {
            DimensionError::new("Latch found no SteelSeries GG on this PC.")
        } else {
            DimensionError::new("Latch could not read SteelSeries GG's settings.")
        }
    })?;
    let props: CoreProps = serde_json::from_str(&text).map_err(|error| {
        log::warn!(
            "Sonar: {} does not hold the JSON Latch expects: {error}",
            path.display()
        );
        DimensionError::new("Latch could not read SteelSeries GG's settings.")
    })?;
    props
        .gg_encrypted_address
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| DimensionError::new("SteelSeries GG has not started."))
}

/// True only for a bare loopback `host[:port]`: `127.0.0.1:6327` (any of
/// 127.0.0.0/8), `[::1]:2`, or `localhost:1`. Anything else is refused,
/// including userinfo (`[::1]@evil.com`), a path, query or fragment, because
/// TLS verification is off and a URL parser could read another host out of
/// it.
fn is_loopback_authority(authority: &str) -> bool {
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let Some((ip, after)) = rest.split_once(']') else {
                return false;
            };
            let port = match after {
                "" => None,
                _ => match after.strip_prefix(':') {
                    Some(port) => Some(port),
                    None => return false,
                },
            };
            if !ip.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback()) {
                return false;
            }
            (None, port)
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (Some(host), Some(port)),
            None => (Some(authority), None),
        },
    };
    let host_ok = host.is_none_or(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
    });
    let port_ok = port.is_none_or(|port| {
        !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
    });
    host_ok && port_ok
}

/// Percent-encode one path segment (ids are UUIDs today; be safe anyway).
fn encode_segment(segment: &str) -> String {
    use std::fmt::Write as _;
    segment
        .bytes()
        .fold(String::with_capacity(segment.len()), |mut out, byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                out.push(char::from(byte));
            } else {
                // Writing to a String cannot fail.
                let _ = write!(out, "%{byte:02X}");
            }
            out
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreProps {
    gg_encrypted_address: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubAppsResponse {
    sub_apps: Option<SubApps>,
}

#[derive(Deserialize)]
struct SubApps {
    sonar: Option<SubApp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubApp {
    is_enabled: Option<bool>,
    is_ready: Option<bool>,
    is_running: Option<bool>,
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    web_server_address: Option<String>,
}

/// A config entry's header. serde skips the EQ payloads (`data`,
/// `defaultData`) without building them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigHeader {
    #[serde(default, deserialize_with = "lenient_string")]
    id: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    virtual_audio_device: Option<String>,
}

impl ConfigHeader {
    fn is_game(&self) -> bool {
        self.virtual_audio_device.as_deref() == Some(GAME_CHANNEL)
    }

    fn into_game_preset(self) -> Option<Preset> {
        if !self.is_game() {
            return None;
        }
        let name = self.name.filter(|n| !n.trim().is_empty())?;
        Some(Preset { id: self.id?, name })
    }
}

/// A string, or a number written as one; anything else is `None` rather
/// than a failed parse of the whole list.
fn lenient_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}
