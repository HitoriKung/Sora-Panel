// The profile: details, password, two-step sign in, passkeys and devices.
import { state, h, svg, t, icon, get, post, put, del, when, toast, act, btn, quiet, tag, dialog, confirmDo, formPanel, listPanel, page, refresh, go, head, field, copyText, count } from "./core.js";
import { words } from "./dash.js";
import { line } from "./settings.js";
import { action } from "./shell.js";
import { canKey, makeKey } from "./keys.js";

/** "Chrome on Windows" from a browser's user agent. */
function device(a = "") {
  const os = /iPhone|iPad/.test(a) ? (/iPad/.test(a) ? "iPad" : "iPhone") : /Android/.test(a) ? "Android" : /Windows/.test(a) ? "Windows" : /Mac OS X|Macintosh/.test(a) ? "macOS" : /CrOS/.test(a) ? "ChromeOS" : /Linux/.test(a) ? "Linux" : "";
  const b = /Edg\//.test(a) ? "Edge" : /OPR\/|Opera/.test(a) ? "Opera" : /SamsungBrowser/.test(a) ? "Samsung Internet" : /Firefox|FxiOS/.test(a) ? "Firefox" : /Chrome|CriOS/.test(a) ? "Chrome" : /Safari/.test(a) ? "Safari" : /curl|python|node|Go-http/i.test(a) ? "Program" : "";
  return { name: b && os ? t(`${b} on ${os}`) : b || os || t("Unknown device"), phone: /iPhone|Android.*Mobile|Mobile/.test(a) };
}
const current = { name: "current", label: "Current password", type: "password", generate: false, required: true, autocomplete: "current-password" };

/** Shown once. Only their traces stay on the server. */
async function showCodes(list) {
  const text = list.join("\n");
  const save = () => { const a = h("a", { href: URL.createObjectURL(new Blob([`${state.brand?.name || "SORA PANEL"} - ${state.me.user.username}\r\n\r\n${list.join("\r\n")}\r\n`], { type: "text/plain" })), download: "recovery-codes.txt" }); a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 5000); };
  await dialog({ title: "Keep your recovery codes", text: "If you lose your phone, one of these codes opens your account together with the password. Each works once. They are not shown again.", label: "I have saved them", cancel: null,
    body: [h("div", { class: "codes" }, list.map((c) => h("code", null, c))), h("div", { class: "row", style: "margin:0.8rem 0 1rem" }, btn("Download", save, { icon: "down" }), btn("Copy", () => copyText(text), { icon: "copy" }))] });
}
/** The QR code as the server drew it. It stays black on white in the dark too, or phones cannot read it. */
const qr = ([n, path]) => h("div", { class: "qr" }, svg("svg", { viewBox: `-3 -3 ${n + 6} ${n + 6}`, role: "img", "aria-label": t("QR code for your authenticator app"), "shape-rendering": "crispEdges" }, svg("path", { d: path })));
export async function twoOn() {
  let s;
  if (!(await dialog({ title: "Turn on two-step sign in", text: "First confirm that it is you.", label: "Continue", fields: [current], submit: async (v) => { s = await post("/me/totp", { action: "setup", ...v }); } }))) return;
  const key = s.secret.match(/.{1,4}/g).join(" ");
  const text = h("div", { class: "qrtext", hidden: true }, h("p", { class: "small muted" }, t("Choose to type the key yourself in the app, then enter this one. The type is time-based.")), h("div", { class: "copyrow" }, h("code", { class: "secret" }, key), quiet("Copy", "copy", () => copyText(s.secret))));
  const picture = s.qr && qr(s.qr);
  const swap = btn("Show the key as text", () => { const on = text.hidden; text.hidden = !on; if (picture) picture.hidden = on; swap.lastChild.textContent = t(on ? "Show the QR code" : "Show the key as text"); }, { class: "quiet" });
  if (!picture) { text.hidden = false; swap.hidden = true; }
  let made;
  const ok = await dialog({ title: "Scan this code", text: "Open an authenticator app on your phone, such as Google Authenticator or Microsoft Authenticator, and scan the picture. Then type the six digits it shows.", label: "Turn on", wide: "qrdlg", body: [picture, text, swap],
    after: (() => { const f = field({ name: "code", label: "Six digits from the app", required: true, autocomplete: "one-time-code", placeholder: "123456" }), c = f.querySelector("input"); c.inputMode = "numeric"; c.maxLength = 7; c.classList.add("otp"); return f; })(),
    submit: async (v) => { made = await post("/me/totp", { action: "enable", code: v.code }); } });
  if (ok) {
    await showCodes(made.codes);
    toast("Two-step sign in is on"); if (document.querySelector(".frame")) refresh(); }
  return ok;
}
const twoOff = async () => { if (await dialog({ title: "Turn off two-step sign in?", text: "Your password alone will then be enough to sign in.", danger: true, label: "Turn off", fields: [current], submit: (v) => post("/me/totp", { action: "disable", ...v }) })) { toast("Two-step sign in is off"); refresh(); } };

