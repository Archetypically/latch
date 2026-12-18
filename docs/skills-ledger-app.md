# Skills ledger: the gpui app

What the skills changed in the settings window, flyout, tray strings and error
sentences, commit `26ae82c` on `wip/polish-app`. Nobody has seen these changes
render: this was written and linted on Linux, so every visual claim below is
unverified on Windows.

## How web rules were translated

| Web rule | In gpui here |
| --- | --- |
| `prefers-reduced-motion` | Windows "Animation effects", read into `cx.set_reduce_motion`; gpui's `with_animation` then draws the end state |
| `:focus-visible` | `.focus_visible(...)` on a border that is transparent at rest, so the ring never shifts layout |
| Hit areas 24 to 44 px | Minimum control bounds: controls 32 px tall, rows 36 to 40 px, switch 46 x 26 |
| Layout shift | Stable element sizes: no weight change on selection, labels that swap keep their row width |
| CSS transitions | None in gpui; a one-shot `with_animation` keyed by a counter so it plays once per change |
| `aria-disabled` | gpui has no disabled role: a disabled control drops its tab stop and click handler and dims |
| `text-wrap: balance` | Not available; copy kept to one or two short sentences instead |

## Emil Kowalski

Second pass, commit on `wip/motion`, driven by Evan's note that Emil's skills
are mostly motion. Every animation is still unverified on Windows: nobody has
seen one play. gpui 0.3 turned out to have more than the first pass assumed:
besides one-shot `with_animation`, it has `with_spring`, a spring whose
position and velocity live in element state under a stable id, so retargeting
it mid-flight continues from where it is. That is the gpui equivalent of a CSS
transition (it supersedes the "CSS transitions" row in the table above), and
it is what the switch uses.

What moves now (tokens in `src/ui/theme.rs` `motion`):

| What | Trigger | Motion | Duration and curve |
| --- | --- | --- | --- |
| Bolt (flyout header, settings status bar) | A real idle/engaged change while the window is open | Slides along one axis, color follows position | Throw 180 ms, release 220 ms, DESIGN.md `cubic-bezier(0.2, 0, 0, 1)`; shorter in proportion when interrupted |
| Flyout | Opening | Content fades in and travels 6 px out of the taskbar edge (up for a bottom taskbar) | 160 ms, `cubic-bezier(0.23, 1, 0.32, 1)` |
| Dropdown | Opened by the pointer | Fades in and settles 4 px down from its trigger | 120 ms, `cubic-bezier(0.23, 1, 0.32, 1)` |
| Switch knob, track and edge | A click, Enter or Space on that switch | Knob slides 18 px, track fill and colors follow it | Critically damped spring, 0.15 s response (about 150 ms), no bounce |

Nothing else moves: no hover motion, no exit animations, no animated sizes.

