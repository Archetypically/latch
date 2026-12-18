// Applies a saved theme before first paint, so a visitor whose saved choice
// differs from the system never sees the wrong one flash. Loaded as a file
// because the CSP in _headers allows no inline script. app.js owns the toggle.
// The js class lets the stylesheet give script-only controls their place from
// the first frame, so nothing moves when app.js runs.
document.documentElement.classList.add("js");
try {
  const saved = localStorage.getItem("theme");
  if (saved === "dark" || saved === "light") {
    document.documentElement.dataset.theme = saved;
  }
} catch {
  /* storage may be unavailable */
}
