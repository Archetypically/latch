# Latch visual design

One design language for the app (tray icon, flyout, settings window) and the
website. Change it here first, then in code.

## Character

Quiet, precise, mechanical. A latch engages; a latch releases. Latch is a
piece of good hardware: you notice it when it clicks into place, and never
otherwise. No gaming-RGB energy, no glow, no neon, no gradients for their own
sake, no mascots.

The one moment of delight is the throw: the instant a game starts and the
latch engages. Spend motion and accent color there and almost nowhere else.

## The mark

A keeper (the strike plate: a bracket open on one side) and a bolt (a short
rounded bar). The bolt's position is the state.

- **Idle:** the bolt sits back, clear of the keeper.
- **Engaged:** the bolt is thrown into the keeper. The bolt takes the accent.
- **Attention:** a dimension failed or the config is broken. A small notch
  marks the mark's corner in the attention color; the bolt keeps its
  position, so you can still read idle or engaged.

It must read at 16 px on light and dark taskbars. Draw it on a pixel grid,
not as an illustration. The SVG source is `assets/latch.svg`; the tray
renders state variants from `src/win/icon.rs` at the exact pixel size.

## Color

Neutrals carry everything. Hue appears only as state.

| Token | Dark | Light |
| --- | --- | --- |
| Background | `#161616` | `#F7F7F5` |
| Surface (raised) | `#1F1F1E` | `#FFFFFF` |
| Text | `#ECECEA` | `#1A1A19` |
| Secondary text | `#9A9A96` | `#62625E` |
| Hairline | white 9% | black 9% |
| Hover fill | white 5% | black 4% |
| Selected fill, controls | white 8% | black 6% |
| Accent: brass (engaged) | `#D4AD62` | `#8C6A2C` |
| Accent fill (engaged chip) | brass 16% | brass 14% |
| Attention | `#F07060` | `#C2410C` |

Brass means "engaged". Do not use it for links, buttons or decoration. Focus
rings are 1 px secondary text, like smolcast. Secondary text keeps at least
4.5:1 on its background.

## Type

- App: Segoe UI Variable (system), falling back to Segoe UI. Executable names
  and file paths in Cascadia Mono, falling back to Consolas.
- Sizes (app): title 20, section 14 semibold, body 14, secondary 12.
- Sentence case everywhere. Labels are the body face, never tracked caps.

## Space and shape

- 4 px grid. Window padding 24, section gap 24, row height 40, control
  height 32.
- Radii: window 8, controls 6, chips and key caps 4.
- Hairline dividers instead of boxes. No card inside a card.
- Windows 11: Mica behind the settings window and flyout, real dark mode,
  follow the system theme.

## Motion

- The throw: the bolt slides into the keeper over 180 ms,
  `cubic-bezier(0.2, 0, 0, 1)`. Release slides back over 150 ms, same curve:
  the exit is the faster of the two (Emil Kowalski's rule).
- Arrivals: the flyout fades in and travels 6 px out of the taskbar edge
  over 160 ms, `cubic-bezier(0.23, 1, 0.32, 1)`. Closing is instant.
- Switches: the knob slides on a critically damped spring (0.15 s response,
  about 150 ms, no bounce), only when the user flips it. Held, the knob
  follows the pointer 1:1 and widens 4 px; released, it springs to the
  nearer side.
- Segmented controls: the selection fill slides to the clicked option on
  the switch's spring. Keys move it at once.
- Setup: page content arrives in up to three parts, 240 ms each, 70 ms
  apart, rising 8 px. It is seen once, so it can take longer than settings.
  The last page throws the bolt (install) or releases it (uninstall).
- Grace notes in settings: a new or moved game's row slides in 6 px over
  200 ms; "Saved" fades in fast and out slowly; Remove's confirm window
  drains linearly along the button.
- Everything else: 120 ms opacity or position, never bounce, never animate
  layout size.
- Respect reduced motion: state changes still show, without the slide.

## Words

Follow the unslop rules (`cursor/plugins` pstack/skills/unslop): plain words,
sentence case, no em dashes, no hype. Name the mechanism: "Turns HDR on when
Overwatch starts", not "Elevate your gaming".
