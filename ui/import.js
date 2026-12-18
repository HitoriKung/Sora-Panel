// Moving in from Plesk or DirectAdmin: upload a backup, choose what comes along, follow the import and read the result.
import { state, h, t, icon, get, post, del, upload, size, count, when, toast, act, btn, quiet, tag, dialog, confirmDo, listPanel, panel, head, staff, page, every, go, refresh, field } from "./core.js";

const ST = { reading: ["Being read", ""], ready: ["Ready to import", "good"], running: ["Running", ""], done: ["Imported", "good"], failed: ["Failed", "bad"] };
const bar = (j) => h("div", { class: "moving" }, h("div", { class: "bar" }, h("i", { style: `width:${j?.pct || 0}%` })), h("div", { class: "small muted" }, t(j?.msg || "Waiting")));

async function bring() {
  const file = h("input", { type: "file", id: "movefile", accept: ".tar,.gz,.tgz,.zst,.tzst,.xml" }), said = h("p", { class: "hint", "aria-live": "polite" });
  const r = await dialog({ title: "Upload a backup", label: "Upload file", body: [h("div", { class: "field" }, h("label", { for: "movefile" }, t("Backup file")), file, h("p", { class: "hint" }, t("One .tar, .tar.gz or .tar.zst file, as DirectAdmin or Plesk made it. Do not unpack it.")), said)],
    fields: [{ name: "path", label: "Or a file that is already in your files", placeholder: "backup.tar.gz", hint: "Better for backups over 1 GB: bring the file by FTP and write its path here." }],
    submit: async (v) => {
      if (v.path.trim()) return post("/moves/file", { path: v.path.trim().replace(/^\/+/, "") });
      const f = file.files[0];
      if (!f) throw new Error("Choose a backup file");
      return upload("/moves", [f], (n) => { said.textContent = n < 100 ? t(`${n}% uploaded`) : t("Looking into the file"); });
    } });
  if (r) go(`import/${r.id}`);
}
const how = () => h("div", { class: "howto" }, [
  ["DirectAdmin", "Administrators and resellers find it under Create/Restore Backups, customers under Create/Restore Backups in their own account. Choose everything and download the .tar.gz or .tar.zst file."],
  ["Plesk", "Open Tools & Settings, then Backup Manager, or Backup & Restore of one subscription. Make a full backup without a password, then download it."],
].map(([n, x]) => h("div", null, h("b", null, n), h("p", { class: "muted" }, t(x)))));

page("import", async (id) => {
  if (id) return one(id);
  const { moves, days } = await get("/moves");
  if (moves.some((m) => m.job?.state === "running")) every(2000, refresh);
  return [h("a", { class: "back", href: "#/backups" }, icon("back"), t("Backups")),
    head("Move from Plesk or DirectAdmin", staff() ? "Bring whole accounts with their websites, databases, email and DNS from another panel." : "Bring your websites, databases, email and DNS from another panel into this account.", btn("Upload a backup", bring, { class: "main", icon: "up" })),
    listPanel("Uploaded backups", moves, [
      { label: "File", cell: (m) => h("a", { class: "name", href: `#/import/${m.id}` }, m.name) }, { label: "Size", num: 1, cell: (m) => size(m.size) }, { label: "Uploaded", cell: (m) => when(m.created_at) },
      { label: "Status", cell: (m) => (m.job?.state === "running" ? bar(m.job) : tag(...ST[m.status])) },
      { acts: 1, cell: (m) => [h("a", { class: "btn quiet", href: `#/import/${m.id}` }, t(m.status === "ready" ? "Choose" : "Open")), m.job?.state !== "running" && quiet("Remove", "trash", async () => { if (await confirmDo("Remove this backup?", "Only the uploaded file and its report are removed. What was imported stays.", "Remove", () => del(`/moves/${m.id}`), "Removed")) refresh(); }, true)] },
    ], { title: "No backups uploaded", text: `Uploaded files are removed after the import, or after ${days} days.` }),
    panel("How to get the backup", how())];
});

