import { state, h, t, icon, get, post, put, del, upload, size, count, limit, when, siteUrl, toast, act, btn, quiet, tag, statusTag, dialog, confirmDo, formPanel, table, listPanel, panel, head, facts, staff, ownerCol, days, barChart, page, widget, wlist, letter, hueOf, every, go, refresh, beforeLeaving, values, popup, parts, cells, copyText, listRow, quietList, face, stamp, clock, dayOf, moveTo } from "./core.js";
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
const more = (label, list) => btn(label, (e) => popup(e, list), { icon: "dots", iconOnly: true, class: "quiet" });
page("email", async (tab = "") => {
  const [x, doms] = await Promise.all([get("/mailboxes"), mainDomains()]), s = state.me.server, none = !doms.length;
  const dom = { name: "domain_id", label: "Domain", type: "select", options: doms.map((d) => [d.id, d.name]) };
  const addBox = async () => { if (await dialog({ title: "Create mailbox", label: "Create mailbox", fields: [{ name: "local", label: "Name before the @", required: true, placeholder: "info" }, dom, { name: "password", label: "Password", type: "password", required: true }, { name: "quota_mb", label: "Mailbox size (MB)", type: "number", min: 1, max: 102400, value: 250 }], submit: (v) => post("/mailboxes", v) })) { toast("Mailbox created"); refresh(); } };
  const addFwd = async () => { if (await dialog({ title: "Add forwarder", label: "Add forwarder", fields: [{ name: "local", label: "Name before the @", required: true, placeholder: "sales" }, dom, { name: "dest", label: "Forward to", required: true, placeholder: "someone@example.com" }], submit: (v) => post("/aliases", v) })) { toast("Forwarder added"); refresh(); } };
  const edit = async (m) => { if (await dialog({ title: `${m.local}@${m.domain}`, fields: [{ name: "password", label: "New password", type: "password", hint: "Leave empty to keep the current one." }, { name: "quota_mb", label: "Mailbox size (MB)", type: "number", min: 1, max: 102400, value: m.quota_mb }], submit: (v) => put(`/mailboxes/${m.id}`, v) })) { toast("Mailbox updated"); refresh(); } };
  const removeBox = async (m) => { if (await confirmDo(`Delete ${m.local}@${m.domain}?`, "All mail in this mailbox is deleted for good.", "Delete mailbox", () => del(`/mailboxes/${m.id}`), "Mailbox deleted")) refresh(); };
  const removeFwd = async (a) => { if (await confirmDo("Delete this forwarder?", `${a.local}@${a.domain}`, "Delete", () => del(`/aliases/${a.id}`), "Forwarder deleted")) refresh(); };
  const SHEETS = {
    "": () => quietList(x.mailboxes, (m) => {
      const a = `${m.local}@${m.domain}`, max = m.quota_mb * 1048576, pct = Math.min(100, (m.used * 100) / max);
      return listRow({ href: `#/mail/${m.id}`, face: letter(a), name: a, sub: staff() && m.owner,
        mid: h("div", { class: "quota" }, h("span", { class: "small muted num" }, t(`${size(m.used)} of ${size(max)}`)), h("div", { class: "bar" }, h("i", { class: pct >= 90 ? "high" : "", style: `width:${pct}%` }))),
        state: m.unread ? h("span", { class: "cond busy" }, t(`${count(m.unread)} unread`)) : h("span", { class: "muted" }, t("Nothing unread")),
        acts: more(`More for ${a}`, [["Open", "mail", () => go(`mail/${m.id}`)], s.webmail && ["Open in Roundcube", "link", () => roundcube(m.id)], ["Password and size", "key", () => edit(m)], 0, ["Delete", "trash", () => removeBox(m), { danger: true }]]) });
    }, { find: (m) => `${m.local}@${m.domain} ${m.owner}`, empty: ["mail", "No mailboxes yet", none ? "Add a domain first, then create its mailboxes." : "Create an address such as info@example.com.", none ? h("a", { class: "btn main", href: "#/sites/new" }, icon("plus"), t("Add website")) : btn("Create mailbox", addBox, { class: "main", icon: "plus" })] }),
    forwarders: () => quietList(x.aliases, (a) => listRow({ face: face("send"), name: `${a.local}@${a.domain}`, sub: staff() && a.owner, mid: [h("div", { class: "small muted" }, t("Forwards to")), h("div", { class: "oneline", title: a.dest }, a.dest)],
      acts: quiet(`Delete forwarder ${a.local}@${a.domain}`, "trash", () => removeFwd(a)) }),
    { find: (a) => `${a.local}@${a.domain} ${a.dest}`, empty: ["send", "No forwarders", "Pass mail for one address on to another.", btn("Add forwarder", addFwd, { class: "main", icon: "plus", disabled: none })] }),
    setup: () => [
      panel("Outlook, Thunderbird and phones", [cells([["Username", t("The full email address"), 1], ["Server", doms.length === 1 ? doms[0].name : t("The domain of the address"), doms.length !== 1], ["Incoming (IMAP)", `${s.imaps_port} · SSL/TLS`, 1], ["Outgoing (SMTP)", `${s.smtps_port} · SSL/TLS`, 1], ["Incoming (POP3)", `${s.pop3s_port} · SSL/TLS`, 1], ["Or outgoing", `${s.submission_port} · STARTTLS`, 1]]),
        h("p", { class: "muted small after" }, t("IMAP keeps mail on the server, so every device shows the same. The domain needs a certificate from Let's Encrypt, otherwise mail programs show a warning."))]),
      !none && mailRecords(doms)],
  };
  if (!SHEETS[tab]) tab = "";
  return [
    head("Email", "Open a mailbox here, or add it to Outlook or a phone.", tab === "forwarders" ? x.aliases.length > 0 && btn("Add forwarder", addFwd, { class: "main", icon: "plus" }) : tab === "" && x.mailboxes.length > 0 && btn("Create mailbox", addBox, { class: "main", icon: "plus" })),
    s.mail_way === "off" && h("div", { class: "note warn" }, state.me.user.role === "admin" ? [t("Mail to other servers cannot be sent yet. Mail between addresses on this server already works."), " ", link("#/mail-server", t("Set up sending"))] : t("Mail can be received and sent between addresses on this server. Sending to other servers is not set up yet.")),
    parts("Email", "email", tab, [["", "Mailboxes", "mail", x.mailboxes.length], ["forwarders", "Forwarders", "send", x.aliases.length], ["setup", "Setup", "gear"]]),
    SHEETS[tab]()];
});
/** Do the public DNS records let other servers trust mail from this domain? */
let checked = 0;
function mailRecords(doms) {
  const WHAT = { mx: ["Mail exchanger (MX)", "Tells other servers where to deliver mail for this domain."], a: ["Mail server address", "Points the mail server name at this server."], spf: ["SPF", "Lists the servers allowed to send mail for this domain."], dkim: ["DKIM", "A signature that proves mail really came from this domain."], dmarc: ["DMARC", "Tells receivers what to do with mail that fails SPF and DKIM."] };
  const out = h("div", { class: "mcheck" });
  const look = async (id) => {
    checked = id;
    out.replaceChildren(h("div", { class: "empty" }, t("Checking public DNS...")));
    let l;
    try {
      const r = await get(`/domains/${id}/mail-check`);
      l = [h("p", { class: "muted small" }, t(r.items.every((i) => i.ok) ? "Everything is in place. Mail from this domain should reach inboxes." : r.zone_here ? "Records marked as missing are already in this panel's DNS. If the domain uses other name servers, add them there. Changes can take a few hours to show." : "Add the missing records at the company that runs the DNS of this domain.")),
        ...r.items.map((i) => h("div", { class: "mitem" + (i.ok ? " ok" : "") }, h("div", { class: "mi-h" }, i.ok ? tag("Found", "good") : tag("Missing", "warn"), h("b", null, t(WHAT[i.key][0])), h("span", { class: "muted small" }, t(WHAT[i.key][1]))),
          !i.ok && facts([["Type", i.type], ["Name", i.name], ["Value", h("div", { class: "copyrow" }, h("code", { class: "wrap" }, i.want), quiet("Copy", "copy", () => copyText(i.want)))], i.found.length && ["Now", i.found.join(" | ")]].filter(Boolean))))];
    } catch (e) { l = [h("div", { class: "note warn" }, t(e.message))]; }
    if (checked === id) out.replaceChildren(...l);
  };
  const first = doms.find((d) => d.id === checked) || doms[0];
  look(first.id);
  return panel("Mail records", [h("p", { class: "muted", style: "margin-bottom:.8rem" }, t("Without these, Gmail and Outlook may reject mail or put it in spam.")), out],
    doms.length > 1 ? h("select", { class: "short", "aria-label": t("Domain"), onchange: (e) => look(Number(e.target.value)) }, doms.map((x) => h("option", { value: x.id, selected: x.id === first.id }, x.name))) : h("span", { class: "muted" }, first.name));
}
const FOLDERS = { inbox: "Inbox", sent: "Sent", trash: "Trash", drafts: "Drafts", junk: "Junk" }, FICON = { inbox: "inbox", sent: "send", trash: "trash", drafts: "edit", junk: "warn" };
const mailView = { q: "", only: "", shown: 50, top: 0 };
/** Open Roundcube for a mailbox in a new tab. */
async function roundcube(id) {
  const w = window.open("", "_blank"), r = await act(() => post(`/mailboxes/${id}/webmail`));
  if (!r) return w?.close();
  const url = `${r.tls ? "https:" : "http:"}//${location.hostname}:${r.port}${r.path}`;
  if (w) { w.opener = null; w.location.replace(url); } else location.href = url;
}
const fileData = (f) => new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(String(r.result).split(",")[1] || ""); r.onerror = no; r.readAsDataURL(f); });
/** "Anna <anna@b.c>" as [Anna, anna@b.c]. */
const person = (s = "") => { const m = /^\s*"?([^"<]*?)"?\s*<([^>]+)>\s*$/.exec(s); return m ? [m[1] || m[2], m[2]] : [s, s]; };
/** Today the time, before that the day. */
const brief = (s) => { const at = stamp(s), d = new Date(at * 1000); return dayOf(at) === t("Today") ? clock(at) : d.toLocaleDateString(document.documentElement.lang || "en", { day: "numeric", month: "short", year: d.getFullYear() === new Date().getFullYear() ? undefined : "2-digit" }); };
const quote = (d) => `\n\n${t(`On ${when(d.date)}, ${d.from} wrote:`)}\n${(d.text || "").split("\n").map((l) => "> " + l).join("\n")}`;
page("mail", async (id, folder = "inbox", msg) => {
  const v = mailView;
  if (v.box !== id + "/" + folder) Object.assign(v, { box: id + "/" + folder, q: "", only: "", shown: 50, top: 0 });
  const qs = new URLSearchParams({ folder, q: v.q, limit: v.shown, ...(v.only ? { [v.only]: 1 } : {}) });
  const x = await get(`/mailboxes/${id}/messages?${qs}`), view = h("article", { class: "mview" });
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
  const here = `#/mail/${id}/${encodeURIComponent(folder)}`, narrow = () => matchMedia("(max-width: 800px)").matches;
  /** Close the message and draw the list again. */
  const shut = () => { moveTo(here, true); return refresh(); };
  const blank = () => view.replaceChildren(h("div", { class: "mnone" }, face("mail"), h("p", { class: "muted" }, t("Choose a message to read it."))));
  const open = async (mid, again) => {
    if (!again) moveTo(`${here}/${mid}`, !narrow());
    list.querySelectorAll(".mrow").forEach((r) => r.classList.toggle("on", r.dataset.id === String(mid)));
    shell.classList.add("reading");
    let d;
    try { d = await get(`/messages/${mid}`); } catch (e) { toast(e.message, true); moveTo(here, true); shell.classList.remove("reading"); return blank(); }
    const b = list.querySelector(`.mrow.unread[data-id="${Number(mid)}"]`);
    if (b) {
      b.classList.remove("unread");
      const left = shell.querySelector(".mfolders [aria-current] .tabn");
      if (left) { const n = Number(left.textContent.replace(/\D/g, "")) - 1; n > 0 ? (left.textContent = count(n)) : left.remove(); }
    }
    const [name, addr] = person(d.from), subj = (p) => (new RegExp(`^${p}:`, "i").test(d.subject) ? d.subject : `${p}: ${d.subject || ""}`);
    const others = [...String(d.to).split(/,\s*/), ...d.cc].filter((a) => a && a.toLowerCase() !== x.address.toLowerCase());
    const star = quiet(d.flagged ? "Remove star" : "Star", "star", async () => { if (await act(() => put(`/messages/${mid}`, { flagged: !d.flagged }))) refresh(); });
    if (d.flagged) star.classList.add("on");
    const bin = async () => {
      if (!trash && !drafts) return (await act(() => del(`/messages/${mid}`), "Message moved to the trash")) && shut();
      if (await confirmDo("Delete this message?", "It cannot be brought back.", "Delete message", () => del(`/messages/${mid}`), "Message deleted")) shut();
    };
    const move = async (to) => { if (await act(() => put(`/messages/${mid}`, { folder: to }), "Message moved")) shut(); };
    view.replaceChildren(
      h("div", { class: "mtools" }, h("a", { class: "btn quiet mback", href: here, "aria-label": t("Back to the list"), title: t("Back to the list") }, icon("back")),
        drafts ? btn("Edit draft", () => compose({ title: "Edit draft", to: d.to, cc: d.cc.join(", "), bcc: d.bcc.join(", "), subject: d.subject, text: d.text, draft_id: d.id }), { class: "main", icon: "edit" })
          : [btn("Reply", () => compose({ title: "Reply", to: d.reply_to[0] || addr, subject: subj("Re"), text: quote(d), reply: d.id }), { icon: "reply" }),
            btn("Forward", () => compose({ title: "Forward", subject: subj("Fwd"), text: `\n\n${t("---------- Forwarded message ----------")}\n${t("From")}: ${d.from}\n${t("Date")}: ${when(d.date)}\n${t("Subject")}: ${d.subject}\n${t("To")}: ${d.to}\n\n${d.text}` }), { icon: "send" })],
        h("span", { class: "gap" }), star, quiet(trash || drafts ? "Delete for good" : "Delete", "trash", bin),
        more("More", [!drafts && !sent && others.length > 0 && ["Reply all", "reply", () => compose({ title: "Reply all", to: d.reply_to[0] || addr, cc: others.join(", "), subject: subj("Re"), text: quote(d), reply: d.id })],
          ["Mark as unread", "mail", async () => { if (await act(() => put(`/messages/${mid}`, { seen: false }))) shut(); }], 0,
          ...x.folders.filter((f) => String(f.id) !== String(x.folder)).map((f) => [t(`Move to ${label(f)}`), FICON[f.name.toLowerCase()] || "folder", () => move(f.id)])])),
      h("div", { class: "mpaper" }, h("h2", null, d.subject || t("(no subject)")),
        h("div", { class: "mperson" }, letter(name), h("div", null, h("b", null, name), name !== addr && h("span", { class: "muted small" }, " ", addr),
          h("div", { class: "small muted" }, t("To"), " ", d.to || t("(nobody yet)"), d.cc.length > 0 && [" · ", t("Cc"), " ", d.cc.join(", ")], d.bcc.length > 0 && [" · ", t("Bcc"), " ", d.bcc.join(", ")])), h("time", { class: "small muted" }, when(d.date))),
        d.attachments.length > 0 && h("div", { class: "attl" }, d.attachments.map((a, i) => h("a", { class: "attc", href: `/api/messages/${mid}/attachment/${i}` }, icon("clip"), h("span", null, a.name), h("span", { class: "muted" }, size(a.size))))),
        // sandboxed without scripts or same-origin access; remote pictures are blocked by the panel's CSP
        d.html ? h("iframe", { sandbox: "", title: t("Message"), srcdoc: d.html }) : h("div", { class: "text" }, d.text)));
    if (narrow() && !again) scrollTo(0, 0);
  };
  const row = (m) => {
    const [name] = sent || drafts ? [m.rcpt || t("(nobody yet)")] : person(m.sender);
    return h("div", { class: "mrow" + (m.seen ? "" : " unread"), "data-id": m.id },
      h("button", { type: "button", class: "mopen", onclick: () => open(m.id) }, letter(name), h("span", { class: "mtext" },
        h("span", { class: "mtop" }, h("span", { class: "mname oneline" }, name), h("time", { class: "small muted", title: when(m.created_at) }, brief(m.created_at))),
        h("span", { class: "msub oneline" }, !m.seen && h("span", { class: "sr" }, t("Unread"), " "), m.answered ? h("span", { class: "muted", title: t("Replied") }, "↩ ") : null, m.subject || t("(no subject)")))),
      h("button", { type: "button", class: "mstar" + (m.flagged ? " on" : ""), "aria-label": t(m.flagged ? "Remove star" : "Star"), "aria-pressed": String(!!m.flagged), onclick: async () => { if (await act(() => put(`/messages/${m.id}`, { flagged: !m.flagged }))) refresh(); } }, icon("star")));
  };
  const list = h("div", { class: "mrows", onscroll: () => { v.top = list.scrollTop; } }, x.messages.length ? [x.messages.map(row), x.total > x.messages.length && h("div", { class: "more" }, btn(`Show more (${x.total - x.messages.length} left)`, () => { v.shown += 50; refresh(); }, { class: "quiet" }))]
    : h("div", { class: "mnone" }, face(v.q || v.only ? "search" : "inbox"), h("p", { class: "muted" }, t(v.q || v.only ? "Nothing matches." : "No mail in this folder."))));
  let timer;
  const search = async (e) => {
    v.q = e.target.value.trim(); v.shown = 50; v.top = 0;
    await refresh();
    const i = document.querySelector(".mbar input"); // the page was drawn again: keep typing where it was
    if (i) { i.focus(); i.setSelectionRange(i.value.length, i.value.length); }
  };
  const find = h("label", { class: "find" }, h("span", { class: "sr" }, t("Search mail")), h("input", { type: "search", placeholder: t("Search mail"), value: v.q, oninput: (e) => { clearTimeout(timer); timer = setTimeout(() => search(e), 350); } }));
  const only = h("div", { class: "seg", role: "group", "aria-label": t("Show") }, [["", "All"], ["unread", "Unread"], ["flagged", "Starred"]].map(([k, l]) => h("button", { type: "button", "aria-pressed": String(v.only === k), onclick: () => { v.only = k; v.shown = 50; v.top = 0; refresh(); } }, t(l))));
  const unread = x.folders.find((f) => String(f.id) === String(x.folder))?.unread || 0;
  const shell = h("section", { class: "panel mailbox" },
    h("div", { class: "mside" }, btn("New message", () => compose(), { class: "main", icon: "edit" }),
      h("nav", { class: "mfolders", "aria-label": t("Mail folder") }, x.folders.map((f) => h("a", { href: `#/mail/${id}/${encodeURIComponent(f.id)}`, "aria-current": String(f.id) === String(x.folder) ? "page" : null }, icon(FICON[f.name.toLowerCase()] || "folder"), h("span", null, label(f)), f.unread > 0 && h("b", { class: "tabn num" }, count(f.unread)))))),
    h("div", { class: "mlist" }, h("div", { class: "mbar" }, find, h("div", { class: "mshow" }, only, unread > 0 && quiet("Mark all as read", "check", () => act(() => post(`/mailboxes/${id}/read`, { folder: x.folder }), "All marked as read", refresh)))), list),
    view);
  blank();
  if (msg) await open(msg, true);
  requestAnimationFrame(() => { list.scrollTop = v.top; });
  return [back("#/email", "Email"), head(x.address, null, state.me.server.webmail && btn("Open in Roundcube", () => roundcube(id), { icon: "link" }), quiet("Reload", "redo", refresh)), shell];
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
  const pick = h("select", { class: "short", "aria-label": t("Domain"), onchange: (e) => go(`dns/${e.target.value}`) }, doms.map((d) => h("option", { value: d.id }, d.name)));
  pick.value = cur.id;
  const ORDER = ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA"], rows = [...z.records].sort((a, b) => ORDER.indexOf(a.type) - ORDER.indexOf(b.type) || (b.name === "@") - (a.name === "@") || a.name.localeCompare(b.name));
  const kinds = ORDER.filter((k) => rows.some((r) => r.type === k)), v = zoneView;
  if (v.id !== cur.id) Object.assign(v, { id: cur.id, type: "", q: "" });
  if (!kinds.includes(v.type)) v.type = "";
  const reset = async () => { if (await confirmDo("Restore the default records?", "Every record in this zone is replaced, including the ones you added.", "Replace all records", () => post(`/domains/${cur.id}/dns/reset`), "Default records restored")) refresh(); };
  const remove = async (r) => { if (await confirmDo(`Delete this ${r.type} record?`, `${r.name}: ${r.value}`, "Delete record", () => del(`/dns/${r.id}`), "Record deleted")) refresh(); };
  const life = (s) => (s % 86400 === 0 ? `${s / 86400} d` : s % 3600 === 0 ? `${s / 3600} h` : s % 60 === 0 ? `${s / 60} min` : `${s} s`);
  const body = h("div"), types = h("div", { class: "toggles", role: "group", "aria-label": t("Type") });
  const draw = () => {
    types.replaceChildren(...["", ...kinds].map((k) => h("button", { type: "button", class: "toggle", "aria-pressed": String(v.type === k), onclick: () => { v.type = k; draw(); } }, k || t("All"))));
    const l = rows.filter((r) => (!v.type || r.type === v.type) && `${r.name} ${r.type} ${r.value}`.toLowerCase().includes(v.q.toLowerCase()));
    body.replaceChildren(...(l.length ? l.map((r) => h("div", { class: "drow", onclick: (e) => e.target.closest("button") || String(getSelection()) || edit(r) },
      h("span", { class: "dtype" }, r.type),
      h("div", { class: "dname" }, h("b", null, r.name === "@" ? z.domain : r.name), r.name !== "@" && h("span", { class: "muted" }, "." + z.domain)),
      h("div", { class: "dvalue" }, (r.type === "MX" || r.type === "SRV") && h("span", { class: "tag plain", title: t("Priority") }, r.prio), h("code", { title: r.value }, r.value)),
      h("span", { class: "dttl small muted num", title: t("TTL (seconds)") + ": " + r.ttl }, t(life(r.ttl))),
      h("div", { class: "lacts" }, quiet("Copy value", "copy", () => copyText(r.value)), more(`More for ${r.type} ${r.name}`, [["Edit", "edit", () => edit(r)], 0, ["Delete", "trash", () => remove(r), { danger: true }]]))))
      : [h("div", { class: "empty" }, h("b", null, t(rows.length ? "Nothing matches" : "This zone is empty")), t(rows.length ? "Try a shorter search." : "Restore the defaults or add records one by one."))]));
  };
  draw();
  return [
    head("DNS", "Where the names of your domain point to.", doms.length > 1 && pick, btn("Add record", () => edit(), { class: "main", icon: "plus" })),
    h("section", { class: "panel nsbar" }, h("div", { class: "setwhat" }, h("b", null, t("Name servers")), h("p", { class: "small muted" }, t(s.ns1 ? "Enter these at the company where you bought the domain." : "The name servers of this server are not configured yet."))), s.ns1 && cells([["First", s.ns1], s.ns2 && ["Second", s.ns2]])),
    h("section", { class: "panel nbox" }, h("div", { class: "ntools" }, types, h("div", { class: "row" },
      rows.length > 6 && h("label", { class: "find" }, h("span", { class: "sr" }, t("Search")), h("input", { type: "search", placeholder: t("Search"), value: v.q, oninput: (e) => { v.q = e.target.value.trim(); draw(); } })),
      more("More", [["Restore defaults", "undo", reset]]))), body),
  ];
});
const zoneView = { id: 0, type: "", q: "" };

