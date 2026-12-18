// End-to-end test against a running panel with a fresh data folder.
// Usage: node tests/e2e.mjs [panel url] [data folder]
// Goes through the first setup, which installs PHP 8.4 and MariaDB (about 120 MB). All ports are
// read from the panel, so it can run next to another one.
import { readFileSync, writeFileSync, existsSync, mkdirSync } from "node:fs";
import { randomBytes } from "node:crypto";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import dgram from "node:dgram";

const BASE = process.argv[2] || "http://127.0.0.1:8880", DATA = process.argv[3] || "data";
const pw = () => randomBytes(12).toString("base64url");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const check = (name, ok, info) => { ok ? pass++ : fail++; console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok ? "" : "  -> " + JSON.stringify(info)?.slice(0, 400)}`); return ok; };

class Client {
  cookie = "";
  async raw(method, path, body, headers = {}) {
    const h = { "X-Sora": "1", ...(this.cookie && { Cookie: this.cookie }), ...headers };
    if (body && !(body instanceof FormData)) { h["Content-Type"] = "application/json"; body = JSON.stringify(body); }
    const r = await fetch(BASE + "/api" + path, { method, headers: h, body });
    const c = r.headers.get("set-cookie");
    if (c) this.cookie = c.split(";")[0];
    return r;
  }
  async call(method, path, body, headers) { const r = await this.raw(method, path, body, headers); return { status: r.status, ...(await r.json().then((j) => (Array.isArray(j) ? { list: j } : j)).catch(() => ({}))) }; }
  get = (p) => this.call("GET", p);
  post = (p, b = {}) => this.call("POST", p, b);
  put = (p, b) => this.call("PUT", p, b);
  del = (p) => this.call("DELETE", p);
}
async function login(username, password) { const c = new Client(); c.res = await c.post("/login", { username, password }); return c; }

const cfg = {};
function site(host, path = "/", o = {}) {
  return new Promise((ok, no) => {
    const r = (o.tls ? https : http).request({ host: "127.0.0.1", port: o.tls ? cfg.https : cfg.http, path, method: o.method || "GET", servername: host, rejectUnauthorized: false, headers: { Host: host, ...o.headers } }, (x) => { const cert = o.tls && x.socket.getPeerCertificate(), b = []; x.on("data", (d) => b.push(d)); x.on("end", () => ok({ status: x.statusCode, headers: x.headers, body: Buffer.concat(b).toString(), cert })); });
    r.on("error", no);
    r.end(o.body);
  });
}
/** Line based client for FTP, SMTP and POP3. */
async function talk(port) {
  const s = net.connect(port, "127.0.0.1"); let buf = "";
  s.on("data", (d) => (buf += d)); s.on("error", () => {});
  const read = async (done = /^\d{3} .*\r\n$|^[+-].*\r\n$/m) => { for (let i = 0; i < 400; i++) { if (done.test(buf)) { const b = buf; buf = ""; return b; } await sleep(10); } const b = buf; buf = ""; return "TIMEOUT " + b; };
  const t = { hello: await read(), cmd: async (c, done) => { s.write(c + "\r\n"); return read(done); }, end: () => s.end() };
  return t;
}
async function ftpData(c, cmd, send) {
  const m = /\|\|\|(\d+)\|/.exec(await c.cmd("EPSV")); const d = net.connect(+m[1], "127.0.0.1"); let out = "";
  d.on("error", () => {}); d.on("data", (x) => (out += x)); const closed = new Promise((r) => d.on("close", r));
  const first = await c.cmd(cmd, /^(150|5\d\d) .*\r\n/m);
  if (!first.includes("150")) { d.destroy(); return { first, out }; }
  if (send != null) d.end(send);
  await closed;
  return { first: first + (first.includes("226") || first.includes("552") ? "" : await c.cmd("NOOP", /^(226|552)[^]*^200 .*\r\n/m)), out };
}
function dns(name, type) {
  return new Promise((ok) => {
    const q = Buffer.concat([Buffer.from([0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]), ...name.split(".").map((l) => Buffer.from([l.length, ...Buffer.from(l)])), Buffer.from([0, 0, type, 0, 1])]);
    const s = dgram.createSocket("udp4"); const t = setTimeout(() => { s.close(); ok(null); }, 2000);
    s.on("message", (m) => { clearTimeout(t); s.close(); ok({ rcode: m[3] & 15, aa: !!(m[2] & 4), answers: m.readUInt16BE(6), raw: m }); });
    s.send(q, cfg.dns, "127.0.0.1");
  });
}
const until = async (fn, secs = 60) => { for (let i = 0; i < secs * 2; i++) { const x = await fn(); if (x) return x; await sleep(500); } return null; };
const saveFile = (c, path, text, extra = {}) => c.post("/files/save", { path, text, ...extra });

// ---------- Sign in ----------
const stateFile = `${DATA}/e2e-admin.json`;
let adminPass;
const setup = await new Client().get("/setup");
if (setup.needed) {
  const c = new Client(); adminPass = pw();
  const want = [...(setup.have.php.includes("8.4") ? [] : ["php-8.4"]), ...(setup.have.mariadb ? [] : ["mariadb"])];
  check("setup from this computer needs no code", setup.code === false, setup);
  check("setup under another name asks for the code", (await new Promise((ok) => { const u = new URL(BASE); http.get({ host: u.hostname, port: u.port, path: "/api/setup", headers: { Host: "evil.example" } }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok(JSON.parse(b).code)); }); })) === true);
  check("everything else is closed before setup", (await c.get("/users")).status === 401);
  check("weak passwords are refused", (await c.post("/setup", { username: "admin", password: "short" })).status === 400);
  check("unknown components are refused", (await c.post("/setup", { username: "admin", password: adminPass, components: ["php-../.."] })).status === 400);
  const r = await c.post("/setup", { username: "admin", password: adminPass, email: "admin@example.com", panel_name: "Test Host", hostname: "srv.test", prefs: { lang: "en", theme: "dark", evil: "x" }, components: want });
  check("setup creates the administrator and signs in", r.ok && (await c.get("/me")).user?.username === "admin", r);
  check("the look is remembered", JSON.stringify((await c.get("/me")).prefs) === '{"lang":"en","theme":"dark"}');
  check("setup runs only once", (await new Client().post("/setup", { username: "evil", password: pw() })).status === 403 && !existsSync(`${DATA}/setup-code.txt`));
  const end = await until(async () => { const j = await c.get("/setup/jobs"); return want.every((n) => j[n] && j[n].state !== "running") && j; }, 900);
  check("setup installs PHP and MariaDB", want.every((n) => end?.[n].state === "done"), end);
  writeFileSync(stateFile, JSON.stringify({ adminPass }));
} else adminPass = JSON.parse(readFileSync(stateFile, "utf8")).adminPass;
const admin = await login("admin", adminPass);
check("admin signs in", admin.res.ok, admin.res);
for (const [k, v] of Object.entries((await admin.get("/settings")).config)) if (k.endsWith("_port")) cfg[k.slice(0, -5)] = v;
{
  const opens = (name) => new Promise((ok) => http.get({ host: "127.0.0.1", port: cfg.http, path: "/api/brand", headers: { Host: name } }, (r) => { r.resume(); ok(r.statusCode === 200); }));
  check("the server name opens the panel", await opens("srv.test"));
  await admin.put("/settings", { hostname: "Other.test" });
  check("a new server name takes over", (await opens("other.test")) && !(await opens("srv.test")) && (await admin.get("/settings")).address.domain === "other.test");
  await admin.put("/branding", { name: "Test Host", domain: "own.other.test" }); await admin.put("/settings", { hostname: "srv.test" });
  check("an address chosen under Branding stays", (await opens("own.other.test")) && !(await opens("srv.test")));
  await admin.put("/branding", { name: "Test Host", domain: "srv.test" });
}
check("no cookie means 401", (await new Client().get("/me")).status === 401);
{ const c = new Client(); c.cookie = admin.cookie; const r = await fetch(BASE + "/api/logout", { method: "POST", headers: { Cookie: c.cookie } }); check("requests without X-Sora are refused (CSRF)", r.status === 403); }
check("wrong password is refused", (await login("admin", "wrong-password")).res.status === 401);
check("SQL in the username does nothing", (await login("admin' OR 1=1 --", "x")).res.status === 401);

// ---------- Components ----------
let c = await admin.get("/components");
for (const [name, have] of [["php-8.4", c.installed.includes("8.4")], ["mariadb", c.mariadb]]) {
  if (have) continue;
  await admin.post("/components", { name });
  const j = await until(async () => { const j = (await admin.get("/components")).jobs[name]; return j && j.state !== "running" && j; }, 900);
  check(`${name} installs with a verified checksum`, j?.state === "done", j);
}
check("component names cannot be paths", (await admin.post("/components", { name: "php-../.." })).status === 400);
const sys = await admin.get("/system");
for (const s of sys.services) if ((s.name !== "phpmyadmin" || c.phpmyadmin) && s.name !== "webmail") check(`service ${s.label} is running`, s.running, s.error);

// ---------- Accounts and roles ----------
const P = { res: pw(), bob: pw(), eve: pw() };
const plans = (await admin.get("/plans")).list, plan = (n) => plans.find((p) => p.name === n).id;
const rid = (await admin.post("/users", { username: "shop", role: "reseller", password: P.res, plan_id: plan("Reseller") })).id;
check("admin creates a reseller", !!rid);
const res = await login("shop", P.res);
const rp = await res.post("/plans", { name: "Mini", disk_mb: 200, bandwidth_mb: 1000, max_domains: 2, max_subdomains: 2, max_databases: 2, max_mailboxes: 2, max_ftp: 2, max_cron: 4, max_users: 9, allow_apps: true });
check("reseller creates a plan", !!rp.id, rp);
const bid = (await res.post("/users", { username: "bob", role: "admin", password: P.bob, plan_id: rp.id })).id;
const eid = (await admin.post("/users", { username: "eve", role: "user", password: P.eve, plan_id: plan("Business") })).id;
const bob = await login("bob", P.bob), eve = await login("eve", P.eve);
check("a reseller can only create customers", (await bob.get("/me")).user.role === "user");
check("reseller sees only own customers", (await res.get("/users")).list.map((u) => u.username).sort().join() === "bob,shop");
check("reseller cannot open a foreign account", (await res.get(`/users/${eid}`)).status === 404);
check("reseller cannot change the admin", (await res.put("/users/1", { password: pw() })).status === 404);
check("reseller cannot use another owner's plan", (await res.post("/users", { username: "xyz", password: pw(), plan_id: plan("Business") })).status === 400);
for (const p of ["/system", "/settings", "/audit", "/components", "/ip-rules"]) check(`customer gets 403 on ${p}`, (await bob.get(p)).status === 403 && (await res.get(p)).status === 403);
check("customer cannot create accounts", (await bob.post("/users", { username: "abc", password: pw() })).status === 403);
check("applications stay off when the reseller's plan forbids them", (await bob.get("/me")).apps_allowed === false);
for (const u of ["../x", "a", "con", "Bob Smith", "bob"]) check(`username "${u}" is refused`, (await admin.post("/users", { username: u, role: "user", password: pw(), plan_id: plan("Starter") })).status === 400);

// ---------- Websites and PHP ----------
const d1 = await bob.post("/domains", { kind: "domain", name: "bob.localhost" });
check("customer adds a domain", !!d1.id, d1);
check("www. names are refused", (await bob.post("/domains", { kind: "domain", name: "www.x.localhost" })).status === 400);
check("another account cannot take a subdomain of it", (await eve.post("/domains", { kind: "domain", name: "evil.bob.localhost" })).status === 400);
check("another account cannot read it", (await eve.get(`/domains/${d1.id}`)).status === 404 && (await eve.del(`/domains/${d1.id}`)).status === 404);
let r = await site("bob.localhost");
check("welcome page is served", r.status === 200 && r.body.includes("bob.localhost"), r);
check("unknown host gives 404", (await site("nobody.localhost")).status === 404);
const www = "domains/bob.localhost/public_html";
await bob.post("/files/delete", { path: www, names: ["index.html"] });
await saveFile(bob, `${www}/index.php`, `<?php header("X-Test: yes"); setcookie("a","1"); echo json_encode(["v"=>PHP_VERSION,"uri"=>$_SERVER["REQUEST_URI"],"info"=>$_SERVER["PATH_INFO"]??"","get"=>$_GET,"post"=>$_POST,"cookie"=>$_COOKIE,"mem"=>ini_get("memory_limit"),"https"=>$_SERVER["HTTPS"]??"","proxy"=>getenv("HTTP_PROXY"),"host"=>$_SERVER["HTTP_HOST"]]);`);
r = await site("bob.localhost", "/?x=1", { headers: { Cookie: "a=b; sora_session=secret", Proxy: "http://evil" } });
let j = {}; try { j = JSON.parse(r.body); } catch { /* shown below */ }
const newest = [...(await admin.get("/components")).installed].sort((a, b) => parseFloat(b) - parseFloat(a))[0];
check("the newest PHP runs", j.v?.startsWith(newest) && r.headers["x-test"] === "yes", r);
check("query and cookies arrive, the panel cookie does not", j.get?.x === "1" && j.cookie?.a === "b" && !j.cookie?.sora_session, j);
check("HTTP_PROXY header is dropped", !j.proxy, j);
j = JSON.parse((await site("bob.localhost", "/nice/url?z=2")).body); check("clean URLs reach index.php", j.uri === "/nice/url?z=2", j);
j = JSON.parse((await site("bob.localhost", "/index.php/extra/path")).body); check("PATH_INFO works", j.info === "/extra/path", j);
j = JSON.parse((await site("bob.localhost", "/", { method: "POST", body: "n=" + "y".repeat(200000), headers: { "Content-Type": "application/x-www-form-urlencoded" } })).body); check("large POST without length arrives", j.post?.n?.length === 200000);
check("PHP settings are saved", (await bob.put(`/domains/${d1.id}`, { php_settings: { memory_limit: "77M" } })).ok);
j = JSON.parse((await site("bob.localhost")).body); check("PHP settings apply", j.mem === "77M", j.mem);
check("ini injection is refused", (await bob.put(`/domains/${d1.id}`, { php_settings: { memory_limit: "1M\nopen_basedir=" } })).status === 400);
const many = await Promise.all(Array.from({ length: 40 }, (_, i) => site("bob.localhost", `/?i=${i}`)));
check("40 parallel PHP requests", many.every((x, i) => x.status === 200 && JSON.parse(x.body).get.i === String(i)), many.map((x) => x.status));
await eve.post("/domains", { kind: "domain", name: "eve.localhost" });
await saveFile(eve, "secret.txt", "eve-secret");
const abs = JSON.stringify(`${process.cwd().replaceAll("\\", "/")}/${DATA}`.replace(/.*(?=[A-Z]:\/.*[A-Z]:\/)/, ""));
await saveFile(bob, `${www}/spy.php`, `<?php error_reporting(0); $d=${abs}; echo json_encode([@file_get_contents("$d/homes/eve/secret.txt"),@file_get_contents("$d/secret.key"),@scandir("$d/homes"),function_exists("shell_exec"),function_exists("proc_open"),class_exists("COM"),ini_set("open_basedir","C:/")]);`);
j = JSON.parse((await site("bob.localhost", "/spy.php")).body);
check("PHP cannot read other accounts, the panel key or run programs", j.every((x) => x === false), j);
await saveFile(bob, `${www}/.env`, "SECRET=1");
await saveFile(bob, `${www}/Private/a.txt`, "x");
for (const p of ["/.env", "/%2eenv", "/ENV~1", "/../../../secret.txt", "/..%5c..%5cx", "/index.php::$DATA", "/index.php.", "/index.php%20", "/nul", "/%00"]) { const x = await site("bob.localhost", p); check(`GET ${p} leaks nothing`, !x.body.includes("SECRET") && !x.body.includes("<?php"), x.status + x.body.slice(0, 80)); }
await saveFile(bob, `${www}/fail.php`, `<?php nope();`);
check("PHP errors are hidden from visitors", (r = await site("bob.localhost", "/fail.php")).status === 500 && !r.body.includes("nope"), r);
check("and written to the error log", (await bob.get(`/domains/${d1.id}/logs?kind=error`)).text.includes("nope"));

// Static files, redirects, protection, HTTPS
await saveFile(bob, `${www}/big.txt`, "0123456789".repeat(1000));
r = await site("bob.localhost", "/big.txt", { headers: { Range: "bytes=5-9" } }); check("range requests", r.status === 206 && r.body === "56789", r);
await bob.post(`/domains/${d1.id}/redirects`, { path: "/old", target: "https://example.com/new", code: 301 });
r = await site("bob.localhost", "/old"); check("redirects", r.status === 301 && r.headers.location === "https://example.com/new", r);
check("javascript: redirect targets are refused", (await bob.post(`/domains/${d1.id}/redirects`, { path: "/x", target: "javascript:alert(1)", code: 301 })).status === 400);
await bob.post("/files/create", { path: www, name: "private area", dir: true }); await saveFile(bob, `${www}/private area/a.txt`, "hidden");
await bob.post(`/domains/${d1.id}/protected`, { path: "/private area", username: "u", password: "letmein1" });
const basic = (x) => ({ headers: { Authorization: "Basic " + Buffer.from(x).toString("base64") } });
for (const p of ["/private%20area/a.txt", "//PRIVATE%20area/./a.txt", "/PRIVAT~1/a.txt"]) check(`protected: ${p}`, (await site("bob.localhost", p)).body !== "hidden");
check("protected folder rejects a wrong password", (await site("bob.localhost", "/private%20area/a.txt", basic("u:nope"))).status === 401);
check("protected folder opens with the password", (await site("bob.localhost", "/private%20area/a.txt", basic("u:letmein1"))).body === "hidden");
check("force HTTPS needs a certificate", (await bob.put(`/domains/${d1.id}`, { force_https: true })).status === 400);
check("self-signed certificate", (await bob.post(`/domains/${d1.id}/ssl`, { action: "self" })).ok);
r = await site("bob.localhost", "/", { tls: true }); check("HTTPS with the right certificate", r.status === 200 && r.cert.subject.CN === "bob.localhost" && JSON.parse(r.body).https === "on", r);
await bob.put(`/domains/${d1.id}`, { force_https: true }); r = await site("bob.localhost", "/a?b=1"); check("HTTP is sent to HTTPS", r.status === 308 && r.headers.location === `https://bob.localhost${cfg.https === 443 ? "" : ":" + cfg.https}/a?b=1`, r);
await bob.put(`/domains/${d1.id}`, { force_https: false });
const sub = await bob.post("/domains", { kind: "subdomain", parent_id: d1.id, name: "blog" }); check("subdomain", sub.name === "blog.bob.localhost" && (await site("blog.bob.localhost")).status === 200, sub);
const al = await bob.post("/domains", { kind: "alias", parent_id: d1.id, name: "bobby.localhost" }); check("alias shows the same site", !!al.id && JSON.parse((await site("bobby.localhost")).body).host.startsWith("bobby.localhost"), al);
check("plan limit stops a third domain", (await bob.post("/domains", { kind: "domain", name: "third.localhost" })).status === 403);

