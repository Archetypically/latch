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

### emil-design-eng, review-animations, improve-animations, animate
- Applied: dropdowns fade in over 120 ms with the DESIGN.md curve when the pointer opens them (`src/ui/settings.rs` `fade_in`, `src/ui/theme.rs` `motion::MICRO`). Closing is instant.
- Applied: keyboard-opened dropdowns show at once (frequency rule: keys never animate).
- Translated: the throw already follows the rules (one moment, ease-out, transform-like position, reduced motion shows the end state). Left as is.
- Not followed: "exits faster than enters". DESIGN.md makes the release 220 ms against a 180 ms throw so letting go reads slower; that is a deliberate brand choice.
- Not followed: a sliding switch knob. gpui has no transition, and a keyed animation would also play on every window open (better-motion: skip state animation on first render). The knob stays instant.

### interrupt-ui
- Not followed: the throw restarts from its endpoint if a game starts and stops within 180 ms, instead of from the bolt's current spot. It cannot happen in practice (the runtime polls slower than that).

### find-animation-opportunities, remove-animations
- Applied: one opportunity taken (the dropdown); nothing removed, since the only other motion is the throw.

### fix-layout-shift
- Applied: segmented controls no longer bold the selected option, which widened it and shifted its neighbours (`src/ui/controls.rs`).
- Not followed: "Remove game" grows to "Click again to remove". It is the last control in its row and the hint appears beside it at the same moment, so nothing under the pointer moves.

### break-ui
- Translated by reading: long exe names and game names truncate with an ellipsis (rail, flyout, pickers); multi-line TOML errors now show their first line only in the flyout and status bar (`config_error_line`).

### apple-design
- Translated: feedback on press-down (every control has an `.active` state now, the switch included); spatial consistency (the bolt always moves along one axis).

### animation-performance
- Translated: opacity only, no layout properties animated.

### choreograph
- Not applicable: nothing animates together.

### animation-vocabulary, ask-emil
- Not applicable: a glossary and a router.

### gestures
- Not applicable: no drag in the app.

### learn-taste
- Not applicable: writes rules from your corrections; there were none this round.

### ui-research, pick-ui-library, prototype
- Not applicable: need a browser, a JS library choice, or a variant picker page.

### ask-sonner, animate-expo, mobile-native, write-swift
- Not applicable: React toasts, React Native, mobile web and Swift.

## Jakub Krehel

### better-interface, interface-review
- Applied: "Add game" is never disabled at rest. Empty Enter or click shows "Type the game's file name, like Overwatch.exe." under the field (`src/ui/settings.rs`).
- Applied: Escape takes back a pending Remove (`on_root_key`). The text field's comment already promised this.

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
- Translated: "app screens" scope; controls 32 to 40 px, motion is state only (micro 120 ms, the throw).
- Not followed: tooltips (none in the app), toasts for success. Latch's toasts report an effect the screen cannot show (a game engaging while you play), which Hallmark allows.
- Dark mode: both palettes are derived, never pure black or white; elevation in dark is lighter. No change.

## unslop
- Applied: removed parentheses from tray labels and a colon that did not introduce a list ("Add the first one: type...").
- Not followed: "Config file error: ..." keeps a colon as a label before a value, like "HDR: On". Error codes stay in parentheses, "(error 31)", as reference, not prose.
- Every changed string checked: no em or en dashes, sentence case, no filler.
