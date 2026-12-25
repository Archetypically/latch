# Skills ledger: website

The website polish pass, Friday, December 18, 2026, on `wip/polish-site`. Each
section covers one skill folder. "Translated" means a web rule turned into
something else. The site already runs on the web, so that almost always reads
N/A. File refs sit under `site/public/`. I had no browser, so I rendered
nothing here.

## Hallmark

- **Applied:**
  - Re-ran the Floor and the gates through sloplint: 0 FAIL, 0 WARN.
  - Ran the hero and finish reviews in-thread, per gates.md §6, and recorded them in the stamp (`styles.css`, line 7).
  - The finish review found two issues, and I fixed both:
    - The copy button changed width with its label. Its labels now share one cell (`index.html`, `styles.css`).
    - The config paragraph said a broken edit keeps the config. It now says Latch keeps it.
  - Microinteractions: the copy confirmation lasts 2.5s, and screen readers announce it (`app.js`).
  - Dark mode: the browser bar colour now follows a saved theme (`app.js`).
  - Kept the page at 450 visible words by dropping "Windows only" from the FAQ.
- **Translated:** N/A.
- **Exceptions:**
  - Render-tier checks (folds, screenshots). I had no browser here, and the stamp says so.
  - Sloplint reports false FAILs when it runs on `public/` directly, because it can't resolve `/styles.css`. The README has a workaround.

## Emil Kowalski

### emil-design-eng

- **Applied:**
  - Hover styles sit behind `(hover: hover) and (pointer: fine)` (`styles.css`).
  - One press scale for every button.
  - Theme switches no longer animate colours element by element (`app.js`).