const PARTS = [["files", "Website files"], ["databases", "Databases"], ["mail", "Mailboxes with their mail"], ["dns", "DNS records"], ["tasks", "Scheduled tasks", "They arrive turned off, so nothing runs twice."]];
const KINDS = { domain: "Website", subdomain: "Subdomain", alias: "Alias" };
async function one(id) {
  const m = await get(`/moves/${id}`), running = m.job?.state === "running";
  const top = [h("a", { class: "back", href: "#/import" }, icon("back"), t("All imports")), h("div", { class: "head" }, h("div", null, h("h1", null, m.name), h("p", null, [m.look?.from, size(m.size), when(m.created_at)].filter(Boolean).join(" · "))))];
  if (running) { every(1500, refresh); return [...top, panel(m.status === "reading" ? "Looking into the file" : "Importing", [bar(m.job), h("p", { class: "muted" }, t("You can leave this page. You get a notification when it has finished."))])]; }
  if (m.result) return [...top, report(m.result)];
  if (m.status !== "ready") return [...top, panel("This file cannot be imported", [h("div", { class: "note bad" }, t(m.note || "Start again with a new upload.")), btn("Upload a backup", bring, { class: "main", icon: "up" })])];
  const [users, plans] = staff() ? await Promise.all([get("/users"), get("/plans")]) : [[], []], admin = state.me.user.role === "admin", me = state.me.user.id, single = m.look.accounts.length === 1;
  const options = h("form", { class: "mparts", onsubmit: (e) => e.preventDefault() }, PARTS.map(([name, label, hint]) => field({ name, label, hint, type: "check", value: true })), field({ name: "over", label: "Replace what is already there", hint: "Files with the same name are written over. Databases and mailboxes are never replaced.", type: "check" }));
  const cards = m.look.accounts.map((a, i) => {
    const usable = !(a.reseller && !admin), free = staff() && usable;
    const to = h("select", { "aria-label": t("Import into") }, (!single || staff()) && h("option", { value: "" }, t("Do not import")), free && h("option", { value: "new" }, t(a.reseller ? "New reseller" : "New account")), (staff() ? users : [state.me.user]).map((u) => h("option", { value: String(u.id) }, u.id === me ? t(staff() ? `${u.username} (you)` : "My account") : u.username)));
    to.value = free && !a.sites.some((s) => s.here) ? "new" : staff() ? "" : i === 0 ? String(me) : "";
    const name = field({ name: "username", label: "Username", value: a.suggest, hint: a.taken ? "This name is already taken. Choose another one." : null }), kind = plans.filter((p) => p.owner_id === me || admin);
    const plan = field({ name: "plan_id", label: "Plan", type: "select", options: kind.map((p) => [p.id, p.name]) });
    const boss = !a.reseller && admin && field({ name: "parent_id", label: "Belongs to", type: "select", options: [[0, a.parent ? `As before (${a.parent}), if that reseller is here` : "Administrator"], ...users.filter((u) => u.role !== "user").map((u) => [u.id, u.username])] });
    const extra = h("div", { class: "three" }, name, plan, boss), boxes = a.sites.map((s) => h("input", { type: "checkbox", checked: true, "aria-label": s.name, value: s.name }));
    const sites = h("ul", { class: "msites" }, a.sites.map((s, n) => h("li", null, h("label", { class: "check" }, boxes[n], h("span", null, h("b", null, s.name), " ", tag(KINDS[s.kind]), s.here != null && [" ", tag("Already on this server", "warn")],
      h("span", { class: "hint" }, [s.files ? `${count(s.files)} ${t("files")}, ${size(s.size)}` : null, s.boxes ? `${count(s.boxes)} ${t("mailboxes")}, ${count(s.mails)} ${t("messages")}` : null, s.dns ? `${count(s.dns)} ${t("DNS records")}` : null].filter(Boolean).join(" · ")))))));
    const draw = () => { const on = to.value !== ""; extra.hidden = to.value !== "new"; sites.classList.toggle("off", !on); boxes.forEach((b) => (b.disabled = !on)); };
    to.addEventListener("change", draw); draw();
    const val = (n) => card.querySelector(`[name=${n}]`)?.value;
    const card = h("section", { class: "panel" }, h("header", null, h("h2", null, a.name), a.reseller && tag("Reseller"), a.suspended && tag("Suspended", "bad"), h("label", { class: "mto" }, h("span", null, t("Import into")), to)),
      h("div", { class: "body" }, extra, sites, a.databases.length > 0 && h("p", { class: "small muted" }, t("Databases"), ": ", a.databases.map((d) => `${d.name} (${size(d.size)})`).join(", ")), a.tasks > 0 && h("p", { class: "small muted" }, t("Scheduled tasks"), ": ", count(a.tasks)), !a.password && to.value === "new" && h("p", { class: "small muted" }, t("The backup holds no password that can be used here. The account gets a new one.")), !usable && h("p", { class: "small muted" }, t("This is a reseller account. You can bring its websites into one of your accounts."))));
    return { card, value: () => to.value && { i, to: to.value === "new" ? "new" : to.value, username: val("username"), plan_id: Number(val("plan_id")), parent_id: Number(val("parent_id") || 0), skip: boxes.filter((b) => !b.checked).map((b) => b.value) } };
  });
  const start = async () => {
    const accounts = cards.map((c) => c.value()).filter(Boolean), v = Object.fromEntries([...options.elements].filter((e) => e.name).map((e) => [e.name, e.checked]));
    if (!accounts.length) return toast("Choose at least one account", true);
    if (await act(() => post(`/moves/${id}`, { accounts, ...v }), "Import started")) refresh();
  };
  return [...top, cards.map((c) => c.card), panel("What comes along", [options, h("p", { class: "muted" }, t("FTP accounts and settings of the other panel are not part of the import. The old server stays as it is, so you can check everything here before you change the nameservers.")), btn("Start import", start, { class: "main", icon: "down" })])];
}
function report(r) {
  const bad = r.lines.filter((l) => l.level === "bad").length, text = () => r.logins.map((l) => [t(l.what), l.name, l.password].join("\t")).join("\n");
  const order = { bad: 0, warn: 1, good: 2 }, lines = [...r.lines].sort((a, b) => order[a.level] - order[b.level]);
  return [h("section", { class: "panel checkup" }, h("div", { class: "check-top " + (bad ? "warn" : "good") }, h("span", { class: "orb" }, icon(bad ? "warn" : "check")), h("div", null, h("h2", null, t(bad ? "Imported, but some parts need a look" : "The import finished")), h("p", { class: "muted" }, t("Open the websites through the preview before you point the domains to this server."))), h("a", { class: "btn main", href: "#/sites" }, t("Websites")))),
    r.logins.length > 0 && panel("New passwords", [h("p", { class: "muted" }, t("These could not be taken from the backup. Write them down now: they are gone when this report is removed.")),
      h("div", { class: "scroll" }, h("table", { class: "stack" }, h("tbody", null, r.logins.map((l) => h("tr", null, h("td", null, t(l.what)), h("td", null, h("b", null, l.name)), h("td", null, h("code", null, l.password))))))), btn("Copy all", () => act(() => navigator.clipboard.writeText(text()), "Copied"), { icon: "copy" })]),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Report"))), h("ul", { class: "findings" }, lines.map((l) => h("li", null, h("span", { class: "flag " + l.level }, icon(l.level === "good" ? "check" : "warn")), h("div", { class: "what" }, h("b", null, [t(l.what), l.name].filter(Boolean).join(": ")), l.text && h("p", null, t(l.text)))))))];
}
