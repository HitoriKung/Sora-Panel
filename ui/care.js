// Looking after websites and customers: check and repair, maintenance, partial restore, security check, announcements, use of the server.
import { state, h, t, icon, get, post, upload, put, del, size, count, when, siteUrl, toast, act, btn, quiet, tag, dialog, confirmDo, formPanel, table, listPanel, panel, head, staff, page, every, go, refresh, openEditor } from "./core.js";
import { lineChart, choice } from "./dash.js";
import { KIND } from "./shell.js";
import { incidents, parts, cleanFile } from "./protect.js";

const link = (href, text, cls) => h("a", { href, class: cls }, text);

// ---- Check and repair a website ----
const TOPIC = { hosting: ["box", "Hosting"], dns: ["dns", "Domain"], https: ["lock", "HTTPS"], files: ["folder", "Files"], php: ["code", "PHP"], app: ["app", "Application"], answer: ["globe", "Answer"] };
const SAYS = { good: "Fine", note: "Note", warn: "Should be improved", bad: "Needs repair" };
export function health(d) {
  const box = h("section", { class: "panel checkup", "aria-live": "polite" });
  const run = async () => {
    box.replaceChildren(h("div", { class: "check-top wait" }, h("span", { class: "orb" }, icon("pulse")), h("div", null, h("h2", null, t("Checking the website")), h("p", { class: "muted" }, t("Domain, HTTPS, files, PHP and the start page")))));
    let x;
    try { x = await get(`/domains/${d.id}/check`); } catch (e) { box.replaceChildren(h("div", { class: "body" }, h("div", { class: "note bad" }, t(e.message)), btn("Check again", run, { icon: "redo" }))); return; }
    const bad = x.items.filter((i) => i.level === "bad").length, warn = x.items.filter((i) => i.level === "warn").length, worst = bad ? "bad" : warn ? "warn" : "good";
    box.replaceChildren(
      h("div", { class: "check-top " + worst }, h("span", { class: "orb" }, icon(worst === "good" ? "check" : "warn")), h("div", null, h("h2", null, t(bad ? (bad === 1 ? "1 problem found" : `${bad} problems found`) : warn ? (warn === 1 ? "1 thing can be improved" : `${warn} things can be improved`) : "Everything is fine")), h("p", { class: "muted" }, t(`Checked ${when(x.at)}`))), btn("Check again", run, { icon: "redo" })),
      h("ul", { class: "findings" }, x.items.map((i) => h("li", null, h("span", { class: "flag " + i.level, title: t(SAYS[i.level]) }, icon(TOPIC[i.topic][0])),
        h("div", { class: "what" }, h("b", null, t(i.title), h("span", { class: "sr" }, ` (${t(SAYS[i.level])})`)), i.text && h("p", null, t(i.text)), i.detail && h("pre", { class: "log" }, i.detail)),
        h("div", { class: "row" }, i.file && btn("Open the file", () => openEditor(d.user_id, i.file, /(?: on line |\.php:)(\d+)/.exec(i.detail || "")?.[1]), { icon: "code" }),
          i.link && h("a", { class: "btn", href: i.link }, t(i.topic === "dns" ? "DNS" : i.topic === "app" ? "Console" : i.link.includes("/logs") ? "Error log" : i.link.includes("/protect") ? "Protected folders" : "Files")),
          i.fix && btn(i.label, async (e) => {
            const b = e.currentTarget; if (b) b.disabled = true;
            const ok = i.fix === "certificate" ? await act(() => post(`/domains/${d.id}/ssl`, { action: "letsencrypt" }), "Request started") : await act(() => post(`/domains/${d.id}/repair`, { fix: i.fix }), "Repaired");
            if (b) b.disabled = false;
            if (ok && i.fix === "certificate") go(`site/${d.id}/https`); else if (ok) setTimeout(run, ["start", "restart"].includes(i.fix) ? 2500 : 600);
          }, { class: "main" }))))));
  };
  run();
  return box;
}

