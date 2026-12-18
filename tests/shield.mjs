// The filter for dangerous requests, the check of new files, cleaning, incidents by role and the lists of the firewall.
// Runs on a fresh test panel only. Attackers come from 127.0.0.2 and up, because 127.0.0.1 is never blocked.
// node tests/shield.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import http from "node:http";
const [BASE, PASS, DATA] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 1500))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 500) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "") {
  return async (method, path, body) => {
    const form = body instanceof FormData;
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(body && !form && { "Content-Type": "application/json" }) }, body: form ? body : body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = (await r.json().catch(() => ({}))) ?? {}; Object.defineProperty(j, "status", { value: r.status, configurable: true, writable: true }); return j;
  };
}
const admin = client();
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values(await admin("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900); } }
await admin("POST", "/login", { username: "admin", password: PASS });
const WEB = (await admin("GET", "/settings")).config.http_port, tag = Date.now().toString(36).slice(-5), pass = "T" + crypto.randomUUID();
const ask = (host, path, { ip = "127.0.0.1", method = "GET", headers = {}, body } = {}) => new Promise((ok) => { const q = http.request({ host: "127.0.0.1", port: WEB, localAddress: ip, method, path, agent: false, headers: { Host: host, ...(body && { "Content-Length": Buffer.byteLength(body) }), ...headers } }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok({ status: r.statusCode, body: b })); r.on("error", () => ok({ status: 0, body: b })); }); q.on("error", (e) => ok({ status: 0, body: String(e) })); q.end(body); });
const limits = { disk_mb: 500, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 3, max_mailboxes: 5, max_ftp: 3, max_cron: 5, max_users: 0, cpu_pct: 100, ram_mb: 1200, max_apps: 5, allow_apps: false };
const plan = (await admin("POST", "/plans", { name: "Shield " + tag, ...limits })).id, big = (await admin("GET", "/plans")).find((p) => p.name === "Reseller").id;
const join = async (who, name, role, plan_id, parent_id) => { const r = await who("POST", "/users", { username: name, password: pass, role, plan_id, parent_id }); if (!r.id) throw new Error(JSON.stringify(r)); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { id: r.id, api: c, name }; };
const re = await join(admin, "sr" + tag, "reseller", big), a = await join(admin, "sa" + tag, "user", plan, re.id), b = await join(admin, "sb" + tag, "user", plan);
const dom = a.name + ".localhost", id = (await a.api("POST", "/domains", { kind: "domain", name: dom })).id, www = `domains/${dom}/public_html`, home = `${DATA}/homes/${a.name}`;
const save = (path, text) => a.api("POST", "/files/save", { path, text });
await save(`${www}/index.php`, "<?php echo 'page ', json_encode($_GET), json_encode($_POST), count($_FILES);");
await save(`${www}/a.html`, "static");
check("the website works", (await ask(dom, "/?q=hello")).body.startsWith("page"));

