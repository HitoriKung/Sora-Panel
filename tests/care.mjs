// GitHub, console, parts of backups, maintenance, website check, file scan, announcements, resource use and
// default look. Needs the debug build, started with SORA_TEST_GITHUB=http://127.0.0.1:18991, and root.
// node tests/care.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { createHmac, randomBytes } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync, chownSync } from "node:fs";
import http from "node:http";
import { crc32 } from "node:zlib";
const [BASE, PASS, DATA] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 900))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 300) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "", token) {
  return async (method, path, body) => {
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(token && { Authorization: "Bearer " + token }), ...(body && { "Content-Type": "application/json" }) }, body: body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = (await r.json().catch(() => ({}))) ?? {}; Object.defineProperty(j, "status", { value: r.status, configurable: true }); return j;
  };
}
const admin = client();
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values(await admin("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900); } }
await admin("POST", "/login", { username: "admin", password: PASS });
const cfg = (await admin("GET", "/settings")).config;
const site = (host, path = "/", headers = {}) => new Promise((ok) => http.get({ host: "127.0.0.1", port: cfg.http_port, path, headers: { Host: host, ...headers } }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok({ status: r.statusCode, headers: r.headers, body: b })); }).on("error", (e) => ok({ status: 0, headers: {}, body: String(e) })));
const pass = "T" + crypto.randomUUID(), tag = Date.now().toString(36).slice(-5);
const limits = { disk_mb: 2000, bandwidth_mb: -1, max_domains: 5, max_subdomains: 20, max_databases: 3, max_mailboxes: 1, max_ftp: 2, max_cron: 2, max_users: 0, cpu_pct: 100, ram_mb: 1200, max_apps: 12, allow_apps: true };
const plan = (await admin("POST", "/plans", { name: "Care " + tag, ...limits })).id;
const join = async (who, name, role, plan_id) => { const r = await who("POST", "/users", { username: name, password: pass, role, plan_id }); if (!r.id) throw new Error(JSON.stringify(r)); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { id: r.id, api: c, name }; };
const a = await join(admin, "cra" + tag, "user", plan), b = await join(admin, "crb" + tag, "user", plan);
const big = (await admin("GET", "/plans")).find((p) => p.name === "Reseller").id;
const r = await join(admin, "crr" + tag, "reseller", big), rp = (await r.api("POST", "/plans", { name: "Sub " + tag, ...limits })).id, c = await join(r.api, "crc" + tag, "user", rp);
const dom = `${a.name}.localhost`, d = (await a.api("POST", "/domains", { kind: "domain", name: dom })).id, www = `domains/${dom}/public_html`, home = `${DATA}/homes/${a.name}`;
const save = (path, text, who = a) => who.api("POST", "/files/save", { path, text }), read = async (path) => (await a.api("GET", "/files/read?path=" + encodeURIComponent(path))).text;