// ---------- Files ----------
check("file manager refuses ..", (await bob.get("/files/read?path=../eve/secret.txt")).status === 400);
check("file manager refuses other accounts", (await bob.get(`/files?user_id=${eid}`)).status === 404);
check("reseller may open a customer's files", (await res.get(`/files?user_id=${bid}`)).items?.length > 0);
{ const f = new FormData(); f.append("file", new Blob(["hello"]), "up.txt"); check("upload", (await bob.call("POST", "/files/upload?path=", f)).files === 1); check("read back", (await bob.get("/files/read?path=up.txt")).text === "hello"); }
check("zip", (await bob.post("/files/zip", { path: "", names: ["up.txt", "domains"], name: "all.zip" })).ok);
await bob.post("/files/create", { path: "", name: "out", dir: true });
check("unzip", (await bob.post("/files/unzip", { path: "out", file: "all.zip" })).ok && (await bob.get("/files/read?path=out/up.txt")).text === "hello");
check("copy, move, rename", (await bob.post("/files/copy", { path: "", names: ["up.txt"], to: "out/domains" })).ok && (await bob.post("/files/move", { path: "", names: ["up.txt"], to: "tmp" })).ok && (await bob.post("/files/rename", { path: "tmp", from: "up.txt", to: "b.txt" })).ok);
check("a folder cannot go inside itself", (await bob.post("/files/copy", { path: "", names: ["out"], to: "out/domains" })).status === 400);