const row = (ic, title, text, ...end) => h("div", { class: "setrow" }, h("span", { class: "lface", "aria-hidden": "true" }, icon(ic)), h("div", { class: "setwhat" }, h("b", null, title), h("p", { class: "small muted" }, text)), h("div", { class: "row" }, end));


// ---- The subjects of the profile ----
const TABS = [
  ["Account", [["", "Your details", "user"], ["alerts", "Alerts", "bell"]]],
  ["Security", [["security", "Password and sign in", "key"], ["protect", "Protection", "shield"], ["devices", "Devices and history", "screen"], ["activity", "Activity", "list"]]],
];
const links = (...list) => h("section", { class: "panel setlinks" }, list.filter(Boolean).map(([to, ic, name, text, end]) => line(to, ic, t(name), t(text), end)));
/** Save choices about safety. The server asks for the password first, see `sure` in core.js. */
const keep = async (v) => { await put("/me/safety", v); state.me = await get("/me"); toast("Settings saved"); refresh(); };
const form = (title, text, fields, save = keep) => { const f = formPanel(title, fields.filter(Boolean), save, "Save changes", text && h("p", { class: "muted small setintro" }, t(text))); f.classList.add("setform"); return f; };
const flip = (name, label, value, hint) => ({ name, label, type: "check", value, hint });

/** What already protects the account, and what is still missing. */
function checkup(x, u) {
  const able = canKey() && x.server.keys, old = x.pass_at && Date.now() / 1000 - x.pass_at > 365 * 86400;
  const list = [
    [!!u.totp_enabled, "Two-step sign in", u.totp_enabled ? "A stolen password alone opens nothing." : "The most important step: a stolen password alone then opens nothing.", "security"],
    u.totp_enabled && [x.codes > 2, "Recovery codes", x.codes ? `${x.codes} codes left for the day you lose your phone` : "Without them a lost phone locks you out.", "security"],
    (able || x.keys > 0) && [x.keys > 0, "Passkey", x.keys ? "You can sign in without a password." : "Sign in with a finger or your face. It cannot be guessed or stolen.", "security"],
    [!!u.email, "Email address", u.email ? "Warnings and a link for a new password can reach you." : "Without one nobody can warn you or send a link for a new password.", ""],
    old && [false, "Password", "You have not changed it for more than a year.", "security"],
    x.forever > 0 && [false, "API tokens without an end", x.forever === 1 ? "1 token works until you remove it." : `${x.forever} tokens work until you remove them.`, "api"],
    [x.set.tell_device && x.set.tell_failed, "Warnings", x.set.tell_device && x.set.tell_failed ? "You hear of new devices and failed attempts." : "Some warnings are turned off.", "alerts"],
  ].filter(Boolean);
  const open = list.filter((i) => !i[0]);
  return h("section", { class: "panel checkup" },
    h("header", null, h("span", { class: "lface " + (open.length ? "warn" : "good"), "aria-hidden": "true" }, icon(open.length ? "shield" : "check")), h("div", { class: "setwhat" }, h("h2", null, t(open.length ? "Make your account safer" : "Your account is well protected")), h("p", { class: "small muted" }, t(`${list.length - open.length} of ${list.length} in place`)))),
    h("ul", null, [...open, ...list.filter((i) => i[0])].map(([ok, name, text, to]) => h("li", null, h("a", { href: to === "api" ? "#/api" : `#/profile${to && "/" + to}`, class: ok ? "ok" : "" }, icon(ok ? "check" : "warn"), h("span", { class: "setwhat" }, h("b", null, t(name)), h("small", { class: "muted" }, t(text))), !ok && h("span", { class: "go" }, t("Set up")))))));
}