// ---------- A stand-in for GitHub ----------
/** A ZIP file without compression, with the leading folder GitHub adds. */
function zip(files) {
  const parts = [], dir = []; let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const n = Buffer.from("octo-x-123/" + name), t = Buffer.from(text), crc = crc32(t), h = Buffer.alloc(30), e = Buffer.alloc(46);
    h.writeUInt32LE(0x04034b50, 0); h.writeUInt16LE(20, 4); h.writeUInt32LE(crc, 14); h.writeUInt32LE(t.length, 18); h.writeUInt32LE(t.length, 22); h.writeUInt16LE(n.length, 26);
    e.writeUInt32LE(0x02014b50, 0); e.writeUInt16LE(20, 4); e.writeUInt16LE(20, 6); e.writeUInt32LE(crc, 16); e.writeUInt32LE(t.length, 20); e.writeUInt32LE(t.length, 24); e.writeUInt16LE(n.length, 28); e.writeUInt32LE(at, 42);
    parts.push(h, n, t); dir.push(e, n); at += 30 + n.length + t.length;
  }
  const c = Buffer.concat(dir), z = Buffer.alloc(22); z.writeUInt32LE(0x06054b50, 0); z.writeUInt16LE(dir.length / 2, 8); z.writeUInt16LE(dir.length / 2, 10); z.writeUInt32LE(c.length, 12); z.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, c, z]);
}
const sha = (n) => String(n).repeat(40).slice(0, 40), TOKEN = "ghp_" + randomBytes(12).toString("hex");
const G = { main: sha(1), seen: [], versions: {
  [sha(1)]: { "index.html": "one", "about.html": "about", "old/gone.html": "x", "server.js": "const rl=require('readline').createInterface({input:process.stdin});rl.on('line',l=>console.log('got:'+l.toUpperCase()));require('http').createServer((q,s)=>s.end('app one')).listen(process.env.PORT,'127.0.0.1',()=>console.log('ready'))", "package.json": '{"name":"x","scripts":{"start":"node server.js"}}' },
  [sha(2)]: { "index.html": "two", "server.js": "require('http').createServer((q,s)=>s.end('app two')).listen(process.env.PORT,'127.0.0.1')", "package.json": '{"name":"x","scripts":{"start":"node server.js"}}' },
  [sha(3)]: { "../../evil.html": "out", "index.html": "three" },
} };
const hub = http.createServer((q, s) => {
  const auth = q.headers.authorization, say = (n, x) => { s.writeHead(n, { "Content-Type": "application/json" }); s.end(JSON.stringify(x)); };
  G.seen.push([q.url, auth]);
  const m = /^\/repos\/octo\/(site|secret)(?:\/(commits|zipball)\/(.+))?$/.exec(decodeURIComponent(q.url));
  if (!m || (m[1] === "secret" && auth !== "Bearer " + TOKEN)) return say(404, { message: "Not Found" });
  if (!m[2]) return say(200, { default_branch: "main" });
  const id = m[3] === "main" ? G.main : m[3];
  if (!G.versions[id]) return say(422, { message: "No commit found" });
  if (m[2] === "commits") return say(200, { sha: id, commit: { message: `Version ${id[0]}\n\nmore`, author: { name: "Octo" } } });
  s.writeHead(200, { "Content-Type": "application/zip" }); s.end(zip(G.versions[id]));
});
await new Promise((ok) => hub.listen(18991, "127.0.0.1", ok));

// ---------- A website from GitHub ----------
const state = async (q, who = a) => who.api("GET", "/deploys?" + q), settled = (q) => until(async () => { const x = await state(q); return x.job?.state !== "running" && x.runs?.[0]?.status !== "running" && x; }, 60);
check("nothing is connected at first", (await state("domain=" + d)).deploy === null);
check("other addresses are refused", (await a.api("PUT", "/deploys", { domain: d, repo: "https://evil.example/octo/site" })).status === 400);
check("a private repository needs a token", (await a.api("PUT", "/deploys", { domain: d, repo: "octo/secret" })).status === 400);
check("a wrong branch is noticed", (await a.api("PUT", "/deploys", { domain: d, repo: "octo/site", branch: "nope" })).status === 400);
await save(`${www}/upload.txt`, "my upload");
const con = await a.api("PUT", "/deploys", { domain: d, repo: "https://github.com/octo/site", run: true });
check("a repository is connected, the branch is found", con.id && con.branch === "main", con);
let s = await settled("domain=" + d);
check("its files are on the website", s.runs[0].status === "done" && s.runs[0].message === "Version 1" && (await site(dom)).body === "one" && (await site(dom, "/old/gone.html")).status === 200, s);
const hook = async (id, secret, body, event = "push", sig) => { const t = JSON.stringify(body), x = await fetch(`${BASE}/api/hooks/github/${id}`, { method: "POST", headers: { "Content-Type": "application/json", "X-GitHub-Event": event, "X-Hub-Signature-256": sig ?? "sha256=" + createHmac("sha256", secret).update(t).digest("hex") }, body: t }); return { status: x.status, ...(await x.json().catch(() => ({}))) }; };
G.main = sha(2);
check("a ping is answered", (await hook(con.id, s.deploy.secret, { zen: "x" }, "ping")).started === false && !!(await state("domain=" + d)).deploy.heard);
check("a push to another branch changes nothing", (await hook(con.id, s.deploy.secret, { ref: "refs/heads/dev" })).started === false);
check("a forged message is refused", (await hook(con.id, "wrong", { ref: "refs/heads/main" })).status === 403 && (await hook(con.id, "", { ref: "refs/heads/main" }, "push", "")).status === 403 && (await hook(99999, "", { ref: "refs/heads/main" })).status === 403);
check("a push updates the website", (await hook(con.id, s.deploy.secret, { ref: "refs/heads/main" })).started === true && (await until(async () => (await site(dom)).body === "two", 20)) === true);
s = await settled("domain=" + d);
check("files that left the repository go, uploads stay", (await site(dom, "/about.html")).status === 404 && !existsSync(`${home}/${www}/old`) && (await read(`${www}/upload.txt`)) === "my upload", s.runs);
check("an earlier version comes back", (await a.api("POST", `/deploys/${con.id}/run`, { sha: sha(1) })).ok && (await until(async () => (await site(dom)).body === "one", 20)) === true); await settled("domain=" + d);
check("only versions it had before", (await a.api("POST", `/deploys/${con.id}/run`, { sha: sha(7) })).status === 400);
G.main = sha(3); await a.api("POST", `/deploys/${con.id}/run`, {}); s = await settled("domain=" + d);
check("an archive cannot write outside", !existsSync(`${home}/${www}/../../evil.html`) && !existsSync(`${home}/evil.html`) && !existsSync(`${home}/domains/evil.html`), s.runs[0]); G.main = sha(1);
check("connections of others are closed", (await state("domain=" + d, b)).status === 404 && (await b.api("POST", `/deploys/${con.id}/run`, {})).status === 404 && (await b.api("DELETE", `/deploys/${con.id}`)).status === 404 && (await b.api("PUT", "/deploys", { domain: d, repo: "octo/site" })).status === 404);
const was = s.deploy.secret; await a.api("POST", `/deploys/${con.id}/secret`); check("a new secret ends the old one", (await hook(con.id, was, { ref: "refs/heads/main" })).status === 403);
await a.api("PUT", "/deploys", { domain: d, repo: "octo/secret", token: TOKEN }); s = await state("domain=" + d);
check("the token is kept, but never shown", s.deploy?.has_token === true && !JSON.stringify(s).includes(TOKEN), s);
G.seen = []; await a.api("PUT", "/deploys", { domain: d, repo: "other/site" }); check("and never goes to another owner", G.seen.length > 0 && G.seen.every((x) => !x[1]), G.seen);
check("disconnecting keeps the files", (await a.api("DELETE", `/deploys/${con.id}`)).ok && (await state("domain=" + d)).deploy === null && existsSync(`${home}/${www}/index.html`));

