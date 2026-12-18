# Skills ledger: website

The website polish pass, Friday, December 18, 2026, on `wip/polish-site`. Each
section covers one skill folder. "Translated" means a web rule turned into
something else. On the site, which is itself web, that is almost always N/A.
File refs are under `site/public/`. No browser was available, so nothing here
was rendered.

## Hallmark

- **Applied:**
  - Re-ran the Floor and the gates through sloplint: 0 FAIL, 0 WARN.
  - Ran the hero and finish reviews in-thread, per gates.md §6, and recorded them in the stamp (`styles.css`, line 7).
  - The finish review found two issues, both fixed:
    - The copy button changed width with its label. Its labels now share one cell (`index.html`, `styles.css`).
    - The config paragraph said a broken edit keeps the config. It now says Latch keeps it.
  - Microinteractions: the copy confirmation lasts 2.5s and is announced (`app.js`).
  - Dark mode: the browser bar colour now follows a saved theme (`app.js`).
  - Kept the page at 450 visible words by dropping "Windows only" from the FAQ.
- **Translated:** N/A.
- **Not followed:**
  - Render-tier checks (folds, screenshots). There is no browser here, so the stamp says so.
  - Sloplint reports false FAILs when it runs on `public/` directly, because it can't resolve `/styles.css`. The workaround is in the README.

## Emil Kowalski

### emil-design-eng

- **Applied:**
  - Hover is gated behind `(hover: hover) and (pointer: fine)` (`styles.css`).
  - One press scale for every button.
  - Theme switches no longer animate colours element by element (`app.js`).
- **Translated:** N/A.
- **Not followed:** "Exits faster than enters". The release takes 220ms and the throw 180ms. That is DESIGN.md's call: the release reads as a deliberate un-latch. Your call if you want it flipped.

### review-animations

- **Applied:** Audited every transition. All use `--ease-latch` (an ease-out) and run under 300ms. Fixed the issues listed under the other Emil skills.
- **Translated:** N/A.
- **Not followed:** None.

### interrupt-ui

- **Applied:** None needed. The throw, the labels and the switch all use transitions, so they retarget mid-flight. The keeper's 120ms `seat` keyframe is too short to need interrupting.
- **Translated:** N/A.
- **Not followed:** None.

### improve-animations

- **Applied:** Rewrote reduced motion (see motion below).
- **Translated:** N/A.
- **Not followed:** Blur to mask the label crossfade. DESIGN.md's motion has no blur, and at 120ms and 4px any double exposure is brief.

### animate

- **Applied:** No new animation. Nothing on the page lacked feedback.
- **Translated:** N/A.
- **Not followed:** None.

### choreograph

- **Applied:** Kept the existing order: the bolt lands, then HDR, then Sonar 80ms later.
- **Translated:** N/A.
- **Not followed:** None.

### animation-performance

- **Applied:** Confirmed that only `transform`, `opacity` and colours animate. No layout properties animate.
- **Translated:** N/A.
- **Not followed:** None.

### remove-animations

- **Applied:** Theme switches now apply without any transition (`app.js`). No scroll reveals were added.
- **Translated:** N/A.
- **Not followed:** None.

### fix-layout-shift

- **Applied:**
  - The theme toggle and copy button no longer appear late. CSS places them from first paint through the `js` class (`theme-init.js`, `styles.css`).
  - The copy button keeps a fixed width.
  - `scrollbar-gutter: stable`, so moving between `/` and the 404 page doesn't shift the content sideways.
- **Translated:** N/A.
- **Not followed:** Width and height attributes on the inline SVGs. The CSS that sizes them blocks rendering, so they never shift.

### break-ui

- **Applied:** Checked the 320px width by arithmetic. The `#how` table needs about 313px but has 280px. Under 40rem its headings now wrap and its cells close up (`styles.css`). This is a lead, not verified.
- **Translated:** N/A.
- **Not followed:** None.

### find-animation-opportunities

- **Applied:** None. The page has one idea, the throw, and adding motion would dilute it.
- **Translated:** N/A.
- **Not followed:** None.

### gestures