// ---- Maintenance mode ----
export function maintenance(d) {
  const url = d.closed_key && `${siteUrl(d.name, d.ssl_type).replace(/\/$/, "")}/?sora-preview=${d.closed_key}`, save = (v) => put(`/domains/${d.id}/maintenance`, v);
  return panel("Maintenance mode", [
    h("p", { class: d.closed ? "note warn" : "muted" }, t(d.closed ? "Visitors see the maintenance page. Nobody but you sees the website." : "Closes the website for visitors while you work on it. You can still open it yourself.")),
    !!d.closed && url && h("div", { class: "copyline" }, h("code", null, url), quiet("Copy", "copy", () => act(() => navigator.clipboard.writeText(url), "Copied"))),
    !!d.closed && h("p", { class: "small muted", style: "margin-bottom:1rem" }, t("With this link you and people you give it to see the website as usual.")),
    h("div", { class: "row", style: d.closed ? "" : "margin-top:1rem" },
      d.closed ? btn("Open the website again", async () => { if (await act(() => save({ on: false }), "The website is open again")) refresh(); }, { class: "main" })
        : btn("Close for maintenance", async () => {
          const r = await dialog({ title: `Close ${d.name} for maintenance?`, text: "Visitors see this page until you open the website again. Search engines are told to come back later.", label: "Close website", fields: [{ name: "title", label: "Headline", value: d.closed_title, placeholder: t("We will be back soon") }, { name: "text", label: "Text", type: "area", words: true, rows: 3, value: d.closed_text, placeholder: t("This website is being improved. Please come back in a little while.") }], submit: (v) => save({ on: true, ...v }) });
          if (r) { toast("The website is closed for visitors"); refresh(); }
        }, { icon: "cone" }),
      !!d.closed && url && h("a", { class: "btn", href: url, target: "_blank", rel: "noopener noreferrer" }, icon("eye"), t("See the website")),
      !!d.closed && btn("New link", async () => { if (await confirmDo("Create a new link?", "The old link stops working.", "Create new link", () => save({ on: true, title: d.closed_title, text: d.closed_text, new_key: true }), "New link created")) refresh(); }, { class: "quiet" })),
  ]);
}

// ---- A zip from somewhere else ----
export async function importBackup(owner) {
  const file = h("input", { type: "file", accept: ".zip,application/zip", id: "zipfile", required: true }), said = h("p", { class: "hint", "aria-live": "polite" });
  const r = await dialog({ title: "Import a .zip file", label: "Upload file", text: "A backup of this panel, or any website as a .zip file. Databases inside it have to be .sql files.", fields: owner,
    body: h("div", { class: "field" }, h("label", { for: "zipfile" }, t("File")), file, said),
    submit: async (v) => {
      const f = file.files[0];
      if (!f) throw new Error("Choose a .zip file");
      if (!/\.zip$/i.test(f.name)) throw new Error("Choose a .zip file");
      return upload(`/backups/import${v.user_id ? "?user_id=" + v.user_id : ""}`, [f], (n) => { said.textContent = n < 100 ? t(`${n}% uploaded`) : t("Looking into the file"); });
    } });
  if (r) { refresh(); await placeImport(r.id); }
}
/** Ask where the content of an uploaded zip goes. */
export async function placeImport(id) {
  const x = await act(() => get(`/backups/${id}/inside`));
  if (!x) return;
  const base = (p) => p.split("/").at(-1).replace(/\.sql$/i, "");
  const fields = [], dbs = [["", "Do not import"], ...x.databases.map((d) => [String(d.id), d.name])];
  if (x.files) fields.push({ name: "to", label: "Files", type: "select", value: x.own ? "home" : x.sites.length ? String(x.sites[0].id) : "", hint: t(x.files === 1 ? "1 file" : `${count(x.files)} files`) + ", " + size(x.size),
    options: [...(x.own ? [["home", "Back into the folders of this account"]] : x.sites.map((s) => [String(s.id), s.name])), ["", "Do not import"]] });
  x.sql.forEach((s, i) => fields.push({ name: "db" + i, label: s.path, type: "select", options: dbs, value: String(x.databases.find((d) => d.name === base(s.path))?.id || (x.sql.length === 1 && x.databases.length === 1 ? x.databases[0].id : "")), hint: size(s.size) }));
  fields.push({ name: "safe", label: "Back up the account first", type: "check", value: true, hint: "So you can go back if something is wrong. This can take a while." });
  const r = await dialog({ title: "Where should it go?", wide: "wide", label: "Import now", danger: true, text: `${x.name}. Files with the same name are replaced and tables with the same name are overwritten. Everything else stays.`, fields,
    body: [x.sql.length > 0 && !x.databases.length && h("div", { class: "note warn" }, t("This account has no database yet. Create one on the Databases page first, then choose Import on this backup.")), !x.own && x.files > 0 && !x.sites.length && h("div", { class: "note warn" }, t("This account has no website yet. Add one first, then choose Import on this backup."))],
    submit: (v) => post(`/backups/${id}/place`, { to: v.to === "home" ? "home" : v.to ? "site" : "", domain_id: Number(v.to) || 0, safe: !!v.safe, databases: x.sql.map((s, i) => ({ path: s.path, id: Number(v["db" + i]) || 0 })).filter((d) => d.id) }) });
  if (!r) return;
  refresh();
  if (!x.own && x.sql.length) await dialog({ title: "Import finished", text: "If the website uses a database, write the name, login and password of the new database into its settings file, such as wp-config.php." });
  else toast(r.message);
}

