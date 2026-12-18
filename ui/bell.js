// Notifications: the bell in the top bar, a sound, the notifications page and notifications on this device.
import { state, h, t, icon, api, get, post, del, when, toast, act, btn, quiet, head, panel, page, go, refresh, formPanel, count } from "./core.js";

const KIND = { good: ["check", "Done"], info: ["horn", "News"], warn: ["warn", "Attention"], bad: ["x", "Problem"], message: ["mail", "Message"] };
const box = { items: [], unread: 0, last: 0, timer: 0 };

/** Text the panel wrote is translated. Text a person wrote stays as written. */
const say = (n, s) => (n.sender ? s : t(s));
function ago(at) {
  const s = Date.now() / 1000 - at;
  if (s < 60) return t("Just now");
  if (s < 3600) return t(`${Math.floor(s / 60)} min ago`);
  if (s < 86400) return t(`${Math.floor(s / 3600)} h ago`);
  return when(at);
}

// ---- Sound, made in the browser: nothing to download ----
let ears = null;
const wake = () => { try { ears ??= new AudioContext(); if (ears.state === "suspended") ears.resume(); } catch { /* no sound on this browser */ } };
addEventListener("pointerdown", wake, { once: true, capture: true });
addEventListener("keydown", wake, { once: true, capture: true });
export const SOUNDS = [["chime", "Chime"], ["pop", "Soft pop"], ["bell", "Small bell"], ["off", "No sound"]];
export function ring(kind = Look.get().sound || "chime") {
  if (kind === "off" || !ears || ears.state !== "running") return;
  const at = ears.currentTime + 0.02, out = ears.createGain();
  out.gain.value = 0.18;
  out.connect(ears.destination);
  const tone = (f, start, len, type = "sine", peak = 1) => {
    const o = ears.createOscillator(), g = ears.createGain();
    o.type = type; o.frequency.setValueAtTime(f, at + start);
    g.gain.setValueAtTime(0.0001, at + start);
    g.gain.exponentialRampToValueAtTime(peak, at + start + 0.012);
    g.gain.exponentialRampToValueAtTime(0.0001, at + start + len);
    o.connect(g).connect(out);
    o.start(at + start); o.stop(at + start + len + 0.05);
    return o;
  };
  if (kind === "pop") { const o = tone(520, 0, 0.16, "sine"); o.frequency.exponentialRampToValueAtTime(900, at + 0.08); }
  else if (kind === "bell") { tone(1318, 0, 0.9, "sine", 0.8); tone(2637, 0, 0.5, "sine", 0.25); tone(3951, 0, 0.25, "sine", 0.1); }
  else { tone(880, 0, 0.35, "sine", 0.9); tone(1318.5, 0.12, 0.55, "sine", 0.8); }
}

// ---- The bell ----
function line(n, close) {
  const [i] = KIND[n.kind] || KIND.info, open = () => { close?.(); if (n.link) go(n.link); };
  return h("li", { class: "note " + n.kind + (n.seen ? "" : " new") },
    h(n.link ? "button" : "div", { type: n.link ? "button" : null, class: "nb", onclick: n.link ? open : null },
      h("span", { class: "ni", "aria-hidden": "true" }, icon(i)),
      h("span", { class: "nt" }, h("b", null, say(n, n.title)), n.body && h("span", { class: "small muted" }, say(n, n.body)),
        h("span", { class: "small muted when" }, n.sender ? t(`From ${n.sender}`) + " · " : "", ago(n.created_at)))));
}
function paint() {
  document.querySelectorAll("[data-bell]").forEach((b) => { b.hidden = !box.unread; b.textContent = box.unread > 99 ? "99+" : count(box.unread); });
  document.querySelectorAll(".bell").forEach((b) => b.setAttribute("aria-label", box.unread ? t(`Notifications, ${box.unread} unread`) : t("Notifications")));
  const list = document.querySelector(".notes-pop ul");
  if (list) {
    const close = () => list.closest("[popover]")?.hidePopover();
    list.replaceChildren(...(box.items.length ? box.items.slice(0, 30).map((n) => line(n, close)) : [h("li", { class: "none" }, icon("check"), h("b", null, t("You are all caught up")), h("span", { class: "small muted" }, t("Finished jobs, backups, certificates and messages appear here.")))]));
  }
}
async function look(first) {
  try {
    const x = await get(box.last ? `/notes?after=${box.last}` : "/notes");
    const fresh = first ? [] : x.items;
    box.items = box.last ? [...x.items, ...box.items].slice(0, 200) : x.items;
    if (box.items[0]) box.last = Math.max(box.last, box.items[0].id);
    box.unread = x.unread;
    paint();
    if (fresh.length) {
      if (document.visibilityState === "visible") { ring(); fresh.slice(0, 3).reverse().forEach((n) => toast(say(n, n.title), n.kind === "bad")); }
      dispatchEvent(new Event("notes"));
    }
  } catch { /* signed out or away: the next look tries again */ }
}
/** Starts looking for news. Called after sign in. */
export function listen() {
  clearInterval(box.timer);
  Object.assign(box, { items: [], unread: 0, last: 0 });
  look(true);
  box.timer = setInterval(() => document.visibilityState === "visible" && state.me && look(), 20000);
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && state.me && look());
}
export function stop() { clearInterval(box.timer); }