async function details(me, u) {
  const x = await get("/me/safety");
  return [checkup(x, u),
    form("Your details", null, [{ name: "name", label: "Full name", value: u.name, autocomplete: "name" }, { name: "email", label: "Email", type: "email", value: u.email, autocomplete: "email", hint: "Warnings and the link for a forgotten password go here." },
      { ...current, hint: "Needed to change the email address.", show: (v) => v.email.trim().toLowerCase() !== (u.email || "").toLowerCase() }],
    async (v) => { await put("/me", v); state.me = await get("/me"); toast("Profile saved"); refresh(); }),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Account"))), h("dl", { class: "ownfacts" }, [["Username", u.username], u.plan && ["Plan", u.plan], ["Member since", when(u.created_at).replace(/,? \d\d:\d\d$/, "")], ["Your IP address now", x.ip]].filter(Boolean).map(([k, v]) => h("div", null, h("dt", null, t(k)), h("dd", null, v))))),
    links(["look", "brush", "Appearance", "Language, colours, layout and dark mode"], me.reports && !u.helper && ["report", "table", "Monthly report", "Visitors, space and attacks of every month"])];
}

async function security(u) {
  const [keys, x] = await Promise.all([get("/me/passkeys"), get("/me/safety")]), able = canKey() && x.server.keys, set = x.set;
  const add = async () => { if (await dialog({ title: "Add a passkey", text: "Your device then asks for a finger, your face or its own code. After that you sign in here without a password.", label: "Continue", fields: [{ name: "name", label: "Name of this device", value: device(navigator.userAgent).name, required: true }, current], submit: (v) => makeKey(v.current, v.name) })) { toast("Passkey added"); refresh(); } };
  const rename = async (k) => { if (await dialog({ title: "Rename passkey", label: "Rename", fields: [{ name: "name", label: "Name", value: k.name, required: true }], submit: (v) => put(`/me/passkeys/${k.id}`, v) })) refresh(); };
  const remove = async (k) => { if (await confirmDo(`Remove ${k.name}?`, "This passkey no longer opens your account. You can also delete it on the device.", "Remove passkey", () => del(`/me/passkeys/${k.id}`), "Passkey removed")) refresh(); };
  const change = async () => { if (await dialog({ title: "Change password", label: "Change password", fields: [current, { name: "password", label: "New password", type: "password", required: true, hint: `At least ${state.me.password_min || 10} characters. Other devices are signed out.` }], submit: (v) => post("/me/password", v) })) { toast("Password changed"); refresh(); } };
  const fresh = async () => { let r; if (await dialog({ title: "Make new recovery codes", text: "The earlier codes stop working.", label: "Continue", fields: [current], submit: async (v) => { r = await post("/me/codes", v); } })) { await showCodes(r.codes); refresh(); } };
  return [
    h("section", { class: "panel setrows" },
      row("lock", t("Password"), x.pass_at ? t(`Changed ${when(x.pass_at)}`) : t("Use a long one that you use nowhere else."), btn("Change password", change)),
      row("shield", t("Two-step sign in"), t(u.totp_enabled ? "Signing in needs your password and a code from your phone." : "Ask for a code from your phone as well as your password. The code also helps when you forget the password."), !!u.totp_enabled && tag("On", "good"), u.totp_enabled ? btn("Turn off", twoOff) : btn("Turn on", twoOn, { class: "main" })),
      !!u.totp_enabled && row("key", t("Recovery codes"), t(x.codes ? `${x.codes} codes left. Each opens your account once if you lose your phone.` : "You have none. Without them a lost phone locks you out."), btn("Make new codes", fresh, { class: x.codes ? "" : "main" }))),
    h("section", { class: "panel setrows" },
      row("finger", t("Passkeys"), t(!x.server.keys ? "Passkeys are turned off on this server" : able ? "Sign in with a finger, your face or the code of your device. Nothing to remember and nothing to steal." : "Passkeys need HTTPS and a panel address with a name. Open the panel there to add one."), able && btn("Add passkey", add, { class: keys.length ? "" : "main" })),
      keys.map((k) => h("div", { class: "setrow keyrow" }, h("span", { class: "lface", "aria-hidden": "true" }, icon("key")), h("div", { class: "setwhat" }, h("b", null, k.name), h("p", { class: "small muted" }, k.rp !== location.hostname && t(`For ${k.rp}. `), t(k.used_at ? `Last used ${when(k.used_at)}` : `Added ${when(k.created_at)}`))), h("div", { class: "row" }, quiet(`Rename ${k.name}`, "edit", () => rename(k)), quiet(`Remove ${k.name}`, "trash", () => remove(k)))))),
    form("Ways into your account", null, [
      x.server.keys && (keys.length > 0 || set.only_keys) && flip("only_keys", "Sign in only with a passkey", set.only_keys, "The password alone then opens nothing here, so it is no use to a thief. A new password by email or code turns this off again."),
      flip("reset_mail", "A new password by email", set.reset_mail, x.server.reset_mail ? "The sign-in page can send a link to your address." : "This server sends no such emails at the moment."),
      flip("reset_code", "A new password with the two-step code", set.reset_code, x.server.reset_code ? "For the day you cannot open your mailbox. If you turn off both ways, only your provider can help." : "Turned off on this server.")])];
}