// ---------- Databases ----------
const dp = pw(), db1 = await bob.post("/databases", { name: "shop1", username: "app", password: dp });
check("create database and user", db1.name === "bob_shop1", db1);
check("a duplicate is refused", (await bob.post("/databases", { name: "shop1" })).status === 400);
const sql = (x, id = db1.id, who = bob) => who.post(`/databases/${id}/query`, { sql: x });
await sql("CREATE TABLE t(id INT PRIMARY KEY, name VARCHAR(50))"); await sql("INSERT INTO t VALUES(1,'สวัสดี'),(2,NULL)");
r = await sql("SELECT * FROM t ORDER BY id"); check("console reads and writes", r.rows?.[0][1] === "สวัสดี" && r.rows[1][1] === null, r);
check("SQL errors are explained", /error/i.test((await sql("SELEC 1")).error));
const db2 = await eve.post("/databases", { name: "x", username: "x", password: pw() });
check("console cannot see other databases", (await sql("SELECT * FROM eve_x.t")).status === 400 && (await sql("SELECT * FROM mysql.user")).status === 400 && (await sql("SHOW DATABASES")).rows.length === 2, (await sql("SHOW DATABASES")).rows);
check("console cannot read files", !(await sql("SELECT LOAD_FILE('C:/Windows/win.ini')")).rows?.[0][0]);
check("console of another account is closed", (await sql("SELECT 1", db2.id)).status === 404);
await saveFile(bob, `${www}/db.php`, `<?php $t=microtime(true); $m=new mysqli("127.0.0.1","bob_app","${dp}","bob_shop1",${cfg.mysql}); echo $m->query("SELECT COUNT(*) c FROM t")->fetch_assoc()["c"]; echo class_exists("PDO")&&in_array("mysql",PDO::getAvailableDrivers())?" pdo":"";`);
r = await site("bob.localhost", "/db.php"); check("PHP talks to MariaDB (mysqli and PDO)", r.body === "2 pdo", r);
const dump = await (await bob.raw("GET", `/databases/${db1.id}/export`)).text(); check("export", dump.includes("CREATE TABLE `t`") && dump.includes("สวัสดี"), dump.slice(0, 200));
{ await sql("DROP TABLE t"); const f = new FormData(); f.append("file", new Blob([dump]), "x.sql"); const i = await bob.call("POST", `/databases/${db1.id}/import`, f); check("import", i.ok && (await sql("SELECT * FROM t")).rows?.length === 2, i); }
{ const f = new FormData(); f.append("file", new Blob(["\\! echo hacked > C:/hacked.txt\nsystem echo hacked > C:/hacked.txt\n"]), "x.sql"); await bob.call("POST", `/databases/${db1.id}/import`, f); check("import cannot start programs", !existsSync("C:/hacked.txt")); }
const uid = (await bob.get("/databases")).databases[0].users[0].id; check("change database password", (await bob.put(`/db-users/${uid}`, { password: pw() })).ok && (await site("bob.localhost", "/db.php")).body !== "2 pdo");

