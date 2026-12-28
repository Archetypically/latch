// Applies a saved theme before first paint, so a visitor whose saved choice
// differs from the system never sees the wrong one flash. A file of its own,
// because the CSP in _headers allows no inline script. app.js owns the toggle.
// The js class lets the stylesheet give script-only controls their place from
// the first frame, so nothing moves when app.js runs. data-effective-theme
// picks the toggle's icon; setting it here keeps the icon from flipping when
// app.js runs.
(() => {
  const root = document.documentElement;
  root.classList.add("js");
  try {
    const saved = localStorage.getItem("theme");
    if (saved === "dark" || saved === "light") {
      root.dataset.theme = saved;
    }
  } catch {
    /* the browser may block storage */
  }
  const dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  root.dataset.effectiveTheme = root.dataset.theme || (dark ? "dark" : "light");
})();
