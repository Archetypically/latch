# Latch visual design

One design language for the app (tray icon, flyout, settings window) and the
website. Change it here first, then in code.

## Character

Quiet and mechanical, like a good door latch: you notice it when it clicks
into place, and not otherwise. No RGB glow, no neon, no gradients for their
own sake, no mascots.

The throw marks the instant a game starts and the latch engages. Spend motion
and accent color there and almost nowhere else.

## The mark

An L (the frame) and a square (the block) that seats in the L's crook. The L
stands for Latch and for the corner a thing fits into; the block shows the
state.

- **Idle:** the L alone, with an empty crook.
- **Engaged:** the block sits in the crook, one unit clear of the frame, in
  the accent.
- **Attention:** a dimension failed or the config has an error. The block sits
  in the crook in the mark's attention red with a 3-unit notch in its
  top-right corner, whether or not a game runs. The notch carries the state
  without color. The tray has one attention state, and in the flyout and the
  settings window the headline already names the engaged game.

On the 16-unit grid: stem x 2 to 6, foot y 10 to 14, both reaching 14; block x
7 to 14, y 2 to 9; the attention notch takes x 11 to 14, y 2 to 5, with square
edges. Outer corners round at 0.75 units, the inner corner does not. It must
read at 16 px on light and dark taskbars. Draw it on a pixel grid, not as an
illustration. `assets/latch.svg` holds the SVG source; the tray renders state
variants from `src/win/icon.rs` at the exact pixel size.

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
| Attention, the mark's block | `#D93A2B` | `#7A1A10` |

Brass means "engaged". Do not use it for links, buttons or decoration. Focus
rings use 1 px of secondary text, like smolcast. Secondary text keeps at least
4.5:1 on its background.

## Type

- App: Segoe UI Variable (system), falling back to Segoe UI. Executable names
  and file paths in Cascadia Mono, falling back to Consolas.
- Sizes (app): title 20, section 14 semibold, body 14, secondary 12.
- Sentence case everywhere. Labels use the body face, never tracked caps.

## Icons

Every menu item, action and button has an icon: the flyout, the tray menu,
the settings rail, and the buttons in settings and setup. Three do not:

- **Cancel and Close:** the window's own X already says it.
- **Start with Windows in the tray menu:** Windows draws an icon in the check
  mark's place, and the check already shows on or off.
- **Rows of the search on Add a game:** each row already has its game's own
  icon. Only a file name that nothing installed matches gets the plus.

Rules:

- Use Windows' own font, Segoe Fluent Icons (Segoe MDL2 Assets on Windows 10).
  Latch ships no icon files, and never mixes in another set. Apps' own icons,
  below, make the one exception.
- One glyph, one meaning, on every surface. `src/win/glyph.rs` lists them; add
  to it there, and check that both fonts have the glyph.
- Size follows the text. A full-height icon draws 1.4 times as tall as the
  capitals beside it: a 14 px em with 14 px labels, 13 px with the tray
  menu's 12 px. With secondary text (the "Saved" check) the ems match. The
  window buttons keep Windows' 10 px.
- The plus fills less of its em than the rest, so it gets 16 px where they
  get 14.
- Icons center in a 16 px cell, so labels line up. Leave a gap of 6 px in
  buttons and 12 px in rows.
- An icon takes its label's ink, also while disabled. No icon takes brass.
- An action that flips shows what a click does, like its label: Pause, then
  Resume; the sun to turn HDR on, the small sun to turn it off.
- Setting values have none: the options of a segmented control, dropdown
  entries, switches.

### Apps' own icons

A game shows its own icon, in full color, wherever Latch names it as a thing
to pick or as the game that runs: the settings rail, the search, and the
headline of the flyout and of the settings status bar. It identifies the game
and never acts as a button or a state.

- 16 px, filling the cell the line icons center in: Windows' own small icon
  size, and as tall as a line icon looks. Latch reads it from the exe at the
  display's exact pixel size, so the window never scales it.
- Never recolor, outline or round the artwork, and give it no tile unless it
  would vanish: black on dark, or white on light. Then it sits on a 20 px tile
  in secondary text gray, 2 px past the icon on each side, corner radius 4. An
  icon counts as vanishing when under a tenth of it reaches 1.5:1 contrast
  with the background, so red, green, orange and blue ones have none.
- Without one, a game shows the controller and a running app the plain app
  glyph. The headlines show nothing: the mark beside them says enough.
- While Latch reads it, its place stays empty, so nothing flashes or moves.

## Space and shape

- 4 px grid. Window padding 24, section gap 24, row height 40, control
  height 32.
