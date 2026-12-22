// Small UI toolkit: DOM builder, API client, dialogs, tables, charts and the router.
// All text goes through textContent, so data from the server can never become markup.

import th from "./th.js";

export const state = { me: null, brand: null };
export const brandName = () => state.brand?.name || "SORA PANEL";
/** The picture of a brand: its logo, else a sign made from its name, else that of the panel. */
export const brandIcon = (b = state.brand) => b?.logo || (b?.name ? Look.mark(b.name, b.color) : "/logo.svg");

// ---- Language ----
// English is the source text. Keys with {} stand for a sentence with a name or number in it.
const DICT = { th }, shapes = {}, known = new Map();
function compile(lang) {
  return Object.entries(DICT[lang]).filter(([k]) => k.includes("{}")).sort((a, b) => b[0].length - a[0].length)
    .map(([k, v]) => [new RegExp("^" + k.split("{}").map((x) => x.replace(/[.*+?^$()|[\]\\{}]/g, "\\$&")).join("(.+?)") + "$", "s"), v]);
}
/** Translate a text of the panel itself. Never call it on names, files or other data of a customer. */
export function t(text) {
  const lang = Look.get().lang, d = DICT[lang];
  if (!d || typeof text !== "string" || !text) return text;
  if (Object.hasOwn(d, text)) return d[text];
  const key = lang + text;
  if (known.has(key)) return known.get(key);
  let out = text;
  for (const [re, v] of (shapes[lang] ||= compile(lang))) {
    const m = re.exec(text);
    if (m) { let i = 0; out = v.replace(/\{(\d?)\}/g, (_, n) => { const x = m[n ? Number(n) : ++i]; return Object.hasOwn(d, x) ? d[x] : x; }); break; }
  }
  if (known.size > 2000) known.clear();
  known.set(key, out);
  if (out === text && window.soraMissing) window.soraMissing.add(text);
  return out;
}
const locale = () => (Look.get().lang === "th" ? "th-TH-u-ca-gregory" : "en-GB");

export function h(tag, props, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "class") e.className = v;
    else if (k === "value" || k === "checked" || k === "disabled" || k === "srcdoc") e[k] = v;
    else if (k === "style") e.style.cssText = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...kids.flat(9).filter((x) => x != null && x !== false));
  return e;
}
export function svg(tag, props, ...kids) {
  const e = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(props || {})) k.startsWith("on") ? e.addEventListener(k.slice(2), v) : e.setAttribute(k, v);
  e.append(...kids.flat().filter((x) => x != null));
  return e;
}

