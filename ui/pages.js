import { state, h, t, icon, get, post, put, del, upload, size, count, limit, when, siteUrl, toast, act, btn, quiet, tag, statusTag, dialog, confirmDo, formPanel, table, listPanel, panel, head, facts, staff, ownerCol, days, barChart, page, widget, wlist, letter, hueOf, every, go, refresh, beforeLeaving, values } from "./core.js";
import { action } from "./shell.js";
import { github } from "./instance.js";
import { health, maintenance, browseBackup, importBackup, placeImport } from "./care.js";
import { cloudCopies } from "./more.js";

const own = () => (staff() ? [ownerCol] : []);
const link = (href, text, cls) => h("a", { href, class: cls }, text);
const back = (href, text) => h("a", { class: "back", href }, icon("back"), t(text));
/** "Account" choice in create forms, for admins and resellers. */
export async function ownerField(label = "Account") {
  if (!staff()) return [];
  const u = await get("/users");
  return [{ name: "user_id", label, type: "select", value: state.me.user.id, options: u.map((x) => [x.id, x.id === state.me.user.id ? `${x.username} (you)` : x.username]) }];
}
const mainDomains = async () => (await get("/domains")).filter((d) => d.kind !== "subdomain");
const phpOptions = () => [["", `Newest installed${state.me.php[0] ? ` (${state.me.php[0]})` : ""}`], ...state.me.php.map((v) => [v, `PHP ${v}`])];

// ---- Overview ----
const USES = [["disk", "Disk space", size], ["bandwidth", "Traffic this month", size], ["users", "Customers"], ["domains", "Domains"], ["subdomains", "Subdomains"], ["databases", "Databases"], ["mailboxes", "Mailboxes"], ["ftp", "FTP accounts"], ["cron", "Scheduled tasks"], ["apps", "Applications"]];
/** What a program needs to connect, each with a button to copy it. */
export const details = (title, list) => dialog({ title, body: facts(list.map(([k, v]) => [k, h("div", { class: "row" }, h("code", null, String(v)), v !== "" && quiet("Copy", "copy", () => act(() => navigator.clipboard.writeText(String(v)), "Copied")))])) });
export function usage(u) {
  return USES.filter(([k]) => u[k]).map(([k, label, f = count]) => {
    const { used, limit: max } = u[k], pct = max > 0 ? Math.min(100, (used * 100) / max) : max === 0 && used ? 100 : 0;
    return h("div", { class: "use" }, h("span", null, t(label)), h("div", { class: "bar" }, h("i", { class: pct >= 90 ? "high" : "", style: `width:${max === -1 ? 0 : pct}%` })), h("span", { class: "r num" }, t(max === -1 ? `${f(used)}, no limit` : `${f(used)} of ${f(max)}`)));
  });
}
/** "50% of the processor, 2 GB memory", or nothing when there is no limit. */
export const limitText = (l) => [l.cpu_pct > 0 && t(`${l.cpu_pct}% of the processor`), l.ram_mb > 0 && t(`${size(l.ram_mb * 1048576)} memory`)].filter(Boolean).join(", ");

