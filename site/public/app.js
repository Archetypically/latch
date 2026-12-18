// Small enhancements. The page works without this file: the hero simulation
// runs on CSS alone, and the theme follows the system.

(() => {
  const root = document.documentElement;
  const dark = window.matchMedia("(prefers-color-scheme: dark)");

  // Theme toggle: flips between light and dark and remembers the choice.
  const toggle = document.querySelector(".theme-toggle");
  const effective = () => root.dataset.theme || (dark.matches ? "dark" : "light");
  const paint = () => {
    const now = effective();
    root.dataset.effectiveTheme = now;
    if (toggle) {
      toggle.querySelector(".visually-hidden").textContent =
        now === "dark" ? "Switch to light theme" : "Switch to dark theme";
    }
  };
  if (toggle) {
    toggle.hidden = false;
    toggle.addEventListener("click", () => {
      const next = effective() === "dark" ? "light" : "dark";
      root.dataset.theme = next;
      try {
        localStorage.setItem("theme", next);
      } catch {
        /* storage may be unavailable */
      }
      paint();
    });
  }
  dark.addEventListener("change", paint);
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

  // Copy the example config.
  const copy = document.querySelector(".copy");
  const example = document.getElementById("config-example");
  if (copy && example && navigator.clipboard) {
    copy.hidden = false;
    let timer;
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(example.textContent);
        copy.textContent = "Copied";
      } catch {
        copy.textContent = "Copy failed";
      }
      clearTimeout(timer);
      timer = setTimeout(() => {
        copy.textContent = "Copy";
      }, 1600);
    });
  }
})();
