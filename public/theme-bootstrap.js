// Aplica el tema antes del primer paint (mismo criterio que
// useThemeStore: localStorage "fichio-theme" → prefers-color-scheme).
//
// Vive en public/ (no inline) para que la CSP estricta del webview pueda
// usar script-src 'self' sin 'unsafe-inline'. Es render-blocking a
// propósito: corre antes de que React monte y evita el flash de tema.
(function () {
  try {
    var t = localStorage.getItem("fichio-theme");
    if (t !== "light" && t !== "dark") {
      t = window.matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark";
    }
    if (t === "dark") document.documentElement.classList.add("dark");
    document.documentElement.style.colorScheme = t;
  } catch (e) {}
})();