// ---------- FTP ----------
const fp = pw(); check("create FTP account", (await bob.post("/ftp", { username: "dev", password: fp, path: www })).ok);
{ const f = await talk(cfg.ftp); await f.cmd("USER bob_dev"); check("FTP wrong password", (await f.cmd("PASS nope")).startsWith("530"));
  await f.cmd("USER bob_dev"); check("FTP sign in", (await f.cmd("PASS " + fp)).startsWith("230"));
  let x = await ftpData(f, "STOR ftp.txt", "via ftp"); check("FTP upload", x.first.includes("226") && (await site("bob.localhost", "/ftp.txt")).body === "via ftp", x);
  x = await ftpData(f, "RETR ftp.txt"); check("FTP download", x.out === "via ftp", x); x = await ftpData(f, "LIST"); check("FTP list", x.out.includes("ftp.txt"));
  await f.cmd("CWD ../../.."); check("FTP jail", (await f.cmd("PWD")).includes('"/"') && !(await ftpData(f, "LIST")).out.includes("domains")); check("FTP cannot use absolute Windows paths", (await ftpData(f, "RETR C:\\Windows\\win.ini")).first.startsWith("550")); f.end(); }

// ---------- DNS ----------
let a = await dns("bob.localhost", 1); check("DNS answers with authority", a?.answers === 1 && a.aa, a);
a = await dns("www.bob.localhost", 1); check("DNS follows CNAME", a?.answers === 2, a);
a = await dns("nope.bob.localhost", 1); check("DNS NXDOMAIN", a?.rcode === 3, a); a = await dns("example.com", 1); check("DNS refuses foreign names", a?.rcode === 5, a);
check("DNS add record", (await bob.post(`/domains/${d1.id}/dns`, { name: "txt", type: "TXT", value: "hello world", ttl: 300 })).ok && (await dns("txt.bob.localhost", 16)).answers === 1);
check("DNS bad values are refused", (await bob.post(`/domains/${d1.id}/dns`, { name: "x", type: "A", value: "999.1.1.1", ttl: 300 })).status === 400 && (await bob.post(`/domains/${d1.id}/dns`, { name: "x.other.com.", type: "A", value: "1.1.1.1", ttl: 300 })).status === 400);

