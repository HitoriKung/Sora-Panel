// Entry point: sign in and the pages for administrators and resellers.
import { state, h, t, icon, brandName, api, get, post, put, del, size, count, limit, when, toast, act, btn, quiet, tag, statusTag, dialog, confirmDo, formPanel, table, listPanel, panel, head, facts, page, every, go, render, refresh, onSignedOut, values, field } from "./core.js";
import { usage } from "./pages.js";
import { adminHome, userHome, words } from "./dash.js";
import { frame, logo, themeButton, saveLook, wearLook, action } from "./shell.js";
import { address } from "./more.js";
import { listen, stop } from "./bell.js";
import { languages } from "./apps.js";
import "./site.js";
import "./guides.js";
import "./plans.js";
import "./files.js";
import "./code.js";
import "./studio.js";
import "./instance.js";
import "./tasks.js";
import "./care.js";
import "./import.js";
import "./mcp.js";

const root = document.getElementById("app");
const brand = () => h("a", { class: "brand", href: "#/" }, logo(), h("span", null, brandName()));
/** Language and theme, for pages without the frame. */
const looks = (again) => h("div", { class: "looks" }, h("button", { type: "button", class: "tool", onclick: async () => { await saveLook({ lang: Look.get().lang === "th" ? "en" : "th" }); again(); } }, icon("globe"), h("span", null, Look.get().lang === "th" ? "English" : "ไทย")), themeButton());

// ---- Sign in ----
function art() {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 700 900"); s.setAttribute("preserveAspectRatio", "xMidYMax slice"); s.setAttribute("aria-hidden", "true");
  const add = (t, p) => { const e = document.createElementNS("http://www.w3.org/2000/svg", t); for (const k in p) e.setAttribute(k, p[k]); s.append(e); };
  add("circle", { cx: 350, cy: 640, r: 400, class: "r1" }); add("circle", { cx: 350, cy: 640, r: 290, class: "r2" }); add("circle", { cx: 350, cy: 640, r: 180, class: "r3" });
  add("rect", { x: 0, y: 640, width: 700, height: 260, class: "r0" });
  [[670, 330, 9], [706, 250, 8], [742, 170, 7], [778, 100, 6], [814, 44, 5]].forEach(([y, w, t]) => add("rect", { x: 350 - w / 2, y, width: w, height: t, rx: t / 2, class: "r4" }));
  return s;
}
/** The sun over the water, and a pane of glass in front of it. */
function gate(...kids) {
  root.replaceChildren(h("div", { class: "gate" },
    h("div", { class: "scene", "aria-hidden": "true" }, h("i", { class: "stars" }), h("i", { class: "sun" }), h("div", { class: "sea" }, [72, 54, 40, 27, 16, 9].map((w, i) => h("i", { style: `--w:${w}%;--n:${i}` })))),
    looks(() => again()), h("main", { class: "pane" }, brand(), kids)));
}
let again = () => {};
function withIcon(f, ic, extra) {
  const c = f.querySelector("input"), box = h("div", { class: "lead-in" }, icon(ic));
  c.replaceWith(box); box.append(c, extra || "");
  return f;
}
function door(msg) {
  let code = false;
  again = () => door();
  const pass = field({ name: "password", label: "Password", type: "password", generate: false, required: true, autocomplete: "current-password" }), word = pass.querySelector("input");
  const eye = h("button", { type: "button", class: "eye", "aria-pressed": "false", "aria-label": t("Show password"), title: t("Show password"), onclick: () => { const on = word.type === "password"; word.type = on ? "text" : "password"; eye.setAttribute("aria-pressed", String(on)); } }, icon("eye"));
  const err = h("p", { class: "form-error", role: "alert" }, t(msg) || ""), fields = h("div", null, withIcon(field({ name: "username", label: "Username", required: true, autocomplete: "username" }), "user"), withIcon(pass, "lock", eye));
  const b = h("button", { class: "btn main" }, t("Sign in"));
  const form = h("form", { onsubmit: async (e) => {
    e.preventDefault(); b.disabled = true; err.textContent = "";
    try {
      const r = await api("POST", "/login", values(form));
      if (r.need_code && !code) { code = true; fields.hidden = true; fields.after(withIcon(field({ name: "code", label: "Code from your authenticator app", required: true, autocomplete: "one-time-code" }), "shield")); form.querySelector("[name=code]").focus(); } else if (r.ok) return boot();
    } catch (x) { err.textContent = t(x.message); }
    b.disabled = false;
  } }, h("h1", null, t("Sign in")), fields, err, b);
  gate(form);
  document.title = `${t("Sign in")} - ${brandName()}`;
  form.querySelector("input").focus();
}
onSignedOut((m) => door(m));

function firstPassword() {
  const f = formPanel("Choose a new password", [{ name: "current", label: "Current password", type: "password", generate: false, required: true, autocomplete: "current-password" }, { name: "password", label: "New password", type: "password", required: true, hint: "At least 10 characters." }],
    async (v) => { await post("/me/password", v); toast("Password changed"); boot(); }, "Save password", h("p", { style: "margin-bottom:1.1rem" }, t("This account still uses the password it was created with.")));
  again = firstPassword;
  gate(f);
}