// ---------- An application from GitHub, and its console ----------
const rt = await admin("GET", "/runtimes");
if (!rt.runtimes.some((x) => x.lang === "node" && x.version)) { await admin("POST", "/components", { name: rt.runtimes.find((x) => x.lang === "node").name }); await until(async () => (await admin("GET", "/runtimes")).runtimes.some((x) => x.lang === "node" && x.version), 300); }
const app = (await a.api("POST", "/apps", { name: "From hub", kind: "own", domain: `hub.${dom}` })).id, look = async () => (await a.api("GET", "/apps")).find((x) => x.id === app);
const dep = await a.api("PUT", "/deploys", { app, repo: "octo/site", run: true }); s = await settled("app=" + app);
check("an application is recognised and starts", (await until(async () => (await site("hub." + dom)).body === "app one", 120)) === true, [dep, s, await look()]);
check("the list shows where it comes from", (await look()).deploy?.repo === "octo/site" && (await look()).deploy.status === "done", (await look()).deploy);
let con1 = await a.api("GET", `/apps/${app}/console`); check("the console shows what it wrote", con1.text?.includes("ready") && con1.at > 0, con1);
const line = `Passw0rd-${tag}`; check("a line reaches the program", (await a.api("POST", `/apps/${app}/input`, { text: line })).ok);
const next = await until(async () => { const x = await a.api("GET", `/apps/${app}/console?from=${con1.at}`); return x.text?.includes("got:" + line.toUpperCase()) && x; }, 10); check("and only the new part is sent", !!next && !next.text.includes("ready"), next);
check("the history does not keep the line", JSON.stringify(await admin("GET", "/audit")).includes("app.input") && !JSON.stringify(await admin("GET", "/audit")).includes(line));
check("control characters are refused", (await a.api("POST", `/apps/${app}/input`, { text: "a\nb" })).status === 400 && (await a.api("POST", `/apps/${app}/input`, { text: "\u0003" })).status === 400);
await a.api("POST", `/apps/${app}/input`, { text: "$(touch " + home + "/pwned); touch pwned" }); await sleep(800); check("nothing is run by a shell", !existsSync(home + "/pwned") && !existsSync(`${home}/apps/from-hub/pwned`));
check("the console of others is closed", (await b.api("GET", `/apps/${app}/console`)).status === 404 && (await b.api("POST", `/apps/${app}/input`, { text: "x" })).status === 404 && (await b.api("GET", `/apps/${app}/usage`)).status === 404);
await a.api("POST", `/apps/${app}/stop`); await until(async () => (await look()).state === "stopped", 20); check("a stopped program takes nothing", (await a.api("POST", `/apps/${app}/input`, { text: "x" })).status === 400);