// ---- A part of a backup ----
export async function browseBackup(b) {
  let x = await act(() => get(`/backups/${b.id}/content?path=`));
  if (!x) return;
  const files = new Map(), dbs = new Set(), where = h("div", { class: "bpath" }), list = h("ul", { class: "bfiles" }), said = h("p", { class: "bsum", "aria-live": "polite" });
  const inside = (p) => [...files.keys()].some((k) => p !== k && p.startsWith(k + "/"));
  const sum = () => { const n = files.size, m = dbs.size; said.textContent = n || m ? [n && t(n === 1 ? "1 file or folder chosen" : `${n} files or folders chosen`), m && t(m === 1 ? "1 database chosen" : `${m} databases chosen`)].filter(Boolean).join(", ") : t("Nothing chosen yet"); };
  const open = async (path) => {
    const now = path === "" && x ? x : await act(() => get(`/backups/${b.id}/content?path=${encodeURIComponent(path)}`));
    if (!now) return;
    const parts = path.split("/").filter(Boolean);
    where.replaceChildren(h("button", { type: "button", onclick: () => open("") }, icon("home"), h("span", { class: "sr" }, t("Home"))), ...parts.flatMap((p, i) => [h("span", { "aria-hidden": "true" }, "›"), h("button", { type: "button", onclick: () => open(parts.slice(0, i + 1).join("/")) }, p)]));
    list.replaceChildren(...(now.items.length ? now.items.map((f) => {
      const full = [...parts, f.name].join("/"), held = inside(full);
      return h("li", null, h("label", null, h("input", { type: "checkbox", checked: held || files.has(full), disabled: held, "aria-label": f.name, onchange: (e) => { if (e.target.checked) { for (const k of [...files.keys()]) if (k.startsWith(full + "/")) files.delete(k); files.set(full, f.dir); } else files.delete(full); sum(); } })),
        f.dir ? h("button", { type: "button", class: "bname", onclick: () => open(full) }, icon("folder"), f.name) : h("span", { class: "bname" }, icon("file"), f.name), h("span", { class: "small muted num" }, f.dir ? t(f.files === 1 ? "1 file" : `${count(f.files)} files`) : size(f.size)));
    }) : [h("li", { class: "muted" }, t("This folder is empty"))]));
    list.scrollTop = 0;
  };
  await open(""); sum();
  const body = h("div", { class: "bpick" },
    h("section", null, h("h3", null, t("Files")), where, list),
    h("section", null, h("h3", null, t("Databases")), x.databases.length ? h("ul", { class: "bfiles dbs" }, x.databases.map((d) => h("li", null, h("label", { class: "check" }, h("input", { type: "checkbox", disabled: !d.there, onchange: (e) => { e.target.checked ? dbs.add(d.name) : dbs.delete(d.name); sum(); } }), h("span", null, h("b", null, d.name), h("span", { class: "hint" }, d.there ? size(d.size) : t("Create a database with this name first, then it can be restored."))))))) : h("p", { class: "muted small" }, t("This backup holds no databases.")), said));
  const r = await dialog({ title: "Restore a part of this backup", text: `${b.owner}, ${when(b.created_at)}. Everything you do not choose stays as it is.`, label: "Restore chosen", wide: "wide", body,
    fields: [{ name: "beside", label: "Where should the files go?", type: "select", options: [["1", "Put them into a new folder, so nothing is overwritten"], ["", "Put them back in their old place and replace newer versions"]] }],
    submit: async (v) => { if (!files.size && !dbs.size) throw new Error("Choose at least one file or database"); if (dbs.size && !(await dialog({ title: "Replace the chosen databases?", text: "They go back to the state of this backup. Newer entries in them are lost.", label: "Restore databases", danger: true, submit: async () => true }))) throw new Error("Nothing was changed"); return post(`/backups/${b.id}/restore`, { files: [...files.keys()], databases: [...dbs], beside: !!v.beside }); } });
  if (!r) return;
  toast(r.message);
  if (r.folder) go(`files/${x.user_id}/${encodeURIComponent(r.folder)}`);
}