// ---- Start ----
const signOut = () => act(async () => { stop(); await post("/logout"); localStorage.removeItem("sora_view"); state.me = null; await ownBrand(); door(); });
const goBack = async () => { if (await act(() => post("/login-back"))) { location.hash = "#/accounts"; boot(); } };
function build() { frame(root, { signOut, goBack }); render(); listen(); }
function wear(brand) { state.brand = brand; Look.brand(brand.color); document.querySelector("link[rel=icon]").href = brand.logo || "/logo.svg"; }
/** The brand that belongs to the address in the browser. */
async function ownBrand() {
  const b = await get("/brand").catch(() => ({}));
  wear(b);
  if (!Look.known() && b.look) Look.set(b.look, false);
  return b;
}
async function boot() {
  try {
    state.me = await get("/me");
    const as = localStorage.getItem("sora_view");
    if (as && (as !== state.me.user.username || state.me.user.seat === "user" || state.me.acting_for)) { localStorage.removeItem("sora_view"); state.me = await get("/me"); }
  } catch {
    const b = await ownBrand();
    return b.setup ? (await import("./install.js")).install(root, { art, brand, looks, boot }) : door();
  }
  const first = await import("./install.js");
  if (first.installing() && state.me.user.role === "admin") return first.progress(root, { art, brand, looks, boot });
  wear(state.me.brand);
  wearLook();
  if (state.me.user.must_change && !state.me.acting_for) return firstPassword();
  build();
}
addEventListener("relabel", () => { if (state.me) { wear(state.me.brand); build(); } });

page("", () => (state.me.user.role === "admin" ? adminHome() : userHome()));