// ---------- Is something wrong with the website? ----------
const look1 = async () => (await a.api("GET", `/domains/${d}/check`)).items || [], has = (l, fix) => l.some((x) => x.fix === fix), fix = (f, id = d) => a.api("POST", `/domains/${id}/repair`, { fix: f });
let l = await look1(); check("the check explains the website", l.length >= 4 && l.every((x) => x.title && x.level), l);
await save(`${www}/index.php`, "<?php ini_set('memory_limit','16M'); str_repeat('x', 99999999);"); await a.api("POST", "/files/delete", { path: www, names: ["index.html"] }); const broke = await site(dom);
l = await look1(); const mem = l.find((x) => x.fix === "memory"); check("a PHP error is explained, with file and repair", mem?.level === "bad" && mem.file === `${www}/index.php`, [broke.status, l]);
const t0 = (await a.api("GET", `/domains/${d}`)); check("repair raises the limit", (await fix("memory")).ok && JSON.stringify(await a.api("GET", `/domains/${d}`)).includes("256M"), t0);
await save(`${www}/index.php`, "<?php echo 'fine';"); chmodSync(`${home}/${www}/index.php`, 0o000); mkdirSync(`${home}/${www}/open`); chownSync(`${home}/${www}/open`, 70000 + a.id, 70000 + a.id); chmodSync(`${home}/${www}/open`, 0o777);
l = await look1(); check("wrong permissions are found", l.filter((x) => x.fix === "rights").length === 2, l); await fix("rights");
check("and repaired", (statSync(`${home}/${www}/index.php`).mode & 0o777) === 0o644 && (statSync(`${home}/${www}/open`).mode & 0o777) === 0o755 && !has(await look1(), "rights") && (await site(dom)).body === "fine", await site(dom));
check("HTTPS cannot be forced without a certificate", (await fix("https")).status === 400); check("unknown repairs are refused", (await fix("format")).status === 404);
const hd = (await look()).sites[0].id, off = (await a.api("GET", `/domains/${hd}/check`)).items; check("a stopped application is noticed", has(off, "start"), off); await fix("start", hd); check("and started again", (await until(async () => (await site("hub." + dom)).body === "app one", 40)) === true);
check("websites of others are closed", (await b.api("GET", `/domains/${d}/check`)).status === 404 && (await b.api("POST", `/domains/${d}/repair`, { fix: "rights" })).status === 404 && (await b.api("PUT", `/domains/${d}/maintenance`, { on: true })).status === 404);

// ---------- Maintenance ----------
const m = await a.api("PUT", `/domains/${d}/maintenance`, { on: true, title: "Back <b>soon</b>", text: "At 5" }); let x = await site(dom);
check("visitors see the notice", x.status === 503 && x.headers["retry-after"] && x.body.includes("Back &lt;b&gt;soon") && !x.body.includes("fine"), x);
check("a wrong key opens nothing", (await site(dom, "/?sora-preview=abc")).status === 503 && (await site(dom, "/", { Cookie: "sora_session_preview=abc" })).status === 503);
x = await site(dom, "/?sora-preview=" + m.key); const ck = x.headers["set-cookie"]?.[0] || ""; check("the owner's link sets a cookie and leaves the address", x.status === 303 && x.headers.location === "/" && /HttpOnly/.test(ck), x.headers);
await save(`${www}/index.php`, "<?php echo 'fine', json_encode($_COOKIE);"); await until(async () => !(await site(dom, "/", { Cookie: ck.split(";")[0] })).body.includes("fine") === false, 5);
x = await site(dom, "/", { Cookie: ck.split(";")[0] + "; a=1" }); check("the owner sees the website, the program not the key", x.status === 200 && x.body.startsWith("fine") && !x.body.includes(m.key), x);
check("the check mentions it and opens the website", has(await look1(), "open") && (await fix("open")).ok && (await site(dom)).status === 200);