- **Applied:** N/A. The page has no drag or swipe.
- **Translated:** N/A.
- **Not followed:** None.

### apple-design

- **Applied:** None.
- **Translated:** N/A.
- **Not followed:** A crossfade on theme change, to avoid an abrupt brightness jump. An instant switch is what a user who presses the toggle expects, and a view transition adds code for little gain.

### mobile-native

- **Applied:**
  - `-webkit-tap-highlight-color: transparent`.
  - `touch-action: manipulation` on links, buttons and labels.
  - 44px targets on coarse pointers.
  - The `theme-color` meta follows the chosen theme.
- **Translated:** N/A.
- **Not followed:** None.

### animation-vocabulary, ask-emil, learn-taste, ui-research, pick-ui-library, prototype

N/A for all six. Each is a reference or a workflow skill with no rule to audit against.

### animate-expo, ask-sonner, write-swift

N/A for all three. They cover React Native, Sonner and Swift, and the site uses none of them.

### README, ui-cheatsheet, performance-cheatsheet

Read in full, and used through the skills above.

## Jakub Krehel

### better-accessibility

- **Applied:**
  - Reduced motion is gentler, not zero: the bolt, the switch knob, the label slide, the keeper seat and the press scale are gone, and the fades stay.
  - Forced-colours styles for the switch (`styles.css`).
  - The config `<pre>` is a named `role="region"`, because `aria-label` on a plain `pre` is unreliable (`index.html`).
  - Copy results are announced (`app.js`).
  - 44px touch targets.
- **Translated:** N/A.
- **Not followed:** None.

### better-motion

- **Applied:** One press value, 0.96. The label swap travels 4px. Theme changes suppress transitions.
- **Translated:** N/A.
- **Not followed:** Its 150ms press. DESIGN.md fixes all micro motion at 120ms.

### better-ui

- **Applied:** The theme icon keeps a 1.5px stroke at 18px through `vector-effect` (`styles.css`).
- **Translated:** N/A.
- **Not followed:** None.

### better-interface

- **Applied:** Used for severity and coverage in this pass.
- **Translated:** N/A.
- **Not followed:** None.

### better-layout

- **Applied:** The 320px table fix (see break-ui above).
- **Translated:** N/A.
- **Not followed:** The section links hide under 40rem. The page is one short scroll, so a menu would be a new design. Your call.

### better-typography

- **Applied:** Added `-moz-osx-font-smoothing` beside the WebKit property. `font-synthesis: none` on body; every font in the stack ships a bold and the page sets no italics, so nothing is lost.
- **Translated:** N/A.
- **Not followed:**
  - Its curly quotes win over unslop's straight quotes in rendered text.

### better-colors

- **Applied:** Measured every text and background pair the page uses, in both themes. Each passes AA; the lowest is light brass on paper at 4.65:1. One token pair fails and the page never draws it: light brass on brass-fill is 4.16:1 over paper-2 (3.90:1 over paper), so the light chip sets its text in ink through `--color-chip-text`.
- **Translated:** N/A.
- **Not followed:** None.

### better-writing

- **Applied:** The copy button's status messages ("Config copied", "Copy failed") follow its done and failed patterns.
- **Translated:** N/A.
- **Not followed:** None.

### interface-review

- **Applied:** Reviewed my own diff against its removed-signals list. The blanket reduced-motion rule was replaced with a narrower one, not removed.
- **Translated:** N/A.
- **Not followed:** None.

### viewport-audit

- **Applied:** Followed `no-browser.md`. The table is the only width lead.
- **Translated:** N/A.
- **Not followed:** Screenshots. There is no browser.

### break, state-machine, variant, explain-interface, build-design, upskill, afk

N/A for all seven. Each builds a harness page, works from a design source or runs a separate workflow, and none of that applies to a finished page.

## unslop

- **Applied:**
  - The config sentence now names Latch as the actor (rule 32).
  - The FAQ admin answer now reads "It runs as you, with no service and no UAC prompt."
  - The rest of the page already passed.
- **Translated:** N/A.
- **Not followed:** Rule 19, straight quotes. Rendered text keeps its typographic apostrophes, per better-typography.
