// All settings of the server in one place, one subject per page. The pages Firewall, Mail server and
// Security only show what is going on and lead here.
import { state, h, t, icon, get, put, post, when, count, toast, btn, confirmDo, formPanel, panel, facts, page, go, refresh, every, head, tag } from "./core.js";
import { address } from "./more.js";
import { serverBackups } from "./pages.js";
import { MODE } from "./protect.js";
import { action } from "./shell.js";

const save = async (v) => {
  await put("/settings", Object.fromEntries(Object.entries(v).map(([k, x]) => [k, x === true ? "1" : x === false ? "0" : x])));
  toast("Settings saved");
  state.me = await get("/me");
  state.me.need_code ? location.reload() : refresh();
};
const num = (name, label, s, min, max, unit, hint) => ({ name, label, type: "number", min, max, required: true, value: s[name], suffix: t(unit), hint });
const flip = (name, label, s, hint) => ({ name, label, type: "check", value: s[name] === "1", hint });
const WAYS = { direct: "Directly to the receiving servers", relay: "Through an SMTP server", off: "Not sent, only mail between addresses on this server" };
const way = () => state.me.server.mail_way;
const memory = () => Math.round((state.me.server.memory || 0) / 1073741824);

/** One subject: icon, name, what is in it, its state in a word, and its forms. `s` holds the saved values, `g` the state of the firewall. */
const PARTS = {
  general: { icon: "globe", name: "Server and address", text: "Host name, IP address, name servers and the certificate of the panel", now: (s) => s.hostname || ["Not set", "warn"], forms: (s) => [
    { title: "This server", fields: [
      { name: "hostname", label: "Server host name", value: s.hostname, placeholder: "server.example.com", hint: "This name also opens the panel. Point it at this server in DNS first." },
      { name: "server_ip", label: "Public IP address", value: s.server_ip, hint: "New DNS zones point here. Existing zones keep their records." }] },
    { title: "Name servers", text: "Customers enter these two names where they bought their domain. New zones begin with them.", fields: [
      { name: "ns1", label: "Name server 1", value: s.ns1, placeholder: "ns1.example.com" }, { name: "ns2", label: "Name server 2", value: s.ns2, placeholder: "ns2.example.com" }] }],
    more: [["branding", "badge", "Branding", "Name, logo and colours of the panel"]] },
  web: { icon: "code", name: "Websites and PHP", text: "Memory, upload size, time and how many visitors PHP serves at once", now: (s) => `${s.php_memory} MB`, forms: (s) => [
    { title: "PHP of every website", text: "For websites that have not chosen a value of their own.", fields: [
      num("php_memory", "Memory for one page", s, 64, 4096, "MB"), num("php_upload", "Largest upload", s, 2, 4096, "MB"), num("php_time", "Longest time for one page", s, 10, 3600, "seconds"),
      num("php_workers", "Pages of one website at the same time", s, 1, 64, "pages", memory() ? `More pages need more memory. This server has ${memory()} GB for everything.` : "More pages need more memory.")] }],
    more: [["software", "chip", "Software", "PHP versions, Node.js, phpMyAdmin and more"]] },
  email: { icon: "mail", name: "Email", text: "How mail leaves this server, sender of the panel and limits", now: () => ({ direct: "Directly", relay: "Through SMTP server", off: ["Off", "warn"] })[way()], forms: (s) => [
    { title: "How mail is sent", fields: [
      { name: "mail_way", label: "Send mail to other servers", type: "select", value: way(), options: Object.entries(WAYS) },
      { name: "smarthost", label: "SMTP server", value: s.smarthost, placeholder: "smtp.example.com", hint: "Such as Amazon SES, Brevo, Mailgun or a Google Workspace account. TLS is required.", show: (v) => v.mail_way === "relay" },
      { name: "smarthost_port", label: "Port", type: "number", min: 1, max: 65535, value: s.smarthost_port || 587, show: (v) => v.mail_way === "relay" }, { name: "smarthost_user", label: "Username", value: s.smarthost_user, show: (v) => v.mail_way === "relay" },
      { name: "smarthost_pass", label: "Password", type: "password", generate: false, hint: "Leave empty to keep the saved one.", show: (v) => v.mail_way === "relay" }],
      save: (v) => { if (v.mail_way === "relay" && !v.smarthost) throw new Error("Enter the SMTP server"); return save(v); } },
    { title: "Messages from the panel", fields: [{ name: "mail_from", label: "Sender of messages from the panel", type: "email", value: s.mail_from, placeholder: "support@example.com", hint: "Used for tickets, forgotten passwords, invitations and reports. Empty means no such emails." }] },
    { title: "Limits", fields: [
      num("mail_hourly", "Recipients for one mailbox", s, 10, 10000, "per hour", "Outside this server. So a stolen password cannot send spam for long."),
      num("mail_mb", "Largest message", s, 5, 100, "MB"),
      num("mail_days", "Try again for", s, 1, 7, "days", "When a receiving server does not answer. After that the sender is told."),
      flip("php_mail_relay", "Let websites send mail with PHP mail()", s, "Websites can then send to any address. Each account may send 200 messages an hour.")] }],
    more: [["mail-server", "inbox", "Mail server", "The queue, recent deliveries and checks for sending directly"]] },
  database: { icon: "db", name: "Databases", text: "Which database server is used and what counts as slow", now: (s) => (s.mysql_mode === "external" ? "External server" : "MariaDB"), forms: (s) => [
    { title: "Database server", fields: [
      { name: "mysql_mode", label: "Use", type: "select", value: s.mysql_mode || "managed", options: [["managed", "MariaDB installed by the panel"], ["external", "Another MySQL or MariaDB server"]], hint: "Can only be switched while there are no databases." },
      ...[["mysql_host", "Host", s.mysql_host], ["mysql_port", "Port", s.mysql_port || 3306], ["mysql_user", "Administrator login", s.mysql_user || "root"]].map(([name, label, value]) => ({ name, label, value, show: (v) => v.mysql_mode === "external" })),
      { name: "mysql_pass", label: "Password", type: "password", generate: false, hint: "Leave empty to keep the saved one.", show: (v) => v.mysql_mode === "external" }],
      save: async (v) => { await save(v); if (v.mysql_mode === "external") { const r = await post("/settings/test-mysql"); toast(`Connected to ${r.version}`); } } },
    { title: "Slow queries", text: "Every database has a page Speed with its slow queries and the indexes that help.", fields: [
      num("slow_ms", "A query is slow after", s, 50, 60000, "milliseconds"), num("slow_days", "Keep slow queries for", s, 1, 365, "days")] }] },
  backups: { icon: "box", name: "Backups", text: "The schedule for all accounts, how many are kept and Google Drive", forms: (s) => [
    { title: "Storage", fields: [num("backup_keep", "Backups to keep per account", { backup_keep: s.backup_keep || 5 }, 1, 1000, "backups", "When there are more, the oldest is deleted. Complete and database backups are counted on their own.")] }],
    more: [["drive", "cloud", "Google Drive", "Encrypted copies outside of this server"], ["backups", "box", "All backups", "Create, restore and download"]] },
  signin: { icon: "key", name: "Signing in", text: "Passwords, two-step sign in, passkeys and forgotten passwords", now: (s) => (s.need_2fa ? ["Two-step required", "good"] : ""), forms: (s) => [
    { title: "Passwords and sessions", fields: [
      num("password_min", "Shortest password", s, 10, 64, "characters", "For new passwords. Those in use stay valid."),
      num("session_hours", "Sign out after", s, 1, 720, "hours", "When nobody has done anything in the panel for this long.")] },
    { title: "Two-step sign in and passkeys", fields: [
      { name: "need_2fa", label: "Who must use two-step sign in?", type: "select", value: s.need_2fa || "", options: [["", "Nobody, everybody decides alone"], ["admins", "Administrators"], ["staff", "Administrators and resellers"], ["all", "Everybody"]], hint: state.me.user.totp_enabled ? "Whoever has no code yet sets it up at the next visit and cannot do anything else before." : "Whoever has no code yet sets it up before doing anything else. That includes you, right after saving." },
      flip("passkeys_on", "Signing in with a passkey", s, "A finger, a face or the code of the device instead of the password.")] },
    { title: "Forgotten passwords", fields: [
      flip("reset_mail", "A new password by email", s, s.mail_from ? "The sign-in page sends a link to the address of the account." : "Works once a sender address is set under Email."),
      flip("reset_code", "A new password with the two-step code", s, "For people who can no longer open their mailbox. 5 wrong codes close this way for a day.")] },
    { title: "Old programs", fields: [flip("plain_login", "Allow FTP and mail programs to sign in without encryption", s, "Only for old programs. Passwords can then be read on the way to the server.")] }] },
  customers: { icon: "users", name: "What customers may do", text: "Helpers, tickets, AI, API, PHP programs and the monthly report", forms: (s) => [
    { title: "In the panel", fields: [
      flip("helpers_on", "Invite helpers", s, "Customers let somebody work on chosen websites without sharing their password."),
      flip("tickets_on", "Write support tickets", s, "Turn this off if you answer your customers somewhere else. Open tickets stay."),
      flip("monthly_reports", "Send every account a monthly report", s, "Visitors, space used, stopped attacks and backups. Everybody can turn it off on the profile page.")] },
    { title: "Programs and AI", fields: [
      { name: "ai_access", label: "Who may connect an AI?", type: "select", value: s.ai_access, options: [["all", "All accounts"], ["staff", "Only administrators and resellers"], ["off", "Nobody"]], hint: "Every AI only reaches the account it was connected with. Connections of accounts that lose the right stop at once." },
      num("api_rate", "Requests of an API token", s, 10, 6000, "per minute", "Whether an account may use the API is set at the account."),
      { name: "php_exec", label: "Let websites start programs from PHP", type: "check", value: s.php_exec, hint: "Customers can then allow functions such as exec for a website. A website that was broken into can do more harm with them." }],
      save: async ({ ai_access, php_exec, api_rate }) => {
        if (ai_access !== s.ai_access) await put("/ai", { access: ai_access });
        if (php_exec !== s.php_exec) await put("/php-policy", { allow: php_exec });
        await save({ api_rate });
      } }],
    more: [["plans", "plan", "Plans", "Space, traffic, processor and memory for each customer"], ["announcements", "horn", "Announcements", "A bar at the top of the panel"]] },
  security: { icon: "shield", name: "Protection", text: "Floods, password guessing, dangerous requests and the daily file check", now: (s) => (s.guard === "off" || s.shield === "off" ? ["Partly off", "bad"] : ["On", "good"]), forms: (s, g) => [
    { title: "Floods and password guessing", fields: [
      { name: "on", label: "Stop floods and password guessing", type: "check", value: g.on, hint: g.firewall === false ? "The firewall of the server is not available, so the panel turns blocked addresses away itself." : "Blocked addresses are turned away by the firewall of the server." },
      num("rate", "Requests of one visitor", g, 10, 5000, "per second", "Short peaks may be ten times as high."), num("conns", "Open connections of one visitor", g, 20, 5000, "connections"),
      num("guard_wrong", "Block after wrong passwords", s, 5, 200, "attempts", "Within 15 minutes, at the panel, email, FTP and protected folders together."),
      num("guard_attacks", "Block after attacks on websites", s, 3, 200, "attacks", "Within 10 minutes."),
      num("guard_minutes", "Block for", s, 5, 1440, "minutes", "Whoever comes back is blocked longer each time, up to a day."),
      g.firewall !== false && { name: "known", label: "Keep out known networks of criminals", type: "check", value: g.lists?.known, hint: g.lists?.networks ? `${count(g.lists.networks)} networks from the DROP list of Spamhaus, fetched ${when(g.lists.at)}.` : "The DROP list of Spamhaus, fetched once a day. SSH is not affected." },
      g.firewall !== false && { name: "ssh", label: "Stop password guessing for SSH", type: "check", value: g.lists?.ssh, hint: "10 wrong passwords within 10 minutes block an address for SSH only. Trusted addresses and those administrators signed in from are never blocked." }].filter(Boolean),
      save: async ({ guard_wrong, guard_attacks, guard_minutes, ...v }) => {
        const all = async () => { await put("/settings", { guard_wrong, guard_attacks, guard_minutes }); await put("/guard", { on: !!v.on, rate: v.rate, conns: v.conns, known: v.known, ssh: v.ssh }); };
        if (!v.on && g.on) { if (!(await confirmDo("Turn off the protection?", "Floods and password guessing are then no longer stopped for any website on this server.", "Turn off", all, "Settings saved"))) return; } else { await all(); toast("Settings saved"); }
        refresh();
      } },
    { title: "Websites and files", fields: [
      { name: "shield", label: "Dangerous requests", type: "select", value: s.shield, options: Object.entries(MODE), hint: "Finds SQL injection, scripts in addresses, access to files outside of the website, known attacks on WordPress, uploads of programs for attackers and attack tools." },
      { name: "upload", label: "Check new files right away", type: "check", value: s.scan_upload, hint: "Files from the file manager, FTP, websites and imports." },
      { name: "daily", label: "Check all files every day", type: "check", value: s.scan_daily, hint: "Owners are told when something new is found." },
      { name: "auto", label: "Put dangerous files in quarantine by themselves", type: "check", value: s.scan_auto, hint: "Only files that are surely dangerous. The owner is told and can put them back." }],
      save: async (v) => { await put("/scans", v); toast("Settings saved"); refresh(); } }],
    more: [["firewall", "lock", "Firewall", "Blocked and trusted addresses"], ["security", "shield", "Security", "What was stopped, and the file check"]] },
  history: { icon: "clock", name: "History", text: "How long the panel remembers sign ins, changes and attacks", forms: (s) => [
    { title: "What is kept, and for how long", text: "Older entries are deleted by themselves.", fields: [
      num("login_days", "Sign ins", s, 30, 730, "days"), num("audit_days", "Activity log", s, 30, 3650, "days", "Every change made in the panel."), num("incident_days", "Attacks on websites", s, 7, 365, "days", "The monthly report needs at least 35 days.")] }],
    more: [["activity", "list", "Activity log", "Sign ins and every change made in the panel"]] },
  system: { icon: "chip", name: "Ports and folders", text: "On which ports this server listens, and where its data is", forms: () => [],
    more: [["services", "power", "Services", "Start, stop and restart"], ["update", "upward", "Panel update", "Newer versions of the panel"]] },
};
const GROUPS = [["Server", ["general", "web", "email", "database", "backups"]], ["People and safety", ["signin", "customers", "security"]], ["Upkeep", ["history", "system"]]];
for (const [k, p] of Object.entries(PARTS)) action(() => `${t("Settings")}: ${t(p.name)}`, p.icon, () => go("settings/" + k), () => state.me.user.role === "admin");

