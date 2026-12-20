// Databases: a list of them, and a workspace for each with a table editor, an SQL editor and everything needed to connect.
import { state, h, t, icon, get, post, put, del, upload, size, count, toast, act, btn, quiet, tag, dialog, confirmDo, staff, when, head, page, go, refresh, popup, field, values, quietList, listRow, face, cells, copyText } from "./core.js";
import { ownerField } from "./pages.js";
import { editor } from "./editor.js";
import { choice } from "./dash.js";

const q = (n) => "`" + n.replaceAll("`", "``") + "`";
const str = (s) => "'" + String(s).replaceAll("\\", "\\\\").replaceAll("'", "''") + "'";
const store = (k, v) => { try { if (v === undefined) return JSON.parse(localStorage.getItem(k)); localStorage.setItem(k, JSON.stringify(v)); } catch { return null; } };

// ---- The list ----
const openPma = async (d, installed) => {
  if (!installed) { if (await dialog({ title: "phpMyAdmin is not installed yet", text: "Install it once and every account can open its databases with this button.", label: "Go to the installer", submit: async () => true })) go("software"); return; }
  // The tab opens during the click, otherwise the browser blocks it as a pop-up.
  const w = window.open("", "_blank"), r = await act(() => post(`/databases/${d.id}/phpmyadmin`));
  if (!r) return w?.close();
  const url = `${r.tls ? "https:" : "http:"}//${location.hostname}:${r.port}${r.path}`;
  if (w) { w.opener = null; w.location.replace(url); } else location.href = url;
};
const hasPma = (installed) => installed || state.me.user.role === "admin";
const exportLink = (d) => h("a", { href: `/api/databases/${d.id}/export` }).click();
const importDb = (d, then = refresh) => { const i = h("input", { type: "file", accept: ".sql", onchange: async () => { const f = i.files[0]; if (f && (await confirmDo(`Import ${f.name}?`, `Tables with the same name in ${d.name} are replaced.`, "Import", () => upload(`/databases/${d.id}/import`, [f]), "Import finished"))) then(); } }); i.click(); };
const removeDb = async (d, then) => { if (await confirmDo(`Delete ${d.name}?`, "All tables and data in this database are deleted for good.", "Delete database", () => del(`/databases/${d.id}`), "Database deleted")) then(); };
const connect = (d, x) => [["Server", x.host], ["Port", x.port], ["Database name", d.name], ["Username", d.users.map((u) => u.username).join(", ")]];

page("databases", async () => {
  const x = await get("/databases");
  const add = async () => {
    const owner = await ownerField(), pre = staff() ? "account_" : `${state.me.user.username}_`;
    const r = await dialog({ title: "Create database", label: "Create database", fields: [...owner,
      { name: "name", label: "Database name", prefix: pre, required: true }, { name: "username", label: "Database user", prefix: pre, required: true },
      { name: "password", label: "Password for this user", type: "password", required: true, hint: "At least 10 characters. Keep a copy: the panel cannot show it again." }], submit: (v) => post("/databases", v) });
    if (r) { toast(`${r.name} was created`); go(`db/${r.id}`); }
  };
  const row = (d) => listRow({ href: `#/db/${d.id}`, face: face("db"), name: d.name, sub: staff() && d.owner,
    mid: [t(d.tables === 1 ? "1 table" : `${count(d.tables)} tables`), h("div", { class: "small muted num" }, size(d.size))],
    state: h("span", { class: "muted" }, t(d.users.length === 1 ? "1 user" : `${d.users.length} users`)),
    acts: [x.running && hasPma(x.phpmyadmin) && quiet("Open phpMyAdmin", "link", () => openPma(d, x.phpmyadmin)), btn(`More for ${d.name}`, (e) => popup(e, [["Open", "table", () => go(`db/${d.id}`)], ["SQL editor", "code", () => go(`db/${d.id}/sql`)], ["Connection details", "key", () => go(`db/${d.id}/connect`)], 0, ["Export as SQL", "down", () => exportLink(d)], ["Import an SQL file", "up", () => importDb(d)], 0, ["Delete", "trash", () => removeDb(d, refresh), { danger: 1 }]]), { icon: "dots", iconOnly: true, class: "quiet" })] });
  return [
    head("Databases", "Look into your tables and choose who can use them.", !state.me.help && x.databases.length > 0 && btn("Create database", add, { class: "main", icon: "plus", disabled: !x.running })),
    !x.running && h("div", { class: "note warn" }, state.me.user.role === "admin" ? [t("The database server is not running."), " ", h("a", { href: "#/software" }, t("Install MariaDB")), " ", h("a", { href: "#/services" }, t("Check the services"))] : t("The database server is not running. Please contact your hosting provider.")),
    quietList(x.databases, row, { find: (d) => d.name + " " + d.owner, empty: ["db", "No databases yet", "Create one for WordPress or your own PHP application.", btn("Create database", add, { class: "main", icon: "plus", disabled: !x.running })] })];
});

