// Support tickets, API access, branding, appearance and Google Drive.
import { state, h, t, icon, get, post, put, del, upload, size, when, toast, act, btn, quiet, tag, dialog, confirmDo, field, formPanel, listPanel, panel, head, facts, staff, ownerCol, page, every, go, refresh, parts, cells, quietList, listRow, face, copyText } from "./core.js";
import { logo, saveLook, unread, action } from "./shell.js";
import { ownerField } from "./pages.js";

const back = (href, text) => h("a", { class: "back", href }, icon("back"), t(text));

// ---- Support tickets ----
const PRIO = { low: ["Low", "plain"], normal: ["Normal", "plain"], high: ["High", "bad"] };
const STATE = { open: ["Waiting for support", "warn"], answered: ["Answered", "good"], closed: ["Closed", "plain"] };
async function newTicket() {
  const owner = await ownerField("From account");
  const r = await dialog({ title: "New support ticket", label: "Send ticket", text: state.me.user.role === "admin" ? "Choose the account you want to write to." : "Describe the problem. Do not send passwords.", fields: [...owner,
    { name: "subject", label: "Subject", required: true }, { name: "priority", label: "Priority", type: "select", value: "normal", options: [["low", "Low"], ["normal", "Normal"], ["high", "High"]] },
    { name: "text", label: "Message", type: "area", rows: 8, required: true, words: true }], submit: (v) => post("/tickets", v) });
  if (r) { toast("Ticket sent"); go(`ticket/${r.id}`); }
}
action("New support ticket", "ticket", newTicket);
const mark = async () => { try { unread((await get("/me")).tickets); } catch { /* shown again at the next page */ } };
page("tickets", async () => {
  const rows = await get("/tickets");
  every(20000, refresh);
  mark();
  const help = state.me.brand?.support;
  return [head("Support tickets", staff() ? "Questions from your customers, and the ones you send yourself." : "Write to support here and follow the answers.", help && !staff() && h("a", { class: "btn", href: `mailto:${help}` }, icon("mail"), help), btn("New ticket", newTicket, { class: "main", icon: "plus" })),
    listPanel("All tickets", rows, [
      { label: "Subject", cell: (x) => h("div", { class: x.unread ? "fresh" : null }, h("a", { class: "name", href: `#/ticket/${x.id}` }, x.subject), h("div", { class: "small muted" }, `#${x.id}`)) },
      ...(staff() ? [ownerCol] : []),
      { label: "Priority", cell: (x) => tag(...PRIO[x.priority]) }, { label: "Status", cell: (x) => tag(...STATE[x.status]) }, { label: "Updated", cell: (x) => h("span", { class: "nowrap" }, when(x.updated_at)) },
    ], { title: "No tickets yet", text: staff() ? "Questions from customers appear here." : "Is something not working? Send a ticket and support will answer here.", button: btn("New ticket", newTicket, { icon: "plus" }) }, { find: (x) => `${x.subject} ${x.owner} #${x.id}` })];
});
page("ticket", async (id) => {
  const x = await get(`/tickets/${id}`), closed = x.status === "closed";
  mark();
  const draft = document.querySelector("main textarea[data-ticket]");
  const area = h("textarea", { rows: 5, class: "words", "data-ticket": id, "aria-label": t("Your answer"), placeholder: t("Write an answer"), value: draft?.dataset.ticket === id ? draft.value : "" });
  every(15000, () => document.activeElement !== area && !document.querySelector("dialog[open]") && refresh());
  const send = async () => { if (await act(() => post(`/tickets/${id}/replies`, { text: area.value }), "Answer sent")) { area.value = ""; refresh(); } };
  const set = (s, m) => act(() => put(`/tickets/${id}`, { status: s }), m, refresh);
  return [back("#/tickets", "Support tickets"),
    h("div", { class: "head" }, h("div", null, h("h1", null, x.subject), h("p", null, t(`Ticket #${x.id}, opened ${when(x.created_at)}`))), h("div", { class: "row" }, tag(...STATE[x.status]), x.priority === "high" && tag(...PRIO.high),
      closed ? btn("Open again", () => set("open", "Ticket opened again")) : btn("Close ticket", () => set("closed", "Ticket closed"), { icon: "check" }),
      staff() && btn("Delete", async () => { if (await confirmDo("Delete this ticket?", "All messages in it are deleted for good.", "Delete ticket", () => del(`/tickets/${id}`), "Ticket deleted")) go("tickets"); }, { class: "danger", icon: "trash" }))),
    h("div", { class: "talk" }, x.messages.map((m) => {
      const own = !!m.staff !== x.mine;
      return h("article", { class: "say" + (own ? " own" : "") }, h("header", null, h("b", null, m.author), m.staff ? tag("Support", "plain") : null, h("span", { class: "muted small" }, when(m.created_at))), h("div", { class: "text" }, m.body));
    })),
    h("section", { class: "panel reply" }, h("div", { class: "body" }, closed && h("p", { class: "muted", style: "margin-bottom:.7rem" }, t("This ticket is closed. An answer opens it again.")), area), h("footer", null, btn("Send answer", send, { class: "main" })))];
});

