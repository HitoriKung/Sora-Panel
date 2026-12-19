// Notifications: the bell in the top bar, a sound, the notifications page and notifications on this device.
import { state, h, t, icon, api, get, post, del, when, toast, act, btn, quiet, head, panel, page, go, refresh, formPanel, popup, count, clock, dayOf, byDay, parts } from "./core.js";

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
/** One notification. Inside a day only the time is shown. */
function line(n, o = {}) {
  const [i] = KIND[n.kind] || KIND.info, open = () => { o.close?.(); go(n.link); };
  return h("li", { class: "nrow " + n.kind + (n.seen ? "" : " new") },
    h(n.link ? "button" : "div", { type: n.link ? "button" : null, class: "nb", onclick: n.link ? open : null },
      h("span", { class: "ni", "aria-hidden": "true" }, icon(i)),
      h("span", { class: "nt" }, h("b", null, say(n, n.title)), n.body && h("span", { class: "ntext" }, say(n, n.body)),
        h("span", { class: "nwhen" }, n.sender ? t(`From ${n.sender}`) + " · " : "", o.day && dayOf(n.created_at) !== t("Today") ? clock(n.created_at) : ago(n.created_at))),
      !n.seen && h("span", { class: "ndot" }, h("span", { class: "sr" }, t("Unread")))),
    o.end);
}
const nothing = (title, text) => h("li", { class: "none" }, h("span", { class: "ni", "aria-hidden": "true" }, icon("bell")), h("b", null, t(title)), h("span", { class: "small muted" }, t(text)));
const calm = () => nothing("You are all caught up", "Finished jobs, backups, certificates and messages appear here.");
function paint() {
  document.querySelectorAll("[data-bell]").forEach((b) => { b.hidden = !box.unread; b.textContent = box.unread > 99 ? "99+" : count(box.unread); });
  document.querySelectorAll(".bell").forEach((b) => b.setAttribute("aria-label", box.unread ? t(`Notifications, ${box.unread} unread`) : t("Notifications")));
  const list = document.querySelector(".notes-pop ul");
  if (list) {
    const close = () => list.closest("[popover]")?.hidePopover();
    list.replaceChildren(...(box.items.length ? box.items.slice(0, 8).map((n) => line(n, { close })) : [calm()]));
    document.querySelector(".notes-pop .link").hidden = !box.unread;
  }
}
async function look(first) {
  try {
    const x = await get(box.last ? `/notes?after=${box.last}` : "/notes");
    const fresh = first ? [] : x.items;
    const have = new Set(x.items.map((n) => n.id)); // the page may have loaded the same ones meanwhile
    box.items = [...x.items, ...box.items.filter((n) => !have.has(n.id))].sort((a, b) => b.id - a.id).slice(0, 200);
    if (box.items[0]) box.last = Math.max(box.last, box.items[0].id);
    box.unread = x.unread;
    paint();
    if (fresh.length) {
      if (document.visibilityState === "visible") { ring(); fresh.slice(0, 3).reverse().forEach((n) => toast(say(n, n.title), n.kind === "bad")); }
      if (/^#\/notifications\/?$/.test(location.hash)) refresh();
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
    h("div", { class: "nf" }, h("a", { href: "#/notifications" }, t("All notifications")), h("a", { class: "btn quiet", href: "#/notifications/settings", "aria-label": t("Notification settings"), title: t("Notification settings") }, icon("gear"))));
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
let only = false;
page("notifications", async (tab = "") => {
  const me = state.me.user, staff = me.role !== "user";
  const x = await get("/notes");
  box.items = x.items; box.unread = x.unread; if (x.items[0]) box.last = Math.max(box.last, x.items[0].id); paint();
  if (!SHEETS[tab] || (tab === "send" && !staff)) tab = "";
  return [head("Notifications", "Finished jobs, problems and messages in one place."),
    parts("Notifications", "notifications", tab, [["", "All notifications", "bell", box.unread], staff && ["send", "Send", "horn"], ["settings", "Settings", "gear"]]),
    await SHEETS[tab](me)];
});
const SHEETS = {
  "": () => {
    const list = h("ul", { class: "notes big" }), seg = h("div", { class: "seg", role: "group", "aria-label": t("Show") }), acts = h("div", { class: "row" }), top = h("div", { class: "ntools" }, seg, acts);
    const draw = () => {
      const rows = only ? box.items.filter((n) => !n.seen) : box.items;
      top.hidden = !box.items.length;
      seg.replaceChildren(...[[false, "All"], [true, "Unread"]].map(([v, l]) => h("button", { type: "button", "aria-pressed": String(only === v), onclick: () => { only = v; draw(); } }, t(l))));
      acts.replaceChildren(...[box.items.some((n) => !n.seen) && btn("Mark all as read", () => act(readAll, null, refresh), { class: "quiet" }),
        box.items.some((n) => n.seen) && btn("More", (e) => popup(e, [["Clear read", "trash", () => act(() => del("/notes"), "Cleared", async () => { box.items = box.items.filter((n) => !n.seen); refresh(); })]]), { icon: "dots", iconOnly: true, class: "quiet" })].filter(Boolean));
      list.replaceChildren(...(rows.length ? byDay(rows, (n) => n.created_at, (n) => line(n, { day: true, end: quiet("Delete", "trash", async () => {
        if (await act(() => del(`/notes/${n.id}`))) { box.items = box.items.filter((m) => m.id !== n.id); if (!n.seen) box.unread = Math.max(0, box.unread - 1); refresh(); }
      }) })) : [only && box.items.length ? nothing("Nothing unread", "Everything here has been read.") : calm()]));
    };
    draw();
    return h("section", { class: "panel nbox" }, top, list);
  },
  settings: async () => {
    const sub = await current().catch(() => null), blocked = canPush() && Notification.permission === "denied";
    const sound = h("select", { id: "snd", onchange: async (e) => { const { saveLook } = await import("./shell.js"); await saveLook({ sound: e.target.value }); wake(); ring(e.target.value); } },
      SOUNDS.map(([k, l]) => h("option", { value: k, selected: (Look.get().sound || "chime") === k }, t(l))));
    const why = !canPush() ? (isSecureContext ? "This browser cannot show notifications from websites." : "Notifications on this device need the panel to be opened over HTTPS.") : blocked ? "Notifications are blocked for this site. Allow them in the settings of the browser, then reload the page." : "";
    const row = (ic, title, text, ...end) => h("div", { class: "setrow" }, h("span", { class: "lface", "aria-hidden": "true" }, icon(ic)), h("div", { class: "setwhat" }, title, h("p", { class: "small muted" }, t(text))), h("div", { class: "row" }, end));
    return h("section", { class: "panel setrows" },
      row("bell", h("label", { for: "snd" }, t("Sound for new notifications")), "Plays while the panel is open in front of you.", sound, btn("Play", () => { wake(); setTimeout(() => ring(sound.value), 30); })),
      row("app", h("b", null, t("On this device"), " ", sub && tag2("On", "good")), why || "Get notifications on this phone or computer even when the panel is closed. Free, and nothing to install.",
        why ? null : sub ? [btn("Send a test", () => act(() => post("/notes/push/test"), "Test sent. It arrives in a few seconds.")), btn("Turn off", () => act(turnOff, "Turned off for this device", refresh), { class: "quiet" })]
          : btn("Turn on", () => act(turnOn, "Notifications are on for this device", refresh), { class: "main" })));
  },
  send: async (me) => {
    const admin = me.role === "admin", users = (await get("/users")).filter((u) => u.id !== me.id);
    const form = formPanel("Send a notification", [
      { name: "to", label: "To", type: "select", value: admin ? "everyone" : "customers", options: admin ? TO_ADMIN : TO_RESELLER },
      { name: "user_id", label: admin ? "Account" : "Customer", type: "select", options: users.map((u) => [u.id, `${u.username}${u.role === "reseller" ? " (" + t("Reseller") + ")" : ""}`]), show: (v) => v.to === "user" },
      { name: "kind", label: "Kind", type: "select", value: "message", options: [["message", "Message"], ["info", "News"], ["good", "Good news"], ["warn", "Attention"], ["bad", "Problem"]] },
      { name: "title", label: "Title", required: true, placeholder: t("Maintenance tonight at 23:00") },
      { name: "body", label: "Text", type: "area", rows: 3, hint: "Shown under the title, also on phones and computers that turned notifications on." },
    ], async (v) => {
      const r = await post("/notes/send", { ...v, user_id: Number(v.user_id) || 0 });
      toast(r.sent === 1 ? "Sent to 1 account" : `Sent to ${r.sent} accounts`);
      form.reset();
    }, "Send");
    form.classList.add("sendnote");
    return form;
  },
};
const tag2 = (l, k) => h("span", { class: "tag " + k }, t(l));