// ---- Security check ----
page("security", async (part) => {
  if (part !== "files") return incidents();
  const x = await get("/scans"), busy = x.accounts.some((a) => ["running", "waiting"].includes(a.status)), many = staff(), admin = state.me.user.role === "admin";
  if (busy) every(2500, () => document.querySelector("dialog[open]") || refresh());
  const open = x.hits.filter((i) => !i.safe), safe = x.hits.filter((i) => i.safe), last = Math.max(0, ...x.accounts.map((a) => a.at)), files = x.accounts.reduce((n, a) => n + a.files, 0);
  const start = () => act(() => post("/scans", many ? { all: true } : {}), "Check started", refresh), bad = open.filter((i) => i.level === "bad").length;
  const folder = (p) => p.split("/").slice(0, -1).join("/");
  const cols = (done) => [
    { label: "File", cell: (i) => h("div", null, h("button", { type: "button", class: "linkish name", onclick: () => openEditor(i.user_id, i.path) }, i.path.split("/").pop()), h("div", { class: "small muted" }, folder(i.path))) },
    ...(many ? [{ label: "Account", cell: (i) => i.owner }] : []),
    { label: "Why", cell: (i) => h("div", null, tag(i.level === "bad" ? "Dangerous" : "Suspicious", i.level === "bad" ? "bad" : "warn"), h("div", { class: "small" }, t(i.reason))) },
    { label: "Changed", cell: (i) => h("span", { class: "nowrap" }, when(i.changed)) }, { label: "Size", num: 1, cell: (i) => size(i.size) },
    { acts: 1, cell: (i) => [h("a", { class: "btn quiet", href: `#/files/${i.user_id}/${encodeURIComponent(folder(i.path))}`, title: t("Show in folder"), "aria-label": t("Show in folder") }, icon("folder")),
      done ? btn("Report again", () => act(() => post(`/scans/${i.id}/unsafe`), "The file is reported again", refresh), { class: "quiet" }) : btn("It is safe", async () => { if (await dialog({ title: "Is this file safe?", text: `${i.path} is no longer reported until it changes.`, label: "It is safe", submit: () => post(`/scans/${i.id}/safe`) })) refresh(); }, { class: "quiet" }),
      !done && /\.(php|phtml|inc)$/i.test(i.path) && btn("Clean", async () => { if (await cleanFile(i)) { toast("File cleaned"); refresh(); } }, { class: "quiet" }),
      !done && btn("Quarantine", async () => { if (await confirmDo("Put this file in quarantine?", `${i.path} is taken out of the website and kept where nothing can run it. You can put it back later.`, "Quarantine", () => post(`/scans/${i.id}/quarantine`), "The file is in quarantine")) refresh(); }, { class: "danger", icon: "lock" })] }];
  const sealAll = async () => { if (await confirmDo(bad === 1 ? "Put 1 dangerous file in quarantine?" : `Put ${bad} dangerous files in quarantine?`, "They are taken out of the websites and kept where nothing can run them. Suspicious files stay for you to judge.", "Quarantine all", () => post("/scans/quarantine"), "Dangerous files are in quarantine")) refresh(); };
  const held = x.quarantine || [];
  const news = x.accounts.filter((a) => a.changed?.total && !a.changed.first);
  return [head("File check", "Looks for foreign code in PHP files and shows which programs were changed.", btn(busy ? "Checking" : "Check now", start, { class: "main", icon: "bug", disabled: busy })), parts("files", open.length),
    h("section", { class: "panel checkup" }, h("div", { class: "check-top " + (busy ? "wait" : open.length ? (bad ? "bad" : "warn") : last ? "good" : "") }, h("span", { class: "orb" }, icon(busy ? "pulse" : open.length ? "bug" : last ? "check" : "shield")),
      h("div", null, h("h2", null, t(busy ? "Checking all files" : !last ? "Not checked yet" : open.length ? (open.length === 1 ? "1 suspicious file" : `${open.length} suspicious files`) : "No suspicious files")),
        h("p", { class: "muted" }, t(last ? `${count(files)} files checked, last ${when(last)}` : "Press Check now to look through all files."))),
      admin && h("label", { class: "check" }, h("input", { type: "checkbox", checked: !!x.daily, onchange: (e) => act(() => put("/scans", { daily: e.target.checked }), "Saved", refresh) }), h("span", null, t("Check every day"), h("span", { class: "hint muted small" }, t("Owners are told when something new is found.")))))),
    open.length > 0 && listPanel("Suspicious files", open, cols(), { title: "", text: "" }, { find: (i) => i.path + i.owner, actions: bad > 0 && btn("Quarantine all dangerous files", sealAll, { class: "danger", icon: "lock" }) }),
    held.length > 0 && listPanel("Quarantine", held, [
      { label: "File", cell: (q) => h("div", null, h("span", { class: "name" }, q.path.split("/").pop()), h("div", { class: "small muted" }, folder(q.path))) },
      ...(many ? [{ label: "Account", cell: (q) => q.owner }] : []),
      { label: "Why", cell: (q) => h("div", { class: "small" }, t(q.reason), !!q.cleaned && h("div", null, tag("Original of a cleaned file"))) }, { label: "Since", cell: (q) => h("span", { class: "nowrap" }, when(q.at)) }, { label: "Size", num: 1, cell: (q) => size(q.size) },
      { acts: 1, cell: (q) => [btn("Put back", async () => { if (await confirmDo("Put this file back?", q.cleaned ? `The cleaned file ${q.path} is replaced by its original, with the foreign code in it. Only do this when cleaning broke your website.` : `${q.path} returns to the website and runs again. Only do this when you are sure it is harmless.`, "Put back", () => post(`/quarantine/${q.id}/restore`), "The file is back")) refresh(); }, { class: "quiet" }),
        btn("Delete for good", async () => { if (await confirmDo("Delete this file for good?", `${q.path} cannot be brought back afterwards.`, "Delete for good", () => post(`/quarantine/${q.id}/delete`), "File deleted")) refresh(); }, { class: "danger" })] }],
      { title: "", text: "" }, { find: (q) => q.path + q.owner }),
    last > 0 && panel("Changed programs since the check before", news.length ? h("div", { class: "changes" }, news.map((a) => h("details", { open: news.length === 1 }, h("summary", null, many && h("b", null, a.owner), h("span", { class: "muted" }, t(a.changed.total === 1 ? "1 file" : `${count(a.changed.total)} files`))),
      h("ul", null, a.changed.files.map((f) => h("li", null, tag(f.new ? "New" : "Changed", f.new ? "" : "warn"), h("button", { type: "button", class: "linkish", onclick: () => openEditor(a.user_id, f.path) }, f.path))), a.changed.total > a.changed.files.length && h("li", { class: "muted" }, t(`and ${count(a.changed.total - a.changed.files.length)} more`))))))
      : h("p", { class: "muted" }, t(x.accounts.some((a) => a.changed && !a.changed.first) ? "No PHP files were added or changed. If you did not work on your website, every change here deserves a look." : "The next check shows here which programs were added or changed since this one."))),
    safe.length > 0 && listPanel("Marked as safe", safe, cols(1), { title: "", text: "" })];
});