// ---- API access ----
const DOCS = [
  ["Account", [["GET", "/me", "Your account, usage and server ports"], ["GET", "/search?q=text", "Find websites, accounts, databases, mailboxes and tickets"]]],
  ["Websites", [["GET", "/domains", "All websites"], ["POST", "/domains", "Add a website", { kind: "domain", name: "example.com" }], ["PUT", "/domains/{id}", "Change or suspend a website", { status: "suspended" }], ["DELETE", "/domains/{id}", "Delete a website"], ["POST", "/domains/{id}/ssl", "Get a certificate", { action: "letsencrypt" }], ["GET", "/domains/{id}/dns", "DNS records"], ["POST", "/domains/{id}/dns", "Add a DNS record", { type: "A", name: "shop", value: "203.0.113.10", ttl: 3600 }]]],
  ["Applications", [["GET", "/apps", "All applications with their state and usage"], ["POST", "/apps", "Create an application on an address", { name: "Shop", kind: "express", domain: "shop.example.com", cpu_pct: 25, ram_mb: 512 }], ["POST", "/apps", "Create a bot, without an address", { name: "My bot", kind: "discord-js" }], ["GET", "/apps/{id}/bot", "State and design of a Discord bot"], ["PUT", "/apps/{id}/bot", "Change the design of a Discord bot", { design: { commands: [{ name: "rules", description: "Our rules", reply: "Be kind, {user}" }], replies: [] } }], ["POST", "/apps/{id}/restart", "Restart an application"], ["POST", "/apps/{id}/install", "Install the libraries again", { clean: false }], ["DELETE", "/apps/{id}", "Delete an application"]]],
  ["Databases and mail", [["GET", "/databases", "All databases"], ["POST", "/databases", "Create a database with a user", { name: "shop", username: "shop", password: "…" }], ["GET", "/mailboxes", "Mailboxes and forwarders"], ["POST", "/mailboxes", "Create a mailbox", { local: "info", domain_id: 1, password: "…", quota_mb: 250 }]]],
  ["Files, FTP and backups", [["GET", "/files?path=domains", "Files in a folder"], ["POST", "/files/upload?path=domains", "Upload files as multipart form data"], ["GET", "/ftp", "FTP accounts"], ["POST", "/backups", "Create a backup", { kind: "sql" }], ["POST", "/backups/import", "Upload a .zip file as multipart form data"], ["GET", "/backups/{id}/inside", "What an uploaded file holds"], ["POST", "/backups/{id}/place", "Put an uploaded file in place", { to: "site", domain_id: 1, databases: [{ path: "shop.sql", id: 1 }], safe: true }], ["PUT", "/backups/schedule", "Back up automatically", { every: "week", day: 0, at: "03:00", keep: 5 }], ["POST", "/backups/{id}/restore", "Restore a backup"], ["GET", "/tickets", "Support tickets"]]],
  ["Customers and plans", [["GET", "/users", "All accounts"], ["POST", "/users", "Create an account", { username: "anna", password: "…", role: "user", plan_id: 1 }], ["PUT", "/users/{id}", "Change, suspend or allow the API", { status: "suspended", api_access: true }], ["DELETE", "/users/{id}", "Delete an account with everything in it"], ["GET", "/plans", "Plans"], ["POST", "/plans", "Create a plan", { name: "Small", disk_mb: 1024, cpu_pct: 25, ram_mb: 512 }]], "staff"],
  ["Care", [["GET", "/domains/{id}/check", "Find out what is wrong with a website"], ["POST", "/domains/{id}/repair", "Repair a website", { fix: "rights" }], ["PUT", "/domains/{id}/maintenance", "Close a website for visitors", { on: true, title: "Back soon" }], ["GET", "/backups/{id}/content", "What a backup holds"], ["POST", "/backups/{id}/restore", "Restore a part of a backup", { files: ["domains/example.com/public_html/index.php"], databases: [], beside: true }], ["GET", "/scans", "Suspicious files"], ["POST", "/scans", "Start a security check"]]],
  ["GitHub and console", [["GET", "/deploys?domain={id}", "Connection of a website or application"], ["PUT", "/deploys", "Connect a repository", { domain: 1, repo: "https://github.com/name/project", run: true }], ["POST", "/deploys/{id}/run", "Update now"], ["GET", "/apps/{id}/console", "Output of an application"], ["POST", "/apps/{id}/input", "Send a line to an application", { text: "help" }]]],
  ["Customers", [["GET", "/system/usage", "Use of the server by account"], ["GET", "/announcements", "All announcements"], ["POST", "/announcements", "Publish an announcement", { kind: "maintenance", title: "Maintenance on Sunday" }]], "staff"],
  ["Server", [["GET", "/system", "Processor, memory, disk and services"], ["POST", "/services/{name}/restart", "Restart a service"], ["GET", "/audit", "Activity log"], ["GET", "/settings", "Settings"]], "admin"],
];
async function newToken() {
  const r = await dialog({ title: "Create API token", text: "A token acts as this account, without two-step sign in. Keep it secret.", label: "Create token", fields: [{ name: "name", label: "What is it for?", required: true, placeholder: "billing" },
    { name: "readonly", label: "Read only", type: "check", hint: "The token can look at everything but change nothing." },
    { name: "days", label: "Valid for", type: "select", value: "365", options: [["30", "30 days"], ["90", "90 days"], ["365", "1 year"], ["0", "Until I delete it"]] }], submit: (v) => post("/me/tokens", { ...v, days: Number(v.days) }) });
  if (r) {
    await dialog({ title: "Copy your token now", text: "It is shown only once.", body: [h("code", { class: "secret" }, r.token), h("p", { style: "margin-bottom:1rem" }, btn("Copy", () => copyText(r.token), { icon: "copy" }))] });
    refresh();
  }
}
const AREA = { Account: "user", Websites: "globe", Applications: "app", "Databases and mail": "db", "Files, FTP and backups": "folder", "Customers and plans": "users", Care: "shield", "GitHub and console": "branch", Customers: "horn", Server: "gear" };
page("api", async (tab = "") => {
  if (!state.me.api) return [head("API access"), h("div", { class: "note" }, t("API access is turned off for this account. Ask your hosting provider to turn it on."))];
  const tok = await get("/me/tokens"), base = `${location.origin}/api/v1`, role = state.me.user.role, locked = !!state.me.acting_for;
  const curl = (m, p, b) => `curl -H "Authorization: Bearer YOUR_TOKEN"${m === "GET" ? "" : ` -X ${m}`}${b ? ` -H "Content-Type: application/json" -d "${JSON.stringify(b).replaceAll('"', '\\"')}"` : ""} "${base}${p}"`;
  const snip = (text) => h("div", { class: "snipbox" }, h("pre", { class: "snip" }, text), quiet("Copy", "copy", () => copyText(text)));
  const add = () => btn("Create token", newToken, { class: "main", icon: "plus", disabled: locked });
  const SHEETS = {
    "": () => quietList(tok, (x) => {
      const over = x.expires_at && x.expires_at * 1000 < Date.now();
      return listRow({ face: face("key"), name: x.name, sub: t(x.readonly ? "Read only" : "Full access"), mid: [h("div", { class: "small muted" }, t("Valid until")), x.expires_at ? when(x.expires_at) : t("No end date")],
        state: [h("span", { class: "cond " + (over ? "bad" : "on") }, t(over ? "Expired" : "Active")), h("span", { class: "small muted" }, t(x.used_at ? `Used ${when(x.used_at)}` : "Not used yet"))],
        acts: !locked && quiet(`Delete token ${x.name}`, "trash", async () => { if (await confirmDo(`Delete ${x.name}?`, "Programs that use this token stop working.", "Delete token", () => del(`/me/tokens/${x.id}`), "Token deleted")) refresh(); }) });
    }, { find: (x) => x.name, empty: ["key", "No API tokens", "Create one to control the panel from your own programs.", add()] }),
    start: () => [location.protocol === "http:" && h("div", { class: "note warn" }, t("This address is not encrypted. Open the panel over HTTPS, so nobody can read the token.")),
      panel("How to connect", [cells([["Address", base], ["Sign in", "Authorization: Bearer YOUR_TOKEN"], ["Format", "JSON", 1], ["Limit", t("120 requests per minute"), 1]]), h("p", { class: "muted small after" }, t("A token may do what its account may do. Errors come with a status of 400 or higher and an \"error\" text."))]),
      panel("First request", snip(curl("GET", "/me")))],
    reference: () => {
      const groups = DOCS.filter((d) => !d[2] || role === "admin" || (d[2] === "staff" && staff())), box = h("div", { class: "llist" });
      const draw = (q) => {
        const l = groups.map(([title, list]) => [title, list.filter(([m, p, text]) => `${m} ${p} ${text} ${t(text)} ${t(title)}`.toLowerCase().includes(q))]).filter(([, list]) => list.length);
        box.replaceChildren(...(l.length ? l.map(([title, list]) => h("details", { class: "ability", open: !!q }, h("summary", null, face(AREA[title] || "code"), h("b", null, t(title)), h("span", { class: "small muted num" }, list.length), icon("chev")),
          h("div", { class: "calls" }, list.map(([m, p, text, b]) => h("details", null, h("summary", null, h("b", { class: "verb " + m.toLowerCase() }, m), h("code", null, p), h("span", { class: "muted" }, t(text))), snip(curl(m, p, b))))))) : [h("div", { class: "empty" }, h("b", null, t("Nothing matches")), t("Try a shorter search."))]));
      };
      draw("");
      return [h("label", { class: "find wholefind" }, h("span", { class: "sr" }, t("Search for a call")), h("input", { type: "search", placeholder: t("Search for a call"), oninput: (e) => draw(e.target.value.trim().toLowerCase()) })), box];
    },
  };
  if (!SHEETS[tab]) tab = "";
  return [head("API access", "Connect your own programs, such as a billing system, to the panel.", !tab && tok.length > 0 && add()),
    parts("API access", "api", tab, [["", "Tokens", "key", tok.length], ["start", "Get started", "play"], ["reference", "All calls", "code"]]),
    locked && h("div", { class: "note" }, t("Only the account owner can create or delete tokens.")), SHEETS[tab]()];
});