// ---------- Parts of a backup ----------
const db = await a.api("POST", "/databases", { name: "shop", username: "shop", password: pass }), sql = (q, id = db.id) => a.api("POST", `/databases/${id}/query`, { sql: q });
await sql("CREATE TABLE t(a INT)"); await sql("INSERT INTO t VALUES(1),(2)"); await save(`${www}/one.txt`, "one"); await save(`${www}/two.txt`, "two");
await a.api("POST", "/backups", {}); const bk = await until(async () => { const y = (await a.api("GET", "/backups"))[0]; return y && y.status !== "running" && y; }, 60);
const inn = await a.api("GET", `/backups/${bk.id}/content?path=${encodeURIComponent(www)}`); check("a backup can be looked into", inn.items?.some((f) => f.name === "one.txt" && f.size === 3 && !f.dir) && inn.databases[0]?.there === true && (await a.api("GET", `/backups/${bk.id}/content`)).items.some((f) => f.name === "domains" && f.dir), inn);
await save(`${www}/one.txt`, "new one"); await save(`${www}/two.txt`, "new two"); const part = (o) => a.api("POST", `/backups/${bk.id}/restore`, o);
let p1 = await part({ files: [`${www}/one.txt`] }); check("one file comes back, the others stay", p1.message && (await read(`${www}/one.txt`)) === "one" && (await read(`${www}/two.txt`)) === "new two", p1);
p1 = await part({ files: [www + "/two.txt"], beside: true }); check("or into a folder of its own", p1.folder && (await read(`${p1.folder}/${www}/two.txt`)) === "two" && (await read(`${www}/two.txt`)) === "new two", p1);
await sql("DELETE FROM t"); await part({ databases: [db.name || `${a.name}_shop`] }); check("one database comes back", (await sql("SELECT * FROM t")).rows?.length === 2, await sql("SELECT * FROM t"));
const name = (await a.api("GET", "/databases")).databases[0].name; await a.api("DELETE", `/databases/${db.id}`); p1 = await part({ databases: [name] }); const back = (await a.api("GET", "/databases")).databases[0];
check("even after it was deleted", back?.name === name && (await sql("SELECT * FROM t", back.id)).rows?.length === 2, [p1, back]);
check("what is not inside is refused", (await part({ files: ["../../x"] })).status >= 400 && (await part({ files: ["nothing.txt"] })).status === 404 && (await part({ databases: ["mysql"] })).status === 404 && (await part({ files: [] })).status === 400);
check("backups of others are closed", (await b.api("GET", `/backups/${bk.id}/content`)).status === 404 && (await b.api("POST", `/backups/${bk.id}/restore`, { files: [www] })).status === 404);

// ---------- Dangerous files ----------
const scanned = async (who = a) => { await who.api("POST", "/scans", {}); return until(async () => { const y = await who.api("GET", "/scans"); return y.accounts?.every((q) => q.status === "done") && y; }, 60); };
let sc = await scanned(); check("a clean account has no findings", sc.hits.length === 0 && sc.accounts.length === 1 && sc.accounts[0].files > 3 && sc.accounts[0].changed.first === true, sc);
await save(`${www}/shell.php`, "<?php @eval($_POST['x']);"); await save(`${www}/index.php`, "<?php echo 'fine2';"); sc = await scanned();
check("a back door is found", sc.hits.length === 1 && sc.hits[0].path === `${www}/shell.php` && sc.hits[0].level === "bad", sc.hits); check("changed files are listed", sc.accounts[0].changed.total === 2, sc.accounts[0].changed);
const hit = sc.hits[0].id; check("findings are private", (await b.api("GET", "/scans")).hits.length === 0 && (await b.api("POST", `/scans/${hit}/trash`)).status === 404 && (await c.api("PUT", "/scans", { daily: false })).status === 403);
await a.api("POST", `/scans/${hit}/safe`); check("a finding can be declared safe", (await scanned()).hits[0].safe === 1); await save(`${www}/shell.php`, "<?php @eval($_POST['y']);"); check("until the file changes", (await scanned()).hits[0].safe === 0);
check("or moved to the trash", (await a.api("POST", `/scans/${hit}/trash`)).ok && !existsSync(`${home}/${www}/shell.php`) && (await a.api("GET", "/files/trash")).items.some((i) => i.name === "shell.php") && (await a.api("GET", "/scans")).hits.length === 0);