// ---- Email ----
page("email", async () => {
  const [x, doms] = await Promise.all([get("/mailboxes"), mainDomains()]);
  const dom = { name: "domain_id", label: "Domain", type: "select", options: doms.map((d) => [d.id, d.name]) }, none = !doms.length;
  const addBox = async () => { if (await dialog({ title: "Create mailbox", label: "Create mailbox", fields: [{ name: "local", label: "Name before the @", required: true, placeholder: "info" }, dom, { name: "password", label: "Password", type: "password", required: true }, { name: "quota_mb", label: "Mailbox size (MB)", type: "number", min: 1, max: 102400, value: 250 }], submit: (v) => post("/mailboxes", v) })) { toast("Mailbox created"); refresh(); } };
  const addFwd = async () => { if (await dialog({ title: "Add forwarder", label: "Add forwarder", fields: [{ name: "local", label: "Name before the @", required: true, placeholder: "sales" }, dom, { name: "dest", label: "Forward to", required: true, placeholder: "someone@example.com" }], submit: (v) => post("/aliases", v) })) { toast("Forwarder added"); refresh(); } };
  const edit = async (m) => { if (await dialog({ title: `${m.local}@${m.domain}`, fields: [{ name: "password", label: "New password", type: "password", hint: "Leave empty to keep the current one." }, { name: "quota_mb", label: "Mailbox size (MB)", type: "number", min: 1, max: 102400, value: m.quota_mb }], submit: (v) => put(`/mailboxes/${m.id}`, v) })) { toast("Mailbox updated"); refresh(); } };
  const s = state.me.server;
  return [
    head("Email", "Open a mailbox here, or add it to Outlook or a phone.", btn("Check mail records", () => mailCheck(doms), { icon: "shield", disabled: none }), btn("Set up a mail program", mailHelp, { icon: "gear", disabled: !x.mailboxes.length }), btn("Create mailbox", addBox, { class: "main", icon: "plus", disabled: none })),
    none && h("div", { class: "note" }, t("Add a domain first, then create its mailboxes.")),
    s.mail_way === "off" && h("div", { class: "note warn" }, state.me.user.role === "admin" ? [t("Mail to other servers cannot be sent yet. Mail between addresses on this server already works."), " ", link("#/mail-server", t("Set up sending"))] : t("Mail can be received and sent between addresses on this server. Sending to other servers is not set up yet.")),
    listPanel("Mailboxes", x.mailboxes, [
      { label: "Address", cell: (m) => link(`#/mail/${m.id}`, `${m.local}@${m.domain}`, "name") }, ...own(), { label: "Unread", num: 1, cell: (m) => count(m.unread) },
      { label: "Used", num: 1, cell: (m) => t(`${size(m.used)} of ${size(m.quota_mb * 1048576)}`) },
      { acts: 1, cell: (m) => [link(`#/mail/${m.id}`, t("Open"), "btn quiet"), s.webmail && quiet(`Open ${m.local}@${m.domain} in Roundcube`, "link", () => roundcube(m.id)), quiet(`Edit ${m.local}@${m.domain}`, "edit", () => edit(m)), quiet(`Delete ${m.local}@${m.domain}`, "trash", async () => { if (await confirmDo(`Delete ${m.local}@${m.domain}?`, "All mail in this mailbox is deleted for good.", "Delete mailbox", () => del(`/mailboxes/${m.id}`), "Mailbox deleted")) refresh(); }, 1)] },
    ], { title: "No mailboxes yet", text: "Create an address such as info@example.com." }, { find: (m) => `${m.local}@${m.domain} ${m.owner}` }),
    listPanel("Forwarders", x.aliases, [
      { label: "Address", cell: (a) => h("span", { class: "name" }, `${a.local}@${a.domain}`) }, { label: "Forwards to", cell: (a) => a.dest }, ...own(),
      { acts: 1, cell: (a) => quiet(`Delete forwarder ${a.local}@${a.domain}`, "trash", () => act(() => del(`/aliases/${a.id}`), "Forwarder deleted", refresh), 1) },
    ], { title: "No forwarders", text: "Pass mail for one address on to another." }, { actions: btn("Add forwarder", addFwd, { icon: "plus", disabled: none }) }),
  ];
});
/** Do the public DNS records let other servers trust mail from this domain? */
async function mailCheck(doms, pick) {
  const d = doms.find((x) => x.id === pick) || doms[0];
  const out = h("div", { class: "mcheck" }, h("div", { class: "empty" }, t("Checking public DNS...")));
  const sel = h("select", { "aria-label": t("Domain"), onchange: (e) => { document.querySelector("dialog[open]")?.close(); mailCheck(doms, Number(e.target.value)); } }, doms.map((x) => h("option", { value: x.id, selected: x.id === d.id }, x.name)));
  const WHAT = { mx: ["Mail exchanger (MX)", "Tells other servers where to deliver mail for this domain."], a: ["Mail server address", "Points the mail server name at this server."], spf: ["SPF", "Lists the servers allowed to send mail for this domain."], dkim: ["DKIM", "A signature that proves mail really came from this domain."], dmarc: ["DMARC", "Tells receivers what to do with mail that fails SPF and DKIM."] };
  get(`/domains/${d.id}/mail-check`).then((r) => out.replaceChildren(
    h("p", { class: "muted small" }, t(r.items.every((i) => i.ok) ? "Everything is in place. Mail from this domain should reach inboxes." : r.zone_here ? "Records marked as missing are already in this panel's DNS. If the domain uses other name servers, add them there. Changes can take a few hours to show." : "Add the missing records at the company that runs the DNS of this domain.")),
    ...r.items.map((i) => h("div", { class: "mitem" + (i.ok ? " ok" : "") }, h("div", { class: "mi-h" }, i.ok ? tag("Found", "good") : tag("Missing", "warn"), h("b", null, t(WHAT[i.key][0])), h("span", { class: "muted small" }, t(WHAT[i.key][1]))),
      !i.ok && facts([["Type", i.type], ["Name", i.name], ["Value", h("code", { class: "wrap" }, i.want)], i.found.length && ["Now", i.found.join(" | ")]].filter(Boolean)))))).catch((e) => out.replaceChildren(h("div", { class: "note warn" }, t(e.message))));
  return dialog({ title: "Mail records", text: "Without these, Gmail and Outlook may reject mail or put it in spam.", wide: "wide", body: [h("label", { class: "field" }, h("span", { class: "label" }, t("Domain")), sel), out] });
}
/** Settings for Outlook, Thunderbird and phones. */
function mailHelp() {
  const s = state.me.server;
  return dialog({ title: "Set up a mail program", text: "Outlook, Thunderbird, iPhone and Android ask for these settings.", body: [
    facts([["Username", t("The full email address")], ["Server", t("The domain of the address, such as example.com")], ["Incoming (IMAP)", t(`Port ${s.imaps_port}, SSL/TLS`)], ["Incoming (POP3)", t(`Port ${s.pop3s_port}, SSL/TLS`)], ["Outgoing (SMTP)", t(`Port ${s.smtps_port}, SSL/TLS, with sign in`)], ["Or outgoing", t(`Port ${s.submission_port}, STARTTLS, with sign in`)]]),
    h("p", { class: "muted small", style: "margin:1rem 0" }, t("IMAP keeps mail on the server, so every device shows the same. The domain needs a certificate from Let's Encrypt, otherwise mail programs show a warning."))] });
}
const FOLDERS = { inbox: "Inbox", sent: "Sent", trash: "Trash", drafts: "Drafts", junk: "Junk" };
const mailView = { q: "", only: "", shown: 50 };
/** Open Roundcube for a mailbox in a new tab. */
async function roundcube(id) {
  const w = window.open("", "_blank"), r = await act(() => post(`/mailboxes/${id}/webmail`));
  if (!r) return w?.close();
  const url = `${r.tls ? "https:" : "http:"}//${location.hostname}:${r.port}${r.path}`;
  if (w) { w.opener = null; w.location.replace(url); } else location.href = url;
}
const fileData = (f) => new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(String(r.result).split(",")[1] || ""); r.onerror = no; r.readAsDataURL(f); });
/** "Name <a@b.c>" stays, a bare "<a@b.c>" loses its brackets. */
const who = (s = "") => s.replace(/^\s*<([^>]+)>\s*$/, "$1");
const quote = (d) => `\n\n${t(`On ${when(d.date)}, ${d.from} wrote:`)}\n${(d.text || "").split("\n").map((l) => "> " + l).join("\n")}`;
page("mail", async (id, folder = "inbox") => {
  const v = mailView;
  if (v.box !== id + "/" + folder) Object.assign(v, { box: id + "/" + folder, q: "", only: "", shown: 50 });
  const qs = new URLSearchParams({ folder, q: v.q, limit: v.shown, ...(v.only ? { [v.only]: 1 } : {}) });
  const x = await get(`/mailboxes/${id}/messages?${qs}`), view = h("section", { class: "panel mview" }, h("div", { class: "empty" }, icon("mail"), t("Choose a message to read it.")));
  const label = (f) => t(FOLDERS[f.name.toLowerCase()]) || f.name, now = String(x.folder).toLowerCase(), trash = now === "trash", sent = now === "sent", drafts = now === "drafts";
  const compose = async (o = {}) => {
    const files = [], chips = h("div", { class: "attl" }), more = !!(o.cc || o.bcc);
    const pick = h("input", { type: "file", multiple: true, hidden: true, onchange: (e) => { for (const f of e.target.files) files.push(f); e.target.value = ""; draw(); } });
    const draw = () => chips.replaceChildren(...files.map((f, i) => h("span", { class: "attc" }, icon("file"), `${f.name} `, h("span", { class: "muted" }, size(f.size)), quiet(`Remove ${f.name}`, "x", () => { files.splice(i, 1); draw(); }))));
    const body = async (v2, draft) => {
      if (files.reduce((n, f) => n + f.size, 0) > 20 << 20) throw new Error("Attachments can be 20 MB together at most");
      const attachments = await Promise.all(files.map(async (f) => ({ name: f.name, type: f.type || "application/octet-stream", data: await fileData(f) })));
      return post(`/mailboxes/${id}/messages`, { ...v2, attachments, reply_to: o.reply || undefined, draft: !!draft, draft_id: o.draft_id || undefined });
    };
    let form;
    const save = btn("Save draft", async (e) => {
      form = e.target.closest("form");
      try { await body(values(form), true); toast("Draft saved"); form.closest("dialog").close(); refresh(); } catch (er) { toast(er.message, true); }
    }, { class: "quiet", icon: "save" });
    const r = await dialog({ title: o.title || "New message", text: `From ${x.address}`, label: "Send", wide: "wide",
      fields: [{ name: "to", label: "To", required: true, value: o.to, placeholder: "name@example.com, another@example.com" },
        { name: "more", label: "Cc and Bcc", type: "check", value: more },
        { name: "cc", label: "Cc", value: o.cc, show: (f) => f.more }, { name: "bcc", label: "Bcc", value: o.bcc, show: (f) => f.more, hint: "Other recipients do not see these addresses." },
        { name: "subject", label: "Subject", value: o.subject }, { name: "text", label: "Message", type: "area", rows: 12, value: o.text }],
      submit: (v2) => body(v2, false), after: h("div", { class: "row attrow" }, btn("Attach files", () => pick.click(), { class: "quiet", icon: "clip" }), pick, save, chips) });
    if (r) { toast(r.warning ? `Some recipients failed: ${r.warning}` : "Message sent", !!r.warning); refresh(); }
  };
  const open = async (m, b) => {
    list.querySelectorAll(".pick").forEach((p) => p.setAttribute("aria-pressed", p === b));
    if (b.classList.contains("unread")) {
      b.classList.remove("unread");
      const left = document.querySelector(".tabs [aria-current] .badge");
      if (left) { const n = Number(left.textContent) - 1; n > 0 ? (left.textContent = n) : left.remove(); }
    }
    try {
      const d = await get(`/messages/${m.id}`);
      const addr = (/<([^>]+)>/.exec(d.from) || [0, d.from])[1], subj = (p) => (new RegExp(`^${p}:`, "i").test(d.subject) ? d.subject : `${p}: ${d.subject || ""}`);
      const others = [...String(d.to).split(/,\s*/), ...d.cc].filter((a) => a && a.toLowerCase() !== x.address.toLowerCase());
      const move = h("select", { "aria-label": t("Move to folder"), onchange: (e) => e.target.value && act(() => put(`/messages/${m.id}`, { folder: e.target.value }), "Message moved", refresh) }, h("option", { value: "" }, t("Move to folder")), x.folders.filter((f) => String(f.id) !== String(x.folder)).map((f) => h("option", { value: f.id }, label(f))));
      const star = quiet(d.flagged ? "Remove star" : "Star", "star", async () => { if (await act(() => put(`/messages/${m.id}`, { flagged: !d.flagged }))) refresh(); });
      if (d.flagged) star.classList.add("on");
      view.replaceChildren(h("header", { class: "mhead" }, h("h2", null, d.subject || t("(no subject)")), h("div", { class: "row mtools" },
        drafts ? btn("Edit draft", () => compose({ title: "Edit draft", to: d.to, cc: d.cc.join(", "), bcc: d.bcc.join(", "), subject: d.subject, text: d.text, draft_id: d.id }), { class: "main", icon: "edit" })
          : [btn("Reply", () => compose({ title: "Reply", to: d.reply_to[0] || addr, subject: subj("Re"), text: quote(d), reply: d.id }), { icon: "reply" }),
            others.length > 0 && !sent && btn("Reply all", () => compose({ title: "Reply all", to: d.reply_to[0] || addr, cc: others.join(", "), subject: subj("Re"), text: quote(d), reply: d.id })),
            btn("Forward", () => compose({ title: "Forward", subject: subj("Fwd"), text: `\n\n${t("---------- Forwarded message ----------")}\n${t("From")}: ${d.from}\n${t("Date")}: ${when(d.date)}\n${t("Subject")}: ${d.subject}\n${t("To")}: ${d.to}\n\n${d.text}` }))],
        star, quiet("Mark as unread", "mail", async () => { if (await act(() => put(`/messages/${m.id}`, { seen: false }))) refresh(); }),
        h("div", null, move),
        quiet(trash || drafts ? "Delete for good" : "Delete", "trash", async () => {
          if (!trash && !drafts) return act(() => del(`/messages/${m.id}`), "Message moved to the trash", refresh);
          if (await confirmDo("Delete this message?", "It cannot be brought back.", "Delete message", () => del(`/messages/${m.id}`), "Message deleted")) refresh();
        }, 1))),
      h("div", { class: "body" }, facts([["From", who(d.from)], ["To", d.to], d.cc.length && ["Cc", d.cc.join(", ")], d.bcc.length && ["Bcc", d.bcc.join(", ")], ["Date", when(d.date)], d.attachments.length && ["Attachments", h("div", { class: "attl" }, d.attachments.map((a, i) => h("a", { class: "attc", href: `/api/messages/${m.id}/attachment/${i}` }, icon("down"), `${a.name} `, h("span", { class: "muted" }, size(a.size)))))]].filter(Boolean)), h("div", { style: "margin-top:1.2rem" },
        // sandboxed without scripts or same-origin access; remote pictures are blocked by the panel's CSP
        d.html ? h("iframe", { sandbox: "", title: t("Message"), srcdoc: d.html }) : h("div", { class: "text" }, d.text))));
      if (matchMedia("(max-width: 900px)").matches) view.scrollIntoView({ behavior: "smooth" });
    } catch (e) { toast(e.message, true); }
  };
  const row = (m) => h("div", { class: "mrow" },
    h("button", { type: "button", class: "pick" + (m.seen ? "" : " unread"), "aria-pressed": "false", onclick: (e) => open(m, e.currentTarget) },
      h("span", { class: "mfrom" }, sent || drafts ? t(`To ${m.rcpt || "(nobody yet)"}`) : who(m.sender), h("span", { class: "small muted" }, when(m.created_at))),
      h("b", null, m.answered ? h("span", { class: "muted", title: t("Replied") }, "↩ ") : null, m.subject || t("(no subject)")), h("span", { class: "small muted" }, size(m.size))),
    h("button", { type: "button", class: "mstar" + (m.flagged ? " on" : ""), "aria-label": t(m.flagged ? "Remove star" : "Star"), "aria-pressed": String(!!m.flagged), onclick: async () => { if (await act(() => put(`/messages/${m.id}`, { flagged: !m.flagged }))) refresh(); } }, icon("star")));
  const list = h("div", { class: "list" }, x.messages.length ? [x.messages.map(row), x.total > x.messages.length && h("div", { class: "more" }, btn(`Show more (${x.total - x.messages.length} left)`, () => { v.shown += 50; refresh(); }, { class: "quiet" }))]
    : h("div", { class: "empty" }, t(v.q || v.only ? "Nothing matches." : "No mail in this folder.")));
  let timer;
  const find = h("label", { class: "find" }, h("span", { class: "sr" }, t("Search mail")), h("input", { type: "search", placeholder: t("Search mail"), value: v.q, oninput: (e) => { clearTimeout(timer); timer = setTimeout(() => { v.q = e.target.value.trim(); v.shown = 50; refresh(); }, 350); } }));
  const chip = (k, l) => h("button", { type: "button", class: "chip", "aria-pressed": String(v.only === k), onclick: () => { v.only = k; v.shown = 50; refresh(); } }, t(l));
  const unread = x.folders.find((f) => String(f.id) === String(x.folder))?.unread || 0;
  return [back("#/email", "Email"), head(x.address, null, state.me.server.webmail && btn("Open in Roundcube", () => roundcube(id), { icon: "link" }), btn("Reload", refresh, { icon: "redo" }), btn("New message", () => compose(), { class: "main", icon: "edit" })),
    h("nav", { class: "tabs", "aria-label": t("Mail folder") }, x.folders.map((f) => h("a", { href: `#/mail/${id}/${encodeURIComponent(f.id)}`, "aria-current": String(f.id) === String(x.folder) ? "page" : null }, label(f), f.unread > 0 && h("b", { class: "badge" }, count(f.unread))))),
    h("div", { class: "split mail" }, h("section", { class: "panel mlist" }, h("div", { class: "mbar" }, find, h("div", { class: "chips" }, chip("", "All"), chip("unread", "Unread"), chip("flagged", "Starred")),
      unread > 0 && quiet("Mark all as read", "check", () => act(() => post(`/mailboxes/${id}/read`, { folder: x.folder }), "All marked as read", refresh))), list), view)];
});