// ---- FTP ----
page("ftp", async () => {
  const rows = await get("/ftp"), s = state.me.server;
  const edit = async (f) => {
    const owner = f ? [] : await ownerField();
    if (await dialog({ title: f ? f.username : "Create FTP account", label: f ? "Save" : "Create account", fields: [...owner, !f && { name: "username", label: "Username", prefix: staff() ? "account_" : `${state.me.user.username}_`, required: true },
      { name: "password", label: f ? "New password" : "Password", type: "password", required: !f, hint: f ? "Leave empty to keep the current one." : null }, { name: "path", label: "Folder", value: f?.path ?? "", placeholder: "domains/example.com/public_html", hint: "The account cannot leave this folder. Leave empty for all files." }].filter(Boolean), submit: (v) => (f ? put(`/ftp/${f.id}`, v) : post("/ftp", v)) })) { toast(f ? "FTP account updated" : "FTP account created"); refresh(); }
  };
  const remove = async (f) => { if (await confirmDo(`Delete ${f.username}?`, "The files stay in place. Only this login is removed.", "Delete account", () => del(`/ftp/${f.id}`), "FTP account deleted")) refresh(); };
  return [head("FTP accounts", "Upload and manage the files of your websites with an FTP program.", rows.length > 0 && btn("Create account", () => edit(), { class: "main", icon: "plus" })),
    h("section", { class: "panel nsbar" }, h("div", { class: "setwhat" }, h("b", null, t("Connection details")), h("p", { class: "small muted" }, t("Enter these in your FTP program, such as FileZilla."))), cells([["Server", s.ip || location.hostname], ["Port", s.ftp_port], ["Encryption", t("Explicit FTP over TLS"), 1]])),
    quietList(rows, (f) => listRow({ open: () => edit(f), face: face("ftp"), name: f.username, sub: staff() && f.owner, mid: [h("div", { class: "small muted" }, t("Folder")), h("div", { class: "oneline", title: "/" + f.path }, f.path ? "/" + f.path : t("All files of the account"))],
      acts: [quiet("Copy username", "copy", () => copyText(f.username)), more(`More for ${f.username}`, [["Password and folder", "key", () => edit(f)], 0, ["Delete", "trash", () => remove(f), { danger: true }]])] }),
    { find: (f) => f.username + " " + f.path, empty: ["ftp", "No FTP accounts yet", "Create one to upload files with a program such as FileZilla.", btn("Create account", () => edit(), { class: "main", icon: "plus" })] })];
});