// ---------- Requests ----------
const form = { "Content-Type": "application/x-www-form-urlencoded" };
for (const [n, p, o] of [["SQL injection", "/?id=1%27+UNION+SELECT+1,2,3--+-"], ["a script in the address", "/?s=%3Cscript%3Ealert(1)%3C/script%3E"], ["files of the server", "/?f=../../../../etc/passwd"], ["secret files", "/.env"], ["a static page too", "/a.html?x=1%27+or+%271%27=%271"], ["an attack tool", "/", { headers: { "User-Agent": "sqlmap/1.8#stable" } }], ["SQL in a form", "/", { method: "POST", headers: form, body: "user=admin%27+or+1%3D1--&p=x" }], ["SQL in JSON", "/", { method: "POST", headers: { "Content-Type": "application/json" }, body: '{"u":"x\' UNION SELECT null,null-- "}' }]]) { const r = await ask(dom, p, o); check(`stops ${n}`, r.status === 403 && !r.body.includes("page {"), r); }
const part = (name, text) => ({ method: "POST", headers: { "Content-Type": "multipart/form-data; boundary=XX" }, body: `--XX\r\nContent-Disposition: form-data; name="f"; filename="${name}"\r\n\r\n${text}\r\n--XX--\r\n` });
check("stops the upload of a web shell", (await ask(dom, "/", part("x.php", "<?php @eval($_POST['a']);"))).status === 403);
check("but not of honest files", (await ask(dom, "/", part("plugin.php", "<?php function a() { return 1; }"))).status === 200 && (await ask(dom, "/", part("a.png", "\x89PNG data"))).status === 200);
for (const [n, p, o] of [["a search with SQL words", "/?q=select+a+union+from+the+list"], ["names with quotes", "/?q=O%27Brien+and+Sons"], ["Thai text", "/?q=%E0%B8%AA%E0%B8%A7%E0%B8%B1%E0%B8%AA%E0%B8%94%E0%B8%B5"], ["an editor that sends HTML and PHP", "/", { method: "POST", headers: form, body: "content=" + encodeURIComponent("<script>x()</script><p onclick=\"a()\">SELECT * FROM t WHERE a = 1 or b = 2</p><?php echo 1; ?>") }]]) { const r = await ask(dom, p, o); check(`lets through: ${n}`, r.status === 200 && r.body.startsWith("page"), r); }
check("the panel and its tools take such text themselves", (await a.api("POST", "/files/save", { path: "note.txt", text: "' UNION SELECT 1,2 -- <script>" })).status === 200);

// ---------- Incidents by role ----------
let x = await a.api("GET", "/incidents");
check("the owner sees what was stopped", x.rows.length >= 6 && x.rows.every((r) => r.site === dom && r.done === "stopped" && r.ip === "127.0.0.1") && x.days.at(-1).requests >= 9, x);
check("the same attack is one line with a count", x.rows.find((r) => r.what === "SQL injection")?.n >= 3, x.rows);
check("the reseller above sees it too", (await re.api("GET", "/incidents")).rows.some((r) => r.site === dom));
x = await b.api("GET", "/incidents");
check("another customer sees nothing of it", x.rows.length === 0 && !JSON.stringify(x).includes(dom) && x.blocked === null, x);
check("nor can change the filter of the website", (await b.api("PUT", `/domains/${id}/shield`, { off: true })).status === 404);
check("only the administrator sets the filter of all", (await a.api("PUT", "/scans", { shield: "off" })).status === 403 && (await re.api("PUT", "/scans", { auto: true })).status === 403);
check("a path can be let through", (await a.api("PUT", `/domains/${id}/shield`, { off: false, skip: ["/index.php"] })).status === 200 && (await ask(dom, "/index.php?f=/etc/passwd")).status === 200 && (await ask(dom, "/?f=/etc/passwd")).status === 403);
check("wrong paths are refused", (await a.api("PUT", `/domains/${id}/shield`, { skip: ["/"] })).status === 400);
await a.api("PUT", `/domains/${id}/shield`, { off: true, skip: [] });
check("the owner can turn it off for one website", (await ask(dom, "/?f=/etc/passwd")).status === 200);
await a.api("PUT", `/domains/${id}/shield`, { off: false, skip: [] });
await admin("PUT", "/scans", { shield: "watch" });
check("recording only lets requests through", (await ask(dom, "/?f=/proc/self/environ")).status === 200 && (await a.api("GET", "/incidents")).rows.some((r) => r.done === "seen"));
check("unknown values are refused", (await admin("PUT", "/scans", { shield: "x" })).status === 400);
await admin("PUT", "/scans", { shield: "on" });

// ---------- Whoever goes on is kept away ----------
for (let i = 0; i < 14; i++) await ask(dom, `/?f=/etc/passwd&i=${i}`, { ip: "127.0.0.9" });
const g = await until(async () => { const g = await admin("GET", "/guard"); return g.blocked.some((x) => x.ip === "127.0.0.9") && g; }, 10);
check("an attacker who goes on is blocked everywhere", g?.blocked.find((x) => x.ip === "127.0.0.9").why === "Attacks on websites" && (await ask(dom, "/", { ip: "127.0.0.9" })).status !== 200, g);
await admin("POST", "/guard/unblock", { ip: "127.0.0.9" });
check("others are not", (await ask(dom, "/", { ip: "127.0.0.10" })).status === 200);