// ---------- Announcements ----------
const now = Math.floor(Date.now() / 1000), tell = (who, o) => who("POST", "/announcements", { kind: "info", title: "Hello", body: "", ...o }), sees = async (who) => (await who.api("GET", "/announcements/now")).map((y) => y.title);
const n1 = (await tell(admin, { title: "To all", kind: "maintenance" })).id; await tell(admin, { title: "Resellers only", audience: "reseller" }); await tell(admin, { title: "Later", starts: now + 9999 }); await tell(r.api, { title: "From my host", audience: "reseller" });
check("everybody sees what is for them", JSON.stringify(await sees(a)) === '["To all"]' && (await sees(r)).includes("Resellers only") && (await sees(c)).join() === "To all,From my host", [await sees(a), await sees(r), await sees(c)]);
check("customers cannot announce", (await tell(a.api, {})).status === 403 && (await r.api("DELETE", `/announcements/${n1}`)).status === 404 && (await r.api("GET", "/announcements")).length === 1); check("an end before the start is refused", (await tell(admin, { starts: now + 100, ends: now + 50 })).status === 400);
await a.api("POST", `/announcements/${n1}/seen`); check("read notices stay away, for this account only", (await sees(a)).length === 0 && (await sees(b)).length === 1);
const n2 = (await tell(admin, { title: "Urgent", kind: "urgent", ends: now + 600 })).id; await a.api("POST", `/announcements/${n2}/seen`); check("urgent ones cannot be dismissed", (await sees(a)).join() === "Urgent"); await admin("DELETE", `/announcements/${n2}`); check("a deleted notice is gone", (await sees(a)).length === 0);

// ---------- Who uses the server ----------
check("the ranking is for staff", (await a.api("GET", "/system/usage")).status === 403); const rank = await r.api("GET", "/system/usage?range=24h"); check("a reseller sees only the own customers", rank.accounts?.length >= 1 && rank.accounts.every((y) => [r.name, c.name].includes(y.username)), rank);
check("the administrator sees all", (await admin("GET", "/system/usage?range=7d")).accounts.length >= 5);

// ---------- The look to begin with ----------
const own = async (who) => (await who.api("GET", "/me")).look; await admin("PUT", "/branding/look", { role: "user", look: { theme: "dark", layout: "top", lang: "th", evil: "x" } }); await admin("PUT", "/branding/look", { role: "reseller", look: { accent: "ocean" } });
check("customers and resellers begin with their own look", (await own(a)).theme === "dark" && (await own(a)).evil === undefined && (await own(r)).accent === "ocean" && (await own(c)).theme === "dark", [await own(a), await own(r)]);
await r.api("PUT", "/branding/look", { role: "user", look: { theme: "auto" } }); check("a reseller decides for the own customers", (await own(c)).theme === "auto" && (await own(a)).theme === "dark"); check("but not for resellers", (await r.api("PUT", "/branding/look", { role: "reseller", look: {} })).status === 403 && (await a.api("PUT", "/branding/look", { look: {} })).status === 403);
await a.api("PUT", "/me/prefs", { theme: "light" }); await c.api("PUT", "/me/prefs", { theme: "light" }); await admin("PUT", "/branding/look", { role: "user", look: { theme: "dark" }, apply: true });
const pr = async (who) => { const y = (await who.api("GET", "/me")); return y.user.prefs ?? y.prefs; }; check("it can be applied to everybody, except customers of resellers with a look", !JSON.stringify(await pr(a)).includes("light") && JSON.stringify(await pr(c)).includes("light"), [await pr(a), await pr(c)]);
check("the login page knows it", (await (await fetch(BASE + "/api/brand")).json()).look?.theme === "dark", await (await fetch(BASE + "/api/brand")).json());

// ---------- Clean up ----------
for (const u of [c, r, a, b]) { const y = await admin("DELETE", `/users/${u.id}`); if (!y.ok) check("account deleted", false, y); }
check("nothing of the accounts is left", (await admin("GET", "/scans")).hits.length === 0 && !existsSync(`${DATA}/scans/${a.id}.json`) && (await admin("GET", "/announcements")).every((y) => y.author === "admin"));
for (const y of await admin("GET", "/announcements")) await admin("DELETE", `/announcements/${y.id}`); await admin("PUT", "/branding/look", { role: "user", look: {} }); await admin("PUT", "/branding/look", { role: "reseller", look: {} }); await admin("DELETE", `/plans/${plan}`);
hub.close(); console.log(`\n${good} passed, ${badN} failed`); process.exit(badN ? 1 : 0);