const ICONS = {
  home: "M4 11l8-7 8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z",
  globe: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  file: "M6 3h8l4 4v14H6zM14 3v4h4",
  db: "M4 6c0-4 16-4 16 0v12c0 4-16 4-16 0zM4 6c0 4 16 4 16 0M4 12c0 4 16 4 16 0",
  mail: "M3 6h18v12H3zM3 7l9 7 9-7",
  dns: "M4 5h16v5H4zM4 14h16v5H4zM8 7.5h.01M8 16.5h.01",
  ftp: "M7 4v14M7 4L3.5 7.5M7 4l3.5 3.5M17 20V6M17 20l3.5-3.5M17 20l-3.5-3.5",
  clock: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3 2",
  app: "M4 5h16v14H4zM8 10l2.5 2L8 14M13 14h3",
  box: "M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8",
  users: "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM3 20c0-7 12-7 12 0M16 4.5a3.5 3.5 0 0 1 0 6M18 14.5c2 .8 3 2.7 3 5.5",
  plan: "M5 4h14v16H5zM9 9h6M9 13h6M9 17h3",
  power: "M12 3v8M7 6a8 8 0 1 0 10 0",
  chip: "M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4",
  shield: "M12 3l8 3v6c0 5-4 8-8 9-4-1-8-4-8-9V6z",
  list: "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01",
  gear: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
  out: "M14 4H5v16h9M10 12h11M17 8l4 4-4 4",
  menu: "M4 7h16M4 12h16M4 17h16",
  plus: "M12 5v14M5 12h14",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  edit: "M4 20l1-4L16 5l3 3L8 19z",
  up: "M12 19V6M6 11l6-6 6 6",
  down: "M12 4v12M6 11l6 6 6-6M5 20h14",
  back: "M15 5l-7 7 7 7",
  play: "M7 5l11 7-11 7z",
  stop: "M7 7h10v10H7z",
  redo: "M19 12a7 7 0 1 1-2-5l2 2M19 4v5h-5",
  link: "M14 5h5v5M19 5l-9 9M11 6H5v13h13v-6",
  key: "M15 9a4 4 0 1 0-4 4l1 0 2 2h2v2h2v2h3v-3z",
  login: "M10 4h9v16h-9M3 12h11M10 8l4 4-4 4",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16 16l5 5",
  sun: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.4 1.4M17.6 17.6L19 19M19 5l-1.4 1.4M6.4 17.6L5 19",
  moon: "M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5z",
  ticket: "M4 5h16v11H11l-5 4v-4H4zM8 9h8M8 12h5",
  brush: "M12 3a9 9 0 0 0 0 18c1.6 0 2-1 1.6-2-.6-1.6.4-3 2-3H18a3 3 0 0 0 3-3c0-5.5-4-10-9-10zM7.5 12h.01M9.5 7.8h.01M14.5 7.8h.01",
  badge: "M4 12V5h7l9 9-7 7zM8 9h.01",
  code: "M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14",
  cloud: "M7 18a4.5 4.5 0 0 1-.5-9 6 6 0 0 1 11.3 1.5A3.8 3.8 0 0 1 17.5 18z",
  user: "M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4.5 20c0-7 15-7 15 0",
  chev: "M7 10l5 5 5-5",
  x: "M6 6l12 12M18 6L6 18",
  phone: "M8 2h8a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2zM11 18h2",
  screen: "M3 4h18v12H3zM8 20h8M12 16v4",
  clip: "M21 11l-8.5 8.5a5 5 0 0 1-7-7L14 4a3.3 3.3 0 0 1 4.7 4.7l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4L15.5 7",
  reply: "M10 8L4 13l6 5M4 13h10a6 6 0 0 1 6 6",
  copy: "M9 9h11v11H9zM5 15V4h11",
  check: "M5 12.5l4.5 4.5L19 7.5",
  right: "M9 5l7 7-7 7",
  upward: "M12 20V5M6 11l6-6 6 6",
  downward: "M12 4v15M6 13l6 6 6-6",
  dots: "M12 5.5h.01M12 12h.01M12 18.5h.01",
  cut: "M6.5 9a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM6.5 20a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM8.5 8L20 18M8.5 16L20 6",
  paste: "M9 5H5v16h14V5h-4M9 3h6v4H9z",
  undo: "M8 5L4 9l4 4M4 9h10a5 5 0 0 1 0 10H9",
  folderplus: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6",
  fileplus: "M6 3h8l4 4v14H6zM12 10v6M9 13h6",
  image: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01",
  film: "M4 5h16v14H4zM10 9l5 3-5 3z",
  lines: "M6 3h8l4 4v14H6zM9 11h6M9 15h6",
  braces: "M9 4C6 4 8 11 5 12c3 1 1 8 4 8M15 4c3 0 1 7 4 8-3 1-1 8-4 8",
  table: "M4 5h16v14H4zM4 10h16M4 14.5h16M10 10v9",
  filter: "M4 5h16l-6 8v6l-4-2v-4z",
  save: "M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6",
  expand: "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5",
  eye: "M2.5 12c4-8 15-8 19 0-4 8-15 8-19 0zM12 9.2a2.8 2.8 0 1 0 0 5.6 2.8 2.8 0 0 0 0-5.6z",
  branch: "M7 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM7 16a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM17 6a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM7 8v8M17 10c0 4-10 1-10 6",
  warn: "M12 4l9.5 16.5h-19zM12 10v5M12 17.4v.4",
  bot: "M12 3v4M6 7h12a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM9 12v2M15 12v2M1.5 12v3M22.500 12v3",
  horn: "M4 10v5h3l8 4V6l-8 4zM18.5 9.5a4 4 0 0 1 0 6M8 15.5V20h3v-3",
  pulse: "M3 12h4l2.5-7 5 14 2.5-7h4",
  bug: "M8 9h8v6a4 4 0 0 1-8 0zM9 9a3 3 0 0 1 6 0M4 8l4 2.5M20 8l-4 2.5M3 14h5M16 14h5M4.5 20L8.5 17M19.5 20l-4-3",
  cone: "M9.5 4h5l4.5 15H5zM8 10h8M6.5 15h11M3 19.5h18",
  spark: "M12 3l2 6.500 6.500 2.500-6.500 2.500-2 6.500-2-6.500-6.500-2.500 6.500-2.500zM19 3v4M17 5h4",
  star: "M12 3.5l2.6 5.5 6 .8-4.400 4.200 1.100 6-5.300-2.900-5.300 2.900 1.100-6L3.400 9.800l6-.8z",
  lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
  inbox: "M4 13l2.500-8h11l2.500 8v6H4zM4 13h4.500l1.500 2.500h4l1.500-2.500H20",
  send: "M21 3L10.500 13.500M21 3l-6.500 18-4-7.500L3 9.500z",
  finger: "M6.5 17.5c.8-1.600 1-3.200 1-5.500a4.500 4.500 0 0 1 9 0c0 1.700-.1 3.300-.5 4.800M12 12c0 3.200-.5 5.700-1.800 8.200M14.700 20.300c.3-.9.6-1.700.8-2.600M4.200 14.500c.2-.8.3-1.600.3-2.500A7.500 7.500 0 0 1 16 5.700M18.400 8.200c.7 1.100 1.100 2.400 1.100 3.800 0 1.300-.1 2.600-.3 3.800",
  bell: "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0M12 3v2",
};
export const hasIcon = (n) => n in ICONS;
export const icon = (n) => {
  const s = svg("svg", { class: "i", viewBox: "0 0 24 24", "aria-hidden": "true" });
  s.append(svg("path", { d: ICONS[n] || "" }));
  return s;
};