### emil-design-eng, animate
- Applied: the frequency gate. The flyout opens a few times a day and a dropdown occasionally: standard motion. Rail and menu arrow keys, Tab, and keyboard-opened dropdowns stay instant.
- Applied: ease-out for things arriving. The dropdown fade used the DESIGN.md curve, which starts from rest; arriving elements now use Emil's strong ease-out (`enter_curve`), so they move on the first frame. The bolt keeps the DESIGN.md curve, since it moves on screen from one place to another (ease-in-out territory).
- Applied: origin-aware entrances. gpui cannot `scale()` a div, so a few px of travel from the source replaces Emil's `scale(0.95)`: the dropdown drops out of its field, the flyout comes out of the taskbar edge (`platform::Edge`, worked out with the flyout's placement, so a top or side taskbar works too; with an auto-hide taskbar, the monitor edge nearest the icon).
- Limit: the flyout entrance moves only its content. gpui cannot animate the window itself or its Mica backdrop, so the window and backdrop appear at once and the content travels inside them. Whether that still reads as coming out of the taskbar needs a feel check on Windows (listed below).
- Applied: no exit animation. A dismissed flyout or dropdown goes at once, the user has already moved on.
- Translated: "springs only where physical". The switch is the one control you push from side to side; it gets a spring, critically damped (Apple's damping 1.0), because a click applies no force worth overshooting. No bounce anywhere.
- Not possible: press feedback `scale(0.97)`. gpui has no transform on divs; every pressable keeps its pressed fill instead.
- Not followed: "exits faster than enters" for the bolt. DESIGN.md has release 220 ms against a 180 ms throw; left as is and raised as a decision for Evan.
- Kept: the dropdown at DESIGN.md's 120 ms, a little under Emil's 150 to 250 ms band for dropdowns. It is a 4 px drop and a fade; longer would be felt on the second use.

### interrupt-ui
- Applied: the throw turns around from where the bolt is. `Throw` (`src/ui/mod.rs`) records where the bolt was when a change began and computes position from the change's own clock, so a release during a throw starts from the bolt's current spot and takes time in proportion to the distance left. Previously it jumped to the far end first. The reversal starts from rest (a tween, not a spring), which reads as the bolt stopping and coming back; it never jumps.
- Applied: the switch can be clicked again mid-slide; the spring retargets with its velocity. Five quick clicks end in the state of the last.
- Applied: nothing waits for an animation. State changes on the click; closing a flyout mid-entrance closes it.

### review-animations, improve-animations (self-audit)

| Before | After | Why |
| --- | --- | --- |
| Dropdown fade on `cubic-bezier(0.2, 0, 0, 1)` | `cubic-bezier(0.23, 1, 0.32, 1)` plus a 4 px drop | Entering elements ease out; a pure fade has no origin |
| Bolt restarted from its far end if interrupted | Starts from its current position, duration scaled by distance | Animate from where the element is |
| A window opened within 180 ms of a change replayed the whole throw from its own first frame | Each window records the throw generation when it opens; position comes from the change's clock | A window should draw the state, not replay a change it never saw |
| Switch knob jumped | Spring, gated on a click on that switch | Feedback for a direct action, without moving on reloads |
| Flyout content appeared at once over Mica | 160 ms fade and 6 px rise from the taskbar | Spatial consistency with the icon that opened it |

Verdict: approve, with the feel checks below still owed. Remaining finding I could not fix in my files: a flyout opened from the keyboard (Enter on the tray icon, Win+B) also plays its entrance, because the tray reports one `ToggleFlyout` for both (see the decisions in the report).

### find-animation-opportunities
- Taken: flyout entrance, switch knob, dropdown origin.
- Rejected, segmented control indicator slide: the fill and ink already say which option is chosen, the segments differ in width (a slide needs measured positions), and remove-animations lists sliding segmented controls among motion that rarely earns its place. Instant.
- Rejected, a crossfade when a dimension value changes (HDR Off to On) in the flyout and settings: those values change in the same moment as the throw, which is the one lead (choreograph); a second moving part would compete with it, and a crossfade between two words of different widths shows both at once. The text swaps; the brass color arrives with it.
- Rejected, a stagger on the flyout's rows: one entrance per container, the panel carries its content.

### remove-animations
- Nothing removed: each remaining animation passes the gate (occasional frequency, a named purpose, under 300 ms).

### choreograph
- Applied: one lead per event. Engaging: the bolt leads, the bolt's color is Together with its position, the dimension values and title are Static (they swap). Opening the flyout: the panel is the only entrance.
- Applied: one timing family per component. The switch's knob, track fill and edge are one spring, so they cannot drift apart.

### animation-performance
- Translated: gpui redraws the whole window on every animation frame (there is no compositor-only path), so the budget is kept by keeping animations short (at most 220 ms) and rare, and by animating only position offsets and opacity, never a size, so no layout changes size while they play. `relative()` offsets move an element without moving its neighbours.
- Translated: the switch spring stops asking for frames once within 0.1 px (`SWITCH_EPSILON`) instead of gpui's default 0.001.

### apple-design
- Applied: spatial consistency (the flyout comes out of the edge that holds the icon; the bolt moves on one axis), critically damped springs by default, motion starting from the current on-screen value.
- Translated: feedback on press-down is the `.active` fill on every control.

### Reduced motion (emil-design-eng, apple-design)
- Applied: with Windows "Animation effects" off, gpui draws every one-shot animation's end state and snaps every spring, and the bolt checks `cx.reduce_motion()` itself. States still change, nothing moves.
- Not possible: Emil keeps opacity under reduced motion. gpui's reduce-motion flag ends the whole animation, fade included; doing better would mean bypassing gpui's handling everywhere. Not worth it for a 120 to 160 ms fade.

### Feel checks owed on Windows
- The flyout's rise reads as coming out of the taskbar, not as a nudge, given that only the content moves inside a window and Mica backdrop that appear at once; check DWM does not also animate the popup window, which would double it.
- The switch spring at 0.15 s feels like about 150 ms and settles without a visible tail.
- Release a game mid-throw (start and quit within 180 ms, or fake it with two snapshots) and watch the bolt turn around.
- Slow it down: set `motion::*` durations 5x in a local build and step through.

### fix-layout-shift
- Applied: segmented controls no longer bold the selected option, which widened it and shifted its neighbours (`src/ui/controls.rs`).
- Applied (motion pass): the switch knob moves by a relative offset inside a track of fixed size, and the flyout's and dropdown's travel is a relative offset, so no animation changes anything's layout box; the flyout's window is still fitted to its content, not to the animated position.
- Not followed: "Remove game" grows to "Click again to remove". It is the last control in its row and the hint appears beside it at the same moment, so nothing under the pointer moves.

### break-ui
- Translated by reading: long exe names and game names truncate with an ellipsis (rail, flyout, pickers); multi-line TOML errors now show their first line only in the flyout and status bar (`config_error_line`).

### animation-vocabulary, ask-emil
- Not applicable: a glossary and a router.

### gestures
- Not applicable: no drag in the app. Its "bounce only after a drag applied force" rule is why the switch spring has none.

### learn-taste
- Not applicable: writes rules from your corrections; there were none this round.

### ui-research, pick-ui-library, prototype
- Not applicable: need a browser, a JS library choice, or a variant picker page.

### ask-sonner, animate-expo, mobile-native, write-swift
- Not applicable: React toasts, React Native, mobile web and Swift.

## Jakub Krehel

### better-interface, interface-review
- Applied: "Add game" is never disabled at rest. Empty Enter or click shows "Type the game's file name, like Overwatch.exe." under the field (`src/ui/settings.rs`).
- Applied: Escape takes back a pending Remove (`on_root_key`). The text field's comment already promised this. Inside a text field with unsaved edits, the first Escape puts back the field's text and the second takes back the Remove.

### state-machine
- Translated: used its state inventory as a checklist (rest, hover, pressed, focused, disabled, selected, loading, error) per control, not its throwaway page.
- Applied: the switch had no pressed state; it does now. A focused text field dimmed its own ring on hover; hover now applies only when unfocused (`src/ui/text_input.rs`).

### better-accessibility
- Translated: every pointer path has a keyboard path (Tab order, arrows in the rail and menus, Enter and Space via gpui's keyboard click, Escape).
- Not followed: field and quiet-button outlines are about 1.6:1 against the pane, short of 3:1. The old comment in `theme.rs` claimed 3:1; it now says what is true. Raising it is your call (see the report).
- Not followed: the Primary button's focus ring is its border turning from text color to secondary; visible, but weak. A real outer ring needs a box-shadow ring I could not check renders.

### better-writing
- Applied: one word per action across the tray menu and flyout ("Re-apply profile", "Pause watching", "Resume watching").
- Applied: toasts now say "Overwatch engaged", matching "Overwatch released" and the flyout.
- Applied: errors stop repeating their source ("Couldn't reach SteelSeries GG. SteelSeries GG is not running." is now the second sentence alone; same for displays and update checks).
- Applied: tooltip "Something needs a look." is now "Click for details."; tray "Check for updates (last check failed)" is now "Retry the update check"; "Up to date (0.1.0)" is now "Latch 0.1.0 is up to date".
- Applied: HDR errors read "turn HDR on for "AW3225QF"" instead of "on on" (`src/win/hdr.rs`).

### better-typography
- Translated: sizes stay at or above 12 px; exe names and paths keep Cascadia Mono. No changing numbers on screen, so tabular figures were not needed.

### better-colors
- Translated: tokens are by role already; brass only marks engaged.

### better-layout, better-ui
- Nothing changed: grouping by hairlines and space already matches DESIGN.md.

### break
- Translated by reading code against its scenario axes (long text, empty lists, failures); see break-ui.

### viewport-audit
- Not applicable: a browser width sweep. Its checks informed the truncation review.

### explain-interface, build-design
- Not applicable: explains websites from URLs; Figma to code.

### afk, upskill, variant
- Not applicable: overnight workflow, session-history tooling, a variant picker page.

## Hallmark (craft, interaction-and-states, microinteractions, dark-mode)
- Applied: the eight-state table drove the switch and text field fixes above.
- Applied: hover is one signal; the focus ring never animates; disabled controls dim and leave the tab order.
- Translated: "app screens" scope; controls 32 to 40 px. Motion marks a change of state or an arrival, never decoration: the throw, the switch spring, the dropdown (120 ms) and the flyout entrance (160 ms); see the Emil section for the full list.
- Not followed: tooltips (none in the app), toasts for success. Latch's toasts report an effect the screen cannot show (a game engaging while you play), which Hallmark allows.
- Dark mode: both palettes are derived, never pure black or white; elevation in dark is lighter. No change.

## unslop
- Applied: removed parentheses from tray labels and a colon that did not introduce a list ("Add the first one: type...").
- Not followed: "Config file error: ..." keeps a colon as a label before a value, like "HDR: On". Error codes stay in parentheses, "(error 31)", as reference, not prose.
- Every changed string checked: no em or en dashes, sentence case, no filler.