// ---------- Mail ----------
const mp = pw(); await bob.post("/mailboxes", { local: "info", domain_id: d1.id, password: mp, quota_mb: 5 }); await bob.post("/aliases", { local: "sales", domain_id: d1.id, dest: "info@bob.localhost" });
{ const s = await talk(cfg.smtp); await s.cmd("EHLO test"); await s.cmd("MAIL FROM:<a@example.com>"); check("SMTP is not an open relay", (await s.cmd("RCPT TO:<x@example.org>")).startsWith("550"));
  check("SMTP accepts a local forwarder", (await s.cmd("RCPT TO:<sales@bob.localhost>")).startsWith("250")); await s.cmd("DATA");
  check("SMTP delivers", (await s.cmd("From: Ann <a@example.com>\r\nTo: sales@bob.localhost\r\nSubject: =?utf-8?B?4Liq4Lin4Lix4Liq4LiU4Li1?=\r\nContent-Type: text/html\r\n\r\n<p>Hi <script>alert(1)</script></p>\r\n..dot\r\n.")).startsWith("250")); s.end(); }
const mb = (await bob.get("/mailboxes")).mailboxes[0], inbox = await bob.get(`/mailboxes/${mb.id}/messages`);
check("webmail shows the message", inbox.messages?.[0]?.subject === "สวัสดี" && inbox.messages[0].sender.includes("Ann"), inbox);
check("webmail opens it", (await bob.get(`/messages/${inbox.messages[0].id}`)).html?.includes("Hi")); check("other accounts cannot read it", (await eve.get(`/messages/${inbox.messages[0].id}`)).status === 404);
check("webmail sends locally", (await bob.post(`/mailboxes/${mb.id}/messages`, { to: "info@bob.localhost", subject: "Test", text: "hello" })).status === 200 && (await bob.get(`/mailboxes/${mb.id}/messages?folder=sent`)).messages.length === 1);
await admin.put("/settings", { mail_way: "off" });
check("external mail explains that sending is off", /other servers is turned off/.test((await bob.post(`/mailboxes/${mb.id}/messages`, { to: "x@example.org", subject: "T", text: "t" })).error));
{ const p = await talk(cfg.pop3); await p.cmd("USER info@bob.localhost"); check("POP3 sign in", (await p.cmd("PASS " + mp)).startsWith("+OK 2")); check("POP3 reads, dots intact", (await p.cmd("RETR 1", /\r\n\.\r\n$/)).includes("\r\n..dot\r\n")); await p.cmd("DELE 1"); await p.cmd("QUIT"); check("POP3 deletes on quit", (await bob.get(`/mailboxes/${mb.id}/messages`)).messages.length === 1); }