const ports = (x) => {
  const c = x.config, m = state.me.server;
  return panel("Ports and folders", [facts([["Panel version", x.version], ["Listens on", c.bind], ["Panel", `${c.panel_tls ? "https" : "http"}, port ${c.panel_port}`], ["Websites", `${c.http_port} and ${c.https_port}`], ["FTP, DNS", `${c.ftp_port}, ${c.dns_port}`], ["SMTP", `${c.smtp_port}, ${m.submission_port}, ${m.smtps_port} (TLS)`], ["IMAP", `${m.imap_port}, ${m.imaps_port} (TLS)`], ["POP3", `${c.pop3_port}, ${m.pop3s_port} (TLS)`], ["MariaDB", c.mysql_port], ["Data folder", h("code", null, c.data_dir)]]),
    h("p", { class: "muted small", style: "margin-top:1rem" }, t(m.linux ? "Ports are set in /etc/sorapanel/config.toml, so that a slip here cannot lock you out. Restart the panel after a change." : "Ports are set in config.toml next to the program."))]);
};
/** The certificate of the panel. Only this part is drawn again while one is on its way, so nothing typed is lost. */
function certificate(x) {
  const spot = h("div"), show = (b) => spot.replaceChildren(...[b.job?.state === "failed" && h("div", { class: "note bad" }, t(`Let's Encrypt did not issue a certificate: ${b.job.msg}`)), address(b, look, b.job, x.settings.hostname)].filter(Boolean));
  let busy = x.address.job?.state === "running";
  const look = async () => { const b = await get("/branding"); busy = b.job?.state === "running"; show(b); };
  every(3000, () => busy && look()); show(x.address);
  return spot;
}
const face = (ic) => h("span", { class: "lface", "aria-hidden": "true" }, icon(ic));
export const line = (to, ic, name, text, end) => h("a", { class: "setlink", href: "#/" + to }, face(ic), h("span", { class: "setwhat" }, h("b", null, name), h("small", { class: "muted" }, text)), end, icon("right"));
const flag = (v) => (v ? (Array.isArray(v) ? tag(...v) : h("span", { class: "muted small" }, t(v))) : null);

