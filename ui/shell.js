// The frame around every page in its four layouts, the account menu and the quick search.
import { state, h, t, icon, get, post, put, act, btn, quiet, go, brandName, brandIcon, count } from "./core.js";
import { bell } from "./bell.js";

const HOSTING = [["sites", "Websites", "globe", "site"], ["files", "Files", "folder", "edit"], ["databases", "Databases", "db", "db"], ["email", "Email", "mail", "mail"], ["dns", "DNS", "dns"], ["ftp", "FTP accounts", "ftp"], ["apps", "Applications", "app", "app"], ["tasks", "Scheduled tasks", "clock"]];
const SERVER = [["settings", "Settings", "gear"], ["services", "Services", "power"], ["software", "Software", "chip"], ["mail-server", "Mail server", "inbox"], ["branding", "Branding", "badge"], ["update", "Panel update", "upward"]];
/** Colours of the tools on the start page with icon cards. */
const HUE = { notifications: 45, sites: 255, files: 75, databases: 160, email: 235, dns: 200, ftp: 130, tasks: 40, apps: 295, backups: 20, accounts: 275, plans: 340, branding: 355, services: 25, software: 220, "mail-server": 235, drive: 145, firewall: 10, activity: 265, settings: 280, tickets: 320, security: 345, usage: 170, announcements: 50, mcp: 305, api: 190, update: 150, guide: 60, helpers: 265, shared: 285, report: 100 };
/** Menu groups of the signed in account: [title, icon, [[page, label, icon, page that belongs to it]]] */
export function menu() {
  const me = state.me, share = ["shared", "Shared with me", "users"];
  if (me.help) return [["Hosting", "globe", [[`site/${me.help.site}`, "Website", "globe", "site"], ["files", "Files", "folder", "files"], ["databases", "Databases", "db", "db"], ["email", "Email", "mail", "mail"], ["dns", "DNS", "dns"]].filter(([p]) => p.startsWith("site") || me.help.rights.includes(p))]];
  if (me.user.helper) return [["Hosting", "globe", [share, ["notifications", "Notifications", "bell"]]]];
  const role = state.me.user.role, admin = role === "admin";
  return [
    ["Hosting", "globe", HOSTING],
    role !== "user" && ["Customers", "users", [["accounts", admin ? "Users and resellers" : "All customers", "users", "account"], ["plans", "Plans", "plan"], ["tickets", "Support tickets", "ticket", "ticket"], ["announcements", "Announcements", "horn"], ["usage", "Resource use", "pulse"], !admin && ["branding", "Branding", "badge"]].filter(Boolean)],
    ["Security and backups", "shield", [["security", "Security", "shield"], admin && ["firewall", "Firewall", "lock"], ["backups", "Backups", "box", "import"], admin && ["drive", "Google Drive", "cloud"], admin && ["activity", "Activity log", "list"]].filter(Boolean)],
    admin && ["Server", "gear", SERVER],
    ["My account", "user", [me.helpers !== false && ["helpers", "Helpers", "users"], me.shared > 0 && share, ["report", "Monthly report", "table"], ["notifications", "Notifications", "bell"], role === "user" && me.tickets_on !== false && ["tickets", "Support tickets", "ticket", "ticket"], (me.ai || admin) && ["mcp", "MCP", "spark", "connect"], me.api && ["api", "API access", "code"], ["guide", "Guides", "lines"]].filter(Boolean)],
  ].filter(Boolean);
}
/** A wide logo carries the name itself, so the text beside it is hidden. */
export const logo = (own = state.brand?.logo) => h("img", { src: own || brandIcon(), alt: own ? brandName() : "", class: own ? "own" : null, onload: (e) => own && e.target.classList.toggle("broad", e.target.naturalWidth > e.target.naturalHeight * 2) });
const brand = () => h("a", { class: "brand", href: "#/" }, logo(), h("span", null, brandName()));
const badge = () => h("b", { class: "badge", "data-badge": "", hidden: !state.me.tickets, title: t("Unread tickets") }, count(state.me.tickets));
/** Show the number of unread tickets wherever the menu appears. */
export function unread(n) {
  state.me.tickets = n;
  document.querySelectorAll("[data-badge]").forEach((b) => { b.hidden = !n; b.textContent = count(n); });
}
const item = ([p, l, i, also]) => h("a", { href: "#/" + p, "data-p": p, "data-also": also, style: `--hue:${HUE[p] ?? 275}` }, icon(i), h("span", null, t(l)), p === "tickets" && badge());

