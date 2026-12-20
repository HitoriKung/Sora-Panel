// Entry point: sign in and the pages for administrators and resellers.
import { state, h, t, icon, brandName, api, get, post, put, del, size, count, limit, when, toast, act, btn, quiet, tag, statusTag, dialog, confirmDo, formPanel, table, listPanel, panel, head, facts, page, every, go, render, refresh, onSignedOut, values, field } from "./core.js";
import { usage } from "./pages.js";
import { adminHome, userHome, words } from "./dash.js";
import { frame, wearLook, action } from "./shell.js";
import { door, firstPassword, needCode, special, next, art, brand, looks } from "./door.js";
import { twoOn } from "./profile.js";
import { listen, stop } from "./bell.js";
import { languages } from "./apps.js";
import "./site.js";
import "./settings.js";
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
import "./helpers.js";
import "./profile.js";
import "./report.js";

const root = document.getElementById("app");
onSignedOut((m) => door(m));

// ---- Start ----
const signOut = () => act(async () => { stop(); await post("/logout"); localStorage.removeItem("sora_view"); state.me = null; await ownBrand(); door(); });
const goBack = async () => { const helped = state.me.help; if (await act(() => post("/login-back"))) { location.hash = helped ? "#/shared" : "#/accounts"; boot(); } };
function build() { frame(root, { signOut, goBack }); render(); if (state.me.help) stop(); else listen(); }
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
    if (!b.setup && special()) return;
    return b.setup ? (await import("./install.js")).install(root, { art, brand, looks, boot }) : door();
  }
  const first = await import("./install.js");
  if (first.installing() && state.me.user.role === "admin") return first.progress(root, { art, brand, looks, boot });
  wear(state.me.brand);
  wearLook();
  if (special()) return;
  if (state.me.user.must_change && !state.me.acting_for) return firstPassword();
  if (state.me.need_code) return needCode(twoOn);
  build();
}
addEventListener("relabel", () => { if (state.me) { wear(state.me.brand); build(); } });

next.boot = boot; next.brand = ownBrand;
// A link from an email, opened in a tab where the panel is already running.
addEventListener("hashchange", () => /^#\/(reset|invite)\//.test(location.hash) && special());

page("", () => state.me.help ? go(`site/${state.me.help.site}`) : state.me.user.helper ? go("shared") : (state.me.user.role === "admin" ? adminHome() : userHome()));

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
      admin && { label: "Type", cell: (u) => t(u.helper ? "Helper" : ROLE[u.role]) + (u.role === "reseller" ? ` (${u.customers})` : "") }, admin && { label: "Belongs to", cell: (u) => u.parent || "" },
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
      formPanel("Sign in", [{ name: "password", label: "New password", type: "password", hint: "Leave empty to keep the current one. A new password signs the account out everywhere and removes its API tokens." }, (u.totp_enabled || u.guarded) ? { name: "reset_totp", label: "Remove two-step sign in and other limits", type: "check", hint: "For customers who are locked out. Also removes allowed networks and the choice to sign in only with a passkey." } : null].filter(Boolean), async (v) => { if (!v.password && !v.reset_totp) throw new Error("Nothing to change"); await put(`/users/${id}`, v); toast("Sign in details saved"); refresh(); })),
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

