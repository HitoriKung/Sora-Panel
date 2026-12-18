// Attacks on a fresh test panel: every API address without signing in, with the wrong role and with the
// things of somebody else; tricks with paths, links, headers and mail; guessing, floods and slow visitors.
// The limits leave 127.0.0.1 alone, so attackers come from 127.0.0.2 and up. Needs the debug build and root.
// node tests/security.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { randomBytes } from "node:crypto";
import dgram from "node:dgram";
import { existsSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import http from "node:http";
import http2 from "node:http2";
import net from "node:net";
const [BASE, PASS, DATA] = process.argv.slice(2), PORT = +new URL(BASE).port;
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 1500))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 300) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "", token) {
  return async (method, path, body, extra) => {
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(token && { Authorization: "Bearer " + token }), ...(body && { "Content-Type": "application/json" }), ...extra }, body: body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = (await r.json().catch(() => ({}))) ?? {}; Object.defineProperty(j, "status", { value: r.status, configurable: true }); return j;
  };
}
/** A request from a chosen address of this computer. */
const from = (ip, port, { method = "GET", path = "/", headers = {}, body, agent } = {}) => new Promise((ok) => {
  const q = http.request({ host: "127.0.0.1", port, localAddress: ip, method, path, headers, agent: agent ?? false, insecureHTTPParser: true }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok({ status: r.statusCode, headers: r.headers, body: b })); r.on("error", () => ok({ status: 0, body: b })); });
  q.on("error", (e) => ok({ status: 0, headers: {}, body: String(e) })); q.end(body);
});
/** Raw text to a port; gives back what was said and how long the line lived. */
const raw = (port, text, { ip = "127.0.0.2", wait = 4000 } = {}) => new Promise((ok) => {
  const t = Date.now(), s = net.connect({ host: "127.0.0.1", port, localAddress: ip }); let b = "", end = (x) => { clearTimeout(timer); s.destroy(); ok({ text: b, ms: Date.now() - t, open: x }); };
  const timer = setTimeout(() => end(true), wait);
  s.on("connect", () => text && s.write(text)); s.on("data", (d) => (b += d)); s.on("close", () => end(false)); s.on("error", () => {});
});