const TIMES = [[0, null], [15, "15 minutes"], [30, "30 minutes"], [60, "1 hour"], [240, "4 hours"], [480, "8 hours"], [1440, "1 day"], [10080, "7 days"]];
async function protect() {
  const x = await get("/me/safety"), set = x.set, nets = set.nets.map((n) => n.replace(/\/(32|128)$/, "")).join("\n"), hours = x.server.hours;
  const near = x.ip.includes(".") ? x.ip.replace(/\.\d+$/, ".0/24") : x.ip;
  const where = form("Where your account opens", "Only from these networks, for example your home and your office. Everybody else is turned away, even with the right password. Empty means everywhere.", [
    { name: "nets", label: "Allowed networks", type: "area", rows: 4, value: nets, placeholder: "203.0.113.7\n198.51.100.0/24", hint: `One per line. You are at ${x.ip} now. Addresses of phones and many homes change, so add the range.` }]);
  where.querySelector("footer").prepend(btn("Add my network", () => { const a = where.elements.nets, l = a.value.split(/\s+/).filter(Boolean); if (!l.includes(near)) a.value = [...l, near].join("\n"); }, { class: "quiet", icon: "plus" }));
  return [
    form("Sessions", null, [
      { name: "idle", label: "Sign out when I do nothing for", type: "select", value: set.idle, options: TIMES.filter(([m]) => !m || m < hours * 60 || m === set.idle).map(([m, l]) => [m, l || t(hours === 1 ? "1 hour, as on the whole server" : `${hours} hours, as on the whole server`)]), hint: "Also when the panel stays open in a forgotten window." },
      flip("one", "Only one device at a time", set.one, "Signing in somewhere signs out all other devices.")], (v) => keep({ ...v, idle: Number(v.idle) })),
    form("Important steps", null, [flip("ask", "Ask for my password before important steps", set.ask, "Before deleting websites, databases, mailboxes, backups and applications, making API tokens and inviting helpers. One answer counts for 10 minutes.")]),
    where,
    links(["helpers", "users", "Helpers", "People who may work on your websites", x.helpers > 0 && tag(count(x.helpers), "plain")], state.me.api && ["api", "code", "API access", "Tokens for your own programs", x.tokens > 0 && tag(count(x.tokens), "plain")], state.me.ai && ["mcp", "spark", "MCP", "AI programs connected to your account", x.ai > 0 && tag(count(x.ai), "plain")])];
}

async function alerts(me, u) {
  const { set } = await get("/me/safety");
  return [
    form("Warnings about your account", "They appear under the bell. A changed password, email address or security setting is always reported.", [
      flip("tell_device", "A sign in from a new device or network", set.tell_device),
      flip("tell_failed", "Failed attempts to sign in", set.tell_failed, "After 5 wrong passwords within an hour, or as soon as somebody uses the right one and is stopped."),
      flip("tell_token", "A new API token", set.tell_token),
      flip("tell_staff", "My provider opens my account", set.tell_staff, "For example when support looks at a problem."),
      flip("by_mail", "Send these warnings by email too", set.by_mail, u.email ? `To ${u.email}` : "Add an email address to your details first.")]),
    me.reports && !u.helper && form("Monthly report", null, [flip("reports", "Send me a report of my websites every month", !!u.reports, "Visitors, space used, stopped attacks and backups, in the first days of the next month.")], async (v) => { await put("/me", { name: u.name, email: u.email, ...v }); toast("Settings saved"); refresh(); }),
    links(["notifications/settings", "bell", "Sound and this device", "The sound of the panel, and notifications while it is closed"])].filter(Boolean);
}