- **Translated:** N/A.
- **Applied (Evan's call):** "Exits faster than enters". The release now takes 150ms against the 180ms throw.

### review-animations

- **Applied:** Audited every transition. All use `--ease-latch` (an ease-out) and run under 300ms. Fixed the issues under the other Emil skills.
- **Translated:** N/A.
- **Exceptions:** None.

### interrupt-ui

- **Applied:** Nothing. The throw, the labels and the switch all use transitions, so they retarget mid-flight. The keeper's 120ms `seat` keyframe ends too soon to need interrupting.
- **Translated:** N/A.
- **Exceptions:** None.

### improve-animations

- **Applied:** Rewrote reduced motion (see motion below).
- **Translated:** N/A.
- **Exceptions:** Blur to mask the label crossfade. DESIGN.md's motion has no blur, and at 120ms and 4px any double exposure passes quickly.

### animate

- **Applied:** No new animation. Nothing on the page lacked feedback.
- **Translated:** N/A.
- **Exceptions:** None.

### choreograph

- **Applied:** Kept the existing order: the bolt lands, then HDR, then Sonar 80ms later.
- **Translated:** N/A.
- **Exceptions:** None.

### animation-performance

- **Applied:** Confirmed that only `transform`, `opacity` and colours animate. No layout properties animate.
- **Translated:** N/A.
- **Exceptions:** None.

### remove-animations

- **Applied:** Theme switches now apply without any transition (`app.js`). I added no scroll reveals.
- **Translated:** N/A.
- **Exceptions:** None.

### fix-layout-shift

- **Applied:**
  - The theme toggle and copy button no longer appear late. CSS places them from first paint through the `js` class (`theme-init.js`, `styles.css`).
  - The copy button keeps a fixed width.
  - `scrollbar-gutter: stable`, so moving between `/` and the 404 page doesn't shift the content sideways.
- **Translated:** N/A.
- **Exceptions:** Width and height attributes on the inline SVGs. The CSS that sizes them blocks rendering, so they never shift.

### break-ui

- **Applied:** Checked the 320px width by arithmetic. The `#how` table needs about 313px but has 280px. Under 40rem its headings now wrap and its cells close up (`styles.css`). I have not verified this.
- **Translated:** N/A.
- **Exceptions:** None.

### find-animation-opportunities

- **Applied:** None. The page has one idea, the throw, and adding motion would dilute it.
- **Translated:** N/A.
- **Exceptions:** None.

### gestures

- **Applied:** N/A. The page has no drag or swipe.
- **Translated:** N/A.
- **Exceptions:** None.

### apple-design

- **Applied:** None.
- **Translated:** N/A.
- **Exceptions:** A crossfade on theme change, to avoid an abrupt brightness jump. A user who presses the toggle expects an instant switch, and a view transition adds code for little gain.

### mobile-native

- **Applied:**
  - `-webkit-tap-highlight-color: transparent`.
  - `touch-action: manipulation` on links, buttons and labels.
  - 44px targets on coarse pointers.
  - The `theme-color` meta follows the chosen theme.
- **Translated:** N/A.
- **Exceptions:** None.

### animation-vocabulary, ask-emil, learn-taste, ui-research, pick-ui-library, prototype

N/A for all six. Each holds a reference or a workflow, with no rule to audit against.

### animate-expo, ask-sonner, write-swift

N/A for all three. They cover React Native, Sonner and Swift, and the site uses none of them.

### README, ui-cheatsheet, performance-cheatsheet

I read these in full and used them through the skills above.

## Jakub Krehel

### better-accessibility

- **Applied:**
  - Reduced motion drops the movement of the bolt, the switch knob, the label slide, the keeper seat and the press scale, and keeps the fades.
  - Forced-colours styles for the switch (`styles.css`).
  - The config `<pre>` has a named `role="region"`, because screen readers treat `aria-label` on a plain `pre` unreliably (`index.html`).
  - Screen readers announce copy results (`app.js`).
  - 44px touch targets.
- **Translated:** N/A.
- **Exceptions:** None.

### better-motion

- **Applied:** One press value, 0.96. The label swap travels 4px. Theme changes suppress transitions.
- **Translated:** N/A.
- **Exceptions:** Its 150ms press. DESIGN.md fixes all micro motion at 120ms.

### better-ui

- **Applied:** The theme icon keeps a 1.5px stroke at 18px through `vector-effect` (`styles.css`).
- **Translated:** N/A.
- **Exceptions:** None.

### better-interface

- **Applied:** Used for severity and coverage in this pass.
- **Translated:** N/A.
- **Exceptions:** None.

### better-layout

- **Applied:** The 320px table fix (see break-ui above).
- **Translated:** N/A.
- **Exceptions:** The section links hide under 40rem. The page takes one short scroll, so a menu would need a new design. Your call.

### better-typography

- **Applied:** Added `-moz-osx-font-smoothing` beside the WebKit property. `font-synthesis: none` on body; every font in the stack ships a bold and the page sets no italics, so it loses nothing.
- **Translated:** N/A.
- **Exceptions:**
  - Its curly quotes win over unslop's straight quotes in rendered text.

### better-colors

- **Applied:** Measured every text and background pair the page uses, in both themes. Each passes AA; light brass on paper scores lowest at 4.65:1. One token pair fails and the page never draws it: light brass on brass-fill gets 4.16:1 over paper-2 (3.90:1 over paper), so the light chip sets its text in ink through `--color-chip-text`.
- **Translated:** N/A.
- **Exceptions:** None.

### better-writing

- **Applied:** The copy button's status messages ("Config copied", "Copy failed") follow its done and failed patterns.
- **Translated:** N/A.
- **Exceptions:** None.

### interface-review

- **Applied:** Reviewed my own diff against its removed-signals list. A narrower rule replaced the blanket reduced-motion rule.
- **Translated:** N/A.
- **Exceptions:** None.

### viewport-audit

- **Applied:** Followed `no-browser.md`. Only the table might overflow.
- **Translated:** N/A.
- **Exceptions:** Screenshots. I had no browser.

### break, state-machine, variant, explain-interface, build-design, upskill, afk

N/A for all seven. Each builds a harness page, works from a design source or runs a separate workflow, and none of that applies to a finished page.

## unslop

- **Applied:**
  - The config sentence now names Latch as the actor (rule 32).
  - The FAQ admin answer now reads "It runs as you, with no service and no UAC prompt."
  - The rest of the page already passed.
- **Translated:** N/A.
- **Exceptions:** Rule 19, straight quotes. Rendered text keeps its typographic apostrophes, per better-typography.