// ---- Announcements ----
const FOR = { all: "Everybody", user: "Customers", reseller: "Resellers" };
const local = (at) => { if (!at) return ""; const d = new Date(at * 1000); return new Date(d - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16); };
page("announcements", async () => {
  const rows = await get("/announcements"), admin = state.me.user.role === "admin", now = Date.now() / 1000, again = () => { dispatchEvent(new Event("announced")); refresh(); };
  const edit = async (a) => {
    const r = await dialog({ title: a ? "Change announcement" : "New announcement", label: a ? "Save" : "Publish", fields: [
      { name: "kind", label: "Kind", type: "select", value: a?.kind || "info", options: Object.entries(KIND).map(([k, v]) => [k, v[1]]), hint: "Urgent announcements stay until they end. All others can be dismissed." },
      { name: "title", label: "Title", value: a?.title, required: true, placeholder: t("Maintenance on Sunday night") }, { name: "body", label: "Text", type: "area", words: true, rows: 3, value: a?.body },
      admin && { name: "audience", label: "Who sees it?", type: "select", value: a?.audience || "all", options: Object.entries(FOR) },
      { pair: [{ name: "starts", label: "Begins", type: "datetime-local", value: a && a.starts > now ? local(a.starts) : "", hint: "Empty means now" }, { name: "ends", label: "Ends", type: "datetime-local", value: local(a?.ends), hint: "Empty means until you delete it" }] },
    ].filter(Boolean), submit: (v) => { const at = (s) => (s ? Math.floor(new Date(s) / 1000) : 0), b = { ...v, starts: at(v.starts) || (a && a.starts <= now ? a.starts : 0), ends: at(v.ends) }; return a ? put(`/announcements/${a.id}`, b) : post("/announcements", b); } });
    if (r) { toast(a ? "Saved" : "Announcement published"); again(); }
  };
  const status = (a) => (a.ends && a.ends <= now ? tag("Ended", "") : a.starts > now ? tag("Planned", "warn") : tag("Visible", "good"));
  return [head("Announcements", admin ? "A bar at the top of the panel, for example before maintenance." : "A bar at the top of the panel of your customers, for example before maintenance.", btn("New announcement", () => edit(), { class: "main", icon: "horn" })),
    listPanel("All announcements", rows, [
      { label: "Announcement", cell: (a) => h("div", { class: "hub" }, icon(KIND[a.kind][0]), h("div", null, h("span", { class: "name" }, a.title), a.body && h("div", { class: "small muted clip" }, a.body))) },
      ...(admin ? [{ label: "For", cell: (a) => t(FOR[a.audience]) }] : []),
      { label: "Time", cell: (a) => h("span", { class: "small" }, a.ends ? `${when(a.starts)} – ${when(a.ends)}` : when(a.starts)) }, { label: "Status", cell: status }, { label: "Dismissed by", num: 1, cell: (a) => count(a.seen) },
      { acts: 1, cell: (a) => [btn("Change", () => edit(a), { class: "quiet" }), quiet(`Delete ${a.title}`, "trash", async () => { if (await confirmDo("Delete this announcement?", "It disappears for everybody at once.", "Delete announcement", () => del(`/announcements/${a.id}`), "Announcement deleted")) again(); }, 1)] },
    ], { title: "No announcements yet", text: "What you publish appears at the top of every page." }, { find: (a) => a.title + a.body })];
});