async function devices() {
  const [sess, logs] = await Promise.all([get("/me/sessions"), get("/me/logins").catch(() => [])]);
  const WHY = { network: "Stopped: other network", onlykey: "Stopped: passkey only", code: "Wrong code", passkey: "Wrong passkey", reset: "Wrong code for a new password" };
  return [
    listPanel("Signed in devices", sess, [{ label: "Device", cell: (s) => h("div", { class: "dev" }, icon(device(s.agent).phone ? "phone" : "screen"), h("div", null, h("span", { class: "name" }, device(s.agent).name), s.current ? tag("This device", "good") : null, h("div", { class: "small muted" }, s.ip))) }, { label: "Signed in", cell: (s) => when(s.created_at) }, { label: "Last used", cell: (s) => when(s.seen_at) },
      { acts: 1, cell: (s) => !s.current && quiet(`Sign out ${device(s.agent).name}`, "out", () => act(() => del(`/me/sessions/${s.id}`), "The device was signed out", refresh), 1) }], {}, { actions: sess.length > 1 && btn("Sign out others", () => act(() => del("/me/sessions"), "Other devices were signed out", refresh)) }),
    listPanel("Sign in history", logs, [{ label: "Result", cell: (l) => l.ok ? tag({ passkey: "With a passkey", reset: "With a new password", recovery: "With a recovery code" }[l.why] || "Signed in", "good") : tag(WHY[l.why] || "Wrong password", "bad") }, { label: "Device", cell: (l) => device(l.agent).name }, { label: "IP address", cell: (l) => h("code", null, l.ip) }, { label: "Time", cell: (l) => when(l.at) }],
      { title: "No sign ins yet", text: "Sign ins and failed attempts of this account are listed here." }, { find: (l) => `${l.ip} ${l.agent}` })];
}
const BY = { you: "You", api: "Your API token", ai: "Your AI", other: "Provider or helper" };
async function activity() {
  const rows = await get("/me/activity");
  return listPanel("Activity", rows, [{ label: "Time", cell: (r) => h("span", { class: "nowrap" }, when(r.at)) }, { label: "What was done", cell: (r) => h("span", { style: "overflow-wrap:anywhere" }, `${words(r.action)} ${r.action === "safety.change" ? "" : r.detail}`) }, { label: "By", cell: (r) => h("span", { class: "nowrap" }, t(BY[r.by])) }, { label: "IP address", cell: (r) => h("code", null, r.ip) }],
    { title: "Nothing yet", text: "Changes made in your account are listed here." }, { find: (r) => `${words(r.action)} ${r.detail} ${r.ip} ${t(BY[r.by])}` });
}
const SHEETS = { "": details, security: (me, u) => security(u), protect, devices, activity, alerts };
page("profile", async (tab = "") => {
  const me = (state.me = await get("/me")), u = me.user;
  if (me.acting_for) return [head("Profile"), h("div", { class: "note" }, t("Only the account owner can change the profile and security settings."))];
  if (!SHEETS[tab]) tab = "";
  setTimeout(() => { const a = document.querySelector(".own .setnav [aria-current]"), n = a?.parentElement; if (n && n.scrollWidth > n.clientWidth) n.scrollLeft = a.offsetLeft - n.offsetLeft - 60; }, 60);
  return [head("Profile and security", `Signed in as ${u.username}`),
    h("div", { class: "setpage own" },
      h("nav", { class: "setnav", "aria-label": t("Profile") }, TABS.map(([name, list]) => [h("b", null, t(name)), list.map(([k, l, ic]) => h("a", { href: `#/profile${k && "/" + k}`, "aria-current": k === tab ? "page" : null }, icon(ic), t(l)))])),
      h("div", { class: "setmain" }, await SHEETS[tab](me, u)))];
});
for (const [, list] of TABS) for (const [k, l, ic] of list) if (k) action(() => `${t("Profile")}: ${t(l)}`, ic, () => go("profile/" + k), () => !state.me.help);