// ---------- New files ----------
const send = (name, text) => { const f = new FormData(); f.append("file", new Blob([text]), name); return a.api("POST", `/files/upload?path=${encodeURIComponent(www)}`, f); };
let r = await send("shell.php", "<?php system($_GET['c']);");
check("an uploaded web shell is named at once", r.found?.length === 1, r);
check("an honest file is not", (await send("ok.php", "<?php echo 1;")).found?.length === 0);
x = await a.api("GET", "/scans");
check("it is on the list, untouched", x.hits.some((h) => h.path.endsWith("/shell.php") && h.level === "bad") && existsSync(`${home}/${www}/shell.php`), x);
check("the owner is told", (await until(async () => { const n = await a.api("GET", "/notes"); return JSON.stringify(n).includes("Dangerous files"); }, 10)), await a.api("GET", "/notes"));
await save(`${www}/put.php`, "<?php file_put_contents(__DIR__ . '/dropped.php', '<?php @ev' . 'al($_POST[1]);'); echo 'done';");
await ask(dom, "/put.php", part("a.png", "x"));
check("a program that a website wrote is found", await until(async () => (await a.api("GET", "/scans")).hits.some((h) => h.path.endsWith("/dropped.php")), 130, 3000));
await admin("PUT", "/scans", { auto: true });
r = await send("second.php", "<?php eval(base64_decode($_POST['c']));");
x = await a.api("GET", "/scans");
check("dangerous files go to quarantine by themselves when wanted", r.found?.length === 1 && !existsSync(`${home}/${www}/second.php`) && x.quarantine.some((q) => q.path.endsWith("/second.php")), [r, x]);
check("the incident says so", (await a.api("GET", "/incidents")).rows.some((i) => i.kind === "file" && i.done === "quarantine"));
await admin("PUT", "/scans", { auto: false });

// ---------- Cleaning ----------
const honest = "<?php\n/** My page */\nfunction hello($a) { return \"Hello $a\"; }\nif (true) { echo hello('you'); }\n";
await send("infected.php", `<?php @eval(base64_decode('JHggPSAxOw==')); ?>${honest}`);
const hit = (await a.api("GET", "/scans")).hits.find((h) => h.path.endsWith("/infected.php"));
r = await a.api("GET", `/scans/${hit?.id}/preview`);
check("it shows what would be removed", r.removes?.length === 1 && r.removes[0].includes("base64_decode"), r);
check("nobody else may look or clean", (await b.api("GET", `/scans/${hit?.id}/preview`)).status === 404 && (await b.api("POST", `/scans/${hit?.id}/clean`)).status === 404);
r = await a.api("POST", `/scans/${hit?.id}/clean`);
const now = readFileSync(`${home}/${www}/infected.php`, "utf8");
check("the foreign code is gone and the page works", r.status === 200 && !now.includes("eval") && now.endsWith(honest) && (await ask(dom, "/infected.php")).body.trim() === "Hello you", [r, now]);
check("the file still belongs to the account", statSync(`${home}/${www}/infected.php`).uid === statSync(home).uid);
const kept = (await a.api("GET", "/scans")).quarantine.find((q) => q.path.endsWith("/infected.php"));
check("the original can come back", !!kept?.cleaned && (await a.api("POST", `/quarantine/${kept.id}/restore`)).status === 200 && readFileSync(`${home}/${www}/infected.php`, "utf8").includes("eval"), kept);
const whole = (await a.api("GET", "/scans")).hits.find((h) => h.path.endsWith("/shell.php"));
check("a file that is nothing but a web shell is not cleaned", (await a.api("GET", `/scans/${whole.id}/preview`)).removes?.length === 0 && (await a.api("POST", `/scans/${whole.id}/clean`)).status === 400 && existsSync(`${home}/${www}/shell.php`));

