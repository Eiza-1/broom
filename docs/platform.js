// Works out which download fits this visitor. "phone" and "other" have none.
function platformOf(nav) {
  const hint = (nav.userAgentData && nav.userAgentData.platform || "").toLowerCase();
  const ua = (nav.userAgent || "").toLowerCase();
  // iPads say they are Macs, but no Mac has a touch screen.
  const ipad = /macintosh/.test(ua) && nav.maxTouchPoints > 1;
  if (ipad || /android|iphone|ipad|ipod|windows phone/.test(ua) || hint === "android" || hint === "ios") return "phone";
  if (/cros/.test(ua) || hint === "chrome os" || hint === "chromium os") return "other";
  if (hint === "windows" || /windows nt/.test(ua)) return "windows";
  if (hint === "macos" || /macintosh|mac os x/.test(ua)) return "mac";
  if (hint === "linux" || /linux|x11/.test(ua)) return /aarch64|arm/.test(ua) ? "other" : "linux";
  return "other";
}
if (typeof module !== "undefined") module.exports = platformOf;
