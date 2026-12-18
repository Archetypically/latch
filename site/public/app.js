// Small enhancements. The page works without this file: the hero simulation
// runs on CSS alone, and the theme follows the system.

(() => {
  const root = document.documentElement;
  const dark = window.matchMedia("(prefers-color-scheme: dark)");
  const themeColors = document.querySelectorAll('meta[name="theme-color"]');
  const chrome = { light: "#f7f7f5", dark: "#161616" };

  // Theme toggle: flips between light and dark and remembers the choice.
  const toggle = document.querySelector(".theme-toggle");
  const effective = () => root.dataset.theme || (dark.matches ? "dark" : "light");
  const paint = () => {
    const now = effective();
    root.dataset.effectiveTheme = now;
    // A saved choice can differ from the system, so the browser bar follows
    // the page rather than each meta tag's media query.
    if (root.dataset.theme) {
      themeColors.forEach((meta) => meta.setAttribute("content", chrome[now]));
    }
    if (toggle) {
      toggle.querySelector(".visually-hidden").textContent =
        now === "dark" ? "Switch to light theme" : "Switch to dark theme";
    }
  };
  // Every colour on the page changes at once, so per-element colour
  // transitions would only make the switch arrive in pieces. The class lives
  // in styles.css because the CSP blocks injected style elements.
  const withoutTransitions = (change) => {
    root.classList.add("no-transitions");
    change();
    void root.offsetHeight;
    requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("no-transitions")));
  };
  if (toggle) {
    toggle.addEventListener("click", () => {
      const next = effective() === "dark" ? "light" : "dark";
      withoutTransitions(() => {
        root.dataset.theme = next;
        paint();
      });
      try {
        localStorage.setItem("theme", next);
      } catch {
        /* storage may be unavailable */
      }
    });
  }
  dark.addEventListener("change", () => withoutTransitions(paint));
  paint();

  // Hero simulation: announce each engage and release, the way the app's
  // toast names what changed.
  const game = document.getElementById("game");
  const status = document.getElementById("demo-status");
  if (game && status) {
    game.addEventListener("change", () => {
      status.textContent = game.checked
        ? "Overwatch started. Latch engaged: HDR on, Sonar game preset Overwatch."
        : "Overwatch quit. Latch released: HDR off, Sonar game preset Flat.";
    });
  }

  // Copy the example config. The three labels share one cell, so the button
  // keeps the width of the longest and nothing beside it moves.
  const copy = document.querySelector(".copy");
  const copyStatus = document.getElementById("copy-status");
  const example = document.getElementById("config-example");
  // Without the Clipboard API, or when it refuses, select the config so
  // Ctrl+C copies it.
  const selectExample = () => {
    const range = document.createRange();
    range.selectNodeContents(example);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  };
  if (copy && example) {
    if (!navigator.clipboard) {
      copy.hidden = true;
    } else {
      let timer;
      copy.addEventListener("click", async () => {
        let state = "done";
        try {
          await navigator.clipboard.writeText(example.textContent);
        } catch {
          state = "failed";
          selectExample();
        }
        copy.dataset.state = state;
        if (copyStatus) {
          copyStatus.textContent =
            state === "done"
              ? "Config copied"
              : "Copy failed. The config is selected; press Ctrl+C to copy it.";
        }
        clearTimeout(timer);
        timer = setTimeout(() => {
          copy.dataset.state = "idle";
          if (copyStatus) copyStatus.textContent = "";
        }, 2500);
      });
    }
  }
})();