page("settings", async (part = "") => {
  const x = await get("/settings"), s = x.settings;
  return PARTS[part] ? one(part, x, s, part === "security" ? await get("/guard") : {}) : all(s);
});

/** The first page: every subject with its state, and a search through all settings. */
function all(s) {
  const index = Object.entries(PARTS).flatMap(([k, p]) => p.forms(s, {}).flatMap((f) => f.fields).map((f) => ({ k, p, label: t(f.label), words: `${f.label} ${t(f.label)} ${t(f.hint || "")}`.toLowerCase() })));
  const list = h("div"), card = (k) => line("settings/" + k, PARTS[k].icon, t(PARTS[k].name), t(PARTS[k].text), flag(PARTS[k].now?.(s)));
  const draw = (q = "") => {
    if (!q) return list.replaceChildren(...GROUPS.map(([name, keys]) => h("section", { class: "setgroup" }, h("h2", null, t(name)), h("div", { class: "panel setlinks" }, keys.map(card)))));
    const hits = index.filter((i) => i.words.includes(q)), subjects = Object.keys(PARTS).filter((k) => `${PARTS[k].name} ${t(PARTS[k].name)} ${t(PARTS[k].text)}`.toLowerCase().includes(q));
    list.replaceChildren(hits.length || subjects.length ? h("div", { class: "panel setlinks" }, subjects.map(card), hits.slice(0, 30).map((i) => line("settings/" + i.k, i.p.icon, i.label, t(i.p.name)))) : h("p", { class: "muted" }, t("Nothing matches")));
  };
  draw();
  return [head("Settings", "Everything that applies to the whole server."),
    h("div", { class: "setall" }, h("label", { class: "find setfind" }, h("span", { class: "sr" }, t("Find a setting")), icon("search"), h("input", { type: "search", placeholder: t("Find a setting"), oninput: (e) => draw(e.target.value.trim().toLowerCase()) })), list)];
}

async function one(part, x, s, g) {
  const p = PARTS[part];
  const forms = p.forms(s, g).map((f) => { const form = formPanel(f.title, f.fields, f.save || save, "Save changes", f.text && h("p", { class: "muted small setintro" }, t(f.text))); form.classList.add("setform"); return form; });
  const extra = part === "general" ? certificate(x) : part === "system" ? ports(x) : part === "backups" ? serverBackups(await get("/backups/schedule")) : null;
  return [head(p.name, p.text, h("a", { class: "btn quiet setback", href: "#/settings" }, icon("back"), t("All settings"))),
    h("div", { class: "setpage" },
      h("nav", { class: "setnav", "aria-label": t("Settings") }, GROUPS.map(([name, keys]) => [h("b", null, t(name)), keys.map((k) => h("a", { href: "#/settings/" + k, "aria-current": k === part ? "page" : null }, icon(PARTS[k].icon), t(PARTS[k].name)))])),
      h("div", { class: "setmain" }, part === "backups" ? [extra, forms] : [forms, extra], p.more && h("section", { class: "panel setlinks" }, p.more.map(([to, ic, name, text]) => line(to, ic, t(name), t(text))))))];
}