/** The bell button and its list. */
export function bell() {
  const b = h("button", { type: "button", class: "tool bell", "aria-label": t("Notifications"), title: t("Notifications") }, icon("bell"), h("b", { class: "badge", "data-bell": "", hidden: !box.unread }, count(box.unread)));
  const pop = h("div", { class: "drop right notes-pop", popover: "auto" },
    h("div", { class: "nh" }, h("b", null, t("Notifications")), h("button", { type: "button", class: "link", "data-stay": "", onclick: readAll }, t("Mark all as read"))),
    h("ul", { class: "notes" }),
    h("a", { class: "nf", href: "#/notifications" }, t("All notifications and settings")));
  pop.addEventListener("click", (e) => e.target.closest("a") && pop.hidePopover());
  pop.addEventListener("toggle", (e) => {
    const on = e.newState === "open";
    b.setAttribute("aria-expanded", on);
    if (on) {
      const r = b.getBoundingClientRect();
      pop.style.top = r.bottom + 6 + "px";
      pop.style.left = Math.max(8, Math.min(innerWidth - pop.offsetWidth - 8, r.right - pop.offsetWidth)) + "px";
      paint();
    } else if (box.unread) readAll();
  });
  b.setAttribute("aria-haspopup", "true");
  b.setAttribute("aria-expanded", "false");
  b.popoverTargetElement = pop;
  queueMicrotask(paint);
  return [b, pop];
}
async function readAll() {
  box.items.forEach((n) => (n.seen = 1));
  box.unread = 0;
  paint();
  try { await post("/notes/read", { all: true }); } catch { /* shown again on the next look */ }
}

// ---- This device ----
const canPush = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window && isSecureContext;
async function current() {
  if (!canPush()) return null;
  const reg = await navigator.serviceWorker.getRegistration("/");
  return reg ? reg.pushManager.getSubscription() : null;
}
const bytes = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (s.length % 4)) % 4)), (c) => c.charCodeAt(0));
async function turnOn() {
  if ((await Notification.requestPermission()) !== "granted") throw new Error("Notifications are blocked for this site. Allow them in the settings of the browser, then try again.");
  const { key } = await get("/notes/push");
  const reg = await navigator.serviceWorker.register("/sw.js", { scope: "/" });
  await navigator.serviceWorker.ready;
  let sub = await reg.pushManager.getSubscription();
  // A subscription made for another key cannot be used.
  if (sub && btoa(String.fromCharCode(...new Uint8Array(sub.options.applicationServerKey || []))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "") !== key) { await sub.unsubscribe(); sub = null; }
  sub ??= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: bytes(key) });
  await post("/notes/push", sub.toJSON());
}
async function turnOff() {
  const sub = await current();
  if (!sub) return;
  await api("DELETE", "/notes/push", { endpoint: sub.endpoint });
  await sub.unsubscribe();
}