/** A group of the menu that can be folded. The page that is open stays visible. */
function fold(title, items) {
  const kept = () => { try { return JSON.parse(localStorage.getItem("sora_folded")) || []; } catch { return []; } };
  const shut = kept().includes(title), box = h("div", { class: "mgroup" + (shut ? " shut" : "") });
  const top = h("button", { type: "button", class: "group", "aria-expanded": String(!shut), onclick: () => {
    const on = box.classList.toggle("shut"), rest = kept().filter((x) => x !== title);
    top.setAttribute("aria-expanded", String(!on));
    localStorage.setItem("sora_folded", JSON.stringify(on ? [...rest, title] : rest));
  } }, h("span", null, t(title)), icon("chev"));
  box.append(top, ...items.map(item));
  return box;
}

// ---- Where am I: the path above the page, a prompt and a status line. Each layout shows what fits it. ----
function trail() {
  const [name = "", ...rest] = location.hash.replace(/^#\/?/, "").split("/"), h1 = document.querySelector("main h1")?.textContent || "";
  const hit = menu().flatMap(([g, , items]) => items.map((x) => [g, x])).find(([, x]) => x[0] === name || (name && x[3] === name));
  const out = [["", t("Overview")]];
  if (hit) out.push([null, t(hit[0])], [hit[1][0], t(hit[1][1])]);
  if (h1 && h1 !== out[out.length - 1][1] && (rest.length || !hit) && name) out.push([null, h1]);
  return { out, path: [name, ...rest].filter(Boolean).map(decodeURIComponent) };
}
function whereAmI() {
  const { out, path } = trail(), u = state.me?.user;
  document.querySelectorAll(".bar .where").forEach((c) => c.replaceChildren(icon(out.length > 1 ? "folder" : "home"), ...out.flatMap(([href, l], i) => [i > 0 && h("span", { class: "wsep", "aria-hidden": "true" }, "›"), href != null && i < out.length - 1 ? h("a", { href: "#/" + href }, l) : h("span", { "aria-current": i === out.length - 1 ? "page" : null }, l)].filter(Boolean))));
  document.querySelectorAll(".prompt").forEach((p) => p.replaceChildren(h("b", null, `${u?.username || "you"}@${brandName().toLowerCase().replace(/[^a-z0-9]+/g, "-")}`), ":", h("span", null, "~/" + path.join("/")), "$", h("i", { class: "caret", "aria-hidden": "true" })));
  const n = document.querySelector("main table:not(.grid) tbody")?.children.length ?? document.querySelectorAll("main .card, main .app, main .plancard, main .lrow, main .drow").length;
  document.querySelectorAll(".status").forEach((st) => st.replaceChildren(h("span", null, n ? t(n === 1 ? "1 item" : `${n} items`) : t("Ready")), h("span", { class: "gap" }), u && h("span", null, t(`Signed in as ${u.username}`)), h("span", null, t(Look.get().lang === "th" ? "ไทย" : "English"))));
}
const up = () => {
  const p = location.hash.replace(/^#\/?/, "").split("/").filter(Boolean); p.pop();
  // One thing of a list, such as #/site, has no page of its own: go to the list.
  const list = p.length === 1 && menu().flatMap((g) => g[2]).find((x) => x[3] === p[0]);
  location.hash = "#/" + (list ? list[0] : p.join("/"));
};

let picked = {};
/** Save a change of the look for this account. On a customer's account it is only shown. */
export async function saveLook(change) {
  const away = !!state.me?.acting_for;
  Look.set(change, !away);
  dispatchEvent(new Event("look"));
  // Only what was chosen is kept, so everything else follows the default look.
  if (state.me && !away) { state.me.prefs = { ...state.me.prefs, ...change }; await act(() => put("/me/prefs", state.me.prefs)); }
  if (!state.me) picked = { ...picked, ...change };
}
/** Put on the look of the account that has just signed in: the default, then its own choices. */
export function wearLook() {
  const { prefs = {}, look = {}, acting_for } = state.me, base = Object.keys(look).length ? { ...Look.first, ...look } : Object.keys(prefs).length || acting_for ? Look.first : Look.get();
  Look.set({ ...base, ...prefs }, !acting_for);
  // What was chosen on the sign-in page goes along.
  const chosen = picked; picked = {};
  if (Object.keys(chosen).length && !acting_for) saveLook(chosen);
}

// ---- Menus ----
/** A button that opens a small menu under it. */
function drop(button, cls, ...kids) {
  const box = h("div", { class: "drop " + cls, popover: "auto", onclick: (e) => e.target.closest("a,button:not([data-stay])") && box.hidePopover() }, kids);
  const place = () => {
    const r = button.getBoundingClientRect(), w = box.offsetWidth;
    box.style.top = r.bottom + 6 + "px";
    box.style.left = Math.max(8, Math.min(innerWidth - w - 8, cls === "right" ? r.right - w : r.left)) + "px";
  };
  button.setAttribute("aria-haspopup", "true");
  button.setAttribute("aria-expanded", "false");
  box.addEventListener("toggle", (e) => { const on = e.newState === "open"; button.setAttribute("aria-expanded", on); if (on) place(); });
  button.popoverTargetElement = box;
  return [button, box];
}
const flip = () => saveLook({ theme: Look.dark() ? "light" : "dark" });
export function themeButton() {
  const b = h("button", { type: "button", class: "tool", onclick: flip });
  const draw = () => { const l = t(Look.dark() ? "Use light mode" : "Use dark mode"); b.replaceChildren(icon(Look.dark() ? "sun" : "moon")); b.setAttribute("aria-label", l); b.title = l; };
  draw();
  const again = () => (b.isConnected ? draw() : removeEventListener("look", again));
  addEventListener("look", again);
  return b;
}
const ROLE = { admin: "Administrator", reseller: "Reseller", user: "Customer" };
const role = (u) => (u.helper ? "Helper" : ROLE[u.role]);

// ---- Announcements ----
export const KIND = { info: ["horn", "News", ""], maintenance: ["cone", "Maintenance", "warn"], urgent: ["warn", "Urgent", "bad"] };
/** The bar at the top of the panel. */
export function banners(box) {
  let shown = "";
  const look = async () => {
    const list = await get("/announcements/now").catch(() => null), key = JSON.stringify(list) + Look.get().lang;
    if (!list || key === shown) return;
    shown = key;
    box.replaceChildren(...list.map((a) => {
      const [ic] = KIND[a.kind] || KIND.info;
      return h("div", { class: "news " + a.kind, role: a.kind === "urgent" ? "alert" : "status" }, icon(ic), h("div", null, h("b", null, a.title), a.body && h("p", null, a.body)),
        a.kind !== "urgent" && quiet("Dismiss", "x", async (e) => { const el = e.currentTarget?.closest(".news") || e.target.closest(".news"); if (await act(() => post(`/announcements/${a.id}/seen`))) { el.remove(); shown = ""; } }));
    }));
  };
  look();
  const timer = setInterval(() => (box.isConnected ? document.visibilityState === "visible" && look() : clearInterval(timer)), 120000);
  addEventListener("announced", () => box.isConnected && look());
}

/** Staff switch between their own view and the one of a customer, which shows only their own things. */
function viewSwitch() {
  const u = state.me.user, seat = u.seat || u.role;
  if (seat === "user" || state.me.acting_for) return null;
  const pick = async (user) => {
    if (user === (u.role === "user")) return;
    user ? localStorage.setItem("sora_view", u.username) : localStorage.removeItem("sora_view");
    location.hash = "#/";
    location.reload();
  };
  return h("div", { class: "viewsw", role: "group", "aria-label": t("View") },
    [[false, seat === "admin" ? "Admin" : "Reseller", seat === "admin" ? "shield" : "users"], [true, "User", "user"]].map(([user, l, i]) => h("button", { type: "button", "aria-pressed": String(user === (u.role === "user")), onclick: () => pick(user) }, icon(i), h("span", null, t(l)))));
}
// ---- Frame ----
export function frame(root, { signOut, goBack }) {
  const u = state.me.user, help = state.me.help, small = help || u.helper, groups = menu(), toggle = () => f.classList.toggle("open"), home = ["", "Overview", "home"], news = h("div", { class: "newses" });
  const account = drop(h("button", { type: "button", class: "tool me" }, h("span", { class: "face", "aria-hidden": "true" }, (help ? state.me.acting_for : u.username)[0].toUpperCase()), h("span", { class: "who" }, help ? state.me.acting_for : u.username, h("small", null, t(help ? "Helper" : role(u)))), icon("chev")), "right",
    viewSwitch(), !help && item(["profile", "Profile and security", "user"]), item(["look", "Appearance", "brush"]),
    h("div", { class: "langs", role: "group", "aria-label": t("Language") }, [["en", "English"], ["th", "ไทย"]].map(([k, l]) => h("button", { type: "button", lang: k, "aria-pressed": String(Look.get().lang === k), onclick: async () => { await saveLook({ lang: k }); dispatchEvent(new Event("relabel")); } }, l))),
    h("button", { type: "button", onclick: signOut }, icon("out"), h("span", null, t("Sign out"))));
  const find = h("button", { type: "button", class: "tool findall", onclick: palette, "aria-label": t("Search"), "aria-keyshortcuts": "Control+K" }, icon("search"), h("span", null, t("Search")), h("kbd", null, "Ctrl K"));
  const f = h("div", { class: "frame" },
    h("button", { type: "button", class: "shade", "aria-label": t("Close menu"), onclick: toggle }),
    h("div", { class: "side" }, brand(), viewSwitch(), h("nav", { "aria-label": t("Main") }, item(home), groups.map(([title, , items]) => fold(title, items)))),
    h("div", { class: "body" },
      h("div", { class: "bar" },
        h("button", { type: "button", class: "tool burger", "aria-label": t("Menu"), onclick: toggle }, icon("menu")), brand(),
        h("div", { class: "xnav", role: "group", "aria-label": t("Navigation") }, [["Back", "back", () => history.back()], ["Forward", "right", () => history.forward()], ["Up one level", "upward", up], ["Refresh", "redo", () => dispatchEvent(new HashChangeEvent("hashchange"))]].map(([l, i, fn]) => h("button", { type: "button", class: "tool", "aria-label": t(l), title: t(l), onclick: fn }, icon(i)))),
        h("nav", { class: "where", "aria-label": t("You are here") }), h("div", { class: "prompt", "aria-hidden": "true" }),
        h("nav", { class: "menus", "aria-label": t("Main") }, item(home), groups.map(([title, i, items]) => drop(h("button", { type: "button", "data-group": items.flatMap((x) => [x[0], x[3]]).filter(Boolean).join(" ") }, t(title), items.some((x) => x[0] === "tickets") && badge(), icon("chev")), "left", items.map(item)))),
        h("a", { class: "tool homeward", href: "#/" }, icon("home"), h("span", null, t("All tools"))),
        h("span", { class: "gap" }), find, themeButton(), !help && bell(),
        !small && h("a", { class: "tool tickets", href: "#/tickets", "aria-label": t("Support tickets"), title: t("Support tickets") }, icon("ticket"), badge()), account),
      u.seat && u.seat !== u.role && h("div", { class: "acting viewing" }, t("You are viewing the panel as a customer. Only your own websites, mail and files are shown."), btn(`Back to ${u.seat === "admin" ? "Admin" : "Reseller"} view`, () => { localStorage.removeItem("sora_view"); location.hash = "#/"; location.reload(); })),
      help ? h("div", { class: "acting helping" }, h("span", null, t(`You are helping ${u.username} with ${help.name}.`)), btn("Back to my account", goBack)) : state.me.acting_for && h("div", { class: "acting" }, t(`You are signed in as ${u.username}.`), btn(`Return to ${state.me.acting_for}`, goBack)),
      news, h("main", null), h("div", { class: "status", role: "status" })),
    h("nav", { class: "dock", "aria-label": t("Favourites") }, small ? groups[0][2].map(item) : [home, HOSTING[0], HOSTING[1], HOSTING[2], HOSTING[3], u.role === "user" ? HOSTING[6] : ["accounts", "Accounts", "users", "account"]].map(item)));
  root.replaceChildren(f);
  banners(news);
  let soon = 0;
  new MutationObserver(() => { cancelAnimationFrame(soon); soon = requestAnimationFrame(whereAmI); }).observe(f.querySelector("main"), { childList: true });
}

/** The start page of the card layout: every tool as a card. */
export function cards(numbers = {}, flat) {
  const box = h("div", { class: "tools" });
  const draw = (q = "") => {
    const hits = menu().map(([title, , items]) => [title, items.filter(([, l]) => (l + " " + t(l)).toLowerCase().includes(q))]).filter(([, i]) => i.length);
    const card = ([p, l, i]) => h("a", { class: "card", href: "#/" + p, style: `--hue:${HUE[p] ?? 295}` }, h("span", { class: "tile" }, icon(i)), h("b", null, t(l)), numbers[p] != null && h("small", { class: "num" }, numbers[p]), p === "tickets" && badge());
    if (flat) return box.replaceChildren(hits.length ? h("div", { class: "cards" }, hits.flatMap(([, items]) => items).map(card)) : h("p", { class: "muted" }, t("Nothing matches")));
    box.replaceChildren(...(hits.length ? hits.map(([title, items]) => h("section", { style: `--n:${Math.min(items.length, 5)}` }, h("h2", null, t(title)), h("div", { class: "cards" }, items.map(([p, l, i]) =>
      h("a", { class: "card", href: "#/" + p, style: `--hue:${HUE[p] ?? 295}` }, h("span", { class: "tile" }, icon(i)), h("b", null, t(l)), numbers[p] != null && h("small", { class: "num" }, numbers[p]), p === "tickets" && badge()))))) : [h("p", { class: "muted" }, t("Nothing matches"))]));
  };
  draw();
  return [h("label", { class: "find cardfind" }, h("span", { class: "sr" }, t("Find a tool")), icon("search"), h("input", { type: "search", placeholder: t("Find a tool"), oninput: (e) => draw(e.target.value.trim().toLowerCase()) })), box];
}

// ---- Quick search (Ctrl+K) ----
const KINDS = { site: ["globe", "Website", (x) => `site/${x.id}`], account: ["user", "Account", (x) => (x.id === state.me.user.id ? "profile" : `account/${x.id}`)], db: ["db", "Database", (x) => `db/${x.id}`], mail: ["mail", "Mailbox", (x) => `mail/${x.id}`], ticket: ["ticket", "Ticket", (x) => `ticket/${x.id}`] };
const actions = [];
/** Let a page add something that can be started from the quick search. */
export const action = (label, ic, fn, allowed = () => true) => actions.push({ label, ic, fn, allowed });
let open = null;
export function palette() {
  if (open || !state.me || document.querySelector("dialog[open]")) return;
  let list = [], at = 0, asked = 0, timer;
  const pages = [["", "Overview", "home"], ...menu().flatMap((g) => g[2]), !state.me.help && ["profile", "Profile and security", "user"], ["look", "Appearance", "brush"]].filter(Boolean).map(([p, l, i]) => ({ icon: i, name: t(l), words: l, note: t("Page"), run: () => go(p) }));
  const tasks = [...actions.filter((a) => !state.me.help && !state.me.user.helper && a.allowed()).map((a) => ({ icon: a.ic, name: typeof a.label === "function" ? a.label() : t(a.label), words: typeof a.label === "function" ? a.label() : a.label, note: t("Action"), run: a.fn })),
    { icon: Look.dark() ? "sun" : "moon", name: t(Look.dark() ? "Use light mode" : "Use dark mode"), words: "theme light dark mode", note: t("Action"), run: flip }];
  const input = h("input", { type: "text", role: "combobox", "aria-expanded": "true", "aria-controls": "found", "aria-label": t("Search"), placeholder: t("Search pages, websites, accounts, mailboxes"), spellcheck: "false", autocomplete: "off" });
  const ul = h("ul", { id: "found", role: "listbox", "aria-label": t("Results") });
  const mark = () => { [...ul.children].forEach((li, i) => li.setAttribute("aria-selected", String(i === at))); const li = ul.children[at]; li?.scrollIntoView({ block: "nearest" }); li ? input.setAttribute("aria-activedescendant", li.id) : input.removeAttribute("aria-activedescendant"); };
  const pick = (i) => { const x = list[i]; if (!x) return; d.close(); x.run(); };
  const draw = () => {
    at = Math.min(at, Math.max(0, list.length - 1));
    ul.replaceChildren(...(list.length ? list.map((x, i) => h("li", { role: "option", id: "opt" + i, onclick: () => pick(i), onmousemove: () => { if (at !== i) { at = i; mark(); } } }, icon(x.icon), h("span", { class: "name" }, x.name), h("span", { class: "muted small" }, x.note))) : [h("li", { class: "none" }, t("Nothing matches"))]));
    mark();
  };
  const search = async () => {
    const q = input.value.trim(), low = q.toLowerCase(), n = ++asked;
    const fit = (x) => (x.name + " " + x.words).toLowerCase().includes(low);
    const own = [...pages.filter(fit), ...tasks.filter(fit)];
    list = own; at = 0; draw();
    clearTimeout(timer);
    if (!q || state.me.help || state.me.user.helper) return;
    timer = setTimeout(async () => {
      const found = await get(`/search?q=${encodeURIComponent(q)}`).catch(() => []);
      if (n !== asked) return;
      const keep = list[at];
      list = [...own.slice(0, 5), ...found.filter((x) => KINDS[x.kind]).map((x) => { const [ic, l, to] = KINDS[x.kind]; return { icon: ic, name: x.name, note: [t(l), x.note].filter(Boolean).join(", "), run: () => go(to(x)) }; }), ...own.slice(5)];
      at = Math.max(0, list.indexOf(keep));
      draw();
    }, 140);
  };
  input.addEventListener("input", search);
  input.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); if (list.length) { at = (at + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length; mark(); } }
    if (e.key === "Enter") { e.preventDefault(); pick(at); }
  });
  const d = h("dialog", { class: "palette", "aria-label": t("Search"), onclose: () => { d.remove(); open = null; }, onclick: (e) => e.target === d && d.close() },
    h("div", { class: "ask" }, icon("search"), input, h("kbd", null, "Esc")), ul, h("div", { class: "keys" }, h("span", null, h("kbd", null, "↑"), h("kbd", null, "↓"), t("to move")), h("span", null, h("kbd", null, "Enter"), t("to open"))));
  open = d;
  document.body.append(d);
  d.showModal();
  input.focus();
  search();
}
addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.code === "KeyK" && state.me) { e.preventDefault(); open ? open.close() : palette(); }
});