// ---- DNS ----
page("dns", async (id) => {
  const doms = await mainDomains(), s = state.me.server;
  if (!doms.length) return [head("DNS"), h("section", { class: "panel" }, table([], [], { title: "No domains yet", text: "Every domain you add gets its own DNS zone.", button: h("a", { class: "btn main", href: "#/sites" }, t("Go to websites")) }))];
  const cur = doms.find((d) => d.id === Number(id)) || doms[0], z = await get(`/domains/${cur.id}/dns`);
  const edit = async (r) => {
    const fields = [
      { pair: [{ name: "type", label: "Type", type: "select", value: r?.type || "A", options: ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA"] }, { name: "ttl", label: "TTL (seconds)", type: "number", min: 60, max: 604800, value: r?.ttl || 3600 }] },
      { name: "name", label: "Name", value: r?.name ?? "@", hint: `@ means ${z.domain} itself. Use * for a wildcard.` },
      { name: "prio", label: "Priority", type: "number", min: 0, max: 65535, value: r?.prio ?? 10, show: (v) => v.type === "MX" || v.type === "SRV" },
      { name: "value", label: "Value", value: r?.value, required: true, hint: "SRV: weight port host. CAA: 0 issue \"letsencrypt.org\"." },
    ];
    if (await dialog({ title: r ? "Edit record" : "Add record", label: r ? "Save" : "Add record", fields, submit: (v) => (r ? put(`/dns/${r.id}`, v) : post(`/domains/${cur.id}/dns`, v)) })) { toast("DNS zone updated"); refresh(); }
  };
  const pick = h("select", { "aria-label": t("Domain"), onchange: (e) => go(`dns/${e.target.value}`) }, doms.map((d) => h("option", { value: d.id }, d.name)));
  pick.value = cur.id;
  return [
    head("DNS", s.ns1 ? `Set the name servers at your registrar to ${[s.ns1, s.ns2].filter(Boolean).join(" and ")}.` : "The name servers of this server are not configured yet.", h("div", null, pick)),
    listPanel(z.domain, z.records, [
      { label: "Name", cell: (r) => h("span", { class: "name" }, r.name) }, { label: "Type", cell: (r) => tag(r.type, "plain") },
      { label: "Value", cell: (r) => h("code", { style: "overflow-wrap:anywhere" }, (r.type === "MX" || r.type === "SRV" ? `${r.prio} ` : "") + r.value) }, { label: "TTL", num: 1, cell: (r) => r.ttl },
      { acts: 1, cell: (r) => [quiet(`Edit ${r.type} record ${r.name}`, "edit", () => edit(r)), quiet(`Delete ${r.type} record ${r.name}`, "trash", async () => { if (await confirmDo(`Delete this ${r.type} record?`, `${r.name}: ${r.value}`, "Delete record", () => del(`/dns/${r.id}`), "Record deleted")) refresh(); }, 1)] },
    ], { title: "This zone is empty", text: "Restore the defaults or add records one by one." }, { find: (r) => `${r.name} ${r.type} ${r.value}`, actions: [
      btn("Restore defaults", async () => { if (await confirmDo("Restore the default records?", "Every record in this zone is replaced, including the ones you added.", "Replace all records", () => post(`/domains/${cur.id}/dns/reset`), "Default records restored")) refresh(); }),
      btn("Add record", () => edit(), { class: "main", icon: "plus" })] }),
  ];
});

// ---- FTP ----
page("ftp", async () => {
  const rows = await get("/ftp"), s = state.me.server;
  const edit = async (f) => {
    const owner = f ? [] : await ownerField();
    if (await dialog({ title: f ? f.username : "Create FTP account", label: f ? "Save" : "Create account", fields: [...owner, !f && { name: "username", label: "Username", prefix: staff() ? "account_" : `${state.me.user.username}_`, required: true },
      { name: "password", label: f ? "New password" : "Password", type: "password", required: !f, hint: f ? "Leave empty to keep the current one." : null }, { name: "path", label: "Folder", value: f?.path ?? "", placeholder: "domains/example.com/public_html", hint: "The account cannot leave this folder. Leave empty for all files." }].filter(Boolean), submit: (v) => (f ? put(`/ftp/${f.id}`, v) : post("/ftp", v)) })) { toast(f ? "FTP account updated" : "FTP account created"); refresh(); }
  };
  return [head("FTP accounts", "Upload and manage the files of your websites with an FTP program.", btn("Create account", () => edit(), { class: "main", icon: "plus" })),
    listPanel("All accounts", rows, [{ label: "Username", cell: (f) => h("span", { class: "name" }, f.username) }, ...own(), { label: "Folder", cell: (f) => h("code", null, "/" + f.path) },
      { acts: 1, cell: (f) => [quiet(`Connection details of ${f.username}`, "key", () => details(`Connection details of ${f.username}`, [["Server", s.ip || location.hostname], ["Port", s.ftp_port], ["Username", f.username], ["Encryption", t("Explicit FTP over TLS")]])), quiet(`Edit ${f.username}`, "edit", () => edit(f)), quiet(`Delete ${f.username}`, "trash", async () => { if (await confirmDo(`Delete ${f.username}?`, "The files stay in place. Only this login is removed.", "Delete account", () => del(`/ftp/${f.id}`), "FTP account deleted")) refresh(); }, 1)] }],
    { title: "No FTP accounts yet", text: "Create one to upload files with a program such as FileZilla." }, { find: (f) => f.username })];
});

// ---- Scheduled tasks ----
const PRESETS = [["*/5 * * * *", "Every 5 minutes"], ["*/15 * * * *", "Every 15 minutes"], ["0 * * * *", "Every hour"], ["0 3 * * *", "Every day at 03:00"], ["0 3 * * 0", "Every Sunday at 03:00"], ["0 3 1 * *", "First day of the month at 03:00"]];
const KIND = { php: "PHP script", url: "Open a page", backup: "Backup", command: "Command" };
page("tasks", async () => {
  const rows = await get("/cron");
  if (rows.some((r) => r.last_status === "running")) every(2500, refresh);
  const edit = async (j) => {
    const owner = j ? [] : await ownerField(), preset = j && !PRESETS.some((p) => p[0] === j.schedule) ? "custom" : j?.schedule || "0 3 * * *";
    const r = await dialog({ title: j ? "Edit task" : "Add task", label: j ? "Save" : "Add task", fields: [...owner, { name: "name", label: "Name", value: j?.name, required: true },
      { name: "kind", label: "What to do", type: "select", value: j?.kind, options: [["php", "Run a PHP script"], ["url", "Open a page of my website"], ["backup", "Back up the account"], ...(state.me.apps_allowed || j?.kind === "command" ? [["command", "Run a command"]] : [])] },
      { name: "command", label: "Script, address or command", value: j?.command, required: true, placeholder: "domains/example.com/public_html/cron.php", show: (v) => v.kind !== "backup" },
      { name: "php_version", label: "PHP version", type: "select", value: j?.php_version || "", options: phpOptions(), show: (v) => v.kind === "php" },
      { name: "preset", label: "When", type: "select", value: preset, options: [...PRESETS, ["custom", "Custom schedule"]], hint: "Times use the clock of the server." },
      { name: "schedule", label: "Cron expression", value: j?.schedule || "0 3 * * *", hint: "Minute, hour, day, month, weekday", show: (v) => v.preset === "custom" }],
      submit: ({ preset: p, ...v }) => { const b = { ...v, schedule: p === "custom" ? v.schedule : p }; return j ? put(`/cron/${j.id}`, b) : post("/cron", b); } });
    if (r) { toast("Task saved"); refresh(); }
  };
  const st = { ok: ["Succeeded", "good"], failed: ["Failed", "bad"], running: ["Running", ""], interrupted: ["Interrupted", "warn"] };
  return [head("Scheduled tasks", null, btn("Add task", () => edit(), { class: "main", icon: "plus" })),
    listPanel("All tasks", rows, [
      { label: "Task", cell: (j) => h("div", null, h("span", { class: "name" }, j.name), h("div", { class: "small muted", style: "overflow-wrap:anywhere" }, t(KIND[j.kind]) + (j.command ? `: ${j.command}` : ""))) }, ...own(),
      { label: "When", cell: (j) => t(PRESETS.find((p) => p[0] === j.schedule)?.[1]) || h("code", null, j.schedule) },
      { label: "Last run", cell: (j) => (j.last_status ? h("div", null, h("button", { type: "button", class: "file", onclick: () => dialog({ title: `Output of ${j.name}`, text: when(j.last_run), body: h("pre", { class: "log", style: "max-height:50vh" }, j.last_output || t("No output")) }) }, tag(...st[j.last_status])), h("div", { class: "small muted" }, when(j.last_run))) : h("span", { class: "muted" }, t("Never"))) },
      { label: "On", cell: (j) => h("input", { type: "checkbox", checked: !!j.enabled, "aria-label": t(`${j.name} is on`), onchange: (e) => act(() => put(`/cron/${j.id}`, { enabled: e.target.checked }), e.target.checked ? "Task turned on" : "Task turned off", refresh) }) },
      { acts: 1, cell: (j) => [quiet(`Run ${j.name} now`, "play", () => act(() => post(`/cron/${j.id}/run`), "Task started", refresh)), quiet(`Edit ${j.name}`, "edit", () => edit(j)), quiet(`Delete ${j.name}`, "trash", async () => { if (await confirmDo(`Delete ${j.name}?`, "The task will not run again.", "Delete task", () => del(`/cron/${j.id}`), "Task deleted")) refresh(); }, 1)] },
    ], { title: "No tasks yet", text: "Run a script or a backup on a schedule." }, { find: (j) => j.name + j.owner })];
});

// ---- Backups ----
const WEEK = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"], OFTEN = [["6h", "Every 6 hours"], ["12h", "Every 12 hours"], ["day", "Every day"], ["week", "Every week"], ["month", "Every month"]];
const zoneName = () => { const m = -new Date().getTimezoneOffset(), p = (n) => String(n).padStart(2, "0"); return `UTC${m < 0 ? "-" : "+"}${p(Math.floor(Math.abs(m) / 60))}:${p(Math.abs(m) % 60)}`; };
/** A schedule as a sentence. */
const often = (p) => ({ "6h": `Every 6 hours, from ${p.at}`, "12h": `Every 12 hours, from ${p.at}`, day: `Every day at ${p.at}`, week: `Every ${WEEK[p.day]} at ${p.at}`, month: `Day ${p.day} of every month at ${p.at}` })[p.every];
const WHAT = [["all", "Files and databases"], ["sql", "Databases only (SQL)"], ["files", "Files only"]];
const SORT = { all: ["Complete", ""], sql: ["SQL", "good"], files: ["Files", "plain"], import: ["Imported", "warn"] };
/** Automatic backups: the schedule of the server, and those of the accounts. */
function autoBackups(x) {
  const admin = state.me.user.role === "admin", mine = x.accounts.find((a) => a.user_id === state.me.user.id);
  const ask = async (p, all) => {
    const owner = all || p ? [] : await ownerField("Account to back up"), v0 = p || { every: "day", at: "03:00", day: 1 };
    if (await dialog({ title: all ? "Back up all accounts automatically" : p && staff() ? `Automatic backups of ${p.owner}` : "Automatic backups", label: "Save schedule", text: all ? "Every account with a website or database is backed up, one after the other." : null, fields: [...owner,
      { name: "every", label: "How often", type: "select", value: v0.every, options: OFTEN },
      !all && { name: "kind", label: "What to back up", type: "select", value: v0.kind || "all", options: WHAT },
      { name: "week", label: "Day of the week", type: "select", value: String(v0.every === "week" ? v0.day : 0), options: WEEK.map((d, i) => [String(i), d]), show: (v) => v.every === "week" },
      { name: "month", label: "Day of the month", type: "number", min: 1, max: 28, value: v0.every === "month" ? v0.day : 1, show: (v) => v.every === "month" },
      { name: "at", label: "Time", type: "time", value: v0.at, required: true, hint: `In your time zone, ${zoneName()}.` },
      { name: "keep", label: all ? "Backups to keep per account" : "Backups to keep", type: "number", min: 1, max: all ? 1000 : x.most, value: all ? x.most : Math.min(p?.keep || x.most, x.most), required: true, hint: "When there are more, the oldest is deleted. Complete and database backups are counted on their own." }].filter(Boolean),
      submit: ({ week, month, ...v }) => put("/backups/schedule", { ...v, zone: -new Date().getTimezoneOffset(), all: !!all, user_id: p?.user_id || Number(v.user_id) || undefined, day: v.every === "week" ? Number(week) : v.every === "month" ? Number(month) : 1 }) })) { toast("Schedule saved"); refresh(); }
  };
  const off = async (p, all) => { if (await confirmDo("Turn off automatic backups?", "Backups that exist already are kept.", "Turn off", () => put("/backups/schedule", { all: !!all, user_id: p?.user_id, every: "" }), "Automatic backups are off")) refresh(); };
  const next = (p) => when(new Date(p.next * 1000).toISOString().slice(0, 19).replace("T", " "));
  const line = (title, p, all, can, none) => h("div", { class: "autoline" }, h("span", { class: "flag" + (p ? " good" : "") }, icon("clock")), h("div", null, h("b", null, title), h("div", { class: "muted" }, p ? t(often(p)) : t(none), p && p.kind && p.kind !== "all" && [" ", tag(...SORT[p.kind])]), p && h("div", { class: "small muted" }, t(`Next backup: ${next(p)}`), " · ", t(`${p.keep || x.most} are kept`)), p?.status === "failed" && h("div", { class: "small wrong" }, t("The last one failed: "), t(p.note))),
    can && h("div", { class: "row" }, p && btn("Turn off", () => off(p, all), { class: "quiet" }), btn(p ? "Change" : "Set a schedule", () => ask(p, all), { class: p ? "" : "main", icon: "clock" })));
  return h("section", { class: "panel" }, h("header", null, h("h2", null, t("Automatic backups")), staff() && btn("Schedule for an account", () => ask(), { icon: "plus" })), h("div", { class: "autolines" },
    admin ? line(t("All accounts"), x.server, true, true, "Off. Turn this on so that nobody loses data.") : x.server && line(t("By your hosting provider"), x.server, true, false),
    !staff() && line(t("My schedule"), mine, false, true, "Off. Choose a time and your files and databases are saved by themselves."),
    staff() && x.accounts.map((p) => line(p.owner, p, false, true))));
}
page("backups", async () => {
  const [rows, drive, plan] = await Promise.all([get("/backups"), cloudCopies(), get("/backups/schedule")]);
  if (rows.some((b) => b.status === "running")) every(2500, refresh);
  const add = async (kind) => {
    const owner = await ownerField("Account to back up"), dbs = staff() ? [] : (await get("/databases").catch(() => ({ databases: [] }))).databases;
    if (await dialog({ title: "Create backup", label: "Create backup", fields: [...owner, { name: "kind", label: "What to back up", type: "select", value: kind, options: WHAT, hint: "An SQL backup is small and quick. It holds one .sql file for each database." },
      dbs.length > 1 && { name: "database", label: "Databases", type: "select", options: [["", "All databases"], ...dbs.map((d) => [d.name, d.name])], show: (v) => v.kind === "sql" }].filter(Boolean),
      submit: (v) => post("/backups", { ...v, database: v.kind === "sql" ? v.database : "" }) })) { toast("Backup started"); refresh(); }
  };
  const st = { ready: ["Ready", "good"], running: ["Running", ""], failed: ["Failed", "bad"] };
  return [head("Backups", "Save all files and databases of an account, or only its databases. Old backups are removed automatically. Mail is not included.", btn("Import .zip", async () => importBackup(await ownerField("Account to import into")), { icon: "up" }), btn("Back up SQL", () => add("sql"), { icon: "db" }), btn("Create backup", () => add("all"), { class: "main", icon: "plus" })),
    autoBackups(plan),
    listPanel("All backups", rows, [
      { label: "Created", cell: (b) => h("span", { class: "name nowrap" }, when(b.created_at)) }, ...own(), { label: "Content", cell: (b) => tag(...(SORT[b.kind] || SORT.all)) }, { label: "Size", num: 1, cell: (b) => (b.size ? size(b.size) : "") }, { label: "Status", cell: (b) => tag(...st[b.status]) }, { label: "Note", cell: (b) => t(b.note) },
      { acts: 1, cell: (b) => [b.status === "ready" && [h("a", { class: "btn quiet", href: `/api/backups/${b.id}/download`, title: t("Download"), "aria-label": t(`Download ${b.file}`) }, icon("down")), b.kind === "import" ? btn("Import", () => placeImport(b.id), { class: "quiet" }) : [b.kind !== "sql" ? btn("Choose files", () => browseBackup(b), { class: "quiet" }) : btn("Choose databases", () => browseBackup(b), { class: "quiet" }), btn("Restore all", async () => { const r = await dialog({ title: "Restore this backup?", text: `${t(b.kind === "sql" ? "Databases" : b.kind === "files" ? "Files" : "Files and databases")} of ${b.owner} go back to ${when(b.created_at)}. Newer versions of the same files and tables are overwritten.`, label: "Restore backup", danger: true, submit: () => post(`/backups/${b.id}/restore`) }); if (r) toast(r.message, /failed/.test(r.message)); }, { class: "quiet" })]], b.status !== "running" && quiet(`Delete ${b.file}`, "trash", async () => { if (await confirmDo("Delete this backup?", b.file, "Delete backup", () => del(`/backups/${b.id}`), "Backup deleted")) refresh(); }, 1)] },
    ], { title: "No backups yet", text: "Create one now, or set a schedule above." }, { find: (b) => b.file }),
    drive];
});