- Radii: window 8, controls 6, chips and key caps 4.
- Hairline dividers instead of boxes. No card inside a card.
- In the settings rail only the games scroll. Add a game and the pages below it
  stay in view, and no row shrinks. While some games sit out of view, a 2 px
  line in the rail's margin shows the list's position.
- A search field opens its list on focus, 4 px below it and as wide. Rows
  stand 48 px tall like the rail's: a name over the file name, and at the right
  edge one short note in secondary text. Six and a half rows show at most, and
  the half one hints at the rest. Neither the pointer nor a click takes the
  focus from the field.
- Every dropdown searches. Open, a search field takes its place, with the list
  4 px below it, or above it where that side has more room. Rows stand 32 px
  tall, seven and a half at most, with a check beside the current choice. The
  list stays on its side while someone types.
- Search forgives left-out letters and slips, and lists good matches first.
  Enter takes the highlighted row; on Add a game a loose match gets no
  highlight, so Enter alone adds nothing by mistake.
- An open list keeps the mouse wheel, also at its ends, so the page behind it
  stays still.
- Windows 11: Mica behind the settings window and flyout, real dark mode,
  follow the system theme.

## Motion

Motion answers the pointer, shows where something came from or marks a change.
Arrivals ease out on `cubic-bezier(0.23, 1, 0.32, 1)`. Things you move ride a
spring with no bounce. Every value lives in `src/ui/theme.rs` `motion`.

- **The throw leads.** The block drops into the crook from 2 units up and to
  the right, fading in, over 230 ms, `cubic-bezier(0.2, 0, 0, 1)`. Release
  lifts it out over 190 ms, same curve: exits run faster than entrances (Emil
  Kowalski's rule). A change halfway turns the block around where it stands.
- **Hover and press:** a control's fill fades in over 100 ms and out over
  180 ms. A press darkens it and pulls its edges in 1 px within 60 ms, then
  lets go over 190 ms.
- **The flyout** rises 12 px out of the taskbar edge as a whole window, over
  200 ms. It closes at once.
- **The rail:** the selection glides to the page you click, and the page comes
  8 px from that side over 200 ms. A new game's row fades in and moves 6 px
  over 250 ms while the others make room. A dragged row follows the pointer.
- **Switches** slide on a spring of about 190 ms. While you hold the knob, it
  follows the pointer and widens 4 px. The segmented fill slides on the same
  spring.
- **Actions report back.** A check replaces the icon for 1.2 s after Re-apply
  and Release all, growing from half size. A ring turns while Latch looks for
  an update. "Saved" fades in fast and out slowly. Remove's confirm window
  drains along the button.
- **Words that change** rise 4 px over 190 ms. An error drops in the same way,
  and shakes once if you repeat the mistake.
- **Dropdowns** drop 4 px over 150 ms and close at once.
- **The wheel over an open list** glides a notch on a spring of about 250 ms.
  Quick notches add up, and a turn back starts from the spot on screen. A
  touchpad moves the list directly.
- **Setup:** the first page arrives in up to three parts, 300 ms each, 90 ms
  apart, rising 8 px. Later pages arrive in one piece, and Back brings them
  from above. The mark stays put. The last page throws the block in (install)
  or lifts it out (uninstall).
- **The keyboard never waits.** Pages, menus, focus and the flyout change at
  once from the keyboard, and so does everything after a config reload. Only a
  switch slides on Space, and its setting has already changed.
- **Nothing** bounces, loops while idle, or animates a control's size.
- **With Windows' animation effects off,** nothing travels or shakes, and the
  fades stay.

## Words

Write in E-Prime: no form of "to be" (is, are, was, were, be, been, being, am,
or a contraction of one). Use the active voice too, and say who or what acts:
"Windows refused the switch", not "the switch was refused". Plain adjectives
can stay, as in "the installed copy", and so can the state words Engaged,
Released, Paused, Saved and Copied. This covers the app, setup, the log,
`--help`, the website, the README and these docs. Quotes keep their speaker's
words.

In the app, setup and the website, use the shortest phrase that gets the point
across. Skip "Latch" when the line already sits in Latch: "While the game
runs.", not "Latch sets HDR this way while the game runs."; "Could not reach
GitHub.", not "Latch could not reach GitHub to check for updates." Keep the
name where the reader could mistake who speaks, as in the tray tooltip, toasts
and Windows' own lists.

Follow Evan's unslop rules (`Archetypically/skills`) too: plain words,
sentence case, no em dashes, no hype. Name the mechanism: "Turns HDR on when
Overwatch starts", not "Elevate your gaming".