/** A page that shows what is going on leads to its settings. */
const toSettings = (part) => h("a", { class: "btn", href: "#/settings/" + part }, icon("gear"), t("Settings"));
page("firewall", async () => {
  const [x, g] = await Promise.all([get("/ip-rules"), get("/guard")]), rules = (kind) => x.rules.filter((r) => (r.kind === "allow") === (kind === "allow"));
  const add = (kind, title, done) => async () => { if (await dialog({ title, label: title, fields: [{ name: "cidr", label: "IP address or range", required: true, placeholder: "203.0.113.0/24" }, { name: "note", label: "Note" }], submit: (v) => post("/ip-rules", { ...v, kind }) })) { toast(done); refresh(); } };
  const list = (title, kind, empty) => listPanel(title, rules(kind), [{ label: "Address", cell: (r) => h("code", null, r.cidr) }, { label: "Note", cell: (r) => r.note }, ...(kind === "allow" ? [] : [{ label: "Since", cell: (r) => when(r.created_at) }]), { acts: 1, cell: (r) => btn(kind === "allow" ? "Remove" : "Unblock", () => act(() => del(`/ip-rules/${r.id}`), kind === "allow" ? "Address removed" : "Address unblocked", refresh), { class: "quiet" }) }], empty, { find: (r) => r.cidr + r.note});
  return [head("Firewall", `Floods and password guessing are stopped before they reach websites, the panel, FTP or mail. Your address is ${x.you}.`, toSettings("security"), btn("Trust address", add("allow", "Trust address", "Address trusted")), btn("Block address", add("block", "Block address", "Address blocked"), { class: "main", icon: "plus" })),
    !g.rooms && h("div", { class: "note bad" }, t("The kernel of this server is too old to keep each application in its own folder. Programs of one account can read all files of that account.")),
    !g.on && h("div", { class: "note bad" }, t("The automatic protection is off. Anyone can flood this server or guess passwords faster.")),
    listPanel("Blocked automatically", [...g.blocked, ...g.lists.ssh_blocked], [{ label: "Address", cell: (r) => h("code", null, r.ip) }, { label: "Reason", cell: (r) => t(r.why) }, { label: "Since", cell: (r) => when(r.since) }, { label: "Until", cell: (r) => when(r.until) }, { acts: 1, cell: (r) => btn("Unblock", () => act(() => post("/guard/unblock", { ip: r.ip }), "Address unblocked", refresh), { class: "quiet" }) }], { title: "Nobody is blocked right now", text: "Addresses that send far too many requests or guess passwords appear here." }, { find: (r) => r.ip }),
    list("Trusted", "allow", { title: "No trusted addresses", text: "Trusted addresses have no limits and are never blocked automatically, for example your office." }),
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
boot();

// ---- Mail server ----
page("mail-server", async (arg) => {
  const x = await get(`/mail-server${arg === "fresh" ? "?fresh=1" : ""}`);
  const CHECK = {
    port25: ["Outgoing port 25", "Other mail servers are reached on port 25. Many cloud providers block it for new servers: ask their support to open it, or send through an SMTP server instead.", "Open", "Blocked"],
    hostname: ["Host name", "The server host name must point at this server's IP address. Receivers check it when mail arrives.", "Points here", "Does not point here"],
    ptr: ["Reverse DNS (PTR)", "The IP address must point back at the host name. Set it at the company that rents you the server, often under Network or rDNS.", "Matches", "Does not match"],
    dkim: ["DKIM keys", "Every domain gets its own key, and mail is signed with it.", "Every domain has one", "Some domains have none"],
  };
  const hint = (c) => c.key === "hostname" || c.key === "ptr" ? (c.value ? t(`Expected ${c.value}, found ${c.found.join(", ") || "nothing"}`) : t("Set the server host name under Settings first.")) : "";
  const way = x.way;
  return [head("Mail server", "How mail leaves this server, and what is still waiting to go out.", toSettings("email"), btn("Check again", () => (location.hash === "#/mail-server/fresh" ? refresh() : go("mail-server/fresh")), { icon: "redo" })),
    h("div", { class: "kpis four" },
      h("div", { class: "kpi" }, h("span", null, t("Sending")), h("b", null, t({ direct: "Directly", relay: "Through SMTP server", off: "Off" }[way]))),
      h("div", { class: "kpi" }, h("span", null, t("Sent in 24 hours")), h("b", null, count(x.sent))),
      h("div", { class: "kpi" }, h("span", null, t("Failed in 24 hours")), h("b", null, count(x.failed))),
      h("div", { class: "kpi" }, h("span", null, t("Waiting in the queue")), h("b", null, count(x.queue.length)))),
      panel("Ready to send directly?", [h("div", { class: "mchecks" }, x.checks.map((c) => h("div", { class: "mitem" + (c.ok ? " ok" : "") },
        h("div", { class: "mi-h" }, c.ok ? tag(CHECK[c.key][2], "good") : tag(CHECK[c.key][3], c.key === "port25" && !c.need ? "" : "warn"), h("b", null, t(CHECK[c.key][0]))),
        !c.ok && h("p", { class: "muted small" }, t(CHECK[c.key][1]), " ", hint(c))))),
        h("p", { class: "muted small", style: "margin-top:.8rem" }, t("Each domain also needs SPF, DKIM and DMARC records. Check them on the Email page with Check mail records."))]),
    listPanel("Queue", x.queue, [
      { label: "To", cell: (q) => h("div", null, h("span", { class: "name" }, q.rcpt), h("div", { class: "small muted" }, t(`From ${q.sender || "(bounce)"}`))) },
      { label: "Size", num: 1, cell: (q) => size(q.size) }, { label: "Tries", num: 1, cell: (q) => count(q.attempts) },
      { label: "Next try", cell: (q) => when(q.next_at) }, { label: "Last answer", cell: (q) => h("span", { class: "small" }, q.last_error || "-") },
      { acts: 1, cell: (q) => [quiet(`Try ${q.rcpt} now`, "redo", () => act(() => post("/mail-server/retry", { id: q.id }), "Trying again now", () => setTimeout(refresh, 1500))), quiet(`Delete the message to ${q.rcpt}`, "trash", async () => { if (await confirmDo("Delete this message?", "It is not sent and the sender is not told.", "Delete message", () => del(`/mail-server/queue/${q.id}`), "Message deleted")) refresh(); }, 1)] },
    ], { title: "The queue is empty", text: "Messages wait here when a receiving server cannot take them yet. They are tried again for three days." }, { actions: x.queue.length > 0 && btn("Try all now", () => act(() => post("/mail-server/retry", {}), "Trying again now", () => setTimeout(refresh, 1500)), { icon: "redo" }), find: (q) => `${q.rcpt} ${q.sender}` }),
    listPanel("Recent deliveries", x.recent, [{ label: "Result", cell: (r) => r.action === "mail.sent" ? tag("Delivered", "good") : tag("Returned", "bad") }, { label: "Message", cell: (r) => h("span", { class: "small" }, r.detail) }, { label: "Time", cell: (r) => when(r.at) }], { title: "Nothing sent yet", text: "Mail to other servers shows up here." }),
  ];
});