// ---- API ----
let touched = Date.now();
for (const e of ["pointerdown", "keydown", "wheel", "touchmove"]) addEventListener(e, () => { touched = Date.now(); }, { passive: true, capture: true });
/** Some accounts want their password again before important steps. Resolves true when it was right. */
let asking;
const sure = () => (asking ??= dialog({ title: "Confirm that it is you", text: "Enter your password to go on. It is not asked again for 10 minutes.", label: "Continue", fields: [{ name: "current", label: "Password", type: "password", generate: false, required: true, autocomplete: "current-password" }], submit: (v) => api("POST", "/me/sure", v) }).finally(() => { asking = null; }));
export async function api(method, path, body, again) {
  const o = { method, headers: { "X-Sora": "1" } };
  // Asked by the page itself while nobody is there: does not keep the session open.
  if (state.me?.idle && Date.now() - touched > 60000) o.headers["X-Sora-Idle"] = "1";
  // Staff looking at the panel as a customer: the server answers as for a customer account.
  const as = localStorage.getItem("sora_view");
  if (as && (!state.me || state.me.user.username === as)) o.headers["X-Sora-View"] = "user";
  if (body instanceof FormData) o.body = body;
  else if (body) { o.body = JSON.stringify(body); o.headers["Content-Type"] = "application/json"; }
  let r;
  try { r = await fetch("/api" + path, o); } catch { throw new Error("The panel did not answer. Check that it is still running."); }
  const j = await r.json().catch(() => ({}));
  if (r.status === 401 && path !== "/login" && state.me) { state.me = null; document.querySelectorAll("dialog").forEach((d) => d.remove()); signedOut(j.error); }
  if (r.status === 428 && !again) { if (await sure()) return api(method, path, body, true); throw new Error("Nothing was changed, because the password was not entered"); }
  if (!r.ok) throw new Error(j.error || `The request failed (${r.status})`);
  return j;
}
export const get = (p) => api("GET", p);
export const post = (p, b) => api("POST", p, b || {});
export const put = (p, b) => api("PUT", p, b);
export const del = (p) => api("DELETE", p);
let signedOut = () => {};
export const onSignedOut = (f) => { signedOut = f; };

export function upload(path, files, progress) {
  return new Promise((ok, no) => {
    const f = new FormData();
    for (const x of files) f.append("file", x);
    const x = new XMLHttpRequest();
    x.open("POST", "/api" + path);
    x.setRequestHeader("X-Sora", "1");
    x.upload.onprogress = (e) => e.lengthComputable && progress?.(Math.round((e.loaded * 100) / e.total));
    x.onerror = () => no(new Error("The upload was interrupted"));
    x.onload = () => {
      let j = {};
      try { j = JSON.parse(x.responseText); } catch { /* handled by status */ }
      x.status < 300 ? ok(j) : no(new Error(j.error || `Upload failed (${x.status})`));
    };
    x.send(f);
  });
}