// ---- Who keeps the server busy? ----
const keep = { range: "24h", by: "cpu" };
page("usage", async () => {
  const x = await get(`/system/usage?range=${keep.range}`), by = keep.by, rows = x.accounts.filter((a) => a.cpu != null || a.now).sort((a, b) => (b[by] || 0) - (a[by] || 0)), pct = (v) => `${Math.round((v || 0) * 10) / 10}%`;
  const top = Math.max(by === "cpu" ? 1 : 1048576, ...rows.map((a) => a[by] || 0)), say = (v) => (by === "cpu" ? pct(v) : size(v || 0));
  const set = (k) => (v) => { keep[k] = v; refresh(); };
  const line = (a, i) => {
    const chart = h("div", { class: "usechart" }), d = h("details", { class: "rank", ontoggle: () => {
      if (!d.open || chart.firstChild) return;
      chart.append(h("div", { class: "cols" }, [["cpu", "Processor", pct], ["ram", "Memory", (v) => size(v)]].map(([k, n, text]) => h("div", null, h("h3", { class: "chart-title" }, t(n)), lineChart(a.days || [], [{ key: k, label: n }], { name: n, text, bytes: k === "ram", left: k === "ram" ? 58 : 42, height: 150 })))),
        a.apps.length ? h("div", null, h("h3", { class: "chart-title" }, t("Applications of this account")), table(a.apps, [{ label: "Application", cell: (p) => link(`#/app/${p.id}`, p.name) }, { label: "Processor", num: 1, cell: (p) => pct(p.cpu) }, { label: "Memory", num: 1, cell: (p) => size(p.ram) }], {}, "")) : "");
    } },
      h("summary", null, h("span", { class: "place num" }, i + 1), h("span", { class: "who" }, h("b", null, a.username), h("small", { class: "muted" }, a.plan || t(a.role === "admin" ? "Administrator" : "No limit"))),
        h("span", { class: "share" }, h("span", { class: "bar" }, h("i", { style: `width:${((a[by] || 0) * 100) / top}%` }))), h("b", { class: "num val" }, say(a[by])),
        h("span", { class: "num small muted peak" }, t(`Peak ${by === "cpu" ? pct(a.top) : size(a.ram_top || 0)}`)), h("span", { class: "num small nowtoo" }, a.now ? t(`Now ${pct(a.now.cpu)}, ${size(a.now.ram)}`) : "")),
      h("div", { class: "inside" }, chart, h("div", { class: "row" }, a.role !== "admin" && link(`#/account/${a.id}`, t("Open account"), "btn"), a.plan && link("#/plans", t("Change limits in the plan"), "btn quiet"))));
    return h("li", null, d);
  };
  return [head("Resource use", "Average use of the whole server by account, for finding out who needs a larger plan or has a runaway program."),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Accounts by use")), h("div", { class: "row" }, choice("Order", [["cpu", "Processor"], ["ram", "Memory"]], by, set("by")), choice("Time", [["24h", "24 hours"], ["7d", "7 days"], ["30d", "30 days"]], keep.range, set("range")))),
      x.since && rows.length ? h("ol", { class: "ranks" }, rows.map(line)) : h("div", { class: "empty" }, h("b", null, t("No figures yet")), t("The first figures appear here in a few minutes."))),
    h("p", { class: "small muted", style: "margin-top:0.9rem" }, x.since ? t(`Recorded since ${when(x.since)}. Programs of websites, applications and scheduled tasks are counted.`) : "")];
});

