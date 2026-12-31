// Detección liviana de mobile/tablet webview (Android/iOS) para elegir flujos
// SAF/share en lugar de pickers de carpeta desktop-only.

export function isMobilePlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent ?? "";
  if (/Android|iPhone|iPad|iPod/i.test(ua)) return true;
  // iPadOS en modo escritorio se presenta como Macintosh con touch.
  return /Macintosh/i.test(ua) && (navigator.maxTouchPoints ?? 0) > 1;
}