// ---- Formatting ----
export function size(n) {
  if (n == null) return "";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < 4) { n /= 1024; i++; }
  return `${i && n < 10 ? n.toFixed(1) : Math.round(n)} ${u[i]}`;
}
export const count = (n) => Number(n || 0).toLocaleString("en");
export const limit = (n, f = count) => (n === -1 ? t("Unlimited") : f(n));
const tr = t;
export function when(t) {
  if (!t) return tr("Never");
  const d = typeof t === "number" ? new Date(t * 1000) : new Date(t.replace(" ", "T") + "Z");
  return d.toLocaleString(locale(), { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
}
/** The day of a moment in words, as a heading over a list. */
export function dayOf(at) {
  const d = new Date(at * 1000), n = new Date(), ago = Math.round((new Date(n.getFullYear(), n.getMonth(), n.getDate()) - new Date(d.getFullYear(), d.getMonth(), d.getDate())) / 864e5);
  return ago <= 0 ? tr("Today") : ago === 1 ? tr("Yesterday") : d.toLocaleDateString(locale(), { day: "numeric", month: "long", year: "numeric" });
}
/** Rows under the day they belong to. */
export function byDay(rows, at, draw) {
  const out = []; let day;
  for (const r of rows) { const d = dayOf(at(r)); if (d !== day) { out.push(h("li", { class: "dayhead" }, h("h3", null, d))); day = d; } out.push(draw(r)); }
  return out;
}
export const siteUrl = (n, ssl) => {
  const s = state.me.server, p = ssl ? s.https_port : s.http_port;
  return `${ssl ? "https" : "http"}://${n}${p === (ssl ? 443 : 80) ? "" : ":" + p}/`;
};

// ---- Feedback ----
export function toast(msg, bad, action) {
  const box = document.getElementById("toasts");
  const el = h("div", { class: "toast" + (bad ? " bad" : "") }, t(msg), action && h("button", { type: "button", onclick: () => { el.remove(); action.run(); } }, t(action.label)));
  box.append(el);
  // the top layer keeps messages above an open dialog
  if (box.showPopover) { box.popover = "manual"; if (box.matches(":popover-open")) box.hidePopover(); box.showPopover(); }
  setTimeout(() => el.remove(), bad || action ? 8000 : 3500);
}
/** Run an action, report the result, then refresh the page. */
export async function act(fn, done, refresh) {
  try { const r = await fn(); if (done) toast(done); if (refresh) await refresh(); return r ?? true; } catch (e) { toast(e.message, true); return false; }
}

export const btn = (label, onclick, o = {}) =>
  h("button", { type: "button", class: "btn " + (o.class || ""), disabled: o.disabled, "aria-label": o.iconOnly ? t(label) : null, title: o.iconOnly ? t(label) : null,
    onclick: async (e) => { const b = e.currentTarget; b.disabled = true; try { await onclick(e); } finally { b.disabled = !!o.disabled; } } },
    o.icon && icon(o.icon), !o.iconOnly && t(label));
export const quiet = (label, ic, fn, danger) => btn(label, fn, { icon: ic, iconOnly: true, class: "quiet" + (danger ? " danger" : "") });
export const tag = (text, kind = "") => h("span", { class: "tag " + kind }, t(text));
export const statusTag = (s) => tag(s === "active" ? "Active" : "Suspended", s === "active" ? "good" : "bad");

export function password(n = 18) {
  const c = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789-_", out = [];
  const limit = 256 - (256 % c.length);
  while (out.length < n) for (const b of crypto.getRandomValues(new Uint8Array(n))) if (b < limit && out.length < n) out.push(c[b % c.length]);
  return out.join("");
}

/** A menu at the mouse. list: [label, icon, run, {key, danger}], 0 draws a line, anything false is left out. */
export function popup(e, list) {
  document.querySelectorAll(".drop.ctx").forEach((x) => x.remove());
  const back = document.activeElement, rows = list.filter((x) => x || x === 0).filter((x, i, a) => x || (i && a[i - 1] && a.slice(i).some(Boolean)));
  const box = h("div", { class: "drop ctx", popover: "auto", role: "menu", oncontextmenu: (x) => x.preventDefault(), onkeydown: (x) => {
    const b = [...box.querySelectorAll("button")], n = b.indexOf(document.activeElement), to = { ArrowDown: n + 1, ArrowUp: n - 1, Home: 0, End: b.length - 1 }[x.key];
    if (to != null) { x.preventDefault(); b[(to + b.length) % b.length].focus(); }
  } }, rows.map((x) => (x ? h("button", { type: "button", role: "menuitem", class: x[3]?.danger ? "danger" : null, onclick: () => { box.hidePopover(); x[2](); } }, icon(x[1]), h("span", null, t(x[0])), x[3]?.key && h("kbd", null, x[3].key)) : h("hr"))));
  document.body.append(box);
  box.addEventListener("toggle", (x) => { if (x.newState === "closed") { box.remove(); if (document.activeElement === document.body) back?.focus?.({ preventScroll: true }); } });
  box.showPopover();
  box.style.left = Math.max(8, Math.min(e.clientX, innerWidth - box.offsetWidth - 8)) + "px";
  box.style.top = Math.max(8, Math.min(e.clientY, innerHeight - box.offsetHeight - 8)) + "px";
  box.querySelector("button")?.focus({ preventScroll: true });
}

/** Hide the menus around a page, so that it has the whole window. */
export const solo = (on) => document.querySelector(".frame")?.classList.toggle("solo", on);
/** Open the code editor in a tab of its own, or here when the browser does not allow that. */
export function openEditor(uid, path, line) {
  const to = `#/edit/${uid}/${encodeURIComponent(path)}${line ? "/" + line : ""}`;
  if (!window.open(to, "_blank")) location.hash = to;
}

let seq = 0;
/** One form control. f: {name,label,type,value,options,hint,prefix,suffix,required,rows,min,max,placeholder} */
export function field(f) {
  const id = "f" + ++seq;
  let c;
  const base = { id, name: f.name, required: f.required, placeholder: t(f.placeholder), disabled: f.disabled };
  if (f.type === "check") {
    return h("div", { class: "field", "data-f": f.name }, h("label", { class: "check" }, h("input", { ...base, type: "checkbox", checked: !!f.value }), h("span", null, t(f.label), f.hint && h("span", { class: "hint" }, t(f.hint)))));
  }
  if (f.type === "select") {
    c = h("select", base, f.options.map((o) => { const [v, l] = Array.isArray(o) ? o : [o, o]; return h("option", { value: v }, t(l)); }));
    if (f.value != null) c.value = f.value;
  } else if (f.type === "area") c = h("textarea", { ...base, class: f.words ? "words" : null, rows: f.rows || 4, value: f.value ?? "", spellcheck: "false" });
  else c = h("input", { ...base, type: f.type || "text", value: f.value ?? "", min: f.min, max: f.max, autocomplete: f.autocomplete || (f.type === "password" ? "new-password" : "off"), spellcheck: "false" });
  let box = c;
  if (f.type === "password" && f.generate !== false) {
    box = h("div", { class: "join" }, c,
      btn("Show", (e) => { c.type = c.type === "password" ? "text" : "password"; e.currentTarget && (e.currentTarget.textContent = t(c.type === "password" ? "Show" : "Hide")); }),
      btn("Generate", () => { c.value = password(); c.type = "text"; c.dispatchEvent(new Event("input", { bubbles: true })); }));
  } else if (f.prefix || f.suffix) box = h("div", { class: "join" }, f.prefix && h("span", { class: "add" }, f.prefix), c, f.suffix && h("span", { class: "add" }, f.suffix));
  return h("div", { class: "field", "data-f": f.name }, h("label", { for: id }, t(f.label)), box, f.hint && h("div", { class: "hint" }, t(f.hint)));
}
export function values(form) {
  const v = {};
  for (const e of form.elements) if (e.name) v[e.name] = e.type === "checkbox" ? e.checked : e.type === "number" ? Number(e.value) : e.value;
  return v;
}
/** Hide fields whose `show` rule is false. Hidden fields are disabled, so they never block submit. */
function rules(form, fields) {
  const run = () => {
    const v = values(form);
    for (const f of fields) if (f.show) {
      const el = form.querySelector(`[data-f="${f.name}"]`), on = f.show(v);
      el.hidden = !on;
      el.querySelectorAll("input,select,textarea").forEach((c) => (c.disabled = !on));
    }
  };
  form.addEventListener("input", run);
  run();
}
export function group(fields) { return fields.map((f) => (f.pair ? h("div", { class: "two" }, f.pair.map(field)) : field(f))); }

/** Form inside a page panel. */
export function formPanel(title, fields, submit, label = "Save changes", extra) {
  const err = h("p", { class: "form-error", role: "alert" });
  const form = h("form", { class: "panel", onsubmit: async (e) => {
    e.preventDefault();
    const b = form.querySelector("[type=submit]");
    b.disabled = true; err.textContent = "";
    try { await submit(values(form)); } catch (x) { err.textContent = t(x.message); }
    b.disabled = false;
  } }, title && h("header", null, h("h2", null, t(title))), h("div", { class: "body" }, extra, group(fields), err), h("footer", null, h("button", { class: "btn main" }, t(label))));
  form.querySelector("footer button").type = "submit";
  rules(form, fields.flatMap((f) => f.pair || f));
  return form;
}

/** Modal form. Resolves with the result of submit, or undefined when cancelled. */
export function dialog({ title, text, fields = [], body, after, submit, label = "Save", danger, cancel = "Cancel", wide }) {
  return new Promise((done) => {
    let result;
    const err = h("p", { class: "form-error", role: "alert" });
    const form = h("form", { method: "dialog", onsubmit: async (e) => {
      e.preventDefault();
      if (!submit) return d.close();
      const b = form.querySelector(".go");
      b.disabled = true; err.textContent = "";
      try { result = (await submit(values(form))) ?? true; d.close(); } catch (x) { err.textContent = t(x.message); err.scrollIntoView({ block: "nearest" }); }
      b.disabled = false;
    } },
      h("div", { class: "dh" }, h("h2", { id: "dt" }, t(title)), text && h("p", null, t(text))),
      h("div", { class: "db" }, body, group(fields), after, err),
      h("div", { class: "df" }, submit && btn(cancel, () => d.close()), h("button", { class: "btn go " + (danger ? "solid-danger" : "main") }, submit ? t(label) : t("Close"))));
    const d = h("dialog", { class: wide, "aria-labelledby": "dt", onclose: () => { d.remove(); done(result); } }, form);
    document.body.append(d);
    rules(form, fields.flatMap((f) => f.pair || f));
    d.showModal();
    (form.querySelector(".db input:not([disabled]),.db select,.db textarea") || form.querySelector(".go")).focus();
  });
}
/** Ask before something destructive. Returns true after it has worked. */
export async function confirmDo(title, text, label, fn, done) {
  const r = await dialog({ title, text, label, danger: true, submit: async () => { const x = await fn(); if (x?.warning) toast(x.warning, true); return true; } });
  if (r) toast(done);
  return !!r;
}

// ---- Tables ----
/** cols: [{label, cell, num, acts, find}] */
export function table(rows, cols, empty, cls = "stack") {
  if (!rows.length) return h("div", { class: "empty" }, h("b", null, t(empty.title)), t(empty.text), empty.button && h("div", null, empty.button));
  return h("div", { class: "scroll" }, h("table", { class: cls },
    h("thead", null, h("tr", null, cols.map((c) => h("th", { class: c.num ? "r" : null, scope: "col" }, c.acts ? h("span", { class: "sr" }, t("Actions")) : c.raw ? c.label : t(c.label))))),
    h("tbody", null, rows.map((r) => h("tr", null, cols.map((c, i) => h("td", { class: c.acts ? "acts" : c.num ? "r" : null, "data-label": i && !c.acts ? (c.raw ? c.label : t(c.label)) : null }, c.cell(r))))))));
}
/** Panel with a title, optional search box and a table. */
export function listPanel(title, rows, cols, empty, o = {}) {
  const box = h("div", null, table(rows, cols, empty));
  const find = rows.length > 8 && o.find && h("label", { class: "find" }, h("span", { class: "sr" }, t("Search")), h("input", { type: "search", placeholder: t("Search"), oninput: (e) => {
    const q = e.target.value.toLowerCase();
    box.replaceChildren(table(rows.filter((r) => o.find(r).toLowerCase().includes(q)), cols, { title: "Nothing matches", text: "Try a shorter search." }));
  } }));
  return h("section", { class: "panel" }, h("header", null, h("h2", null, t(title)), h("div", { class: "row" }, find, o.actions)), box);
}
export const panel = (title, body, actions) => h("section", { class: "panel" }, h("header", null, h("h2", null, t(title)), actions), h("div", { class: "body" }, body));
export const head = (title, text, ...actions) => h("div", { class: "head" }, h("div", null, h("h1", null, t(title)), text && h("p", null, t(text))), h("div", { class: "row" }, actions));
/** Parts of one page: [address, name, icon, number]. */
export const parts = (name, base, now, list) => h("nav", { class: "tabs icons", "aria-label": t(name) }, list.filter(Boolean).map(([k, l, ic, n]) => h("a", { href: `#/${base}${k && "/" + k}`, "aria-current": k === now ? "page" : null }, icon(ic), t(l), n > 0 && h("span", { class: "tabn num" }, count(n)))));
/** Seconds from a moment as the server writes it, "2026-01-31 08:00:00" in UTC. */
export const stamp = (s) => Date.parse(String(s).replace(" ", "T") + "Z") / 1000;
export const copyText = (text) => act(async () => { try { await navigator.clipboard.writeText(String(text)); } catch { throw new Error("The browser did not allow copying. Select the text and press Ctrl+C."); } }, "Copied");
/** Values to type into another program, side by side, each with a button to copy it. A third entry leaves the button out. */
export const cells = (list) => h("dl", { class: "conn" }, list.filter(Boolean).map(([k, v, plain]) => h("div", null, h("dt", null, t(k)), h("dd", null, h("span", null, String(v)), !plain && quiet("Copy", "copy", () => copyText(v))))));
export const face = (ic) => h("span", { class: "lface", "aria-hidden": "true" }, icon(ic));
/** A row of a quiet list: picture, name, two columns and buttons. A click anywhere opens it. */
export const listRow = (o) => h("div", { class: "lrow" + (o.href || o.open ? "" : " still") + (o.cls ? " " + o.cls : ""), onclick: (o.href || o.open) && ((e) => e.target.closest("a,button,input,select") || String(getSelection()) || (o.open ? o.open() : go(o.href.slice(2)))) },
  o.face, h("div", null, o.href ? h("a", { class: "name", href: o.href }, o.name) : h("b", { class: "name" }, o.name), o.sub && h("div", { class: "small muted" }, o.sub)),
  h("div", { class: "lmid" }, o.mid), h("div", { class: "lstate" }, o.state), h("div", { class: "lacts" }, o.acts));
/** A quiet list in a panel, with a search box once it gets long. empty: [icon, title, text, button] */
export function quietList(rows, draw, o) {
  if (!rows.length) return h("div", { class: "lempty" }, h("span", { class: "lface big" }, icon(o.empty[0])), h("h2", null, t(o.empty[1])), h("p", { class: "muted" }, t(o.empty[2])), o.empty[3]);
  const body = h("div"), show = (q) => { const l = rows.filter((r) => !q || o.find(r).toLowerCase().includes(q)); body.replaceChildren(...(l.length ? l.map(draw) : [h("div", { class: "empty" }, h("b", null, t("Nothing matches")), t("Try a shorter search."))])); };
  show("");
  const search = o.find && rows.length > 6 && h("label", { class: "find wholefind" }, h("span", { class: "sr" }, t("Search")), h("input", { type: "search", placeholder: t("Search"), oninput: (e) => show(e.target.value.trim().toLowerCase()) }));
  return h("div", null, search, h("div", { class: "llist" }, body));
}
export const facts = (list) => h("dl", { class: "facts" }, list.filter(Boolean).map(([k, v]) => [h("dt", null, t(k)), h("dd", null, v)]));
/** Somebody who was invited may do only what was ticked. Everybody else may do everything here. */
export const may = (right) => !state.me.help || state.me.help.rights.includes(right);
/** The address of a folder on the files page. For somebody who was invited it starts at the website. */
export const folderLink = (uid, path) => { const f = state.me.help?.folder; return `#/files/${uid}/${encodeURIComponent(f ? (path === f ? "" : path.startsWith(f + "/") ? path.slice(f.length + 1) : path) : path)}`; };
export const staff = () => state.me.user.role !== "user";
export const ownerCol = { label: "Account", cell: (r) => r.owner };

// ---- Charts: one series, one hue, so the title names it ----
export function days(rows, n) {
  const m = new Map(rows.map((r) => [r.day, r])), out = [];
  for (let i = n - 1; i >= 0; i--) { const d = new Date(Date.now() - i * 864e5).toISOString().slice(0, 10); out.push(m.get(d) || { day: d, hits: 0, bytes: 0 }); }
  return out;
}
export const dayName = (d) => (typeof d === "string" ? new Date(d + "T00:00Z") : d).toLocaleDateString(locale(), { day: "numeric", month: "short", timeZone: typeof d === "string" ? "UTC" : undefined });
export const clock = (t, exact) => new Date(t * 1000).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit", second: exact ? "2-digit" : undefined, hour12: false });
/** A round end and round steps for an axis. Sizes step in powers of two, so their labels stay short. */
export function scale(top, bytes, most = 4) {
  top = Math.max(bytes ? 1024 : 4, top);
  const unit = bytes ? 1024 ** Math.floor(Math.log(top) / Math.log(1024)) : 1, v = top / unit, mag = 10 ** Math.floor(Math.log10(v));
  const step = ([1, 2, 2.5, 5, 10].map((x) => (x * mag) / 10).concat([1, 2, 2.5, 5, 10].map((x) => x * mag)).find((s) => v / s <= most && (bytes || (s >= 1 && Number.isInteger(s)))) || mag * 10) * unit;
  return { step, max: Math.ceil(top / step - 1e-9) * step };
}
export function barChart(rows, name, { key = "hits", height } = {}) {
  const say = key === "bytes" ? size : (v) => (v >= 1000 ? `${v / 1000}k` : String(v));
  const box = h("div", { class: "chart" }), tip = h("div", { class: "tip" });
  const draw = () => {
    const W = box.clientWidth || 600, H = height || (W > 900 ? 270 : 210), L = key === "bytes" ? 58 : 46, B = 24, T = 8;
    const { max, step } = scale(Math.max(...rows.map((r) => r[key])), key === "bytes"), y = (v) => T + (H - T - B) * (1 - v / max);
    const bw = (W - L) / rows.length, w = Math.min(W > 900 ? 40 : 24, Math.max(2, bw - 2));
    const every = Math.ceil(rows.length / Math.max(2, Math.floor((W - L) / 70)));
    const s = svg("svg", { viewBox: `0 0 ${W} ${H}`, height: H, role: "img", "aria-label": t(name) });
    for (let v = 0; v <= max; v += step) s.append(svg("line", { x1: L, x2: W, y1: y(v), y2: y(v), class: v ? "gl" : "gl base" }), svg("text", { x: L - 8, y: y(v) + 4, "text-anchor": "end" }, say(v)));
    rows.forEach((r, i) => {
      const x = L + i * bw + (bw - w) / 2, t = y(r[key]), rr = Math.min(4, w / 2, y(0) - t);
      const show = () => { tip.replaceChildren(...[h("b", null, dayName(r.day)), r.visitors > 0 && h("div", null, tr(`${count(r.visitors)} visitors`)), h("div", null, tr(`${count(r.hits)} requests, ${size(r.bytes)}`))].filter(Boolean)); tip.style.left = Math.min(W - 90, Math.max(90, x + w / 2)) + "px"; tip.style.top = Math.max(44, t - 8) + "px"; tip.style.opacity = 1; };
      const hide = () => (tip.style.opacity = 0);
      s.append(svg("rect", { class: "hit", x: L + i * bw, y: T, width: bw, height: H - T - B, tabindex: 0, "aria-label": `${dayName(r.day)}: ${r[key]}`, onmouseenter: show, onmouseleave: hide, onfocus: show, onblur: hide }));
      s.append(svg("path", { class: "b", d: r[key] ? `M${x} ${y(0)}V${t + rr}q0 ${-rr} ${rr} ${-rr}H${x + w - rr}q${rr} 0 ${rr} ${rr}V${y(0)}z` : "" }));
      if (i % every === 0) s.append(svg("text", { x: x + w / 2, y: H - 6, "text-anchor": "middle" }, dayName(r.day)));
    });
    box.replaceChildren(s, tip);
  };
  new ResizeObserver(() => box.clientWidth && box.dataset.w !== String(box.clientWidth) && ((box.dataset.w = box.clientWidth), draw())).observe(box);
  return h("div", null, box, h("details", { class: "data" }, h("summary", null, t("Show as table")), table([...rows].reverse(), [{ label: "Day", cell: (r) => dayName(r.day) }, { label: "Requests", num: 1, cell: (r) => count(r.hits) }, { label: "Transferred", num: 1, cell: (r) => size(r.bytes) }], {}, "")));
}

// ---- Router ----
const routes = {};
export const page = (name, fn) => (routes[name] = fn);
let token = 0, timers = [];
/** Repeat while the current page stays open. */
export function every(ms, fn) { timers.push(setInterval(() => document.visibilityState === "visible" && fn(), ms)); }
export const go = (p) => (location.hash = "#/" + p);
export async function render(quietly) {
  const [name = "", ...args] = location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  // Another part of the same thing, such as a section of one website, keeps the page and its place until the new part is ready.
  const base = (h) => h.replace(/^#\/?/, "").split("/").slice(0, 2).join("/"), same = !!args.length && base(here) === base(location.hash);
  here = location.hash;
  const t = ++token, main = document.querySelector("main");
  if (!main) return;
  timers.forEach(clearInterval); timers = [];
  document.querySelectorAll("[data-p]").forEach((a) => { const on = a.dataset.p === name || (!!name && a.dataset.also === name); on ? a.setAttribute("aria-current", "page") : a.removeAttribute("aria-current"); });
  document.querySelectorAll("[data-group]").forEach((b) => b.classList.toggle("on", !!name && b.dataset.group.split(" ").includes(name)));
  document.querySelector(".frame")?.classList.remove("open", "solo");
  const side = document.querySelector(".side"), now = side?.querySelector("[aria-current]");
  if (now) { const a = now.getBoundingClientRect(), b = side.getBoundingClientRect(); if (a.bottom > b.bottom || a.top < b.top) side.scrollTop += a.top - b.top - b.height / 2; }
  // The page stays until the next one is ready: a thin bar at the top shows the wait instead of an empty page.
  // Only a first page, or one that takes very long, shows the loading line.
  const empty = !main.children.length || main.querySelector(":scope > .load");
  const bar = quietly ? 0 : setTimeout(() => t === token && document.body.classList.add("busy"), 120);
  const slow = quietly ? 0 : setTimeout(() => t === token && main.replaceChildren(h("p", { class: "load" }, tr("Loading"))), empty ? 0 : 6000);
  let out;
  try { out = await (!staff() && /^(accounts?|plans|branding|usage|announcements|settings|firewall|mail-server|services|software|drive|activity|update)$/.test(name) ? routes.missing : routes[name] || routes.missing)(...args); } catch (e) {
    if (!state.me) { clearTimeout(bar); clearTimeout(slow); document.body.classList.remove("busy"); return; }
    out = [head("This page could not be loaded"), h("div", { class: "note bad" }, tr(e.message)), btn("Try again", () => render())];
  }
  clearTimeout(slow);
  if (t !== token) return;
  clearTimeout(bar); document.body.classList.remove("busy");
  const y = scrollY;
  main.replaceChildren(...[out].flat(9).filter(Boolean));
  if (quietly || same) scrollTo(0, y); else scrollTo(0, 0);
  document.title = `${main.querySelector("h1")?.textContent || tr("Overview")} - ${brandName()}`;
}
export const refresh = () => render(true);
/** Change the address without drawing the page again. */
export function moveTo(hash, instead) { if (location.hash !== hash) history[instead ? "replaceState" : "pushState"](null, "", hash); here = location.hash; }
/** Let a page object to being left: ask() resolves to true when it is fine to go. */
let ask = null, here = "";
export const beforeLeaving = (f) => (ask = f);
addEventListener("hashchange", async () => {
  if (!state.me) return;
  const to = location.hash;
  if (ask && to !== here) {
    history.replaceState(null, "", here || "#/");
    if (document.querySelector("dialog[open]") || !(await ask())) return;
    history.pushState(null, "", to);
  }
  ask = null;
  render();
});
page("missing", () => [head("Page not found"), h("a", { class: "btn", href: "#/" }, t("Go to the overview"))]);

// ---- Widgets: cards of one look, for start pages ----
export const widget = (span, title, ic, hue, body, end) => h("section", { class: "wid " + span, style: `--hue:${hue}` }, h("header", null, h("span", { class: "wi" }, icon(ic)), h("h2", null, t(title)), end && h("span", { class: "we" }, end)), h("div", { class: "wb" }, body));
/** Rows of [link, picture, name, below the name, at the end]. */
export const wlist = (items, empty) => (items.length ? h("ul", { class: "wl" }, items.map(([href, lead, name, sub, end]) => h("li", null, h(href ? "a" : "div", { href, class: "wr" }, lead, h("span", { class: "wn" }, h("span", { class: "wt" }, name), sub && h("small", { class: "muted" }, sub)), end && h("span", { class: "wend" }, end))))) : h("div", { class: "wempty muted" }, t(empty)));
export const hueOf = (s) => ([...String(s)].reduce((a, c) => a * 31 + c.charCodeAt(0), 7) >>> 0) % 360;
export const letter = (name) => h("span", { class: "av", style: `--hue:${hueOf(name)}`, "aria-hidden": "true" }, String(name || "?")[0].toUpperCase());