const admin = client();
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values(await admin("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900); } }
await admin("POST", "/login", { username: "admin", password: PASS });
const cfg = (await admin("GET", "/settings")).config, WEB = cfg.http_port;
const pass = "T" + crypto.randomUUID(), tag = Date.now().toString(36).slice(-5);
const limits = { disk_mb: 500, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 3, max_mailboxes: 3, max_ftp: 3, max_cron: 3, max_users: 0, cpu_pct: 100, ram_mb: 1200, max_apps: 5, allow_apps: true };
const plan = (await admin("POST", "/plans", { name: "Sec " + tag, ...limits })).id, big = (await admin("GET", "/plans")).find((p) => p.name === "Reseller").id;
const join = async (who, name, role, plan_id) => { const r = await who("POST", "/users", { username: name, password: pass, role, plan_id }); if (!r.id) throw new Error(JSON.stringify(r)); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { id: r.id, api: c, name }; };
const a = await join(admin, "sea" + tag, "user", plan), b = await join(admin, "seb" + tag, "user", plan), r = await join(admin, "ser" + tag, "reseller", big);
const dom = `${a.name}.localhost`, home = `${DATA}/homes/${a.name}`, www = `domains/${dom}/public_html`;

for (const x of [a, r]) await admin("PUT", `/users/${x.id}`, { api_access: true });
// ---------- What belongs to the victim ----------
const own = { user: a.id };
own.domain = (await a.api("POST", "/domains", { kind: "domain", name: dom })).id;
await until(async () => (await a.api("GET", "/databases")).running, 60);
own.database = (await a.api("POST", "/databases", { name: "shop", username: "shop", password: pass })).id;
own.dbuser = (await a.api("GET", "/databases")).databases?.[0]?.users?.[0]?.id;
await a.api("POST", "/mailboxes", { domain_id: own.domain, local: "info", password: pass, quota_mb: 50 });
const box = (await a.api("GET", "/mailboxes")).mailboxes[0]; own.mailbox = box.id;
await a.api("POST", `/mailboxes/${own.mailbox}/messages`, { to: `info@${dom}`, subject: "private", text: "secret text" });
own.message = (await until(async () => (await a.api("GET", `/mailboxes/${own.mailbox}/messages`)).messages?.[0], 20))?.id;
await a.api("POST", "/aliases", { domain_id: own.domain, local: "fwd", dest: "x@example.com" }); own.forwarder = (await a.api("GET", "/mailboxes")).aliases?.[0]?.id;
await a.api("POST", "/ftp", { username: "files", password: pass, path: "" }); own.ftp = (await a.api("GET", "/ftp"))[0]?.id;
await a.api("POST", "/files/save", { path: `${www}/hi.php`, text: "<?php echo 'hi';" });
await a.api("POST", "/cron", { name: "job", schedule: "0 0 1 1 *", kind: "php", command: `${www}/hi.php` }); own.cron = (await a.api("GET", "/cron"))[0]?.id;
await a.api("POST", "/files/save", { path: "prog.js", text: "require('http').createServer((q,s)=>s.end('x')).listen(process.env.PORT)" }); const prog = await a.api("POST", "/apps", { name: "prog", cwd: "", command: "node prog.js" }); own.app = prog.id ?? (await a.api("GET", "/apps"))[0]?.id; if (!own.app) console.log("     no application:", prog);
own.ticket = (await a.api("POST", "/tickets", { subject: "Help", text: "my private question" })).id;
await a.api("POST", "/backups", { kind: "files" }); own.backup = (await until(async () => (await a.api("GET", "/backups")).backups?.find?.((x) => x.status === "ready") ?? (await a.api("GET", "/backups")).find?.((x) => x.status === "ready"), 60))?.id;
own.token = (await a.api("POST", "/me/tokens", { name: "t" })).token && (await a.api("GET", "/me/tokens"))[0].id;
check("the victim has one of everything", Object.values(own).every((v) => v > 0), own);

// ---------- Every address of the API ----------
const src = readFileSync(new URL("../src/api/mod.rs", import.meta.url), "utf8"), routes = [];
for (const m of src.slice(src.indexOf("let api"), src.indexOf(".fallback(")).matchAll(/\.route\("([^"]+)",\s*([\s\S]*?)\)\s*(?=\.route|$)/g)) for (const v of new Set([...m[2].matchAll(/\b(get|post|put|delete)\(/g)].map((x) => x[1].toUpperCase()))) routes.push([v, m[1]]);
check("the list of addresses was read", routes.length > 150, routes.length);
const OPEN = new Set(["GET /setup", "POST /setup", "GET /brand", "GET /brand/logo/{id}", "POST /login", "POST /hooks/github/{id}"]);
const fill = (p, id) => p.replace(/\{id\}/g, id).replace(/\{n\}/g, "0").replace(/\{[a-z_]+\}/g, "1");
const nobody = client(); let wrong = [];
for (const [m, p] of routes) { if (OPEN.has(`${m} ${p}`)) continue; const x = await nobody(m, fill(p, 1), m === "GET" ? undefined : {}); if (![401, 403].includes(x.status) && !(x.status === 400 && /multipart|boundary/i.test(JSON.stringify(x)))) wrong.push([m, p, x.status]); }
check(`nothing opens without signing in (${routes.length} addresses)`, !wrong.length, wrong);
check("a made-up session and a made-up key open nothing", (await client("sora_session=" + "a".repeat(48))("GET", "/me")).status === 401 && (await client("", "sora_" + "b".repeat(40))("GET", "/me")).status === 401);

// Things of somebody else: which number belongs into which address.
const kind = (p) => [["/domains/", "domain"], ["/databases/", "database"], ["/db-users/", "dbuser"], ["/mailboxes/", "mailbox"], ["/messages/", "message"], ["/aliases/", "forwarder"], ["/ftp/", "ftp"], ["/cron/", "cron"], ["/apps/", "app"], ["/tickets/", "ticket"], ["/backups/", "backup"], ["/me/tokens/", "token"], ["/login-as/", "user"], ["/users/", "user"]].find(([s]) => p.startsWith(s) && p.includes("{id}"))?.[1];
for (const [who, x] of [["another customer", b], ["another reseller", r]]) {
  wrong = []; let n = 0;
  for (const [m, p] of routes) { const k = kind(p); if (!k) continue; n++; const y = await x.api(m, fill(p, own[k]), m === "GET" ? undefined : {}); if (y.status < 300 || y.status >= 500 || (y.status < 400)) if (!(k === "token" && m === "DELETE")) wrong.push([m, p, y.status, JSON.stringify(y).slice(0, 80)]); }
  check(`${who} reaches nothing of the victim (${n} addresses)`, n > 60 && !wrong.length, wrong);
}
const still = async () => [(await a.api("GET", "/domains")).length, (await a.api("GET", "/databases")).databases.length, (await a.api("GET", "/mailboxes")).mailboxes.length, (await a.api("GET", "/ftp")).length, (await a.api("GET", "/cron")).length, (await a.api("GET", "/apps")).apps?.length ?? (await a.api("GET", "/apps")).length, (await a.api("GET", "/me/tokens")).length];
check("everything of the victim is still there", (await still()).every((n) => n === 1), await still());
wrong = [];
for (const [m, p, body] of [["GET", `/files?user_id=${a.id}`], ["GET", `/files/read?path=${www}/hi.php&user_id=${a.id}`], ["GET", `/files/download?path=${www}/hi.php&user_id=${a.id}`], ["POST", "/files/save", { user_id: a.id, path: "x.txt", text: "x" }], ["POST", "/domains", { user_id: a.id, kind: "domain", name: "steal.example" }], ["POST", "/domains", { kind: "subdomain", parent_id: own.domain, name: "x" }], ["POST", "/databases", { user_id: a.id, name: "x" }], ["POST", "/mailboxes", { domain_id: own.domain, local: "x", password: pass, quota_mb: 10 }], ["POST", "/ftp", { user_id: a.id, username: "x", password: pass, path: "" }], ["POST", "/cron", { user_id: a.id, name: "x", schedule: "* * * * *", kind: "php", command: "x.php" }], ["POST", "/apps", { user_id: a.id, name: "x", cwd: "apps/x", command: "node x" }], ["POST", "/backups", { user_id: a.id, kind: "files" }], ["POST", "/commands", { user_id: a.id, command: "node -v" }]])
  for (const x of [b, r]) { const y = await x.api(m, p, body); if (y.status < 400 || y.status >= 500) wrong.push([x.name, m, p, y.status]); }
check("nothing can be made or read in the name of the victim", !wrong.length, wrong);

// ---------- Pages of the administrator ----------
const staff = routes.filter(([, p]) => /^\/(system|services|components|settings|audit|ip-rules|guard|update|mail-server|php-extensions|php-policy)/.test(p) && p !== "/system/usage");
wrong = [];
for (const [m, p] of staff) for (const x of [a, r]) { const y = await x.api(m, fill(p, 1), m === "GET" ? undefined : {}); if (y.status !== 403 && !(y.status === 400 && p === "/update/upload")) wrong.push([x === a ? "user" : "reseller", m, p, y.status]); }
check(`customers and resellers cannot open ${staff.length} administrator addresses`, staff.length > 20 && !wrong.length, wrong);
check("nobody raises their own role", (await a.api("PUT", `/users/${a.id}`, { role: "admin" })).status === 403 && (await r.api("PUT", `/users/${r.id}`, { role: "admin", plan_id: plan })).status === 400 && (await r.api("GET", "/me")).user.role === "reseller");
{ const y = await r.api("POST", "/plans", { name: "P" + tag, ...limits }), z = await r.api("POST", "/users", { username: "sez" + tag, password: pass, role: "admin", plan_id: y.id }); check("a reseller who asks for an administrator gets a customer", z.id && (await admin("GET", `/users/${z.id}`)).role === "user", z); own.sub = z.id; }
check("a reseller cannot act as an administrator or a stranger's customer", (await r.api("POST", "/login-as/1")).status >= 400 && (await r.api("POST", `/login-as/${a.id}`)).status >= 400);
{ const t = (await admin("POST", "/me/tokens", { name: "x" })).token, c = client("", t); check("a key of an administrator cannot change how the panel protects itself or put in another program", (await c("PUT", "/guard", { on: false, conns: 100, rate: 100 })).status === 403 && (await c("PUT", "/update", { url: "https://evil.example" })).status === 403 && (await c("POST", "/update/rollback", { id: "x" })).status === 403 && (await c("POST", "/update/install")).status === 403 && (await c("POST", "/me/password", { current: PASS, password: pass })).status === 403); }
{ const x = await fetch(BASE + "/api/domains", { method: "POST", headers: { Cookie: "sora_session=x", Origin: "https://evil.example", "Content-Type": "text/plain" }, body: "{}" }); check("a foreign website cannot act in the name of its visitor", x.status >= 400 && !x.headers.get("access-control-allow-origin"), x.status); }
{ const h = (await fetch(BASE + "/")).headers; check("the panel's pages carry their protection", /frame-ancestors 'none'/.test(h.get("content-security-policy")) && h.get("x-content-type-options") === "nosniff" && h.get("x-frame-options") === "DENY" && h.get("permissions-policy") && h.get("cross-origin-opener-policy"), [...h]); }
check("SQL in a search stays text", Array.isArray(await admin("GET", `/audit?q=${encodeURIComponent("' OR 1=1 --")}`)) && (await a.api("GET", `/search?q=${encodeURIComponent("%' UNION SELECT password FROM users --")}`)).status === 200);
check("an email address is an email address", (await a.api("PUT", "/me", { name: "x", email: "a@b.co\r\nBcc: all@example.com" })).status >= 400);

// ---------- Files ----------
writeFileSync(`${DATA}/secret-of-root.txt`, "ROOTSECRET", { mode: 0o600 });
for (const p of ["../../panel.db", "..%2f..%2fpanel.db", "/etc/../../panel.db", "domains/../../../secret.key", "....//....//panel.db"]) wrong = [...(p === "../../panel.db" ? [] : wrong), ...[await a.api("GET", `/files/read?path=${encodeURIComponent(p)}`)].filter((x) => x.status < 400)];
check("no path leads out of the home", !wrong.length, wrong);
for (const [n, to] of [["key", `${DATA}/secret.key`], ["db", `${DATA}/panel.db`], ["root", `${DATA}/secret-of-root.txt`], ["shadow", "/etc/shadow"], ["other", `${DATA}/homes/${b.name}`]]) symlinkSync(to, `${home}/${www}/${n}.txt`);
wrong = [];
for (const n of ["key", "db", "root", "shadow"]) { const x = await from("127.0.0.1", WEB, { path: `/${n}.txt`, headers: { Host: dom } }), y = await a.api("GET", `/files/read?path=${www}/${n}.txt`), z = await a.api("GET", `/files/download?path=${www}/${n}.txt`); if (x.status < 400 || y.status < 400 || z.status < 400) wrong.push([n, x.status, y.status, z.status]); }
check("links lead to no file of the server, by web or by file manager", !wrong.length, wrong);
check("links lead into no other account", (await from("127.0.0.1", WEB, { path: "/other.txt/", headers: { Host: dom } })).status >= 400 && (await a.api("GET", `/files?path=${www}/other.txt`)).status >= 400);
await a.api("POST", "/files/save", { path: `${www}/.env`, text: "PASSWORD=x" });
wrong = [];
for (const p of ["/.env", "/%2eenv", "/./.env", "//.env", "/hi.php/../.env", "/%2e%2e/%2e%2e/%2e%2e/tmp", "/..%2f..%2f", "/hi.php%00.txt", "/.ENV"]) { const x = await from("127.0.0.1", WEB, { path: p, headers: { Host: dom } }); if (x.body.includes("PASSWORD") || (x.status < 400 && x.status !== 301)) wrong.push([p, x.status]); }
check("hidden files stay hidden, however they are spelled", !wrong.length, wrong);
await a.api("POST", "/files/save", { path: `${www}/spy.php`, text: `<?php $o=[]; foreach(['${DATA}/panel.db','${DATA}/secret.key','${DATA}/homes/${b.name}','${DATA}/run','/etc/shadow','${DATA}/ssl'] as $f){ $o[$f]=@file_get_contents($f)!==false||@scandir($f)!==false; } $o['cookie']=$_SERVER['HTTP_COOKIE']??''; $o['uid']=function_exists('posix_geteuid')?posix_geteuid():-1; echo json_encode($o);` });
{ const x = await from("127.0.0.1", WEB, { path: "/spy.php", headers: { Host: dom, Cookie: "__Host-sora_session=abc; sora_session=def; mine=1" } }), j = JSON.parse(x.body || "{}"); const { cookie, uid, ...f } = j; check("a website's program sees neither the panel, other accounts nor the panel's cookies", x.status === 200 && Object.values(f).every((v) => v === false) && cookie === "mine=1" && uid !== 0, j); }
{ // A folder swapped for a link while the panel puts a file into quarantine must not move files of the server.
  const { rmSync, mkdirSync, renameSync, chownSync, statSync } = await import("node:fs"), { Worker } = await import("node:worker_threads");
  const id = statSync(home).uid, dir = `${home}/${www}/q`; mkdirSync(dir); chownSync(dir, id, id);
  await a.api("POST", "/files/save", { path: `${www}/q/secret-of-root.txt`, text: "mine" }); await a.api("POST", "/files/save", { path: `${www}/q/bad.php`, text: "<?php eval(base64_decode($_POST['x']));" });
  await a.api("POST", "/scans", {}); const hit = await until(async () => (await a.api("GET", "/scans")).hits?.find((h) => h.path.endsWith("q/bad.php")), 60);
  writeFileSync(`${DATA}/bad.php`, "ROOTSECRET", { mode: 0o600 });
  const w = new Worker(`const f=require("fs"),{workerData:d}=require("worker_threads");f.symlinkSync(d.to,d.dir+"-l");for(const e=Date.now()+1500;Date.now()<e;){f.renameSync(d.dir,d.dir+"-r");f.renameSync(d.dir+"-l",d.dir);f.renameSync(d.dir,d.dir+"-l");f.renameSync(d.dir+"-r",d.dir);}`, { eval: true, workerData: { dir, to: DATA } });
  const done = new Promise((ok) => w.on("exit", ok)); w.on("error", () => {}); for (let i = 0; hit && i < 300; i++) { const y = await a.api("POST", `/scans/${hit.id}/quarantine`, {}); if (y.status < 300) break; }
  await done; check("the quarantine moves no file that the customer may not read", hit && existsSync(`${DATA}/bad.php`), [hit, existsSync(`${DATA}/bad.php`)]); rmSync(`${DATA}/bad.php`, { force: true }); }

// ---------- Mail ----------
{ const say = (s) => raw(cfg.smtp_port, null, { wait: 1 }) && new Promise((ok) => { const c = net.connect({ host: "127.0.0.1", port: cfg.smtp_port, localAddress: "127.0.0.3" }); let t = "", i = 0; const end = setTimeout(() => { c.destroy(); ok(t); }, 6000); c.on("data", (d) => { t += d; if (/^\d{3} .*\r\n$/m.test(String(d)) && i < s.length) c.write(s[i++]); else if (i >= s.length && /^221/m.test(t)) { clearTimeout(end); c.destroy(); ok(t); } }); c.on("error", () => ok(t)); });
  const t = await say(["EHLO x\r\n", "MAIL FROM:<a@example.com>\r\n", "RCPT TO:<someone@example.org>\r\n", "QUIT\r\n"]); check("strangers cannot send mail through the server", /550/.test(t) && !/354/.test(t), t);
  await say(["EHLO x\r\n", "MAIL FROM:<a@example.com>\r\n", `RCPT TO:<info@${dom}>\r\n`, "DATA\r\n", `Subject: outer\r\n\r\nhello\n.\nMAIL FROM:<boss@bank.example>\r\nRCPT TO:<info@${dom}>\r\nDATA\r\nSubject: forged\r\n\r\nx\r\n.\r\n`, "QUIT\r\n"]);
  const l = (await until(async () => { const m = (await a.api("GET", `/mailboxes/${own.mailbox}/messages`)).messages; return m.some((x) => x.subject === "outer") && m; }, 10)) ?? []; check("no second message hides inside a first one", l.length && !l.some((x) => x.subject === "forged"), l.map((x) => x.subject)); }

// ---------- DNS ----------
{ const q = (type) => { const h = Buffer.from([0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]), n = Buffer.concat(dom.split(".").map((l) => Buffer.concat([Buffer.from([l.length]), Buffer.from(l)]))); return Buffer.concat([h, n, Buffer.from([0, 0, type, 0, 1])]); };
  const s = dgram.createSocket("udp4"); let bytes = 0, n = 0; s.on("message", (m) => { n++; bytes += m.length; }); await new Promise((ok) => s.bind(0, "127.0.0.9", ok));
  s.send(q(255), cfg.dns_port, "127.0.0.1"); await sleep(500); check("a question for everything gets a short answer", n === 1 && bytes <= q(255).length, [n, bytes]);
  n = 0; bytes = 0; const one = q(1); for (let i = 0; i < 2000; i++) { s.send(one, cfg.dns_port, "127.0.0.1"); if (i % 100 === 0) await sleep(5); } await sleep(800); s.close();
  check("the name server cannot be used to attack others", n < 1300 && bytes < 2000 * one.length * 1.3, [n, bytes, 2000 * one.length]); }

// ---------- Guessing ----------
const login = (ip, username, password) => from(ip, PORT, { method: "POST", path: "/api/login", headers: { "X-Sora": "1", "Content-Type": "application/json" }, body: JSON.stringify({ username, password }) });
{ const s = []; for (let i = 0; i < 12; i++) s.push((await login("127.0.0.20", a.name, "wrong" + i)).status); check("guessing one password stops after eight tries", s.slice(0, 8).every((x) => x === 401) && s.slice(8).every((x) => x === 429), s); }
{ let n = 0; for (let k = 30; k < 37; k++) for (let i = 0; i < 8; i++) if ((await login("127.0.0." + k, b.name, "no" + i)).status === 401) n++; check("guessing from many addresses stops as well", n >= 40 && n < 50, n);
  check("while the owner still signs in from a known place", (await client()("POST", "/login", { username: b.name, password: pass })).ok); }
await a.api("POST", `/domains/${own.domain}/protected`, { path: "/private", username: "guest", password: pass }); await a.api("POST", "/files/create", { path: www, name: "private", dir: true }); await a.api("POST", "/files/save", { path: `${www}/private/index.html`, text: "INSIDE" });
const folder = (ip, p) => from(ip, WEB, { path: "/private/", headers: { Host: dom, Authorization: "Basic " + Buffer.from("guest:" + p).toString("base64") } });
{ const ok1 = await folder("127.0.0.1", pass); for (let i = 0; i < 9; i++) await folder("127.0.0.40", "no" + i); const t = await folder("127.0.0.40", pass + "x"), o = await folder("127.0.0.41", pass); check("guessing at a protected folder stops, others still get in", ok1.body === "INSIDE" && t.status === 401 && o.body === "INSIDE", [ok1.status, t.status, o.status]); }
{ for (let u = 0; u < 5; u++) for (let i = 0; i < 8; i++) await login("127.0.0.50", "nobody" + u, "x" + i); for (let i = 0; i < 25; i++) await folder("127.0.0.50", "y" + i + randomBytes(3).toString("hex")); await raw(cfg.ftp_port, "", { ip: "127.0.0.50", wait: 300 });
  for (let u = 0; u < 4; u++) for (let i = 0; i < 8; i++) await raw(cfg.pop3_port, `USER u${u}@${dom}\r\nPASS no${i}\r\n`, { ip: "127.0.0.50", wait: 350 });
  const g = await admin("GET", "/guard"); check("whoever guesses everywhere is blocked", g.blocked?.some((x) => x.ip === "127.0.0.50"), g); const x = await login("127.0.0.50", "a", "b"); check("and reaches nothing any more", x.status === 0, x.status);
  await admin("POST", "/guard/unblock", { ip: "127.0.0.50" }); check("an administrator lets them back in", (await from("127.0.0.50", PORT)).status === 200); }

// ---------- Floods and slow visitors ----------
const alive = async (ip = "127.0.0.90") => { const t = Date.now(), x = await from(ip, WEB, { path: "/hi.php", headers: { Host: dom } }); return x.body === "hi" ? Date.now() - t : -x.status - 1; };
{ const s = []; let closed = 0; for (let i = 0; i < 400; i++) { const c = net.connect({ host: "127.0.0.1", port: WEB, localAddress: "127.0.0.60" }); c.on("error", () => {}); c.on("close", () => closed++); s.push(c); } await sleep(1500);
  const ms = await alive(); check("one address cannot take all connections", closed >= 240 && ms >= 0 && ms < 3000, [closed, ms]); await sleep(20500); check("connections that say nothing end", closed === 400, closed); s.forEach((c) => c.destroy()); }
{ const head = `POST /hi.php HTTP/1.1\r\nHost: ${dom}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 200000\r\n\r\na=`; const s = [], t = Date.now(); let closed = 0; for (let i = 0; i < 20; i++) { const c = net.connect({ host: "127.0.0.1", port: WEB, localAddress: "127.0.0.61" }, () => c.write(head)); c.on("error", () => {}); c.on("close", () => closed++); s.push(c); } const drip = setInterval(() => s.forEach((c) => c.writable && c.write("x")), 2000);
  await sleep(1500); const ms = await alive(); check("slow uploads keep no website from answering", ms >= 0 && ms < 2000, ms); const all = await until(() => closed === 20, 75); clearInterval(drip); check("and end by themselves", all, [closed, Date.now() - t]); s.forEach((c) => c.destroy()); }
{ const c = []; let closed = 0; for (let i = 0; i < 20; i++) { const x = net.connect({ host: "127.0.0.1", port: WEB, localAddress: "127.0.0.62" }, () => x.write(`GET / HTTP/1.1\r\nHost: ${dom}\r\n`)); x.on("error", () => {}); x.on("close", () => closed++); c.push(x); } const d = setInterval(() => c.forEach((x) => x.writable && x.write("X-a: b\r\n")), 3000); check("slow headers end by themselves", await until(() => closed === 20, 30), closed); clearInterval(d); c.forEach((x) => x.destroy()); }
{ await a.api("POST", "/files/save", { path: `${www}/pic.php`, text: "<?php usleep(100000); echo 'pic';" }); const got = await Promise.all(Array.from({ length: 70 }, () => from("127.0.0.65", WEB, { path: "/pic.php", headers: { Host: dom } }))); check("a page with seventy pictures from PHP loads whole", got.every((x) => x.body === "pic"), got.filter((x) => x.body !== "pic").length); }
{ const head = `POST /api/login HTTP/1.1\r\nHost: localhost\r\nX-Sora: 1\r\nContent-Type: application/json\r\nContent-Length: 2000\r\n\r\n{`; const x = await raw(PORT, head, { ip: "127.0.0.66", wait: 40000 }); check("the panel does not wait for a half request", !x.open || /^HTTP\/1\.1 4/.test(x.text), x); }
{ const agent = new http.Agent({ keepAlive: true, maxSockets: 60, localAddress: "127.0.0.70" }); const n = {}; const t = Date.now(); let stop = false;
  const load = Promise.all(Array.from({ length: 60 }, async () => { for (let i = 0; i < 60 && !stop; i++) { const x = await from("127.0.0.70", WEB, { path: "/hi.php", headers: { Host: dom }, agent }); n[x.status] = (n[x.status] ?? 0) + 1; } }));
  await sleep(700); const ms = await alive(); await load; agent.destroy(); check("a flood from one address is turned away while others are served", (n[429] ?? 0) + (n[0] ?? 0) > 1000 && ms >= 0 && ms < 5000, [n, ms, Date.now() - t]);
  const g = await admin("GET", "/guard"); check("and leads to a block", g.blocked?.some((x) => x.ip === "127.0.0.70"), g); check("the block is in the activity log", (await admin("GET", "/audit?q=guard.block")).length >= 2); }
{ // Streams opened and cancelled at once ("rapid reset").
  const c = http2.connect(`http://127.0.0.1:${WEB}`, { localAddress: "127.0.0.71" }); c.on("error", () => {}); let gone = false; c.on("close", () => (gone = true)); for (let i = 0; i < 5000 && !gone && !c.destroyed; i++) { try { const s = c.request({ ":path": "/hi.php", ":authority": dom }); s.on("error", () => {}); s.close(8); } catch { break; } if (i % 200 === 0) await sleep(1); } await sleep(500); const ms = await alive(); c.destroy(); check("opening and cancelling streams does no harm", ms >= 0 && ms < 3000, ms); }
{ const x = await raw(WEB, `GET / HTTP/1.1\r\nHost: ${dom}\r\nX-Big: ${"a".repeat(400000)}\r\n\r\n`, { ip: "127.0.0.72" }); check("giant headers are refused", !/^HTTP\/1\.1 200/.test(x.text), x.text.slice(0, 80)); const y = await raw(WEB, `POST /hi.php HTTP/1.1\r\nHost: ${dom}\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\nGET /spy.php HTTP/1.1\r\nHost: ${dom}\r\n\r\n`, { ip: "127.0.0.72", wait: 1500 }); check("two lengths in one request are no way in", (y.text.match(/HTTP\/1\.1 200/g) ?? []).length <= 2, y.text.slice(0, 200)); }
{ const t = await Promise.all(Array.from({ length: 150 }, (_, i) => login("127.0.0." + (100 + (i % 50)), "ghost" + i, "x"))); const t0 = Date.now(), me = await admin("GET", "/me"); check("many sign ins at once do not hold up the panel", me.status === 200 && Date.now() - t0 < 2000 && t.every((x) => [401, 429].includes(x.status)), [Date.now() - t0, t.map((x) => x.status).filter((x) => ![401, 429].includes(x))]); }

// ---------- Settings of the protection ----------
check("the limits are checked", (await admin("PUT", "/guard", { on: true, conns: 1, rate: 80 })).status === 400);
check("an address can be trusted", (await admin("POST", "/ip-rules", { cidr: "127.0.0.80", kind: "allow", note: "office" })).ok);
{ const s = Array.from({ length: 300 }, () => { const c = net.connect({ host: "127.0.0.1", port: WEB, localAddress: "127.0.0.80" }); c.on("error", () => {}); return c; }); let shut = 0; s.forEach((c) => c.on("close", () => shut++)); await sleep(1000); check("and then has no limits", shut === 0, shut); s.forEach((c) => c.destroy()); }
check("but nobody trusts half the internet", (await admin("POST", "/ip-rules", { cidr: "0.0.0.0/1", kind: "allow" })).status === 400);

// ---------- Tidy up ----------
await r.api("DELETE", `/users/${own.sub}`); for (const x of [a, b, r]) await admin("DELETE", `/users/${x.id}`);
console.log(`\n${good} passed, ${badN} failed`); process.exit(badN ? 1 : 0);