// ---------- Tasks ----------
await saveFile(bob, "job.php", `<?php echo "ran in ", PHP_SAPI; echo @file_get_contents(dirname(__DIR__)."/eve/secret.txt");`);
const task = async (who, b) => { const x = await who.post("/cron", { name: b.kind + Math.random(), schedule: "0 3 * * *", ...b }); if (!x.ok) return x; const id = (await who.get("/cron")).list.at(-1) && (await who.get("/cron")).list.find((t) => t.command === (b.command || "") && t.kind === b.kind).id; await who.post(`/cron/${id}/run`); return until(async () => { const t = (await who.get("/cron")).list.find((t) => t.id === id); return t.last_status && t.last_status !== "running" && t; }); };
r = await task(bob, { kind: "php", command: "job.php" }); check("PHP task runs, still jailed", r.last_status === "ok" && r.last_output.includes("ran in cli") && !r.last_output.includes("eve-secret"), r);
r = await task(bob, { kind: "url", command: "http://bob.localhost/big.txt" }); check("page task", r.last_status === "ok", r);
r = await task(bob, { kind: "url", command: BASE + "/" }); check("page task cannot reach other hosts", r.last_status === "failed", r);
check("command tasks need the plan option", (await task(bob, { kind: "command", command: "whoami" })).status === 403); check("bad schedule is refused", (await bob.post("/cron", { name: "x", schedule: "99 * * * *", kind: "backup" })).status === 400);