// ---- Branding ----
let typed = null; // what was typed before a new logo loads the page again
/** The panel's own address with its certificate. */
/** Give the panel another address and ask for its certificate straight away. */
async function move(b, then, value = "") {
  const done = await dialog({ title: "Change the panel address", label: "Save and get a certificate", fields: [{ name: "domain", label: "New address", value: value || b.domain, placeholder: "panel.example.com", required: true, hint: "Point this name at the server in DNS first. The old address stops working once the new one is saved." }],
    submit: async (v) => { await put("/branding", { name: b.name, color: b.color, support: b.support, domain: v.domain.trim().toLowerCase() }); await post("/branding/ssl"); } });
  if (done) { toast("Address saved. Requesting a certificate"); then(); }
}
export const address = (b, then, job = b.job, host = "") => panel("Address and HTTPS", !b.domain ? [h("p", { class: "muted" }, t("Save an address first. Then you can get a free certificate for it.")), h("div", { class: "row", style: "margin-top:1rem" }, btn("Set address", () => move(b, then, host), { class: "main" }))] : [
        host && host !== b.domain && h("div", { class: "note", style: "margin-bottom:1rem" }, t(`The panel opens at ${b.domain}, not at the server host name ${host}.`), " ", h("a", { href: "#", onclick: (e) => { e.preventDefault(); move(b, then, host); } }, t(`Use ${host}`))),
        facts([["Address", h("a", { href: `${b.ssl_type ? "https" : "http"}://${b.domain}${(b.ssl_type ? state.me.server.https_port : state.me.server.http_port) === (b.ssl_type ? 443 : 80) ? "" : ":" + (b.ssl_type ? state.me.server.https_port : state.me.server.http_port)}/`, target: "_blank", rel: "noopener" }, b.domain)], ["Certificate", b.ssl_type ? t(`Valid until ${b.ssl_expires}`) : t("None yet")]]),
        h("div", { class: "row", style: "margin-top:1rem" }, btn(job?.state === "running" ? "Requesting a certificate" : b.ssl_type ? "Renew certificate" : "Get from Let's Encrypt", () => act(() => post("/branding/ssl"), "Request started", then), { class: b.ssl_type ? "" : "main", disabled: job?.state === "running" }), btn("Change address", () => move(b, then), { disabled: job?.state === "running" }))]);
