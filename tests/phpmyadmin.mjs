// Tests the phpMyAdmin button against a running panel that has PHP and MariaDB installed.
// Usage: node tests/phpmyadmin.mjs <panel url> <admin password> [--keep]
// Makes two accounts and deletes them again.
import { randomBytes } from "node:crypto";
const BASE = process.argv[2], PASS = process.argv[3], pw = () => randomBytes(12).toString("base64url"), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const check = (n, ok, info) => { ok ? pass++ : fail++; console.log(`${ok ? "ok  " : "FAIL"} ${n}${ok ? "" : "  -> " + JSON.stringify(info)?.slice(0, 500)}`); };
const client = (cookie = "") => async (m, p, b) => {
  const r = await fetch(BASE + "/api" + p, { method: m, headers: { "X-Sora": "1", Cookie: cookie, "Content-Type": "application/json" }, body: b && JSON.stringify(b) });
  const c = r.headers.get("set-cookie"); if (c) cookie = c.split(";")[0];
  return { status: r.status, ...(await r.json().catch(() => ({}))) };
};
const signIn = async (username, password) => { const c = client(); const r = await c("POST", "/login", { username, password }); if (!r.ok) throw new Error(`${username}: ${JSON.stringify(r)}`); return c; };
const host = new URL(BASE).hostname;

const admin = await signIn("admin", PASS);
if (!(await admin("GET", "/components")).phpmyadmin) {
  await admin("POST", "/components", { name: "phpmyadmin" });
  for (let i = 0; i < 240; i++) { await sleep(1000); const j = (await admin("GET", "/components")).jobs.phpmyadmin; if (j?.state !== "running") { check("phpMyAdmin installs", j?.state === "done", j); break; } }
}
const ids = {}, pws = {}, db = {}, api = {};
for (const u of ["pmaone", "pmatwo"]) {
  pws[u] = pw(); ids[u] = (await admin("POST", "/users", { username: u, name: u, role: "user", password: pws[u], plan_id: 2 })).id;
  api[u] = await signIn(u, pws[u]);
  db[u] = (await api[u]("POST", "/databases", { name: "shop", username: "shop", password: pw() })).id;
  await api[u]("POST", `/databases/${db[u]}/query`, { sql: "CREATE TABLE things(id INT PRIMARY KEY, label VARCHAR(40))" });
  await api[u]("POST", `/databases/${db[u]}/query`, { sql: `INSERT INTO things VALUES(1,'row of ${u}')` });
}
const one = api.pmaone, mine = db.pmaone;
const l = await one("POST", `/databases/${mine}/phpmyadmin`);
check("the owner gets a link", l.status === 200 && l.path?.startsWith(`/db-${mine}/open?t=`), l);
const P = `${BASE.split(":")[0]}://${host}:${l.port}`;
check("another customer is refused", (await api.pmatwo("POST", `/databases/${mine}/phpmyadmin`)).status === 404);
check("nobody gets in without a link", (await fetch(`${P}/db-${mine}/index.php`)).status === 403);
check("a link is tied to its database", (await fetch(`${P}/db-${db.pmatwo}/open${new URL(P + l.path).search}`, { redirect: "manual" })).status === 403);
const l2 = await one("POST", `/databases/${mine}/phpmyadmin`);
const o = await fetch(P + l2.path, { redirect: "manual" }), set = o.headers.getSetCookie(), jar = new Map();
const eat = (r) => r.headers.getSetCookie().forEach((c) => { const [k, ...v] = c.split(";")[0].split("="); /Max-Age=0|1970/i.test(c) ? jar.delete(k) : jar.set(k, v.join("=")); });
eat(o);
check("the link opens and sets a private cookie", o.status === 303 && /HttpOnly; SameSite=Strict/.test(set[0]) && set[0].includes(`Path=/db-${mine}/`), set);
check("a link works once", (await fetch(P + l2.path, { redirect: "manual" })).status === 403);
const go = async (path, init = {}) => { const r = await fetch(`${P}/db-${mine}/${path}`, { redirect: "manual", ...init, headers: { Cookie: [...jar].map(([k, v]) => `${k}=${v}`).join("; "), ...init.headers } }); eat(r); return { status: r.status, text: await r.text(), h: r.headers }; };
let r = await go(`index.php?route=/database/structure&db=pmaone_shop`);
check("it shows the table", r.status === 200 && r.text.includes("things"), [r.status, r.text.slice(0, 300)]);
check("other databases are not listed", !r.text.includes("pmatwo"));
r = await go(`index.php?route=/sql&db=pmaone_shop&table=things&pos=0`);
check("it shows the rows", r.text.includes("row of pmaone"), r.text.slice(0, 300));
const token = /name="token" value="([^"]+)"/.exec(r.text)?.[1].replace(/&#(\d+);/g, (_, n) => String.fromCharCode(n)).replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&") ?? "";
const sql = (q) => go("index.php?route=/import", { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ db: "pmaone_shop", token, sql_query: q, ajax_request: "true", server: "1", is_js_confirmed: "0" }) });
r = await sql("INSERT INTO things VALUES(2,'typed in phpMyAdmin')");
check("it changes data", JSON.stringify(await one("POST", `/databases/${mine}/query`, { sql: "SELECT label FROM things" })).includes("typed in phpMyAdmin"), r.text.slice(0, 400));
r = await sql("SELECT * FROM pmatwo_shop.things");
check("SQL cannot read another account", !r.text.includes("row of pmatwo") && /denied/i.test(r.text), r.text.slice(0, 400));
r = await sql("SELECT * FROM mysql.global_priv");
check("SQL cannot read the server's logins", /denied/i.test(r.text), r.text.slice(0, 400));
for (const p of ["config.inc.php", "CONFIG~1.PHP", "config.inc.php/x", "tmp/", "vendor/autoload.php", "setup/index.php", "libraries/classes/Config.php", "js/../config.inc.php", "js/%2e%2e%5cconfig.inc.php", "composer.json"]) { const x = await go(p); check(`${p} is not served`, x.status >= 400 && !x.text.includes("SORA_DB"), [x.status, x.text.slice(0, 120)]); }
r = await go("favicon.ico"); check("static files are served", r.status === 200);
r = await go("js/messages.php?l=en"); check("interface texts load", r.status === 200 && r.text.includes("Messages"), [r.status, r.text.slice(0, 200)]);
r = await go("index.php?route=/"); check("the password never reaches the page", !/SORA_DB_PASS/.test(r.text) && r.status === 200, r.status);
await one("POST", "/logout");
check("signing out of the panel ends it", (await go("index.php?route=/")).status === 403);
if (!process.argv.includes("--keep")) for (const u in ids) check(`delete ${u}`, (await admin("DELETE", `/users/${ids[u]}`)).ok);
console.log(`\n${pass} passed, ${fail} failed`); process.exit(fail ? 1 : 0);