// ---------- Applications ----------
await admin.post("/files/create", { path: "", name: "app", dir: true });
await saveFile(admin, "app/server.js", `const http=require("http"),c=require("crypto");const s=http.createServer((q,r)=>r.end("node "+q.headers.host+" "+(q.headers["x-forwarded-for"]||"")+" "+(q.headers.cookie||"")));s.on("upgrade",(q,k)=>{k.write("HTTP/1.1 101 Switching Protocols\\r\\nUpgrade: echo\\r\\nConnection: Upgrade\\r\\n\\r\\n");k.pipe(k)});s.listen(process.env.PORT,"127.0.0.1")`);
const ap = await admin.post("/apps", { name: "Node", cwd: "app", command: "node server.js" }); check("application is added", !!ap.id, ap);
const ad = await admin.post("/domains", { kind: "domain", name: "app.localhost" }); await admin.put(`/domains/${ad.id}`, { mode: "proxy", app_id: ap.id });
r = await until(async () => { const x = await site("app.localhost", "/", { headers: { Cookie: "sora_session=zz; k=v" } }); return x.status === 200 && x; }, 20); check("domain reaches the Node.js program", /^node app\.localhost(:\d+)? 127\.0\.0\.1 k=v$/.test(r?.body), r);
check("WebSocket style upgrade works", await new Promise((ok) => { const s = net.connect(cfg.http, "127.0.0.1"); let b = "", sent; s.on("data", (d) => { b += d; if (!sent && b.includes("101")) { sent = 1; s.write("ping-me"); } if (b.includes("ping-me")) { s.destroy(); ok(true); } }); s.write("GET / HTTP/1.1\r\nHost: app.localhost\r\nUpgrade: echo\r\nConnection: Upgrade\r\n\r\n"); setTimeout(() => ok(false), 4000); }));
check("customer cannot add applications", (await bob.post("/apps", { name: "x", cwd: "", command: "cmd" })).status === 403);
await admin.post(`/apps/${ap.id}/stop`); check("stopped application gives 502", (await site("app.localhost")).status === 502);

// ---------- Backups ----------
await bob.post("/backups"); const bk = await until(async () => { const b = (await bob.get("/backups")).list[0]; return b?.status !== "running" && b; }); check("backup", bk?.status === "ready" && !bk.note.includes("could not"), bk);
await sql("DELETE FROM t"); await saveFile(bob, `${www}/big.txt`, "changed"); const rs = await bob.post(`/backups/${bk.id}/restore`);
check("restore brings back files and data", (await site("bob.localhost", "/big.txt")).body.length === 10000 && (await sql("SELECT * FROM t")).rows?.length === 2, rs); check("backup of another account is closed", (await eve.raw("GET", `/backups/${bk.id}/download`)).status === 404);