// ---- Columns ----
const TYPES = [["INT", "Whole number"], ["BIGINT UNSIGNED", "Large whole number, for IDs"], ["DECIMAL(10,2)", "Money and other exact numbers"], ["DOUBLE", "Number with decimals"], ["TINYINT(1)", "Yes or no"], ["VARCHAR(255)", "Short text"], ["TEXT", "Long text"], ["LONGTEXT", "Very long text"], ["DATE", "Date"], ["DATETIME", "Date and time"], ["TIMESTAMP", "Moment in time"], ["TIME", "Time of day"], ["JSON", "JSON data"]];
const typeList = () => TYPES.map(([v, l]) => [v, `${t(l)} (${v})`]);
const is = { text: (c) => /char|text|enum|set\(|json/i.test(c.type), blob: (c) => /blob|binary|^bit|geometry|point|polygon|linestring/i.test(c.type), num: (c) => /int|decimal|float|double|numeric/i.test(c.type), bool: (c) => /^tinyint\(1\)/i.test(c.type), made: (c) => /GENERATED/i.test(c.extra) && !/DEFAULT_GENERATED/i.test(c.extra), auto: (c) => /auto_increment/i.test(c.extra) };
const options = (c) => [...(/^(?:enum|set)\((.*)\)$/is.exec(c.type)?.[1] || "").matchAll(/'((?:[^']|'')*)'/g)].map((m) => m[1].replaceAll("''", "'"));
/** MariaDB writes defaults as SQL, MySQL as bare text. Returns [kind, value]. */
function readDefault(c) {
  const d = c.def;
  if (d == null) return c.nullable === "1" ? ["null", ""] : ["none", ""];
  if (/^null$/i.test(d)) return ["null", ""];
  if (/^(current_timestamp|now)(\(\d*\))?$/i.test(d)) return ["now", ""];
  return ["value", /^'.*'$/s.test(d) ? d.slice(1, -1).replaceAll("''", "'") : d];
}
const define = (v) => [q(v.name), v.type, v.collation && `COLLATE ${v.collation}`, v.nullable ? "NULL" : "NOT NULL", v.auto ? "AUTO_INCREMENT" : { null: v.nullable && "DEFAULT NULL", now: "DEFAULT CURRENT_TIMESTAMP", value: `DEFAULT ${str(v.value)}` }[v.def], v.update && "ON UPDATE CURRENT_TIMESTAMP", v.comment && `COMMENT ${str(v.comment)}`].filter(Boolean).join(" ");
/** Asks for one column. Resolves to its definition in SQL. */
async function askColumn(c, submit) {
  const [def, value] = c ? readDefault(c) : ["null", ""], known = c && TYPES.find(([v]) => v.toLowerCase() === c.type.toLowerCase().replace(/^(int|bigint)\(\d+\)/, "$1"));
  return dialog({ title: c ? `Change ${c.name}` : "Add column", label: c ? "Save column" : "Add column", fields: [
    { name: "name", label: "Name", value: c?.name, required: true, placeholder: "title" },
    { name: "kind", label: "Type", type: "select", value: c ? (known ? known[0] : "") : "VARCHAR(255)", options: [...typeList(), ["", "Another type"]] },
    { name: "own", label: "Type in SQL", value: c?.type, required: true, placeholder: "ENUM('a','b')", show: (v) => v.kind === "" },
    { name: "nullable", label: "May be empty (NULL)", type: "check", value: c ? c.nullable === "1" : true },
    { name: "def", label: "Value for new rows", type: "select", value: def, options: [["none", "None, it must be filled in"], ["null", "Empty (NULL)"], ["value", "A fixed value"], ["now", "The current time"]] },
    { name: "value", label: "Fixed value", value, show: (v) => v.def === "value" },
  ], submit: (v) => {
    const type = v.kind || v.own;
    if (!/^[a-z]+(\s*\((?:[^;'()]|'(?:[^']|'')*')*\))?(\s+[a-z0-9_ ]+)?$/i.test(type.trim())) throw new Error("Check the type of the column");
    const same = c && is.text(c) && is.text({ type }) && !/json/i.test(type);
    return submit(define({ name: v.name, type: c && known && known[0] === v.kind ? c.type : type, nullable: v.nullable, def: v.def === "null" && !v.nullable ? "none" : v.def, value: v.value, auto: c && is.auto(c), update: c && /on update/i.test(c.extra), comment: c?.comment, collation: same && c.collation }), v.name);
  } });
}

// ---- Small helpers ----
const csv = (cols, rows) => "\ufeff" + [cols, ...rows].map((r) => r.map((v) => (v == null ? "" : /[",\r\n]/.test(v) ? `"${String(v).replaceAll('"', '""')}"` : v)).join(",")).join("\r\n");
const give = (name, text) => { const u = URL.createObjectURL(new Blob([text], { type: "text/csv" })); h("a", { href: u, download: name }).click(); setTimeout(() => URL.revokeObjectURL(u), 5000); };
/** Cut a text into statements, leaving strings, names and comments alone. */
export function statements(text) {
  const out = [];
  let from = 0;
  const re = /'(?:[^'\\]|\\[\s\S]|'')*'?|"(?:[^"\\]|\\[\s\S]|"")*"?|`[^`]*`?|--[ \t][^\n]*|#[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|;/g;
  for (const m of text.matchAll(re)) if (m[0] === ";") { out.push([from, m.index]); from = m.index + 1; }
  out.push([from, text.length]);
  return out.map(([a, b]) => ({ a, b, sql: text.slice(a, b).trim() })).filter((x) => x.sql.replace(/--[ \t][^\n]*|#[^\n]*|\/\*[\s\S]*?\*\//g, "").trim());
}
const OPS = [["=", "is"], ["<>", "is not"], ["like", "contains"], ["start", "begins with"], [">", "is more than"], ["<", "is less than"], [">=", "is at least"], ["<=", "is at most"], ["null", "is empty (NULL)"], ["notnull", "is not empty"]];
const keep = {}; // per database: where somebody was

// ---- The workspace ----
page("db", async (id, part = "", name = "") => {
  let tables = [], broken = null;
  const read = async () => { try { tables = await get(`/databases/${id}/schema`); broken = null; } catch (e) { tables = []; broken = e.message; } };
  const [list] = await Promise.all([get("/databases"), read()]), d = list.databases.find((x) => x.id === Number(id));
  if (!d) throw new Error("Database not found");
  const me = (keep[id] ||= { side: innerWidth > 800, sql: "", per: 100, views: {} }), key = `sora-sql-${state.me.user.id}-${id}`;
  const run = (sql, params, whole) => post(`/databases/${id}/query`, { sql, params, whole });
  const side = h("div", { class: "ide-panel" }), top = h("div", { class: "stu-top" }), body = h("div", { class: "stu-body" }), bar = (...l) => top.replaceChildren(...l.filter(Boolean));
  const at = (p, n = "") => `#/db/${id}${p ? "/" + p : ""}${n ? "/" + encodeURIComponent(n) : ""}`;
  const to = (p, n) => { const x = at(p, n); if (location.hash === x) refresh(); else location.hash = x; };
  const again = async () => { await read(); left(); await main(); };

  // ---- Tables on the left ----
  let want = "";
  const names = h("div", { class: "stu-list" }), drawNames = () => {
    const l = tables.filter((x) => x.name.toLowerCase().includes(want));
    names.replaceChildren(...(l.length ? l.map((x) => h("a", { href: at("table", x.name), class: x.name === name ? "on" : null, title: x.name, oncontextmenu: (e) => { e.preventDefault(); tableMenu(e, x); } }, icon(x.view === "1" ? "image" : "table"), h("span", null, x.name), h("small", { class: "num" }, x.view === "1" ? t("View") : "~" + count(x.rows)))) : [h("p", { class: "muted small pad" }, t(want ? "Nothing matches" : "No tables yet"))]));
    names.querySelector(".on")?.scrollIntoView({ block: "nearest" });
  };
  function left() {
    if (part === "" || part === "table") {
      side.replaceChildren(h("header", null, h("h2", null, t("Tables")), btn("New table", createTable, { class: "quiet", icon: "plus", iconOnly: true })), h("label", { class: "stu-find" }, h("span", { class: "sr" }, t("Find a table")), icon("search"), h("input", { type: "search", placeholder: t("Find a table"), value: want, oninput: (e) => { want = e.target.value.trim().toLowerCase(); drawNames(); } })), names);
      drawNames();
    } else if (part === "sql") savedList(); else side.replaceChildren();
    stu.classList.toggle("noside", part === "connect" || part === "speed" || (part === "sql" ? !me.side : innerWidth <= 800 || !tables.length)); // on a phone the overview is the list of tables
  }
  const dropTable = async (x) => { if (await confirmDo(`Delete table ${x.name}?`, "The table and all rows in it are deleted for good.", "Delete table", () => run(`DROP ${x.view === "1" ? "VIEW" : "TABLE"} ${q(x.name)}`), "Table deleted")) to("", ""); };
  const emptyTable = async (x) => { if (await confirmDo(`Empty table ${x.name}?`, "All rows are deleted for good. The table itself stays.", "Delete all rows", () => run(`TRUNCATE TABLE ${q(x.name)}`), "All rows were deleted")) again(); };
  const renameTable = async (x) => { let n; if (await dialog({ title: "Rename table", label: "Rename", fields: [{ name: "to", label: "New name", value: x.name, required: true }], submit: async (v) => { await run(`RENAME TABLE ${q(x.name)} TO ${q(v.to)}`); n = v.to; } })) to("table", n); };
  const doubleTable = async (x) => { let n; if (await dialog({ title: "Copy table", label: "Copy table", fields: [{ name: "to", label: "Name of the copy", value: x.name + "_copy", required: true }, { name: "rows", label: "Copy the rows too", type: "check", value: true }], submit: async (v) => { await run(`CREATE TABLE ${q(v.to)} LIKE ${q(x.name)}`); n = v.to; if (v.rows) { const c = x.columns.filter((c) => !is.made(c)).map((c) => q(c.name)).join(","); await run(`INSERT INTO ${q(v.to)} (${c}) SELECT ${c} FROM ${q(x.name)}`); } } })) { toast("Table copied"); to("table", n); } };
  const tableMenu = (e, x) => popup(e, [["Open", "table", () => to("table", x.name)], ["Query it with SQL", "code", () => { me.sql = `SELECT *\nFROM ${q(x.name)}\nLIMIT 100;`; to("sql"); }], ["Export as CSV", "down", () => exportCsv(x)], ["Copy name", "copy", () => act(() => navigator.clipboard.writeText(x.name), "Copied")], 0, x.view !== "1" && ["Rename", "edit", () => renameTable(x)], x.view !== "1" && ["Copy table", "copy", () => doubleTable(x)], x.view !== "1" && ["Delete all rows", "x", () => emptyTable(x), { danger: 1 }], ["Delete table", "trash", () => dropTable(x), { danger: 1 }]]);
  const keysOf = (x) => { const own = x.indexes.find((i) => i.name === "PRIMARY") || x.indexes.find((i) => i.unique === "1" && i.columns.split(", ").every((c) => x.columns.find((y) => y.name === c)?.nullable !== "1")); return own ? own.columns.split(", ") : []; };
  async function exportCsv(x, where = "", params = []) {
    await act(async () => {
      const k = keysOf(x), rows = [], MOST = 100000;
      for (let off = 0; off < MOST; off += 500) { const r = await run(`SELECT * FROM ${q(x.name)}${where}${k.length ? ` ORDER BY ${k.map(q).join(",")}` : ""} LIMIT 500 OFFSET ${off}`, params, true); rows.push(...r.rows); if (r.rows.length < 500) break; }
      give(`${x.name}.csv`, csv(x.columns.map((c) => c.name), rows));
      toast(rows.length >= MOST ? `The first ${count(MOST)} rows were exported` : `${count(rows.length)} rows were exported`);
    });
  }

  // ---- New table ----
  async function createTable() {
    const rows = h("div", { class: "newcols" }), line = (n = "", type = "VARCHAR(255)", nul = true, def = "", auto = false) => {
      const el = h("div", { class: "newcol" }, h("input", { type: "text", value: n, placeholder: t("Name"), "aria-label": t("Column name"), spellcheck: "false", "data-c": "name" }), (() => { const s = h("select", { "aria-label": t("Type"), "data-c": "type" }, typeList().map(([v, l]) => h("option", { value: v }, l))); s.value = type; return s; })(),
        h("input", { type: "text", value: def, placeholder: t(auto ? "Counts up by itself" : "No default"), "aria-label": t("Value for new rows"), disabled: auto, "data-c": "def" }), h("label", { class: "check" }, h("input", { type: "checkbox", checked: nul, disabled: auto, "data-c": "nul" }), h("span", null, t("May be empty"))),
        auto ? h("span", { class: "tag plain" }, icon("key")) : quiet("Remove column", "x", () => el.remove()));
      el.auto = auto;
      return el;
    };
    rows.append(line("id", "BIGINT UNSIGNED", false, "", true), line("created_at", "TIMESTAMP", false, "now()"), line());
    const nameBox = field({ name: "table", label: "Table name", required: true, placeholder: "products" });
    let made;
    await dialog({ title: "New table", text: "Every table starts with an id that counts up and the time a row was added. Change or add what you need.", wide: "wide", label: "Create table", body: [nameBox, h("div", { class: "field" }, h("span", { class: "label" }, t("Columns")), rows, btn("Add column", () => { rows.append(line()); rows.lastChild.querySelector("input").focus(); }, { icon: "plus" }))], submit: async (v) => {
      const cols = [...rows.children].map((el) => { const g = (k) => el.querySelector(`[data-c=${k}]`), def = g("def").value.trim(); return { name: g("name").value.trim(), type: g("type").value, nullable: g("nul").checked && !el.auto, auto: el.auto, value: def, def: /^(now\(\)|current_timestamp(\(\))?)$/i.test(def) ? "now" : def ? "value" : "none" }; }).filter((c) => c.name);
      if (!cols.length) throw new Error("Give at least one column a name");
      const own = cols.find((c) => c.auto);
      await run(`CREATE TABLE ${q(v.table)} (\n  ${[...cols.map(define), own && `PRIMARY KEY (${q(own.name)})`].filter(Boolean).join(",\n  ")}\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4`);
      made = v.table;
    } });
    if (made) { toast("Table created"); to("table", made); }
  }

  // ---- One table ----
  async function tableView(x) {
    const v = (me.views[x.name] ||= { page: 0, sort: null, down: false, filters: [], tab: "data" }), own = x.view !== "1", keys = own ? keysOf(x) : [], canEdit = keys.length > 0;
    bar(h("a", { class: "btn quiet", href: at(""), "aria-label": t("All tables"), title: t("All tables") }, icon("back")), h("div", { class: "stu-name" }, h("h2", null, x.name)), choice("View", [["data", "Rows"], ["build", "Structure"]], v.tab, (k) => { v.tab = k; tableView(x); }), h("span", { class: "gap" }), quiet(`More for ${x.name}`, "dots", (e) => tableMenu(e, x)));
    return v.tab === "data" ? rowsView(x, v, keys, canEdit, own) : buildView(x, own);
  }
  async function rowsView(x, v, keys, canEdit, own) {
    const grid = h("div", { class: "grid-hold", tabindex: -1 }), foot = h("div", { class: "stu-foot" }), filters = h("div", { class: "stu-filters" }), tools = h("div", { class: "stu-tools" });
    let rows = [], all = null, chosen = new Set(), asked = 0;
    const col = new Map(x.columns.map((c, i) => [c.name, i]));
    const where = () => {
      const w = [], p = [];
      for (const f of v.filters) {
        if (!col.has(f.col) || (!/null/.test(f.op) && f.val === "")) continue;
        const safe = f.val.replace(/[\\%_]/g, "\\$&");
        w.push(`${q(f.col)} ${{ null: "IS NULL", notnull: "IS NOT NULL", like: "LIKE ?", start: "LIKE ?" }[f.op] || `${f.op} ?`}`);
        if (!/null/.test(f.op)) p.push(f.op === "like" ? `%${safe}%` : f.op === "start" ? `${safe}%` : f.val);
      }
      return [w.length ? ` WHERE ${w.join(" AND ")}` : "", p];
    };
    const full = (r) => r.map((y, i) => (y && y.length === 10 && /^(datetime|timestamp)/i.test(x.columns[i]?.type) ? y + " 00:00:00" : y));
    const load = async () => {
      const n = ++asked, [w, p] = where(), order = v.sort && col.has(v.sort) ? `${q(v.sort)}${v.down ? " DESC" : ""}` : keys.map(q).join(",");
      grid.classList.add("busy");
      try {
        const [r, c] = await Promise.all([run(`SELECT * FROM ${q(x.name)}${w}${order ? ` ORDER BY ${order}` : ""} LIMIT ${me.per} OFFSET ${v.page * me.per}`, p.length ? p : undefined), run(`SELECT COUNT(*) FROM ${q(x.name)}${w}`, p.length ? p : undefined)]);
        if (n !== asked) return;
        rows = r.rows.map(full); all = Number(c.rows[0][0]); chosen.clear();
        if (!rows.length && v.page && all) { v.page = Math.max(0, Math.ceil(all / me.per) - 1); return load(); }
        draw();
      } catch (e) { if (n === asked) grid.replaceChildren(h("div", { class: "note bad", style: "margin:1rem" }, e.message)); }
      grid.classList.remove("busy");
    };
    const pick = (r) => keys.map((k) => r[col.get(k)]), match = ` WHERE ${keys.map((k) => `${q(k)}=?`).join(" AND ")} LIMIT 1`;
    const write = (c, r) => canEdit && !is.blob(c) && !is.made(c);
    const set = async (r, c, val) => { const x2 = await act(() => run(`UPDATE ${q(x.name)} SET ${q(c.name)}=?${match}`, [val, ...pick(r)])); if (x2) { const f = await act(() => run(`SELECT * FROM ${q(x.name)}${keys.map((k, i) => `${i ? " AND" : " WHERE"} ${q(k)}=?`).join("")}`, pick(r).map((y, i) => (keys[i] === c.name ? val : y)))); if (f && f.rows[0]) rows[rows.indexOf(r)] = full(f.rows[0]); draw(); } };
    const whole = async (r, c) => { const y = r[col.get(c.name)]; return y && y.length > 2000 ? (await run(`SELECT ${q(c.name)} FROM ${q(x.name)}${match}`, pick(r), true)).rows[0][0] : y; };
    async function editCell(td, r, c) {
      if (!write(c, r)) return toast(canEdit ? "This column cannot be edited here" : "Rows can only be edited in tables with a primary key", true);
      const now = await act(async () => [await whole(r, c)]);
      if (!now || !td.isConnected) return;
      const was = now[0], list = options(c).length ? options(c) : is.bool(c) ? ["0", "1"] : null, long = !list && is.text(c) && (/text|json/i.test(c.type) || (was || "").length > 60 || (was || "").includes("\n"));
      const box = list && !/^set/i.test(c.type) ? h("select", null, list.map((o) => h("option", { value: o }, o))) : long ? h("textarea", { rows: 7, spellcheck: "false" }) : h("input", { type: "text", spellcheck: "false", inputmode: is.num(c) ? "decimal" : null });
      box.value = was ?? ""; box.setAttribute("aria-label", c.name);
      let over = false;
      const end = (save, val = box.value) => { if (over) return; over = true; pop.remove(); td.classList.remove("live"); grid.focus({ preventScroll: true }); if (save && val !== was) set(r, c, val); };
      const pop = h("div", { class: "celled" + (long ? " long" : "") }, box, h("div", { class: "row" }, h("button", { type: "button", class: "btn main", onclick: () => end(true) }, t("Save")), h("button", { type: "button", class: "btn", onclick: () => end(false) }, t("Cancel")), c.nullable === "1" && h("button", { type: "button", class: "btn quiet", onclick: () => end(true, null) }, t("Set to NULL")), h("span", { class: "muted small" }, t(long ? "Ctrl+Enter saves" : "Enter saves"))));
      box.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.preventDefault(); end(false); } if (e.key === "Enter" && (!long || e.ctrlKey || e.metaKey)) { e.preventDefault(); end(true); } });
      pop.addEventListener("focusout", (e) => setTimeout(() => { if (!over && !pop.contains(document.activeElement) && document.hasFocus()) end(box.value === (was ?? "") ? false : true); }));
      td.classList.add("live"); grid.append(pop);
      const a = td.getBoundingClientRect(), b = grid.getBoundingClientRect(), wide = Math.max(a.width, long ? 420 : 260);
      pop.style.width = Math.min(wide, b.width - 16) + "px";
      pop.style.left = grid.scrollLeft + Math.max(8, Math.min(a.left - b.left, b.width - Math.min(wide, b.width - 16) - 8)) + "px";
      pop.style.top = grid.scrollTop + Math.max(0, Math.min(a.top - b.top, b.height - pop.offsetHeight - 8)) + "px";
      box.focus({ preventScroll: true }); box.select?.();
    }
    /** The whole row as a form, also for new rows. */
    async function rowForm(r, copy) {
      let now = r;
      if (r && !copy) { const f = await act(() => run(`SELECT * FROM ${q(x.name)}${match}`, pick(r), true)); if (!f || !f.rows[0]) return; now = full(f.rows[0]); }
      const start = new Map(), parts = x.columns.filter((c) => !is.made(c) && !is.blob(c)).map((c, n) => {
        const i = col.get(c.name), [kind, def] = readDefault(c), fresh = !r || (copy && is.auto(c)), val = fresh ? null : now[i], list = /^enum/i.test(c.type) ? options(c) : is.bool(c) ? ["0", "1"] : null;
        const day = /^date$/i.test(c.type) ? "date" : /^(datetime|timestamp)(\(0\))?$/i.test(c.type) ? "datetime-local" : "text", say = fresh ? t(is.auto(c) ? "Counts up by itself" : kind === "now" ? "The current time" : kind === "value" ? `${def} when left empty` : c.nullable === "1" ? "Empty (NULL)" : "Required") : c.nullable === "1" ? "NULL" : "";
        const show = val == null ? "" : day === "datetime-local" ? val.slice(0, 19).replace(" ", "T") : val;
        const box = list ? h("select", null, h("option", { value: "\0" }, say || "NULL"), list.map((o) => h("option", { value: o }, is.bool(c) ? `${o} (${t(o === "1" ? "Yes" : "No")})` : o))) : /text|json/i.test(c.type) || (val || "").length > 120 ? h("textarea", { rows: /json/i.test(c.type) || (val || "").length > 400 ? 7 : 3, placeholder: say, spellcheck: "false" }) : h("input", { type: day, step: day === "datetime-local" ? 1 : null, placeholder: say, spellcheck: "false", inputmode: is.num(c) ? "decimal" : null });
        box.id = `row${n}`;
        box.value = val == null ? (list ? "\0" : "") : show;
        start.set(c.name, box.value);
        const empty = c.nullable === "1" && !list && !(fresh && kind === "null") && h("label", { class: "check small" }, h("input", { type: "checkbox", checked: !fresh && val == null, onchange: (e) => { box.disabled = e.target.checked; } }), h("span", null, "NULL"));
        if (empty && !fresh && val == null) box.disabled = true;
        return { c, box, fresh, val, empty, el: h("div", { class: "field" }, h("label", { for: box.id }, c.name, " ", h("small", { class: "muted" }, c.type), keys.includes(c.name) && h("span", { class: "keymark", title: t("Primary key") }, icon("key"))), box, empty, c.comment && h("div", { class: "hint" }, c.comment)) };
      });
      const done = await dialog({ title: r && !copy ? "Edit row" : "New row", text: x.name, wide: "drawer", label: r && !copy ? "Save row" : "Add row", body: parts.map((p) => p.el), submit: async () => {
        const list = [];
        for (const p of parts) {
          let y = p.box.value;
          const nul = p.empty ? p.empty.querySelector("input").checked : y === "\0";
          if (p.fresh) { if (nul && p.empty) list.push([p.c, null]); else if (y !== "" && y !== "\0") list.push([p.c, y.replace("T", p.box.type === "datetime-local" ? " " : "T")]); else if (readDefault(p.c)[0] === "none" && is.text(p.c) && !p.empty && y === "" && !options(p.c).length) list.push([p.c, ""]); continue; }
          if (p.box.type === "datetime-local") y = y.replace("T", " ") + (/:\d\d:\d\d$/.test(y) || !y ? "" : ":00");
          if (copy) { list.push([p.c, nul ? null : y]); continue; }
          const was = p.val; if (nul ? was != null : p.box.value !== start.get(p.c.name) || was == null) list.push([p.c, nul ? null : y]);
        }
        if (r && !copy) { if (list.length) await run(`UPDATE ${q(x.name)} SET ${list.map(([c]) => `${q(c.name)}=?`).join(",")}${match}`, [...list.map((l) => l[1]), ...pick(r)]); } else await run(`INSERT INTO ${q(x.name)} (${list.map(([c]) => q(c.name)).join(",")}) VALUES (${list.map(() => "?").join(",")})`, list.map((l) => l[1]));
      } });
      if (done) { toast(r && !copy ? "Row saved" : "Row added"); load(); }
    }
    const removeRows = async (l) => { if (await confirmDo(l.length === 1 ? "Delete this row?" : `Delete ${l.length} rows?`, "Deleted rows cannot be brought back, except from a backup.", "Delete", async () => { for (const r of l) await run(`DELETE FROM ${q(x.name)}${match}`, pick(r)); }, l.length === 1 ? "Row deleted" : "Rows deleted")) load(); };
    const cellMenu = (e, r, c) => { const y = r[col.get(c.name)]; popup(e, [
      write(c, r) && ["Edit cell", "edit", () => editCell(e.target.closest("td"), r, c)], canEdit && ["Edit row", "lines", () => rowForm(r)], ["Copy value", "copy", () => act(async () => navigator.clipboard.writeText((canEdit ? await whole(r, c) : y) ?? ""), "Copied")],
      ["Copy row as JSON", "braces", () => act(() => navigator.clipboard.writeText(JSON.stringify(Object.fromEntries(x.columns.map((k, i) => [k.name, r[i]])), null, 2)), "Copied")], 0,
      ["Filter by this value", "filter", () => { v.filters.push(y == null ? { col: c.name, op: "null", val: "" } : { col: c.name, op: "=", val: y }); v.page = 0; bars(); load(); }], canEdit && write(c, r) && c.nullable === "1" && y != null && ["Set to NULL", "x", () => set(r, c, null)], canEdit && ["Duplicate row", "copy", () => rowForm(r, true)], canEdit && 0, canEdit && ["Delete row", "trash", () => removeRows([r]), { danger: 1 }]]); };
    function draw() {
      const tick = (on, fn, label) => h("input", { type: "checkbox", checked: on, "aria-label": t(label), onchange: fn });
      const link = (c) => x.links.find((l) => l.column === c.name);
      grid.replaceChildren(h("table", { class: "grid" },
        h("thead", null, h("tr", null, canEdit && h("th", { class: "gk" }, tick(rows.length > 0 && chosen.size === rows.length, (e) => { chosen = new Set(e.target.checked ? rows : []); draw(); }, "Select all")), x.columns.map((c) => h("th", { scope: "col", "aria-sort": v.sort === c.name ? (v.down ? "descending" : "ascending") : null }, h("button", { type: "button", title: `${c.name} ${c.type}`, onclick: () => { if (v.sort !== c.name) { v.sort = c.name; v.down = false; } else if (!v.down) v.down = true; else v.sort = null; v.page = 0; load(); } }, keys.includes(c.name) && h("span", { class: "keymark" }, icon("key")), h("b", null, c.name), h("small", null, c.type.replace(/\(.*$/s, "")), v.sort === c.name && h("span", { class: "dirn" + (v.down ? "" : " up") }, icon("chev"))))))),
        h("tbody", null, rows.map((r) => h("tr", { class: chosen.has(r) ? "on" : null }, canEdit && h("td", { class: "gk" }, tick(chosen.has(r), (e) => { e.target.checked ? chosen.add(r) : chosen.delete(r); e.target.closest("tr").classList.toggle("on", e.target.checked); bars(); }, "Select row")),
          x.columns.map((c, i) => { const y = r[i], l = y != null && link(c); return h("td", { class: is.num(c) ? "r" : null, tabindex: 0, ondblclick: (e) => e.target.closest("a") || editCell(e.currentTarget, r, c), oncontextmenu: (e) => { e.preventDefault(); cellMenu(e, r, c); }, onkeydown: (e) => { if (e.target !== e.currentTarget) return; const td = e.currentTarget, n = [...td.parentNode.children].indexOf(td), to = { ArrowRight: td.nextElementSibling, ArrowLeft: td.previousElementSibling, ArrowDown: td.parentNode.nextElementSibling?.children[n], ArrowUp: td.parentNode.previousElementSibling?.children[n] }[e.key]; if (to) { e.preventDefault(); to.focus(); } else if (e.key === "Enter" || e.key === "F2") { e.preventDefault(); editCell(td, r, c); } else if ((e.ctrlKey || e.metaKey) && e.code === "KeyC" && !String(getSelection())) act(() => navigator.clipboard.writeText(y ?? ""), "Copied"); } },
            y == null ? h("i", { class: "nul" }, "NULL") : l ? h("span", null, y, " ", h("a", { href: at("table", l.to_table), title: t(`Go to ${l.to_table}`), "aria-label": t(`Go to ${l.to_table}`), onclick: () => { me.views[l.to_table] = { page: 0, sort: null, down: false, filters: [{ col: l.to_column, op: "=", val: y }], tab: "data" }; } }, icon("right"))) : y.length > 300 ? y.slice(0, 300) + "…" : y); }))))),
        rows.length ? "" : h("div", { class: "empty" }, h("b", null, t(v.filters.length ? "No row matches" : "This table is empty")), t(v.filters.length ? "Change or remove a filter." : "Add the first row, or import an SQL file."), !v.filters.length && own && h("div", null, btn("Add row", () => rowForm(), { class: "main", icon: "plus" }))));
      bars();
    }
    function bars() {
      const pages = Math.max(1, Math.ceil((all || 0) / me.per)), turn = (n) => { v.page = Math.max(0, Math.min(pages - 1, n)); grid.scrollTop = 0; return load(); };
      tools.replaceChildren(...[btn("Filter", () => { v.filters.push({ col: x.columns[0].name, op: is.text(x.columns[0]) ? "like" : "=", val: "" }); bars(); filters.querySelector(".stu-filter:last-of-type input")?.focus(); }, { icon: "filter", class: v.filters.length ? "lit" : "" }), btn("Refresh", load, { icon: "redo", iconOnly: true }), chosen.size > 0 && btn(chosen.size === 1 ? "Delete 1 row" : `Delete ${chosen.size} rows`, () => removeRows([...chosen]), { class: "danger", icon: "trash" }), h("span", { class: "gap" }),
        btn("Export CSV", () => exportCsv(x, ...where()), { icon: "down" }), own && btn("Add row", () => rowForm(), { class: "main", icon: "plus" })].filter(Boolean));
      const focus = filters.contains(document.activeElement);
      if (!focus) filters.replaceChildren(...v.filters.map((f, n) => {
        const a = h("select", { "aria-label": t("Column"), onchange: (e) => { f.col = e.target.value; go(); } }, x.columns.map((c) => h("option", { value: c.name }, c.name))), o = h("select", { "aria-label": t("Comparison"), onchange: (e) => { f.op = e.target.value; i.hidden = /null/.test(f.op); go(); } }, OPS.map(([k, l]) => h("option", { value: k }, t(l)))), i = h("input", { type: "text", "aria-label": t("Value"), placeholder: t("Value"), value: f.val, hidden: /null/.test(f.op), spellcheck: "false", oninput: (e) => { f.val = e.target.value; clearTimeout(f.wait); f.wait = setTimeout(go, 350); } }), go = () => { v.page = 0; load(); };
        a.value = f.col; o.value = f.op;
        return h("div", { class: "stu-filter" }, h("span", { class: "muted small" }, t(n ? "and" : "Where")), a, o, i, quiet("Remove filter", "x", () => { v.filters.splice(n, 1); v.page = 0; document.activeElement.blur(); bars(); load(); }));
      }));
      filters.hidden = !v.filters.length;
      const per = h("select", { "aria-label": t("Rows per page"), onchange: (e) => { me.per = Number(e.target.value); v.page = 0; load(); } }, [50, 100, 250, 500].map((n) => h("option", { value: n }, t(`${n} rows`))));
      per.value = me.per;
      foot.replaceChildren(btn("Previous page", () => turn(v.page - 1), { icon: "back", iconOnly: true, disabled: !v.page }), h("span", null, t(`Page ${count(v.page + 1)} of ${count(pages)}`)), btn("Next page", () => turn(v.page + 1), { icon: "right", iconOnly: true, disabled: v.page >= pages - 1 }), per, h("span", { class: "muted" }, all == null ? "" : t(all === 1 ? "1 row" : `${count(all)} rows`)), h("span", { class: "gap" }), h("span", { class: "muted small wideonly" }, t(canEdit ? "Double-click a cell to change it" : own ? "Add a primary key under Structure to edit rows" : "Views can only be read")));
    }
    body.replaceChildren(tools, filters, grid, foot);
    bars();
    await load();
  }
  function buildView(x, own) {
    const alter = (sql) => run(`ALTER TABLE ${q(x.name)} ${sql}`), act2 = (sql, done) => act(() => alter(sql), done, again), yes = (b) => (b ? icon("check") : "");
    const dropCol = async (c) => { if (await confirmDo(`Delete column ${c.name}?`, "Its values in every row are deleted for good.", "Delete column", () => alter(`DROP COLUMN ${q(c.name)}`), "Column deleted")) again(); };
    const addIndex = async () => { if (await dialog({ title: "Add index", text: "An index makes searching and sorting by these columns fast.", label: "Add index", fields: [{ name: "kind", label: "Type", type: "select", options: [["INDEX", "Index, for speed"], ["UNIQUE INDEX", "Unique, every value only once"], x.indexes.some((i) => i.name === "PRIMARY") ? null : ["PRIMARY KEY", "Primary key, identifies a row"]].filter(Boolean) }], body: h("div", { class: "field" }, h("span", { class: "label" }, t("Columns")), h("div", { class: "ticks" }, x.columns.map((c) => h("label", { class: "check" }, h("input", { type: "checkbox", "data-col": c.name }), h("span", null, c.name))))), submit: async (v) => {
      const c = [...document.querySelectorAll("dialog[open] [data-col]:checked")].map((b) => x.columns.find((y) => y.name === b.dataset.col));
      if (!c.length) throw new Error("Choose at least one column");
      const list = c.map((y) => q(y.name) + (/text|blob/i.test(y.type) ? "(190)" : "")).join(",");
      await alter(`ADD ${v.kind}${v.kind === "PRIMARY KEY" ? "" : ` ${q(`${x.name}_${c.map((y) => y.name).join("_")}`.slice(0, 60))}`} (${list})`);
    } })) { toast("Index added"); again(); } };
    const card = (title, action, cols, rows, none) => h("section", { class: "panel dense" }, h("header", null, h("h2", null, t(title)), action), rows.length ? h("div", { class: "scroll" }, h("table", null, h("thead", null, h("tr", null, cols.map((c) => h("th", null, c && t(c))))), h("tbody", null, rows))) : h("div", { class: "empty" }, t(none)));
    const def = (c) => { const [k, y] = readDefault(c); return is.auto(c) ? t("Counts up by itself") : k === "now" ? t("The current time") : k === "value" ? h("code", null, y === "" ? "''" : y) : k === "null" ? h("i", { class: "nul" }, "NULL") : ""; };
    body.replaceChildren(h("div", { class: "stu-build" },
      h("div", { class: "stu-facts" }, [["Rows", "~" + count(x.rows)], ["Size", size(Number(x.size))], ["Engine", x.engine || t("View")], ["Collation", x.collation || ""]].map(([k, y]) => h("span", null, h("small", { class: "muted" }, t(k)), h("b", null, y)))),
      card("Columns", own && btn("Add column", async () => { if (await askColumn(null, (sql) => alter(`ADD COLUMN ${sql}`))) { toast("Column added"); again(); } }, { icon: "plus" }), ["Name", "Type", "May be empty", "Value for new rows", ""], x.columns.map((c) => h("tr", null, h("td", null, h("span", { class: "row" }, h("b", null, c.name), c.key === "PRI" && h("span", { class: "keymark", title: t("Primary key") }, icon("key")))), h("td", null, h("code", null, c.type)), h("td", null, yes(c.nullable === "1")), h("td", null, def(c)), h("td", { class: "acts" }, own && !is.made(c) && quiet(`Change ${c.name}`, "edit", async () => { if (await askColumn(c, (sql) => alter(`CHANGE COLUMN ${q(c.name)} ${sql}`))) { toast("Column saved"); again(); } }), own && x.columns.length > 1 && quiet(`Delete ${c.name}`, "trash", () => dropCol(c), 1)))), "No columns"),
      own && card("Indexes", btn("Add index", addIndex, { icon: "plus" }), ["Name", "Columns", "Type", ""], x.indexes.map((i) => h("tr", null, h("td", null, h("b", null, i.name)), h("td", null, i.columns), h("td", null, t(i.name === "PRIMARY" ? "Primary key" : i.unique === "1" ? "Unique" : "Index")), h("td", { class: "acts" }, quiet(`Delete ${i.name}`, "trash", async () => { if (await confirmDo(`Delete index ${i.name}?`, "The data stays. Searching by these columns gets slower.", "Delete index", () => alter(i.name === "PRIMARY" ? "DROP PRIMARY KEY" : `DROP INDEX ${q(i.name)}`), "Index deleted")) again(); }, 1)))), "No indexes yet"),
      x.links.length > 0 && card("Links to other tables", null, ["Column", "Points to", ""], x.links.map((l) => h("tr", null, h("td", null, h("b", null, l.column)), h("td", null, h("a", { href: at("table", l.to_table) }, `${l.to_table}.${l.to_column}`)), h("td", { class: "acts" }, quiet(`Delete ${l.name}`, "trash", async () => { if (await confirmDo(`Delete link ${l.name}?`, "The data stays. The database no longer checks that both sides fit together.", "Delete link", () => alter(`DROP FOREIGN KEY ${q(l.name)}`), "Link deleted")) again(); }, 1)))), "")));
  }

  // ---- SQL ----
  const kept = () => store(key) || [];
  let sqlEd = null;
  function savedList() {
    const use = (sql) => { sqlEd.set(sql); sqlEd.focus(); }, row = (s, i) => h("div", { class: "stu-saved" }, h("button", { type: "button", onclick: () => use(s.sql), title: s.sql }, icon("code"), h("span", null, s.name)), quiet(`Delete ${s.name}`, "x", () => { store(key, kept().filter((_, n) => n !== i)); savedList(); }));
    const READY = [["All tables and their size", "SELECT table_name, table_rows, ROUND((data_length + index_length) / 1024 / 1024, 2) AS size_mb\nFROM information_schema.tables\nWHERE table_schema = DATABASE()\nORDER BY size_mb DESC;"], ["Running queries", "SHOW FULL PROCESSLIST;"], ["Create a table", "CREATE TABLE products (\n  id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY,\n  name VARCHAR(255) NOT NULL,\n  price DECIMAL(10,2) NOT NULL DEFAULT 0,\n  created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP\n);"]], mine = kept(), past = me.past || [];
    side.replaceChildren(h("header", null, h("h2", null, t("Queries")), btn("Save this query", saveQuery, { class: "quiet", icon: "save", iconOnly: true })), h("div", { class: "stu-list sqls" },
      h("h3", null, t("Saved")), ...(mine.length ? mine.map(row) : [h("p", { class: "muted small pad" }, t("Keep a query with the button above."))]),
      h("h3", null, t("Examples")), ...READY.map(([n, sql]) => h("div", { class: "stu-saved" }, h("button", { type: "button", onclick: () => use(sql) }, icon("code"), h("span", null, t(n))))),
      past.length ? h("h3", null, t("Run before")) : "", ...past.map((sql) => h("div", { class: "stu-saved" }, h("button", { type: "button", title: sql, onclick: () => use(sql) }, icon("clock"), h("span", null, sql.replace(/\s+/g, " ").slice(0, 60)))))));
  }
  async function saveQuery() { const sql = sqlEd.value.trim(); if (!sql) return toast("Write a query first", true); if (await dialog({ title: "Save this query", text: "It is kept in this browser.", label: "Save", fields: [{ name: "name", label: "Name", required: true }], submit: (v) => { store(key, [...kept(), { name: v.name, sql }]); } })) { toast("Query saved"); savedList(); } }
  function sqlView() {
    const out = h("div", { class: "stu-out" }, h("div", { class: "empty" }, t("The result appears here.")));
    const exec = async () => {
      const all = sqlEd.value, s = sqlEd.chosen.trim() ? statements(sqlEd.chosen) : statements(all);
      if (!s.length) return;
      out.replaceChildren(h("p", { class: "load pad" }, t("Running")));
      let last = null, n = 0, ms = 0;
      try { for (const x of s) { last = await run(x.sql); ms += last.ms; n++; } } catch (e) {
        out.replaceChildren(h("div", { class: "note bad", style: "margin:1rem" }, s.length > 1 ? h("b", null, t(`Statement ${n + 1} of ${s.length}: `)) : "", e.message));
        if (n) refreshTables(s);
        return;
      }
      me.past = [all.trim(), ...(me.past || []).filter((x) => x !== all.trim())].slice(0, 12); savedList();
      const r = last, say = r.columns.length ? t(r.more ? `The first ${count(r.rows.length)} rows, ${ms} ms` : r.rows.length === 1 ? `1 row, ${ms} ms` : `${count(r.rows.length)} rows, ${ms} ms`) : t(`Done. ${count(r.affected)} rows changed, ${ms} ms`);
      out.replaceChildren(h("div", { class: "stu-tools" }, h("span", { class: "row" }, h("span", { class: "flag good" }, icon("check")), say), s.length > 1 && h("span", { class: "muted small" }, t(`${s.length} statements, the last result is shown`)), h("span", { class: "gap" }), r.rows.length > 0 && btn("Export CSV", () => give(`${d.name}.csv`, csv(r.columns, r.rows)), { icon: "down" })),
        r.rows.length ? h("div", { class: "grid-hold" }, h("table", { class: "grid" }, h("thead", null, h("tr", null, r.columns.map((c) => h("th", null, h("b", null, c))))), h("tbody", null, r.rows.map((x) => h("tr", null, x.map((y) => h("td", { title: y }, y == null ? h("i", { class: "nul" }, "NULL") : y.slice(0, 300)))))))) : h("div", { class: "empty" }, t(r.columns.length ? "The query returned no rows." : "The statement has run.")));
      refreshTables(s);
    };
    const refreshTables = (s) => { if (s.some((x) => /^\s*(create|drop|alter|rename|truncate|insert|delete|replace|load)/i.test(x.sql))) read(); };
    sqlEd = editor({ name: "query.sql", language: "sql", label: t("SQL"), text: me.sql, onchange: () => { me.sql = sqlEd.value; } });
    sqlEd.el.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); e.stopPropagation(); exec(); } }, true);
    bar(btn("Queries", () => { me.side = !me.side; left(); }, { icon: "list", class: "quiet" }), h("span", { class: "gap" }), h("span", { class: "muted small wideonly" }, t("Ctrl+Enter runs it, or only the part you selected")), btn("Run", exec, { class: "main", icon: "play" }));
    body.replaceChildren(h("div", { class: "stu-sql" }, sqlEd.el), out);
    setTimeout(() => sqlEd.focus());
  }

  // ---- Connecting ----
  function connectView() {
    const addUser = async () => { if (await dialog({ title: `Add user to ${d.name}`, label: "Add user", fields: [{ name: "username", label: "Username", prefix: `${d.owner}_`, required: true }, { name: "password", label: "Password", type: "password", required: true, hint: "At least 10 characters." }], submit: (v) => post(`/databases/${d.id}/users`, v) })) { toast("Database user added"); refresh(); } };
    const pass = async (u) => { if (await dialog({ title: `New password for ${u.username}`, text: "Websites that use this login need the new password too.", label: "Change password", fields: [{ name: "password", label: "New password", type: "password", required: true }], submit: (v) => put(`/db-users/${u.id}`, v) })) toast("Password changed"); };
    const user = d.users[0]?.username || "username";
    const SAMPLE = { PHP: `$db = new PDO(\n  'mysql:host=${list.host};port=${list.port};dbname=${d.name};charset=utf8mb4',\n  '${user}',\n  'your password'\n);`, WordPress: `define( 'DB_NAME', '${d.name}' );\ndefine( 'DB_USER', '${user}' );\ndefine( 'DB_PASSWORD', 'your password' );\ndefine( 'DB_HOST', '${list.host}:${list.port}' );`, Laravel: `DB_CONNECTION=mysql\nDB_HOST=${list.host}\nDB_PORT=${list.port}\nDB_DATABASE=${d.name}\nDB_USERNAME=${user}\nDB_PASSWORD="your password"`, "Node.js": `const db = await mysql.createConnection({\n  host: '${list.host}',\n  port: ${list.port},\n  user: '${user}',\n  password: 'your password',\n  database: '${d.name}',\n});`, Python: `db = pymysql.connect(\n    host='${list.host}',\n    port=${list.port},\n    user='${user}',\n    password='your password',\n    database='${d.name}',\n)` };
    const code = h("pre", { class: "snip" }), pick = (k) => { code.textContent = SAMPLE[k]; };
    pick("PHP");
    bar();
    body.replaceChildren(h("div", { class: "stu-build" },
      h("section", { class: "panel nsbar" }, h("div", { class: "setwhat" }, h("b", null, t("Connection details")), h("p", { class: "small muted" }, t("Enter these in your website or program."))), cells([["Server", list.host], ["Port", list.port], ["Database name", d.name]])),
      h("div", { class: "cols" },
        h("section", { class: "panel" }, h("header", null, h("h2", null, t("Users")), btn("Add user", addUser, { icon: "plus" })), d.users.length ? h("ul", { class: "ulist" }, d.users.map((u) => h("li", null, h("b", { class: "oneline", title: u.username }, u.username), quiet("Copy username", "copy", () => copyText(u.username)), quiet(`Change password of ${u.username}`, "key", () => pass(u)), quiet(`Delete user ${u.username}`, "trash", async () => { if (await confirmDo(`Delete database user ${u.username}?`, "Websites that use this login lose their database connection.", "Delete user", () => del(`/db-users/${u.id}`), "User deleted")) refresh(); })))) : h("div", { class: "empty" }, t("Nobody can use this database yet."))),
        h("section", { class: "panel" }, h("header", null, h("h2", null, t("Code for your website"))), h("div", { class: "body" }, choice("Language", Object.keys(SAMPLE).map((k) => [k, k]), "PHP", pick), h("div", { class: "snipbox", style: "margin:.8rem 0 0" }, code, quiet("Copy", "copy", () => copyText(code.textContent))))))));
  }

  // ---- Slow queries ----
  async function speedView() {
    bar(h("div", { class: "stu-name" }, h("h2", null, t("Slow queries"))), h("span", { class: "gap" }));
    body.replaceChildren(h("p", { class: "load pad" }, t("Looking at the queries")));
    const x = await get(`/databases/${id}/slow`).catch((e) => ({ error: e.message }));
    if (part !== "speed" || !body.isConnected && stu.isConnected) return;
    if (x.error) return body.replaceChildren(h("div", { class: "note bad", style: "margin:1rem" }, t(x.error)));
    const list = x.queries, indexes = list.flatMap((y) => y.index).filter((y, i, a) => a.findIndex((z) => z.sql === y.sql) === i), ms = (n) => (n >= 10000 ? t(`${Math.round(n / 1000)} s`) : n >= 1000 ? t(`${(n / 1000).toFixed(1)} s`) : t(`${n} ms`));
    const forget = async () => { if (await confirmDo("Start over?", "The list is emptied and fills again with what is slow from now on.", "Empty the list", () => del(`/databases/${id}/slow`), "The list is empty")) speedView(); };
    const addIndex = async (y) => {
      const r = await dialog({ title: `Add an index to ${y.table}?`, text: "An index is like the one at the end of a book: the database finds the rows without reading all of them. Your data stays as it is. Adding one to a large table can take a few minutes, and writing to the table waits until it is done.", label: "Add index", body: h("code", { class: "secret sqlcode" }, y.sql), submit: () => post(`/databases/${id}/index`, { table: y.table, columns: y.columns }) });
      if (r) { toast(r.running ? "The index is being added. This page shows when it is done." : "Index added"); speedView(); }
    };
    const card = (y) => h("details", { class: "slowq" }, h("summary", null,
      h("code", { class: "oneline" }, y.sql), h("span", { class: "sq-n" }, h("b", { class: "num" }, ms(y.avg_ms)), h("small", { class: "muted" }, t("on average"))), h("span", { class: "sq-n" }, h("b", { class: "num" }, count(y.n)), h("small", { class: "muted" }, t(y.n === 1 ? "time" : "times"))), icon("chev")),
      h("div", { class: "sq-b" }, h("pre", { class: "snip" }, y.sql),
        h("p", { class: "small muted" }, t(`Slowest ${ms(y.max_ms)}, last seen ${when(y.at)}`), " · ", t(`looked at ${count(y.looked)} rows to return ${count(y.sent)}`)),
        h("ul", { class: "sq-t" }, y.tips.map((z) => h("li", null, t(z)))),
        y.index.map((z) => h("div", { class: "sq-i" }, h("span", { class: "flag good" }, icon("spark")), h("div", null, h("b", null, t(`An index on ${z.columns.map((c) => c[0]).join(", ")} would help`)), h("code", { class: "small" }, z.sql)), btn("Add index", () => addIndex(z), { class: "main" })))));
    if (x.job?.state === "running") { const timer = setInterval(async () => { if (!body.isConnected) return clearInterval(timer); const z = await get(`/databases/${id}/slow`).catch(() => null); if (z && z.job?.state !== "running") { clearInterval(timer); speedView(); } }, 4000); }
    bar(h("div", { class: "stu-name" }, h("h2", null, t("Slow queries")), h("span", { class: "muted small" }, t(`Everything that took longer than half a second, kept for ${x.days} days`))), h("span", { class: "gap" }), btn("Refresh", speedView, { icon: "redo", class: "quiet" }), list.length > 0 && btn("Start over", forget, { class: "quiet" }));
    body.replaceChildren(h("div", { class: "stu-slow" }, ...[
      x.job?.state === "running" && h("div", { class: "note" }, t("An index is being added. The page renews itself when it is done.")),
      x.job?.state === "failed" && h("div", { class: "note bad" }, t("The last index could not be added: "), x.job.msg || ""),
      list.length > 0 && h("div", { class: "sq-sum" }, h("div", null, h("b", { class: "num" }, count(list.length)), h("span", null, t(list.length === 1 ? "slow query" : "slow queries"))), h("div", null, h("b", { class: "num" }, ms(list.reduce((a, y) => a + y.total_ms, 0))), h("span", null, t("spent on them"))), h("div", null, h("b", { class: "num" }, count(indexes.length)), h("span", null, t(indexes.length === 1 ? "index to add" : "indexes to add")))),
      list.length ? h("section", { class: "panel sq-l" }, list.map(card)) : h("div", { class: "lempty bare" }, h("span", { class: "lface big" }, icon("pulse")), h("h2", null, t("Nothing was slow")), h("p", { class: "muted" }, t("Queries that take longer than half a second show up here, with the reason and what would help."))),
    ].filter(Boolean)));
  }

  // ---- Frame ----
  async function main() {
    if (part === "sql") return sqlView();
    if (part === "connect") return connectView();
    if (part === "speed") return speedView();
    const x = name && tables.find((y) => y.name === name);
    if (x) return tableView(x);
    bar(h("div", { class: "stu-name" }, h("h2", null, t("All tables")), h("span", { class: "muted small num" }, size(d.size))), h("span", { class: "gap" }), tables.length > 0 && btn("New table", createTable, { class: "main", icon: "plus" }));
    const big = [...tables].sort((a, b) => b.size - a.size), most = Math.max(1, ...tables.map((y) => Number(y.size)));
    const row = (y) => listRow({ href: at("table", y.name), face: face(y.view === "1" ? "image" : "table"), name: y.name, sub: y.view === "1" && t("View"),
      mid: [y.view !== "1" && t(Number(y.rows) === 1 ? "About 1 row" : `About ${count(y.rows)} rows`), h("div", { class: "small muted" }, t(y.columns.length === 1 ? "1 column" : `${y.columns.length} columns`))],
      state: y.view !== "1" && h("div", { class: "quota" }, h("span", { class: "small muted num" }, size(Number(y.size || 0))), h("div", { class: "bar" }, h("i", { style: `width:${(y.size * 100) / most}%` }))),
      acts: quiet(`More for ${y.name}`, "dots", (e) => tableMenu(e, y)) });
    body.replaceChildren(broken ? h("div", { class: "note bad", style: "margin:1rem" }, t(broken)) : name ? h("div", { class: "note warn", style: "margin:1rem" }, t("This table does not exist any more.")) : "",
      tables.length ? h("div", { class: "stu-tables" }, big.map(row)) : broken ? "" : h("div", { class: "lempty bare" }, h("span", { class: "lface big" }, icon("table")), h("h2", null, t("No tables yet")), h("p", { class: "muted" }, t("Create the first one here, or import an SQL file you already have.")), h("div", { class: "row" }, btn("New table", createTable, { class: "main", icon: "plus" }), btn("Import an SQL file", () => importDb(d), { icon: "up" }))));
  }
  const nav = (p, ic, l) => h("a", { href: at(p), "aria-current": p === part || (p === "" && part === "table") ? "page" : null }, icon(ic), h("span", null, t(l)));
  const menu = (e) => popup(e, [hasPma(list.phpmyadmin) && ["Open phpMyAdmin", "link", () => openPma(d, list.phpmyadmin)], ["Export as SQL", "down", () => exportLink(d)], ["Import an SQL file", "up", () => importDb(d)], !state.me.help && 0, !state.me.help && ["Delete database", "trash", () => removeDb(d, () => go("databases")), { danger: 1 }]]);
  const stu = h("section", { class: "ide studio" }, h("header", { class: "stu-bar" },
    h("a", { class: "btn quiet", href: "#/databases", title: t("All databases"), "aria-label": t("All databases") }, icon("back")), h("div", { class: "stu-db" }, h("h1", { class: "oneline" }, d.name), staff() && h("span", { class: "small muted" }, d.owner)),
    h("nav", { class: "stu-tabs", "aria-label": t("Database") }, nav("", "table", "Tables"), nav("sql", "code", "SQL"), nav("speed", "pulse", "Speed"), !state.me.help && nav("connect", "key", "Connect")), btn("More", menu, { icon: "dots", iconOnly: true, class: "quiet" })), side, h("div", { class: "ide-main" }, top, body));
  if (innerWidth <= 800) me.side = false;
  left();
  await main();
  return [stu];
});