// ---- Accounts ----
const ROLE = { admin: "Administrator", reseller: "Reseller", user: "Customer" };
const planOptions = (plans) => plans.map((p) => [p.id, p.owner === state.me.user.username ? p.name : `${p.name} (${p.owner})`]);
action("Create account", "plus", () => addAccount(), () => state.me.user.role !== "user");
async function addAccount() {
  const admin = state.me.user.role === "admin", [plans, users] = await Promise.all([get("/plans"), get("/users")]);
  if (!plans.length) { toast("Create a plan first", true); return go("plans"); }
  const r = await dialog({ title: admin ? "Create account" : "Add customer", label: "Create account", fields: [
    admin && { name: "role", label: "Account type", type: "select", options: [["user", "Customer"], ["reseller", "Reseller (sells to own customers)"], ["admin", "Administrator (full access)"]] },
    { name: "username", label: "Username", required: true, hint: "3 to 16 lowercase letters or digits. It cannot be changed later." },
    { pair: [{ name: "name", label: "Full name" }, { name: "email", label: "Email", type: "email" }] },
    { name: "password", label: "Password", type: "password", required: true, hint: "At least 10 characters." },
    admin && { name: "parent_id", label: "Belongs to", type: "select", options: users.filter((u) => u.role !== "user").map((u) => [u.id, u.id === state.me.user.id ? "You" : u.username]), value: state.me.user.id, show: (v) => v.role === "user" },
    { name: "plan_id", label: "Plan", type: "select", options: planOptions(plans), show: (v) => v.role !== "admin" },
    { name: "api_access", label: "Allow API access", type: "check", value: true, hint: "Lets this account control its part of the panel from its own programs." },
    { name: "must_change", label: "Ask for a new password at first sign in", type: "check", value: true },
  ].filter(Boolean), submit: (v) => post("/users", v) });
  if (r) { toast("Account created"); go(`account/${r.id}`); }
}
async function loginAs(u) { if (await act(() => post(`/login-as/${u.id}`))) { location.hash = "#/"; boot(); } }
page("accounts", async () => {
  const rows = await get("/users"), admin = state.me.user.role === "admin", me = state.me.user.id, list = admin ? rows : rows.filter((u) => u.id !== me);
  return [head(admin ? "Users and resellers" : "Customers", null, btn(admin ? "Create account" : "Add customer", addAccount, { class: "main", icon: "plus" })),
    listPanel("All accounts", list, [
      { label: "Username", cell: (u) => h("div", null, u.id === me ? h("span", { class: "name" }, t(`${u.username} (you)`)) : h("a", { class: "name", href: `#/account/${u.id}` }, u.username), u.name && h("div", { class: "small muted" }, u.name)) },
      admin && { label: "Type", cell: (u) => t(ROLE[u.role]) + (u.role === "reseller" ? ` (${u.customers})` : "") }, admin && { label: "Belongs to", cell: (u) => u.parent || "" },
      { label: "Plan", cell: (u) => u.plan || "" }, { label: "Websites", num: 1, cell: (u) => count(u.domains) }, { label: "Disk", num: 1, cell: (u) => size(u.disk) }, { label: "Status", cell: (u) => statusTag(u.status) },
      { acts: 1, cell: (u) => u.id !== me && u.role !== "admin" && btn("Log in as", () => loginAs(u), { class: "quiet", icon: "login" }) },
    ].filter(Boolean), { title: "No customers yet", text: "Create a plan, then add your first customer." }, { find: (u) => `${u.username} ${u.name} ${u.email} ${u.parent}` })];
});
page("account", async (id) => {
  const [u, plans] = await Promise.all([get(`/users/${id}`), get("/plans")]), on = u.status === "active";
  const opts = planOptions(plans);
  if (u.plan_id && !plans.some((p) => p.id === u.plan_id)) opts.unshift([u.plan_id, u.plan]);
  return [h("a", { class: "back", href: "#/accounts" }, icon("back"), t("Accounts")),
    head(u.username, [t(ROLE[u.role]), t(`created ${when(u.created_at)}`), u.parent && t(`belongs to ${u.parent}`)].filter(Boolean).join(", "), statusTag(u.status),
      u.role !== "admin" && btn("Log in as", () => loginAs(u), { icon: "login" }),
      btn(on ? "Suspend" : "Activate", async () => {
        const set = () => put(`/users/${id}`, { status: on ? "suspended" : "active" });
        if (on ? await confirmDo(`Suspend ${u.username}?`, u.role === "reseller" ? "This account and all its customers can no longer sign in, and their websites go offline." : "This account can no longer sign in and its websites go offline. Nothing is deleted.", "Suspend account", set, "Account suspended") : await act(set, "Account is active again")) refresh();
      }),
      btn("Delete", async () => {
        if (await dialog({ title: `Delete ${u.username}?`, text: "All websites, files, databases, mail and backups of this account are deleted for good, also its copies on Google Drive.", label: "Delete account", danger: true, fields: [{ name: "check", label: `Type ${u.username} to confirm`, required: true }], submit: async (v) => { if (v.check.trim() !== u.username) throw new Error("The username does not match"); const r = await del(`/users/${id}`); if (r.warning) toast(r.warning, true); return true; } })) { toast("Account deleted"); go("accounts"); }
      }, { class: "danger", icon: "trash" })),
    h("div", { class: "cols" },
      formPanel("Details", [{ name: "name", label: "Full name", value: u.name }, { name: "email", label: "Email", type: "email", value: u.email }, u.role !== "admin" && { name: "plan_id", label: "Plan", type: "select", value: u.plan_id, options: opts }, u.role !== "admin" && { name: "apps_access", label: "Applications", type: "select", value: u.apps_access, options: [[0, "As set in the plan"], [1, "Allowed"], [-1, "Not allowed"]], hint: u.apps_allowed ? "This account can use applications now." : "This account cannot use applications now." }, { name: "api_access", label: "Allow API access", type: "check", value: u.api_access, hint: u.role === "reseller" ? "When this is off, the API is closed for this reseller and all their customers." : "When this is off, the tokens of this account stop working at once." }].filter(Boolean), async (v) => { if ("apps_access" in v) v.apps_access = Number(v.apps_access); await put(`/users/${id}`, v); toast("Account saved"); refresh(); }),
      formPanel("Sign in", [{ name: "password", label: "New password", type: "password", hint: "Leave empty to keep the current one. A new password signs the account out everywhere and removes its API tokens." }, u.totp_enabled && { name: "reset_totp", label: "Turn off two-step sign in", type: "check", hint: "For customers who lost their phone." }].filter(Boolean), async (v) => { if (!v.password && !v.reset_totp) throw new Error("Nothing to change"); await put(`/users/${id}`, v); toast("Sign in details saved"); refresh(); })),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Usage"))), usage(u.usage))];
});

// ---- Server ----
page("services", async () => {
  const s = await get("/system"), run = (n, a, m) => act(() => post(`/services/${n}/${a}`), m, refresh);
  return [head("Services", state.me.server.linux ? "Ports are set in /etc/sorapanel/config.toml." : "Ports are set in config.toml next to the program."),
    listPanel("All services", s.services, [{ label: "Service", cell: (x) => h("div", null, h("span", { class: "name" }, t(x.label)), x.error && h("div", { class: "small", style: "color:var(--bad)" }, x.error)) }, { label: "Port", num: 1, cell: (x) => x.port || "" }, { label: "Status", cell: (x) => tag(x.running ? "Running" : "Stopped", x.running ? "good" : "bad") },
      { acts: 1, cell: (x) => (x.running ? [btn("Restart", () => run(x.name, "restart", `${x.label} restarted`), { class: "quiet" }), btn("Stop", async () => { if (await confirmDo(`Stop ${x.label}?`, "It stays off until you start it again, even after a restart of the panel.", "Stop service", () => post(`/services/${x.name}/stop`), `${x.label} stopped`)) refresh(); }, { class: "quiet danger" })] : x.name === "mysql" && !s.mariadb ? h("a", { class: "btn quiet", href: "#/software" }, t("Install")) : btn("Start", () => run(x.name, "start", `${x.label} started`), { class: "quiet" })) }], {})];
});
page("software", async () => {
  const c = await get("/components"), job = (n) => c.jobs[n], busy = Object.entries(c.jobs).some(([n, j]) => (n === "mariadb" || /^(php|node|python|bun|go)/.test(n)) && j.state === "running");
  if (busy) every(1500, refresh);
  const install = (n) => act(async () => { await post("/components", { name: n }); }, null, refresh);
  const state_ = (n, label) => { const j = job(n); return j?.state === "running" ? h("div", { style: "min-width:150px" }, h("div", { class: "bar" }, h("i", { style: `width:${j.pct}%` })), h("div", { class: "small muted" }, t(j.msg))) : j?.state === "failed" ? h("span", { class: "small", style: "color:var(--bad)" }, t(j.msg)) : label; };
  const used = (v) => c.used.find((u) => u.v === v)?.n || 0, off = { "7.4": 1, "8.0": 1, "8.1": 1 };
  const rows = [...c.available.php]; for (const v of c.installed) if (!rows.some((r) => r.branch === v)) rows.push({ branch: v, version: "" });
  return [head("Software", state.me.server.linux ? "PHP and MariaDB are packages of the system, so they are updated together with it." : "Downloads come from php.net, mariadb.org and phpmyadmin.net and are checked against their published checksums."),
    c.runtime === false && h("div", { class: "note warn" }, t("This server lacks the Microsoft Visual C++ Redistributable (x64). PHP and MariaDB cannot start without it."), " ", h("a", { href: "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist", target: "_blank", rel: "noopener noreferrer" }, t("Download it from Microsoft"))),
    c.available.error && h("div", { class: "note warn" }, t(c.available.error)),
    listPanel("PHP", rows, [{ label: "Version", cell: (r) => h("div", null, h("span", { class: "name" }, t(`PHP ${r.branch}`)), off[r.branch] && h("div", { class: "small muted" }, t("No longer gets security updates"))) }, { label: "Release", cell: (r) => r.version }, ...(state.me.server.linux ? [] : [{ label: "Download", num: 1, cell: (r) => r.size || "" }]), { label: "Websites", num: 1, cell: (r) => count(used(r.branch)) },
      { label: "Status", cell: (r) => state_(`php-${r.branch}`, c.installed.includes(r.branch) ? tag("Installed", "good") : h("span", { class: "muted" }, t("Not installed"))) },
      { acts: 1, cell: (r) => job(`php-${r.branch}`)?.state !== "running" && (c.installed.includes(r.branch) ? [r.size && btn("Update", () => install(`php-${r.branch}`), { class: "quiet" }), btn("Remove", async () => { if (await confirmDo(`Remove PHP ${r.branch}?`, "You can install it again at any time.", "Remove PHP", () => del(`/components/php-${r.branch}`), "PHP removed")) { state.me = await get("/me"); refresh(); } }, { class: "quiet danger" })] : btn("Install", () => install(`php-${r.branch}`), { class: "quiet", icon: "down" })) }], { title: "The release list is not available", text: "Check the internet connection of this server." }),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Languages for applications"))), h("div", { class: "body langlist" }, languages(c.runtimes, null, refresh))),
    listPanel("Database server", [{}], [{ label: "Server", cell: () => h("span", { class: "name" }, state.me.server.linux ? "MariaDB" : t("MariaDB 11.8 LTS")) }, { label: "Status", cell: () => state_("mariadb", c.external_mysql ? tag("Using an external server") : c.mariadb ? tag("Installed", "good") : h("span", { class: "muted" }, t("Not installed"))) },
      { acts: 1, cell: () => !c.external_mysql && job("mariadb")?.state !== "running" && (c.mariadb ? btn("Update", async () => { if (await confirmDo("Update MariaDB?", "Databases are offline for a moment while the new version is put in place.", "Update", () => post("/components", { name: "mariadb" }), "Update started")) refresh(); }, { class: "quiet" }) : btn("Install", () => install("mariadb"), { class: "quiet", icon: "down" })) }], {}), listPanel("Database tool", [{}], [{ label: "Program", cell: () => h("div", null, h("span", { class: "name" }, t("phpMyAdmin")), h("div", { class: "small muted" }, t("Opens from the Databases page, signed in to one database"))) }, { label: "Status", cell: () => state_("phpmyadmin", c.phpmyadmin ? tag("Installed", "good") : h("span", { class: "muted" }, t("Not installed"))) },
      { acts: 1, cell: () => job("phpmyadmin")?.state !== "running" && (c.phpmyadmin ? [btn("Update", () => install("phpmyadmin"), { class: "quiet" }), btn("Remove", async () => { if (await confirmDo("Remove phpMyAdmin?", "Databases are not touched. You can install it again at any time.", "Remove phpMyAdmin", () => del("/components/phpmyadmin"), "phpMyAdmin removed")) refresh(); }, { class: "quiet danger" })] : btn("Install", () => install("phpmyadmin"), { class: "quiet", icon: "down" })) }], {}),
    listPanel("Webmail", [{}], [{ label: "Program", cell: () => h("div", null, h("span", { class: "name" }, "Roundcube"), h("div", { class: "small muted" }, t(`Full webmail for every mailbox, on port ${state.me.server.webmail_port}. Downloaded from GitHub and checked against its published checksum.`))) },
      { label: "Release", cell: () => c.roundcube_version || "" },
      { label: "Status", cell: () => state_("roundcube", c.roundcube ? tag("Installed", "good") : h("span", { class: "muted" }, t("Not installed"))) },
      { acts: 1, cell: () => job("roundcube")?.state !== "running" && (c.roundcube ? [btn("Update", () => install("roundcube"), { class: "quiet" }), btn("Remove", async () => { if (await confirmDo("Remove Roundcube?", "Mail is not touched, only the webmail program and its settings such as signatures.", "Remove Roundcube", () => del("/components/roundcube"), "Roundcube removed")) { state.me = await get("/me"); refresh(); } }, { class: "quiet danger" })] : btn("Install", () => install("roundcube"), { class: "quiet", icon: "down" })) }], {}), refreshMe(busy)];
});
/** New PHP versions show up in forms once an installation has finished. */
function refreshMe(busy) { if (!busy) get("/me").then((m) => state.me && (state.me = m)).catch(() => {}); return null; }

page("firewall", async () => {
  const [x, g] = await Promise.all([get("/ip-rules"), get("/guard")]), rules = (kind) => x.rules.filter((r) => (r.kind === "allow") === (kind === "allow"));
  const add = (kind, title, done) => async () => { if (await dialog({ title, label: title, fields: [{ name: "cidr", label: "IP address or range", required: true, placeholder: "203.0.113.0/24" }, { name: "note", label: "Note" }], submit: (v) => post("/ip-rules", { ...v, kind }) })) { toast(done); refresh(); } };
  const list = (title, kind, empty) => listPanel(title, rules(kind), [{ label: "Address", cell: (r) => h("code", null, r.cidr) }, { label: "Note", cell: (r) => r.note }, ...(kind === "allow" ? [] : [{ label: "Since", cell: (r) => when(r.created_at) }]), { acts: 1, cell: (r) => btn(kind === "allow" ? "Remove" : "Unblock", () => act(() => del(`/ip-rules/${r.id}`), kind === "allow" ? "Address removed" : "Address unblocked", refresh), { class: "quiet" }) }], empty, { find: (r) => r.cidr + r.note});
  return [head("Protection", `Floods and password guessing are stopped before they reach websites, the panel, FTP or mail. Your address is ${x.you}.`, btn("Trust address", add("allow", "Trust address", "Address trusted")), btn("Block address", add("block", "Block address", "Address blocked"), { class: "main", icon: "plus" })),
    !g.rooms && h("div", { class: "note bad" }, t("The kernel of this server is too old to keep each application in its own folder. Programs of one account can read all files of that account.")),
    !g.on && h("div", { class: "note bad" }, t("The automatic protection is off. Anyone can flood this server or guess passwords faster.")),
    listPanel("Blocked automatically", [...g.blocked, ...g.lists.ssh_blocked], [{ label: "Address", cell: (r) => h("code", null, r.ip) }, { label: "Reason", cell: (r) => t(r.why) }, { label: "Since", cell: (r) => when(r.since) }, { label: "Until", cell: (r) => when(r.until) }, { acts: 1, cell: (r) => btn("Unblock", () => act(() => post("/guard/unblock", { ip: r.ip }), "Address unblocked", refresh), { class: "quiet" }) }], { title: "Nobody is blocked right now", text: "Addresses that send far too many requests or guess passwords appear here." }, { find: (r) => r.ip }),
    h("div", { class: "cols" },
      formPanel("Automatic protection", [{ name: "on", label: "Stop floods and password guessing", type: "check", value: g.on, hint: g.firewall ? "Blocked addresses are turned away by the firewall of the server." : "The firewall of the server is not available, so the panel turns blocked addresses away itself." }, { pair: [{ name: "rate", label: "Requests per second", type: "number", min: 10, max: 5000, required: true, value: g.rate, hint: "For each visitor address. Short peaks may be ten times as high." }, { name: "conns", label: "Open connections", type: "number", min: 20, max: 5000, required: true, value: g.conns, hint: "How many one visitor address may hold at the same time." }] },
        g.firewall && { name: "known", label: "Keep out known networks of criminals", type: "check", value: g.lists.known, hint: g.lists.networks ? `${count(g.lists.networks)} networks from the DROP list of Spamhaus, fetched ${when(g.lists.at)}.` : "The DROP list of Spamhaus, fetched once a day. SSH is not affected." },
        g.firewall && { name: "ssh", label: "Stop password guessing for SSH", type: "check", value: g.lists.ssh, hint: "10 wrong passwords within 10 minutes block an address for SSH only. Trusted addresses and those administrators signed in from are never blocked." }].filter(Boolean), async (v) => { const save = () => put("/guard", { on: !!v.on, rate: +v.rate, conns: +v.conns, known: v.known, ssh: v.ssh }); if (!v.on && g.on) { if (!(await confirmDo("Turn off the protection?", "Floods and password guessing are then no longer stopped for any website on this server.", "Turn off", save, "Settings saved"))) return; } else { await save(); toast("Settings saved"); } refresh(); }),
      list("Trusted", "allow", { title: "No trusted addresses", text: "Trusted addresses have no limits and are never blocked automatically, for example your office." })),
    list("Blocked by you", "block", { title: "Nothing is blocked", text: "Addresses you block stay blocked until you remove them." })];
});
page("activity", async () => {
  const cols = [{ label: "Time", cell: (r) => h("span", { class: "nowrap" }, when(r.at)) }, { label: "Account", cell: (r) => h("span", { class: "name" }, r.actor) }, { label: "Action", cell: (r) => h("span", { style: "overflow-wrap:anywhere" }, `${words(r.action)} ${r.detail}`) }, { label: "Address", cell: (r) => r.ip }];
  let rows = [], q = "", timer;
  const box = h("div"), more = btn("Show older", () => load(true));
  const load = async (add) => { const r = await get(`/audit?q=${encodeURIComponent(q)}${add && rows.length ? `&before=${rows.at(-1).id}` : ""}`); rows = add ? [...rows, ...r] : r; more.hidden = r.length < 100; box.replaceChildren(table(rows, cols, { title: "Nothing found", text: "Try another search." })); };
  await load();
  return [head("Activity log", "Sign ins and every change made in the panel."), h("section", { class: "panel" }, h("header", null, h("h2", null, t("Activity")), h("label", { class: "find" }, h("span", { class: "sr" }, t("Search")), h("input", { type: "search", placeholder: t("Search"), oninput: (e) => { q = e.target.value; clearTimeout(timer); timer = setTimeout(() => act(() => load()), 250); } }))), box), h("div", { style: "margin-top:1rem" }, more)];
});
page("settings", async () => {
  const { settings: s, config: c, address: own } = await get("/settings"), save = async (v) => { await put("/settings", v); toast("Settings saved"); state.me = await get("/me"); refresh(); };
  // Only this part is drawn again while a certificate is on its way, so nothing typed below is lost.
  const spot = h("div"), show = (b) => spot.replaceChildren(...[b.job?.state === "failed" && h("div", { class: "note bad" }, t(`Let's Encrypt did not issue a certificate: ${b.job.msg}`)), address(b, look, b.job, s.hostname)].filter(Boolean));
  let busy = own.job?.state === "running";
  const look = async () => { const b = await get("/branding"); busy = b.job?.state === "running"; show(b); };
  every(3000, () => busy && look()); show(own);
  return [head("Settings"),
    h("div", { class: "cols" },
      formPanel("Server", [{ name: "hostname", label: "Server host name", value: s.hostname, placeholder: "server.example.com", hint: "This name also opens the panel. Point it at this server in DNS first." }, { name: "server_ip", label: "Public IP address", value: s.server_ip, hint: "New DNS zones point here. Existing zones keep their records." }, { pair: [{ name: "ns1", label: "Name server 1", value: s.ns1, placeholder: "ns1.example.com" }, { name: "ns2", label: "Name server 2", value: s.ns2, placeholder: "ns2.example.com" }] }, { name: "backup_keep", label: "Backups to keep per account", type: "number", min: 1, value: s.backup_keep || 5 }], (v) => save({ ...v, acme_staging: "0" })),
      spot,
      panel("Outgoing mail", [h("p", { class: "muted" }, t("How mail reaches other servers, the queue and the checks for sending directly are on their own page.")), h("a", { class: "btn", href: "#/mail-server", style: "margin-top:.8rem" }, icon("mail"), t("Open Mail server"))]),
      false && formPanel("Outgoing mail", [{ name: "mail_from", label: "Sender of messages from the panel", type: "email", value: s.mail_from, placeholder: "support@example.com", hint: "Used to tell people about new tickets. Empty means no such emails." }, { name: "smarthost", label: "SMTP server", value: s.smarthost, placeholder: "smtp.example.com", hint: "Mail to other servers is sent through this account. TLS is required." }, { name: "smarthost_port", label: "Port", type: "number", min: 1, max: 65535, value: s.smarthost_port || 587 }, { name: "smarthost_user", label: "Username", value: s.smarthost_user }, { name: "smarthost_pass", label: "Password", type: "password", generate: false, hint: "Leave empty to keep the saved one." }, { name: "php_mail_relay", label: "Let websites send mail with PHP mail()", type: "check", value: s.php_mail_relay === "1", hint: "Any website on this server could then send through this account." }], (v) => save({ ...v, php_mail_relay: v.php_mail_relay ? "1" : "0" })),
      formPanel("Encryption", [{ name: "plain_login", label: "Allow FTP and mail programs to sign in without encryption", type: "check", value: s.plain_login === "1", hint: "Only for old programs. Passwords can then be read on the way to the server." }], (v) => save({ plain_login: v.plain_login ? "1" : "0" })),
      formPanel("Database server", [{ name: "mysql_mode", label: "Use", type: "select", value: s.mysql_mode || "managed", options: [["managed", "MariaDB installed by the panel"], ["external", "Another MySQL or MariaDB server"]] }, ...[["mysql_host", "Host", s.mysql_host], ["mysql_port", "Port", s.mysql_port || 3306], ["mysql_user", "Administrator login", s.mysql_user || "root"]].map(([name, label, value]) => ({ name, label, value, show: (v) => v.mysql_mode === "external" })), { name: "mysql_pass", label: "Password", type: "password", generate: false, hint: "Leave empty to keep the saved one.", show: (v) => v.mysql_mode === "external" }], async (v) => { await save(v); if (v.mysql_mode === "external") { const r = await post("/settings/test-mysql"); toast(`Connected to ${r.version}`); } }),
      panel("Ports and folders", [facts([["Listens on", c.bind], ["Panel", `${c.panel_tls ? "https" : "http"}, port ${c.panel_port}`], ["Websites", `${c.http_port} and ${c.https_port}`], ["FTP, DNS", `${c.ftp_port}, ${c.dns_port}`], ["SMTP", `${c.smtp_port}, ${state.me.server.submission_port}, ${state.me.server.smtps_port} (TLS)`], ["IMAP", `${state.me.server.imap_port}, ${state.me.server.imaps_port} (TLS)`], ["POP3", `${c.pop3_port}, ${state.me.server.pop3s_port} (TLS)`], ["MariaDB", c.mysql_port], ["Data folder", h("code", null, c.data_dir)]]), h("p", { class: "muted small", style: "margin-top:1rem" }, t(state.me.server.linux ? "Ports are set in /etc/sorapanel/config.toml." : "Ports are set in config.toml next to the program."))]))];
});

// ---- Profile ----
page("profile", async () => {
  const me = (state.me = await get("/me")), u = me.user, locked = !!me.acting_for;
  if (locked) return [head("Profile"), h("div", { class: "note" }, t("Only the account owner can change the profile and security settings."))];
  const [sess, logs] = await Promise.all([get("/me/sessions"), get("/me/logins").catch(() => [])]);
  const twoOn = async () => {
    const s = await post("/me/totp", { action: "setup" });
    if (await dialog({ title: "Turn on two-step sign in", text: "Add this key to an authenticator app (choose manual entry), then type the code it shows.", label: "Turn on", body: h("code", { class: "secret" }, s.secret.match(/.{1,4}/g).join(" ")), fields: [{ name: "code", label: "Code", required: true, autocomplete: "one-time-code" }], submit: (v) => post("/me/totp", { action: "enable", code: v.code }) })) { toast("Two-step sign in is on"); refresh(); }
  };
  const twoOff = async () => { if (await dialog({ title: "Turn off two-step sign in?", text: "Your password alone will then be enough to sign in.", danger: true, label: "Turn off", fields: [{ name: "current", label: "Current password", type: "password", generate: false, required: true }], submit: (v) => post("/me/totp", { action: "disable", ...v }) })) { toast("Two-step sign in is off"); refresh(); } };
  return [head("Profile", `Signed in as ${u.username}`),
    h("div", { class: "cols" },
      formPanel("Your details", [{ name: "name", label: "Full name", value: u.name }, { name: "email", label: "Email", type: "email", value: u.email }], async (v) => { await put("/me", v); toast("Profile saved"); }),
      formPanel("Password", [{ name: "current", label: "Current password", type: "password", generate: false, required: true, autocomplete: "current-password" }, { name: "password", label: "New password", type: "password", required: true, hint: "At least 10 characters. Other devices are signed out." }], async (v) => { await post("/me/password", v); toast("Password changed"); refresh(); }, "Change password")),
    h("div", { class: "cols", style: "margin-top:1.15rem" },
      panel("Two-step sign in", [h("p", { style: "margin-bottom:1rem" }, t(u.totp_enabled ? "Signing in needs your password and a code from your phone." : "Ask for a code from your phone as well as your password.")), u.totp_enabled ? btn("Turn off", twoOff, { class: "danger" }) : btn("Turn on", twoOn, { class: "main" })], u.totp_enabled ? tag("On", "good") : tag("Off")),
      listPanel("Signed in devices", sess, [{ label: "Device", cell: (s) => h("div", { class: "dev" }, icon(device(s.agent).phone ? "phone" : "screen"), h("div", null, h("span", { class: "name" }, device(s.agent).name), s.current ? tag("This device", "good") : null, h("div", { class: "small muted" }, s.ip))) }, { label: "Signed in", cell: (s) => when(s.created_at) }, { label: "Last used", cell: (s) => when(s.seen_at) },
        { acts: 1, cell: (s) => !s.current && quiet(`Sign out ${device(s.agent).name}`, "out", () => act(() => del(`/me/sessions/${s.id}`), "The device was signed out", refresh), 1) }], {}, { actions: sess.length > 1 && btn("Sign out others", () => act(() => del("/me/sessions"), "Other devices were signed out", refresh)) })),
    listPanel("Sign in history", logs, [{ label: "Result", cell: (l) => l.ok ? tag("Signed in", "good") : tag(l.why === "code" ? "Wrong code" : "Wrong password", "bad") }, { label: "Device", cell: (l) => device(l.agent).name }, { label: "IP address", cell: (l) => h("code", null, l.ip) }, { label: "Time", cell: (l) => when(l.at) }],
      { title: "No sign ins yet", text: "Sign ins and failed attempts of this account are listed here." }, { find: (l) => `${l.ip} ${l.agent}` }),
    h("p", { class: "muted small" }, t("A sign in from a new device or network sends an email to the address in your details."))];
});

boot();

/** "Chrome on Windows" from a browser's user agent. */
function device(a = "") {
  const os = /iPhone|iPad/.test(a) ? (/iPad/.test(a) ? "iPad" : "iPhone") : /Android/.test(a) ? "Android" : /Windows/.test(a) ? "Windows" : /Mac OS X|Macintosh/.test(a) ? "macOS" : /CrOS/.test(a) ? "ChromeOS" : /Linux/.test(a) ? "Linux" : "";
  const b = /Edg\//.test(a) ? "Edge" : /OPR\/|Opera/.test(a) ? "Opera" : /SamsungBrowser/.test(a) ? "Samsung Internet" : /Firefox|FxiOS/.test(a) ? "Firefox" : /Chrome|CriOS/.test(a) ? "Chrome" : /Safari/.test(a) ? "Safari" : /curl|python|node|Go-http/i.test(a) ? "Program" : "";
  return { name: b && os ? t(`${b} on ${os}`) : b || os || t("Unknown device"), phone: /iPhone|Android.*Mobile|Mobile/.test(a) };
}

// ---- Mail server ----
page("mail-server", async (arg) => {
  const fresh = arg === "fresh", [x, { settings: s }] = await Promise.all([get(`/mail-server${fresh ? "?fresh=1" : ""}`), get("/settings")]);
  const save = async (v) => { await put("/settings", v); toast("Settings saved"); state.me = await get("/me"); refresh(); };
  const CHECK = {
    port25: ["Outgoing port 25", "Other mail servers are reached on port 25. Many cloud providers block it for new servers: ask their support to open it, or send through an SMTP server instead.", "Open", "Blocked"],
    hostname: ["Host name", "The server host name must point at this server's IP address. Receivers check it when mail arrives.", "Points here", "Does not point here"],
    ptr: ["Reverse DNS (PTR)", "The IP address must point back at the host name. Set it at the company that rents you the server, often under Network or rDNS.", "Matches", "Does not match"],
    dkim: ["DKIM keys", "Every domain gets its own key, and mail is signed with it.", "Every domain has one", "Some domains have none"],
  };
  const hint = (c) => c.key === "hostname" || c.key === "ptr" ? (c.value ? t(`Expected ${c.value}, found ${c.found.join(", ") || "nothing"}`) : t("Set the server host name under Settings first.")) : "";
  const way = x.way, WAYS = { direct: "Directly to the receiving servers", relay: "Through an SMTP server", off: "Not sent, only mail between addresses on this server" };
  return [head("Mail server", "How mail leaves this server, and what is still waiting to go out.", btn("Check again", () => (location.hash === "#/mail-server/fresh" ? refresh() : go("mail-server/fresh")), { icon: "redo" })),
    h("div", { class: "kpis four" },
      h("div", { class: "kpi" }, h("span", null, t("Sending")), h("b", null, t({ direct: "Directly", relay: "Through SMTP server", off: "Off" }[way]))),
      h("div", { class: "kpi" }, h("span", null, t("Sent in 24 hours")), h("b", null, count(x.sent))),
      h("div", { class: "kpi" }, h("span", null, t("Failed in 24 hours")), h("b", null, count(x.failed))),
      h("div", { class: "kpi" }, h("span", null, t("Waiting in the queue")), h("b", null, count(x.queue.length)))),
    h("div", { class: "cols" },
      formPanel("How mail is sent", [
        { name: "mail_way", label: "Send mail to other servers", type: "select", value: way, options: Object.entries(WAYS) },
        { name: "smarthost", label: "SMTP server", value: s.smarthost, placeholder: "smtp.example.com", hint: "Such as Amazon SES, Brevo, Mailgun or a Google Workspace account. TLS is required.", show: (v) => v.mail_way === "relay" },
        { pair: [{ name: "smarthost_port", label: "Port", type: "number", min: 1, max: 65535, value: s.smarthost_port || 587, show: (v) => v.mail_way === "relay" }, { name: "smarthost_user", label: "Username", value: s.smarthost_user, show: (v) => v.mail_way === "relay" }] },
        { name: "smarthost_pass", label: "Password", type: "password", generate: false, hint: "Leave empty to keep the saved one.", show: (v) => v.mail_way === "relay" },
        { name: "mail_from", label: "Sender of messages from the panel", type: "email", value: s.mail_from, placeholder: "support@example.com", hint: "Used for ticket and sign in alerts. Empty means no such emails." },
        { name: "php_mail_relay", label: "Let websites send mail with PHP mail()", type: "check", value: s.php_mail_relay === "1", hint: "Websites can then send to any address. Each account may send 200 messages an hour." },
      ], (v) => { if (v.mail_way === "relay" && !v.smarthost) throw new Error("Enter the SMTP server"); return save({ ...v, php_mail_relay: v.php_mail_relay ? "1" : "0" }); }),
      panel("Ready to send directly?", [h("div", { class: "mchecks" }, x.checks.map((c) => h("div", { class: "mitem" + (c.ok ? " ok" : "") },
        h("div", { class: "mi-h" }, c.ok ? tag(CHECK[c.key][2], "good") : tag(CHECK[c.key][3], c.key === "port25" && !c.need ? "" : "warn"), h("b", null, t(CHECK[c.key][0]))),
        !c.ok && h("p", { class: "muted small" }, t(CHECK[c.key][1]), " ", hint(c))))),
        h("p", { class: "muted small", style: "margin-top:.8rem" }, t("Each domain also needs SPF, DKIM and DMARC records. Check them on the Email page with Check mail records."))])),
    listPanel("Queue", x.queue, [
      { label: "To", cell: (q) => h("div", null, h("span", { class: "name" }, q.rcpt), h("div", { class: "small muted" }, t(`From ${q.sender || "(bounce)"}`))) },
      { label: "Size", num: 1, cell: (q) => size(q.size) }, { label: "Tries", num: 1, cell: (q) => count(q.attempts) },
      { label: "Next try", cell: (q) => when(q.next_at) }, { label: "Last answer", cell: (q) => h("span", { class: "small" }, q.last_error || "-") },
      { acts: 1, cell: (q) => [quiet(`Try ${q.rcpt} now`, "redo", () => act(() => post("/mail-server/retry", { id: q.id }), "Trying again now", () => setTimeout(refresh, 1500))), quiet(`Delete the message to ${q.rcpt}`, "trash", async () => { if (await confirmDo("Delete this message?", "It is not sent and the sender is not told.", "Delete message", () => del(`/mail-server/queue/${q.id}`), "Message deleted")) refresh(); }, 1)] },
    ], { title: "The queue is empty", text: "Messages wait here when a receiving server cannot take them yet. They are tried again for three days." }, { actions: x.queue.length > 0 && btn("Try all now", () => act(() => post("/mail-server/retry", {}), "Trying again now", () => setTimeout(refresh, 1500)), { icon: "redo" }), find: (q) => `${q.rcpt} ${q.sender}` }),
    listPanel("Recent deliveries", x.recent, [{ label: "Result", cell: (r) => r.action === "mail.sent" ? tag("Delivered", "good") : tag("Returned", "bad") }, { label: "Message", cell: (r) => h("span", { class: "small" }, r.detail) }, { label: "Time", cell: (r) => when(r.at) }], { title: "Nothing sent yet", text: "Mail to other servers shows up here." }),
  ];
});