// ---------- WordPress installer, with a stand-in archive made here ----------
{ await bob.post("/files/create", { path: "", name: "wordpress", dir: true }); await saveFile(bob, "wordpress/index.php", "<?php require 'wp-config.php';"); await saveFile(bob, "wordpress/wp-settings.php", `<?php $m=new mysqli('127.0.0.1',DB_USER,DB_PASSWORD,DB_NAME,${cfg.mysql}); echo 'connected '.DB_NAME;`);
  await bob.post("/files/zip", { path: "", names: ["wordpress"], name: "wp.zip" }); mkdirSync(`${DATA}/cache`, { recursive: true }); writeFileSync(`${DATA}/cache/wordpress-latest.zip`, readFileSync(`${DATA}/homes/bob/wp.zip`));
  check("installer refuses a used folder", (await bob.post(`/domains/${d1.id}/wordpress`)).status === 400); await bob.post(`/domains/${sub.id}/wordpress`);
  const w = await until(async () => { const x = (await bob.get(`/domains/${sub.id}`)).wp_job; return x && x.state !== "running" && x; }); r = await site("blog.bob.localhost"); check("installer connects files and database", w?.state === "done" && r.body.startsWith("connected bob_wp"), [w, r.body]); }

// ---------- Tokens, two-step, impersonation, suspension ----------
check("API tokens are off by default", (await bob.post("/me/tokens", { name: "ci" })).status === 403); check("a reseller without the API cannot give it away", (await res.put(`/users/${bid}`, { api_access: true })).status === 403);
await admin.put(`/users/${rid}`, { api_access: true }); check("a reseller with the API can", (await res.put(`/users/${bid}`, { api_access: true })).ok);
const tk = (await bob.post("/me/tokens", { name: "ci" })).token; const api = new Client(); check("API token works", (await api.call("GET", "/domains", null, { Authorization: "Bearer " + tk })).list?.length === 3); check("API token cannot change the password", (await api.call("POST", "/me/password", { current: P.bob, password: pw() }, { Authorization: "Bearer " + tk })).status === 403);
const asBob = await login("shop", P.res); check("reseller signs in as customer", (await asBob.post(`/login-as/${bid}`)).ok && (await asBob.get("/me")).user.username === "bob"); check("but cannot change their password or tokens", (await asBob.post("/me/tokens", { name: "x" })).status === 403); check("and returns", (await asBob.post("/login-back")).ok && (await asBob.get("/me")).user.username === "shop"); check("reseller cannot sign in as a foreign account", (await asBob.post(`/login-as/${eid}`)).status === 404);
await admin.put(`/users/${rid}`, { status: "suspended" }); check("suspending a reseller closes customers too", (await bob.get("/me")).status === 401 && (await login("bob", P.bob)).res.status === 403 && (await site("bob.localhost")).status === 503 && (await api.call("GET", "/me", null, { Authorization: "Bearer " + tk })).status === 401);
await admin.put(`/users/${rid}`, { status: "active" }); check("activation restores them", (await site("bob.localhost")).status === 200 && (await bob.get("/me")).status === 200);
check("blocking your own address is refused", (await admin.post("/ip-rules", { cidr: "127.0.0.0/8" })).status === 400);
for (let i = 0; i < 8; i++) await login("eve", "bad" + i); check("sign in is throttled", (await login("eve", P.eve)).res.status === 429);
await sleep(2500); check("traffic is counted", (await bob.get(`/domains/${d1.id}/stats`)).list[0]?.hits > 50); check("access log", (await bob.get(`/domains/${d1.id}/logs`)).text.includes("GET /big.txt"));

// ---------- Clean up, which is also a test ----------
if (!process.argv.includes("--keep")) {
  check("a reseller with customers cannot be deleted", (await admin.del(`/users/${rid}`)).status === 400);
  for (const id of [bid, rid, eid]) { const x = await admin.del(`/users/${id}`); check(`delete account ${id}`, x.ok && !x.warning, x); }
  await admin.del(`/domains/${ad.id}`); await admin.del(`/apps/${ap.id}`); await admin.post("/files/delete", { path: "", names: ["app", "domains"] });
  check("nothing is left behind", !existsSync(`${DATA}/homes/bob`) && !existsSync(`${DATA}/backups/bob`) && !existsSync(`${DATA}/logs/u${bid}`) && (await admin.get("/databases")).databases.length === 0 && (await site("bob.localhost")).status === 404);
}
console.log(`\n${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