// ---- Panel update ----
page("update", async () => {
  if (state.me.user.role !== "admin") return go("");
  const x = await get("/update"), job = x.job, busy = job?.state === "running";
  if (busy) every(3000, async () => { try { await get("/update"); refresh(); } catch {} });
  const l = x.latest || {};
  const pick = h("input", { type: "file", accept: ".tar.gz,.tgz,application/gzip,application/octet-stream", hidden: true, onchange: async () => {
    const f = pick.files[0]; if (!f) return;
    if (!(await confirmDo("Install this package?", `${f.name} (${size(f.size)}) replaces the running panel. A backup is made first, and the panel goes back to this version by itself if the new one does not start.`, "Install", () => upload("/update/upload", [f]), "Update started"))) return;
    refresh();
  } });
  const install = () => confirmDo(`Update to ${l.version}?`, "The panel restarts and is away for a few seconds. Websites, mail and databases keep running. A backup is made first, and the panel goes back to this version by itself if the new one does not start.", "Update now", () => post("/update/install"), "Update started").then((r) => r && refresh());
  return [head("Panel update", "Keep the panel up to date. Every update is backed up and checked before it goes live."),
    x.problem && h("div", { class: "note warn" }, t(x.problem)),
    h("section", { class: "panel checkup" }, h("div", { class: "check-top " + (busy ? "wait" : x.newer ? "warn" : "good") },
      h("span", { class: "orb" }, icon(busy ? "pulse" : x.newer ? "upward" : "check")),
      h("div", null, h("h2", null, t(busy ? "Updating" : x.newer ? `Version ${l.version} is available` : "The panel is up to date")),
        h("p", { class: "muted" }, t(`Running version ${x.version}`), l.checked ? ", " + t(`checked ${when(l.checked)}`) : "")),
      h("div", { class: "row" },
        x.url && btn("Check for updates", () => act(() => post("/update/check"), null, refresh), { icon: "redo", disabled: busy }),
        x.newer && btn("Update now", install, { class: "main", icon: "upward", disabled: busy || !!x.problem }))),
      job && job.state !== "done" && h("div", { class: "body" }, h("div", { class: "note " + (job.state === "failed" ? "bad" : "") }, busy ? `${t(job.msg)} (${job.pct}%)` : t(job.msg))),
      x.newer && l.notes && h("div", { class: "body" }, h("h3", null, t("What is new")), h("pre", { class: "notes" }, l.notes))),
    h("div", { class: "cols" },
      formPanel("Where updates come from", [{ name: "url", label: "Update address", value: x.url, placeholder: "https://example.com/sorapanel/latest.json", hint: "A JSON file with version, url, sha256 and notes. Leave empty to only install packages you upload." }],
        async (v) => { await put("/update", v); toast("Saved"); refresh(); }),
      panel("Install a package", [h("p", null, t("Upload a release of the panel: the program itself or a .tar.gz with it. It is tested before it replaces the running one.")),
        h("div", { class: "row", style: "margin-top:1rem" }, btn("Upload package", () => pick.click(), { icon: "up", disabled: busy || !!x.problem }), pick)])),
    listPanel("Earlier versions", x.kept, [
      { label: "Version", cell: (k) => h("b", null, k.version) }, { label: "Replaced", cell: (k) => when(k.at) },
      { acts: 1, cell: (k) => btn("Go back to this version", async () => { if (await confirmDo(`Go back to ${k.version}?`, "The program, settings and the panel database from that moment are put back. Changes made in the panel since then are lost. Websites and their files are not touched.", "Go back", () => post("/update/rollback", { id: k.id }), "Going back")) refresh(); }, { class: "quiet", disabled: busy || !!x.problem }) },
    ], { title: "No earlier versions yet", text: "A backup is kept here before each update, the last three of them." })];
});