// ---- The page ----
const TO_ADMIN = [["everyone", "Everybody (customers and resellers)"], ["customers", "All customers"], ["resellers", "All resellers"], ["admins", "Other administrators"], ["user", "One account"]];
const TO_RESELLER = [["customers", "All my customers"], ["user", "One customer"]];
page("notifications", async () => {
  const x = await get("/notes"), admin = state.me.user.role === "admin", staff = state.me.user.role !== "user";
  const sub = await current().catch(() => null), blocked = canPush() && Notification.permission === "denied";
  box.items = x.items; box.unread = x.unread; if (x.items[0]) box.last = Math.max(box.last, x.items[0].id); paint();
  const sound = h("select", { id: "snd", onchange: async (e) => { const { saveLook } = await import("./shell.js"); await saveLook({ sound: e.target.value }); wake(); ring(e.target.value); } },
    SOUNDS.map(([k, l]) => h("option", { value: k, selected: (Look.get().sound || "chime") === k }, t(l))));
  const device = !canPush() ? h("p", { class: "small muted" }, t(isSecureContext ? "This browser cannot show notifications from websites." : "Notifications on this device need the panel to be opened over HTTPS."))
    : blocked ? h("div", { class: "note warn" }, t("Notifications are blocked for this site. Allow them in the settings of the browser, then reload the page."))
    : h("div", { class: "row" }, sub
      ? [tag2("On for this device", "good"), btn("Send a test", () => act(() => post("/notes/push/test"), "Test sent. It arrives in a few seconds.")), btn("Turn off", () => act(turnOff, "Turned off for this device", refresh), { class: "quiet" })]
      : [btn("Turn on for this device", () => act(turnOn, "Notifications are on for this device", refresh), { class: "main", icon: "bell" })]);
  let users = [];
  if (staff) users = (await get("/users")).filter((u) => u.id !== state.me.user.id);
  const send = staff && formPanel("Send a notification", [
    { name: "to", label: "To", type: "select", value: admin ? "everyone" : "customers", options: admin ? TO_ADMIN : TO_RESELLER },
    { name: "user_id", label: admin ? "Account" : "Customer", type: "select", options: users.map((u) => [u.id, `${u.username}${u.role === "reseller" ? " (" + t("Reseller") + ")" : ""}`]), show: (v) => v.to === "user" },
    { name: "kind", label: "Kind", type: "select", value: "message", options: [["message", "Message"], ["info", "News"], ["good", "Good news"], ["warn", "Attention"], ["bad", "Problem"]] },
    { name: "title", label: "Title", required: true, placeholder: t("Maintenance tonight at 23:00") },
    { name: "body", label: "Text", type: "area", rows: 3, hint: "Shown under the title, also on phones and computers that turned notifications on." },
  ], async (v) => {
    const r = await post("/notes/send", { ...v, user_id: Number(v.user_id) || 0 });
    toast(r.sent === 1 ? "Sent to 1 account" : `Sent to ${r.sent} accounts`);
    document.querySelector(".sendnote")?.reset();
  }, "Send");
  if (send) send.classList.add("sendnote");
  const all = box.items;
  return [head("Notifications", "Finished jobs, backups, certificates, problems and messages from your hosting provider, in one place.",
    h("div", { class: "row" }, btn("Mark all as read", () => act(readAll, null, refresh), { icon: "check" }), all.some((n) => n.seen) && btn("Clear read", () => act(() => del("/notes"), "Cleared", async () => { box.items = box.items.filter((n) => !n.seen); refresh(); }), { class: "quiet" }))),
    h("div", { class: "cols notes-page" },
      panel("All notifications", h("ul", { class: "notes big" }, all.length ? all.map((n) => { const li = line(n); li.append(quiet("Delete", "trash", async () => { await act(() => del(`/notes/${n.id}`)); box.items = box.items.filter((m) => m.id !== n.id); li.remove(); })); return li; })
        : h("li", { class: "none" }, icon("check"), h("b", null, t("You are all caught up")), h("span", { class: "small muted" }, t("Finished jobs, backups, certificates and messages appear here."))))),
      h("div", null,
        panel("Sound", h("div", null, h("label", { for: "snd" }, t("Sound for new notifications")), h("div", { class: "join" }, sound, btn("Play", () => { wake(); setTimeout(() => ring(sound.value), 30); })),
          h("p", { class: "small muted" }, t("Plays while the panel is open in front of you.")))),
        panel("On this device", h("div", null, h("p", { class: "small muted" }, t("Get notifications on this phone or computer even when the panel is closed. Free, and nothing to install.")), device)),
        send)),
  ];
});
const tag2 = (l, k) => h("span", { class: "tag " + k }, t(l));
