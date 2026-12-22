// Shows notifications of the panel on this device, also while the panel is closed.
// The text arrives in English; for Thai it is translated with the panel's own Thai texts.
let thai = null;
async function words() {
  if (thai) return thai;
  thai = new Map();
  try {
    const src = await (await fetch("/th.js", { credentials: "same-origin" })).text();
    for (const m of src.matchAll(/^\s*("(?:[^"\\]|\\.)*"): ("(?:[^"\\]|\\.)*"),?$/gm)) thai.set(JSON.parse(m[1]), JSON.parse(m[2]));
  } catch { /* English then */ }
  return thai;
}
/** Like t() in the panel: the exact text, or a text with {} for names and numbers. */
function tr(map, s) {
  if (!s || !map.size) return s;
  if (map.has(s)) return map.get(s);
  for (const [k, v] of map) {
    if (!k.includes("{}")) continue;
    const parts = k.split("{}").map((p) => p.replace(/[.*+?^$()|[\]\\]/g, "\\$&"));
    const m = s.match(new RegExp("^" + parts.join("(.+?)") + "$"));
    if (m) { let i = 1; return v.replace(/\{\d?\}/g, () => m[i++] ?? ""); }
  }
  return s;
}
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("push", (e) => {
  e.waitUntil((async () => {
    let d = {};
    try { d = e.data.json(); } catch { d = { title: e.data?.text() || "" }; }
    const map = d.lang === "th" ? await words() : new Map();
    await self.registration.showNotification(tr(map, d.title) || "New notification", { body: tr(map, d.body) || "", ...(d.icon ? { icon: d.icon } : {}), data: { url: d.url || "/" }, tag: d.url || undefined, renotify: true });
  })());
});
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const url = e.notification.data?.url || "/";
  e.waitUntil((async () => {
    const open = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const here = open.find((c) => new URL(c.url).origin === new URL(url, self.location.origin).origin);
    if (here) { await here.focus(); return here.navigate ? here.navigate(url).catch(() => null) : null; }
    return self.clients.openWindow(url);
  })());
});