// ---- Backups ----
const WEEK = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"], OFTEN = [["6h", "Every 6 hours"], ["12h", "Every 12 hours"], ["day", "Every day"], ["week", "Every week"], ["month", "Every month"]];
const zoneName = () => { const m = -new Date().getTimezoneOffset(), p = (n) => String(n).padStart(2, "0"); return `UTC${m < 0 ? "-" : "+"}${p(Math.floor(Math.abs(m) / 60))}:${p(Math.abs(m) % 60)}`; };
/** A schedule as a sentence. */
const often = (p) => ({ "6h": `Every 6 hours, from ${p.at}`, "12h": `Every 12 hours, from ${p.at}`, day: `Every day at ${p.at}`, week: `Every ${WEEK[p.day]} at ${p.at}`, month: `Day ${p.day} of every month at ${p.at}` })[p.every];
const WHAT = [["all", "Files and databases"], ["sql", "Databases only (SQL)"], ["files", "Files only"]];
const SORT = { all: ["Complete", ""], sql: ["SQL", "good"], files: ["Files", "plain"], import: ["Imported", "warn"] };
/** Only the schedule of the whole server, for the settings. */
export const serverBackups = (x) => autoBackups(x, true);
/** Automatic backups: the schedule of the server, and those of the accounts. */
function autoBackups(x, only) {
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
  return h("section", { class: "panel" }, h("header", null, h("h2", null, t("Automatic backups")), staff() && !only && btn("Schedule for an account", () => ask(), { icon: "plus" })), h("div", { class: "autolines" },
    admin ? line(t("All accounts"), x.server, true, true, "Off. Turn this on so that nobody loses data.") : x.server && line(t("By your hosting provider"), x.server, true, false),
    !only && !staff() && line(t("My schedule"), mine, false, true, "Off. Choose a time and your files and databases are saved by themselves."),
    !only && staff() && x.accounts.map((p) => line(p.owner, p, false, true))));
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
  return [head("Backups", "Save all files and databases of an account, or only its databases. Old backups are removed automatically. Mail is not included.", h("a", { class: "btn", href: "#/import" }, icon("down"), t("Move from another panel")), btn("Import .zip", async () => importBackup(await ownerField("Account to import into")), { icon: "up" }), btn("Back up SQL", () => add("sql"), { icon: "db" }), btn("Create backup", () => add("all"), { class: "main", icon: "plus" })),
    autoBackups(plan),
    listPanel("All backups", rows, [
      { label: "Created", cell: (b) => h("span", { class: "name nowrap" }, when(b.created_at)) }, ...own(), { label: "Content", cell: (b) => tag(...(SORT[b.kind] || SORT.all)) }, { label: "Size", num: 1, cell: (b) => (b.size ? size(b.size) : "") }, { label: "Status", cell: (b) => tag(...st[b.status]) }, { label: "Note", cell: (b) => t(b.note) },
      { acts: 1, cell: (b) => [b.status === "ready" && [h("a", { class: "btn quiet", href: `/api/backups/${b.id}/download`, title: t("Download"), "aria-label": t(`Download ${b.file}`) }, icon("down")), b.kind === "import" ? btn("Import", () => placeImport(b.id), { class: "quiet" }) : [b.kind !== "sql" ? btn("Choose files", () => browseBackup(b), { class: "quiet" }) : btn("Choose databases", () => browseBackup(b), { class: "quiet" }), btn("Restore all", async () => { const r = await dialog({ title: "Restore this backup?", text: `${t(b.kind === "sql" ? "Databases" : b.kind === "files" ? "Files" : "Files and databases")} of ${b.owner} go back to ${when(b.created_at)}. Newer versions of the same files and tables are overwritten.`, label: "Restore backup", danger: true, submit: () => post(`/backups/${b.id}/restore`) }); if (r) toast(r.message, /failed/.test(r.message)); }, { class: "quiet" })]], b.status !== "running" && quiet(`Delete ${b.file}`, "trash", async () => { if (await confirmDo("Delete this backup?", b.file, "Delete backup", () => del(`/backups/${b.id}`), "Backup deleted")) refresh(); }, 1)] },
    ], { title: "No backups yet", text: "Create one now, or set a schedule above." }, { find: (b) => b.file }),
    drive];
});