// ---------- Guessing for WordPress ----------
await save(`${www}/wp-login.php`, "<?php if (($_POST['pwd'] ?? '') === 'right') { header('Location: /wp-admin/', true, 302); exit; } echo 'form';");
const guess = (pwd, ip) => ask(dom, "/wp-login.php", { ip, method: "POST", headers: form, body: `log=admin&pwd=${pwd}` });
for (let i = 0; i < 40; i++) await guess("right", "127.0.0.11");
check("signing in often is no attack", (await ask(dom, "/", { ip: "127.0.0.11" })).status === 200);
for (let i = 0; i < 32; i++) await guess("no" + i, "127.0.0.12");
check("guessing the WordPress password leads to a block", await until(async () => (await admin("GET", "/guard")).blocked.some((x) => x.ip === "127.0.0.12"), 10));
await admin("POST", "/guard/unblock", { ip: "127.0.0.12" });

// ---------- Lists of the firewall ----------
const set = (v) => admin("PUT", "/guard", { on: true, rate: 80, conns: 150, ...v });
let gs = await admin("GET", "/guard");
check("SSH is left alone unless wanted", gs.lists.ssh === false && gs.lists.known === true, gs.lists);
if (gs.firewall) {
  const port = new URL(BASE).port, nft = () => execFileSync("nft", ["list", "table", "inet", `sorapanel_${port}`]).toString();
  const me = (await admin("GET", "/ip-rules")).you;
  writeFileSync(`${DATA}/known-networks.json`, JSON.stringify(["203.0.113.0/24", "2001:db8::/32", "192.0.2.0/24", "10.0.0.0/8", "198.51.100.0/24"]));
  await admin("POST", "/ip-rules", { cidr: "192.0.2.5", kind: "allow", note: "" });
  await set({ known: true });
  const on = await until(async () => { const t = nft(); return t.includes("203.0.113.0/24") && t; }, 15);
  check("known networks are in the firewall, never trusted or private ones", on?.includes("2001:db8::/32") && !on.includes("192.0.2.0/24") && !on.includes("10.0.0.0/8"), on?.slice(0, 600));
  check("they are kept from the panel's ports only", !/dport \{[^}]*\b22\b[^}]*\} ip saddr @bad4/.test(on || ""), me);
  await set({ known: false });
  check("and can be turned off", await until(async () => !nft().includes("203.0.113.0/24"), 15));
  await set({ known: true, ssh: true });
  check("the SSH guard can be turned on", (await admin("GET", "/guard")).lists.ssh === true);
  await sleep(7000);
  const t = "sorapaneltest" + tag;
  for (let i = 0; i < 12; i++) execFileSync("logger", ["-t", "sshd", `Failed password for invalid user ${t} from 203.0.113.77 port ${4000 + i} ssh2`]);
  for (let i = 0; i < 12; i++) execFileSync("logger", ["-t", "sshd", `Failed password for invalid user ${t} from 192.0.2.5 port ${4000 + i} ssh2`]);
  gs = await until(async () => { const g = await admin("GET", "/guard"); return g.lists.ssh_blocked.length && g; }, 20);
  check("guessing for SSH blocks the address, never a trusted one", gs?.lists.ssh_blocked.map((x) => x.ip).join() === "203.0.113.77" && await until(async () => /set ssh4 \{[^}]*elements = \{ 203\.0\.113\.77/s.test(nft()), 10), [gs?.lists, nft().slice(0, 900)]);
  await admin("POST", "/guard/unblock", { ip: "203.0.113.77" });
  check("it can be lifted by hand", await until(async () => !nft().includes("203.0.113.77"), 10));
  await set({ known: true, ssh: false });
} else console.log("     no firewall here, its lists were not checked");

for (const u of [a, b, re]) await admin("DELETE", `/users/${u.id}`);
console.log(`\n${good} passed, ${badN} failed`);
process.exit(badN ? 1 : 0);