page("branding", async () => {
  const b = { ...(await get("/branding")), ...typed }, job = b.job, admin = state.me.user.role === "admin";
  if (job?.state === "running") every(3000, refresh);
  typed = null;
  const keep = () => { typed = Object.fromEntries(new FormData(form)); };
  const again = async () => { state.me = await get("/me"); dispatchEvent(new Event("relabel")); };
  const pick = h("input", { type: "file", accept: "image/png,image/jpeg,image/webp", hidden: true, onchange: () => { if (!pick.files[0]) return; keep(); act(() => upload("/branding/logo", [pick.files[0]]), "Logo saved", again); } });
  const swatch = h("input", { type: "color", class: "colour", "aria-label": t("Pick a colour"), value: b.color || Look.accents.violet, oninput: () => { text.value = swatch.value; show(); } });
  const form = formPanel("Name and colour", [{ name: "name", label: "Panel name", value: b.name, placeholder: admin ? "SORA PANEL" : "My Hosting", hint: "Shown in the menu, the browser tab, emails, webmail and authenticator apps. Without a logo, its first letter becomes the sign." },
    { name: "color", label: "Main colour", value: b.color, placeholder: "#6a3bd1", hint: "Very light colours are made darker, so white text on buttons stays readable." },
    { name: "support", label: "Support email", type: "email", value: b.support, hint: "Customers see it next to their tickets." },
    { name: "domain", label: "Own address of the panel", value: b.domain, placeholder: "panel.example.com", hint: admin ? "Point this name at the server in DNS. Customers who open it see your brand." : "Point this name at the server in DNS. The sign in page shows your brand only at this address; elsewhere nobody knows yet whose customer is coming." }], async (v) => { await put("/branding", v); toast("Branding saved"); await again(); });
  const text = form.querySelector("[name=color]"), name = form.querySelector("[name=name]");
  const mix = h("div", { class: "join" }); text.replaceWith(mix); mix.append(text, h("span", { class: "add" }, swatch));
  const demo = h("div", { class: "demo" }, h("div", { class: "brand" }, logo(b.logo), h("span")), h("span", { class: "btn main" }, t("Sign in")));
  const show = () => { const c = Look.readable(text.value.trim()); demo.style.setProperty("--acc", c || Look.accents.violet); if (/^#[0-9a-f]{6}$/i.test(text.value)) swatch.value = text.value.toLowerCase(); const n = name.value.trim(); demo.querySelector("span").textContent = n || "SORA PANEL"; if (!b.logo) demo.querySelector("img").src = n ? Look.mark(n, text.value.trim()) : "/logo.svg"; };
  form.addEventListener("input", show); show();
  return [head("Branding", admin ? "The look of this panel for your own customers and for resellers without a brand." : "Your customers see your name, logo and colour instead of the hosting company's."),
    job?.state === "failed" && h("div", { class: "note bad" }, t(`Let's Encrypt did not issue a certificate: ${job.msg}`)),
    h("div", { class: "cols" }, form, h("div", { class: "pile" },
      panel("Logo", [demo, h("div", { class: "row", style: "margin-top:1.1rem" }, btn(b.logo ? "Replace logo" : "Upload logo", () => pick.click(), { icon: "up" }), pick, b.logo && btn("Remove logo", () => (keep(), act(() => del("/branding/logo"), "Logo removed", again)), { class: "danger" })), h("p", { class: "muted small", style: "margin-top:.7rem" }, t("PNG, JPEG or WebP up to 512 KB. A wide picture on a transparent background works best."))]),
      address(b, refresh))), defaults(b, admin)];
});
/** With which look do accounts begin? */
let forRole = "user";
function defaults(b, admin) {
  const box = h("div");
  const draw = () => {
    const now = b["look_" + forRole] || {}, some = forRole === "user", first = { layout: "sidebar" };
    const form = h("form", { class: "panel choice layout", onsubmit: async (e) => {
      e.preventDefault();
      const v = Object.fromEntries(new FormData(form)), apply = !!v.apply; delete v.apply;
      const look = Object.fromEntries(Object.entries(v).filter(([, x]) => x));
      if (apply && !(await dialog({ title: some ? "Change the look of all customers now?" : "Change the look of all resellers now?", text: "What they have chosen themselves is replaced. Afterwards they can change it again.", label: "Change for everybody", submit: async () => true }))) return;
      if (await act(() => put("/branding/look", { role: forRole, look, apply }), apply ? "The look was changed for everybody" : "Default look saved")) { b["look_" + forRole] = look; draw(); }
    } },
      h("header", null, h("div", null, h("h2", null, t("Default look")), h("p", { class: "muted small" }, t("How the panel looks until somebody chooses a look of their own."))),
        admin && h("div", { class: "seg", role: "group", "aria-label": t("For") }, [["user", "Customers"], ["reseller", "Resellers"]].map(([k, l]) => h("button", { type: "button", "aria-pressed": String(k === forRole), onclick: () => { forRole = k; draw(); } }, t(l))))),
      h("div", { class: "body" }, h("div", { class: "opts" }, LAYOUTS.map(([v, l, hint]) => h("label", { class: "opt" }, h("input", { type: "radio", name: "layout", value: v, checked: (now.layout || first.layout) === v }), thumb(v), h("span", null, h("b", null, t(l)), h("small", { class: "muted" }, t(hint)))))),
        h("div", { class: "lookrow" }, [["theme", "Light or dark", [["", "Light"], ["dark", "Dark"], ["auto", "Same as the device"]]], ["accent", "Colour", [["", "Colour of the brand"], ...ACCENTS.slice(1)]], ["density", "Spacing", [["", "Comfortable"], ["compact", "Compact"]]], ["lang", "Language", [["", "English"], ["th", "ไทย"]]]].map(([k, l, o]) => field({ name: k, label: l, type: "select", value: now[k] || "", options: o }))),
        field({ name: "apply", label: some ? "Change it for all customers now" : "Change it for all resellers now", type: "check", hint: "Without this, accounts that have chosen a look keep it." })),
      h("footer", null, h("button", { class: "btn main" }, t("Save default look"))));
    box.replaceChildren(form);
  };
  draw();
  return box;
}

// ---- Appearance ----
const LAYOUTS = [["sidebar", "Sidebar", "All tools in a list on the left"], ["rail", "Icon bar", "Liquid Glass with a floating bar of icons"], ["top", "Top menu", "Menus in a bar across the top"], ["cards", "Icon cards", "Liquid Glass with all tools on the start page"],
  ["business", "Business", "Calm navy and clear lines, for offices and agencies"], ["dev", "Developer", "Terminal colours, code font and a prompt that shows where you are"],
  ["friendly", "Friendly", "Soft colours, round cards and colourful icons, easy for everyone"], ["explorer", "File Explorer", "Folders on the left, an address bar and a status line, like a file manager"]];
const ACCENTS = [["", "Standard"], ["violet", "Violet"], ["ocean", "Ocean"], ["emerald", "Emerald"], ["rose", "Rose"], ["amber", "Amber"], ["graphite", "Graphite"]];
function thumb(kind) {
  const lines = (n) => Array.from({ length: n }, () => h("i"));
  return h("span", { class: "thumb " + (kind === "explorer" ? "xp" : kind), "aria-hidden": "true" }, kind !== "cards" && kind !== "top" && h("span", { class: "a" }, lines(kind === "rail" ? 4 : 5)), h("span", { class: "b" }, h("span", { class: "c" }, lines(kind === "top" ? 4 : kind === "explorer" ? 2 : 1)), h("span", { class: "d" }, lines(kind === "cards" ? 8 : kind === "friendly" ? 4 : 3)), kind === "explorer" && h("span", { class: "e" })));
}
page("look", async () => {
  const now = Look.get();
  const choose = (name, title, text, list, draw) => h("fieldset", { class: "panel choice " + name }, h("legend", { class: "sr" }, t(title)), h("header", null, h("h2", { "aria-hidden": "true" }, t(title)), text && h("p", { class: "muted small" }, t(text))),
    h("div", { class: "body opts" }, list.map(([v, l, hint]) => h("label", { class: "opt" }, h("input", { type: "radio", name, value: v, checked: now[name] === v, onchange: async () => { await saveLook({ [name]: v }); if (name === "lang") dispatchEvent(new Event("relabel")); } }), draw && draw(v), h("span", null, h("b", null, name === "lang" ? l : t(l)), hint && h("small", { class: "muted" }, t(hint)))))));
  return [head("Appearance", state.me.acting_for ? "You only try this out. The customer's own choice is kept." : "Saved with your account, so it is the same on every device."),
    choose("layout", "Layout", null, LAYOUTS, thumb),
    h("div", { class: "cols", style: "margin-top:1.15rem" },
      choose("theme", "Light or dark", null, [["light", "Light"], ["dark", "Dark"], ["auto", "Same as this device"]], (v) => h("span", { class: "half " + v, "aria-hidden": "true" })),
      choose("accent", "Colour", null, ACCENTS, (v) => h("span", { class: "dot", "aria-hidden": "true", style: `background:${Look.accents[v] || Look.readable(state.brand?.color) || Look.accents.violet}` })),
      choose("density", "Spacing", null, [["comfortable", "Comfortable"], ["compact", "Compact"]]),
      choose("lang", "Language", null, [["en", "English"], ["th", "ไทย"]]))];
});

// ---- Google Drive ----
async function connectDrive(c) {
  const r = await dialog({ title: "Connect Google Drive", label: "Continue", text: "Create an OAuth client of the type \"TVs and Limited Input devices\" in the Google Cloud Console, then enter it here.", fields: [{ name: "client_id", label: "Client ID", value: c.client_id, required: true }, { name: "client_secret", label: "Client secret", type: "password", generate: false, required: !c.has_secret, hint: c.has_secret ? "Leave empty to keep the saved one." : null }], submit: (v) => post("/cloud/connect", v) });
  if (!r) return;
  await dialog({ title: "Allow access on Google", text: "Open the Google page, sign in and type this code. This window can be closed, the panel goes on waiting.", body: [h("code", { class: "secret big" }, r.code), h("p", { style: "margin-bottom:1rem" }, h("a", { class: "btn main", href: r.url, target: "_blank", rel: "noopener noreferrer" }, icon("link"), r.url))] });
  refresh();
}
async function driveKey(replace) {
  const r = await dialog({ title: replace ? "Use an earlier recovery key" : "Show the recovery key", label: replace ? "Save key" : "Show key", text: replace ? "Needed on a new server, to open the backups an earlier server has put on Google Drive." : "Backups on Google Drive are encrypted. Without this key nobody can open them, not even you.", fields: [replace && { name: "key", label: "Recovery key", required: true }, { name: "current", label: "Your password", type: "password", generate: false, required: true, autocomplete: "current-password" }].filter(Boolean), submit: (v) => post("/cloud/key", v) });
  if (r && !replace) await dialog({ title: "Recovery key", text: "Keep it outside this server, for example in a password manager.", body: [h("code", { class: "secret" }, r.key), h("p", { style: "margin-bottom:1rem" }, btn("Copy", () => copyText(r.key), { icon: "copy" }))] });
  else if (r) toast("Recovery key saved");
}
page("drive", async () => {
  const c = await get("/cloud"), waiting = c.job?.state === "running";
  if (waiting) every(3000, refresh);
  return [head("Google Drive", "Copies of every backup, encrypted before they leave this server.", c.connected ? tag("Connected", "good") : tag(waiting ? "Waiting for Google" : "Not connected", waiting ? "warn" : "plain")),
    waiting && h("div", { class: "note" }, t(c.job.msg)), c.job?.state === "failed" && h("div", { class: "note bad" }, t(c.job.msg)), c.error && h("div", { class: "note bad" }, t(c.error)),
    h("div", { class: "cols" },
      panel("Connection", [h("ol", { class: "steps" }, ["Open the Google Cloud Console, create a project and turn on the Google Drive API.", "Set up the consent screen and publish the app, otherwise Google ends the connection after 7 days.", "Create an OAuth client of the type \"TVs and Limited Input devices\".", "Enter its ID and secret here and type the code on the Google page."].map((x) => h("li", null, t(x)))),
        h("p", { class: "muted small", style: "margin:.9rem 0" }, t("The panel can only see the files it has uploaded itself, nothing else in your Drive.")),
        h("div", { class: "row" }, btn(c.connected ? "Connect again" : "Connect", () => connectDrive(c), { class: c.connected ? "" : "main", icon: "cloud" }), c.connected && btn("Disconnect", async () => { if (await confirmDo("Disconnect Google Drive?", "New backups are no longer copied. Files that are already on Google Drive stay there.", "Disconnect", () => del("/cloud"), "Google Drive disconnected")) { state.me = await get("/me"); refresh(); } }, { class: "danger" }))]),
      formPanel("Copies of backups", [{ name: "on", label: "Copy every new backup to Google Drive", type: "check", value: c.on, hint: "Also backups that customers create themselves." }, { name: "keep", label: "Copies to keep per account on Google Drive", type: "number", min: 1, max: 1000, value: c.keep }], async (v) => { await put("/cloud", v); toast("Settings saved"); refresh(); }),
      panel("Recovery key", [h("p", { style: "margin-bottom:1rem" }, t("If this server is lost, you need this key to open the copies. Save it somewhere else today.")), h("div", { class: "row" }, btn("Show key", () => driveKey(false), { class: "main", icon: "key" }), btn("Use an earlier key", () => driveKey(true)))]),
      panel("After moving to a new server", [h("p", { style: "margin-bottom:1rem" }, t("Enter the earlier recovery key, create the accounts with the same usernames, then look for their copies.")), btn("Look for copies", () => act(async () => { const r = await post("/cloud/scan"); toast(`${r.found} copies found`); }), { icon: "search", disabled: !c.connected })]))];
});
/** Copies on Google Drive, shown under the backups of the server. */
export async function cloudCopies() {
  const x = await get("/cloud/backups");
  if (!x.connected && !x.list.length) return null;
  if (x.list.some((b) => b.status === "uploading" || b.job?.state === "running")) every(3000, refresh);
  const st = { ready: ["Ready", "good"], uploading: ["Uploading", ""], failed: ["Failed", "bad"] };
  return listPanel("Copies on Google Drive", x.list, [
    { label: "Backup", cell: (b) => h("div", null, h("span", { class: "name" }, b.file), b.job && h("div", { class: "small " + (b.job.state === "failed" ? "wrong" : "muted") }, t(b.job.msg), b.job.state === "running" ? ` ${b.job.pct}%` : "")) }, ...(staff() ? [ownerCol] : []),
    { label: "Size", num: 1, cell: (b) => (b.size ? size(b.size) : "") }, { label: "Status", cell: (b) => h("div", null, tag(...(st[b.status] || [b.status])), b.note && h("div", { class: "small muted" }, t(b.note))) },
    { acts: 1, cell: (b) => [b.status === "ready" && btn("Restore", async () => { if (await dialog({ title: "Restore this copy?", text: `${b.file} is downloaded from Google Drive first. Newer versions of the same files and tables of ${b.owner} are overwritten.`, label: "Restore backup", danger: true, submit: () => post(`/cloud/backups/${b.id}/restore`) })) { toast("Restore started"); refresh(); } }, { class: "quiet", disabled: b.job?.state === "running" }),
      b.status !== "uploading" && quiet(`Delete ${b.file}`, "trash", async () => { if (await confirmDo("Delete this copy?", `${b.file} is deleted from Google Drive. The backup on this server is kept.`, "Delete copy", () => del(`/cloud/backups/${b.id}`), "Copy deleted")) refresh(); }, 1)] },
  ], { title: "No copies yet", text: "New backups are copied here when this is turned on." }, { find: (b) => b.file + b.owner });
}
