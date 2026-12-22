// Tests encryption, IMAP, sending mail, tickets, branding, API rights, resource limits and Google Drive
// against a running panel that has been set up. It needs the debug build for the Drive part:
//   set SORA_TEST_GOOGLE=http://127.0.0.1:18990 before starting the panel.
// Usage: node tests/features.mjs <panel url> <admin password> [data folder]
import { randomBytes } from "node:crypto";
import { readFileSync, existsSync, writeFileSync, readdirSync, chownSync, statSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import tls from "node:tls";

const BASE = process.argv[2], PASS = process.argv[3], DATA = process.argv[4];
const pw = () => randomBytes(12).toString("base64url"), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const check = (n, ok, info) => { ok ? pass++ : fail++; console.log(`${ok ? "ok  " : "FAIL"} ${n}${ok ? "" : "  -> " + JSON.stringify(info)?.slice(0, 600)}`); return ok; };
const until = async (fn, secs = 60) => { for (let i = 0; i < secs * 4; i++) { const x = await fn(); if (x) return x; await sleep(250); } return null; };
const client = (cookie = "", token) => async (m, p, b, prefix = "/api") => {
  const form = b instanceof FormData;
  const r = await fetch(BASE + prefix + p, { method: m, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(token && { Authorization: "Bearer " + token }), ...(!form && b && { "Content-Type": "application/json" }) }, body: form ? b : b && JSON.stringify(b) });
  const c = r.headers.get("set-cookie"); if (c) cookie = c.split(";")[0];
  const j = await r.json().catch(() => ({}));
  return Array.isArray(j) ? Object.assign(j, { status: r.status }) : { http: r.status, ...j, status: j.status ?? r.status };
};
const signIn = async (username, password) => { const c = client(); const r = await c("POST", "/login", { username, password }); if (!r.ok) throw new Error(`${username}: ${JSON.stringify(r)}`); return c; };
{ // a fresh panel is set up first
  const c = client(), q = await c("GET", "/setup");
  if (q.needed) {
    const r = await c("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] });
    if (!r.ok) throw new Error(JSON.stringify(r));
    await until(async () => Object.values(await c("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900);
  }
}
const admin = await signIn("admin", PASS);
const cfg = (await admin("GET", "/settings")).config;
const site = (host, path = "/", o = {}) => new Promise((ok, no) => { const r = http.request({ host: "127.0.0.1", port: cfg.http_port, path, method: o.method || "GET", headers: { Host: host, ...o.headers } }, (x) => { let b = ""; x.on("data", (d) => (b += d)); x.on("end", () => ok({ status: x.statusCode, headers: x.headers, body: b })); }); r.on("error", no); r.end(o.body); });

/** A line client that can start with TLS or switch to it. */
async function talk(port, secure, done = /^\d{3} .*\r\n$|^[+-].*\r\n$/m) {
  let s = secure ? tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }) : net.connect(port, "127.0.0.1"), buf = "";
  const hook = () => { s.on("data", (d) => (buf += d.toString("latin1"))); s.on("error", () => {}); }; hook();
  const read = async (re = done, ms = 6000) => { for (let i = 0; i < ms / 10; i++) { if (re.test(buf)) { const b = buf; buf = ""; return b; } await sleep(10); } const b = buf; buf = ""; return "TIMEOUT " + b; };
  const t = { read, write: (x) => s.write(x), cmd: (c, re) => { s.write(c + "\r\n"); return read(re); }, end: () => s.end(),
    async upgrade() { s.removeAllListeners("data"); s = tls.connect({ socket: s, rejectUnauthorized: false }); await new Promise((r, n) => { s.once("secureConnect", r); s.once("error", n); }); hook(); } };
  t.hello = await read();
  return t;
}

// ---------- Accounts ----------
const P = { store: pw(), anna: pw(), carl: pw() }, plans = await admin("GET", "/plans"), plan = (n) => plans.find((p) => p.name === n).id;
check("plans carry CPU and memory limits", plans.find((p) => p.name === "Starter").cpu_pct === 25 && plans.find((p) => p.name === "Reseller").ram_mb === 6144, plans);
const sid = (await admin("POST", "/users", { username: "store", role: "reseller", password: P.store, plan_id: plan("Reseller") })).id;
const store = await signIn("store", P.store);
const small = { name: "Small", disk_mb: 500, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 2, max_mailboxes: 5, max_ftp: 5, max_cron: 5, max_users: 0, cpu_pct: 100, ram_mb: -1 };
const pid = (await store("POST", "/plans", small)).id;
check("a limit of 0 percent is refused", (await store("POST", "/plans", { ...small, name: "Zero", cpu_pct: 0 })).status === 400);
const aid = (await store("POST", "/users", { username: "anna", role: "user", password: P.anna, plan_id: pid })).id;
const cid = (await admin("POST", "/users", { username: "carl", role: "user", password: P.carl, plan_id: plan("Business") })).id;
const anna = await signIn("anna", P.anna), carl = await signIn("carl", P.carl);
const dom = (await anna("POST", "/domains", { kind: "domain", name: "anna.localhost" })).id, www = "domains/anna.localhost/public_html";
const save = (c, path, text) => c("POST", "/files/save", { path, text });

// ---------- CPU and memory ----------
await anna("PUT", `/domains/${dom}`, { php_settings: { memory_limit: "1024M", max_execution_time: "60" } });
await save(anna, `${www}/mem.php`, `<?php $a=[]; for($i=0;$i<40;$i++) $a[]=str_repeat(chr(65+$i%20),10*1048576); echo "used ", count($a);`);
await save(anna, `${www}/cpu.php`, `<?php $t=microtime(true); $n=0; while(microtime(true)-$t<3){ for($i=0;$i<2000;$i++) $n++; } echo $n;`);
check("memory is free without a limit", (await site("anna.localhost", "/mem.php")).body === "used 40");
const full = +(await site("anna.localhost", "/cpu.php")).body;
await store("PUT", `/plans/${pid}`, { ...small, cpu_pct: 1, ram_mb: 200 });
const slow = +(await site("anna.localhost", "/cpu.php")).body;
check(`CPU limit slows a busy website (${full} -> ${slow})`, slow > 0 && slow < full * 0.6, [full, slow]);
let r = await site("anna.localhost", "/mem.php"); check("memory limit stops a greedy website", r.status >= 500 && !r.body.includes("used 40"), r);
await store("PUT", `/plans/${pid}`, small);
check("the website works again afterwards", (await until(async () => (await site("anna.localhost", "/mem.php")).body === "used 40", 10)));
// Sizes instead of numbers: a share of what the owner of the plan has.
const lv = (await store("POST", "/plans", { ...small, name: "Sized", cpu_pct: undefined, ram_mb: undefined, level: "medium" })).id;
check("a reseller creates a plan by size", !!lv);
check("a wrong size is refused", (await store("POST", "/plans", { ...small, name: "Odd", level: "huge" })).status === 400);
const seen = (await store("GET", "/plans")).find((p) => p.id === lv);
check("resellers do not see processor and memory numbers", seen && seen.level === "medium" && !("cpu_pct" in seen) && !("ram_mb" in seen), seen);
const all = await admin("GET", "/plans"), mine = all.find((p) => p.id === lv), rs = all.find((p) => p.name === "Reseller");
check("the size is a quarter of the reseller's share", mine.effective.cpu_pct === Math.floor((rs.cpu_pct * 250) / 1000) && mine.effective.ram_mb === Math.floor((rs.ram_mb * 250) / 1000 / 64) * 64, mine.effective);
const room = await admin("GET", "/plans/room");
check("the plan page knows the server", room.server.cores > 0 && room.server.ram_mb > 0 && room.sized.length === 4, room.server);
check("customers do not get processor and memory limits", !("limits" in (await anna("GET", "/me"))));
await store("DELETE", `/plans/${lv}`);

// ---------- FTP over TLS ----------
const fp = pw(); await anna("POST", "/ftp", { username: "dev", password: fp, path: www });
{ const f = await talk(cfg.ftp_port);
  check("FTP offers TLS", (await f.cmd("FEAT", /^211 .*\r\n/m)).includes("AUTH TLS"));
  check("AUTH TLS", (await f.cmd("AUTH TLS")).startsWith("234")); await f.upgrade();
  await f.cmd("USER anna_dev"); check("FTPS sign in", (await f.cmd("PASS " + fp)).startsWith("230"));
  await f.cmd("PBSZ 0"); check("PROT P", (await f.cmd("PROT P")).startsWith("200"));
  const port = +/\|\|\|(\d+)\|/.exec(await f.cmd("EPSV"))[1]; const raw = net.connect(port, "127.0.0.1");
  f.write("STOR s.txt\r\n"); check("data channel opens", (await f.read(/^150 .*\r\n/m)).includes("150"));
  const d = tls.connect({ socket: raw, rejectUnauthorized: false }); await new Promise((ok) => d.once("secureConnect", ok)); d.end("secret data");
  await f.read(/^226 .*\r\n/m); check("upload over TLS arrives", (await site("anna.localhost", "/s.txt")).body === "secret data"); f.end(); }

// ---------- Mail ----------
const mp = pw(), mc = pw(); await anna("POST", "/mailboxes", { local: "me", domain_id: dom, password: mp, quota_mb: 50 });
const cdom = (await carl("POST", "/domains", { kind: "domain", name: "carl.localhost" })).id; await carl("POST", "/mailboxes", { local: "carl", domain_id: cdom, password: mc, quota_mb: 50 });
const plain = (u, p) => Buffer.from(`\0${u}\0${p}`).toString("base64");
const mail = (from, to, subject, text = "hello\r\n.hidden line") => `From: <${from}>\r\nTo: <${to}>\r\nSubject: ${subject}\r\nMessage-ID: <${randomBytes(6).toString("hex")}@t>\r\nDate: Thu, 17 Dec 2026 10:00:00 +0700\r\n\r\n${text.replace(/^\./gm, "..")}\r\n.`;
{ const s = await talk(cfg.smtps_port, true); const e = await s.cmd("EHLO pc", /^250 .*\r\n/m);
  check("465 speaks TLS and offers sign in", e.includes("AUTH PLAIN LOGIN") && !e.includes("STARTTLS"), e);
  check("sending needs a sign in", (await s.cmd("MAIL FROM:<me@anna.localhost>")).startsWith("530"));
  check("wrong mail password", (await s.cmd("AUTH PLAIN " + plain("me@anna.localhost", "nope"))).startsWith("535"));
  check("mail sign in", (await s.cmd("AUTH PLAIN " + plain("me@anna.localhost", mp))).startsWith("235"));
  check("a mailbox cannot send as somebody else", (await s.cmd("MAIL FROM:<carl@carl.localhost>")).startsWith("553"));
  await s.cmd("MAIL FROM:<me@anna.localhost>"); await s.cmd("RCPT TO:<carl@carl.localhost>"); await s.cmd("DATA");
  check("nor put another name in the message", (await s.cmd(mail("carl@carl.localhost", "carl@carl.localhost", "Fake"))).startsWith("553"));
  await s.cmd("MAIL FROM:<me@anna.localhost>"); await s.cmd("RCPT TO:<carl@carl.localhost>"); await s.cmd("DATA");
  check("mail is sent", (await s.cmd(mail("me@anna.localhost", "carl@carl.localhost", "Hello Carl"))).startsWith("250")); s.end(); }
{ const s = await talk(cfg.submission_port); check("587 offers STARTTLS", (await s.cmd("EHLO pc", /^250 .*\r\n/m)).includes("STARTTLS")); await s.cmd("STARTTLS"); await s.upgrade(); await s.cmd("EHLO pc", /^250 .*\r\n/m);
  await s.cmd("AUTH LOGIN", /^334/m); await s.cmd(Buffer.from("carl@carl.localhost").toString("base64"), /^334/m); check("AUTH LOGIN", (await s.cmd(Buffer.from(mc).toString("base64"))).startsWith("235"));
  await s.cmd("MAIL FROM:<carl@carl.localhost>"); await s.cmd("RCPT TO:<me@anna.localhost>"); await s.cmd("DATA"); await s.cmd(mail("carl@carl.localhost", "me@anna.localhost", "Reply one")); s.end(); }
{ const s = await talk(cfg.smtp_port); check("port 25 has no sign in", !(await s.cmd("EHLO pc", /^250 .*\r\n/m)).includes("AUTH")); await s.cmd("MAIL FROM:<x@example.com>"); check("port 25 does not relay", (await s.cmd("RCPT TO:<x@example.org>")).startsWith("550")); s.end(); }
{ const p = await talk(cfg.pop3s_port, true); await p.cmd("USER me@anna.localhost"); check("POP3 over TLS", (await p.cmd("PASS " + mp)).startsWith("+OK 1")); p.end(); }

const tagged = /^a\d* (OK|NO|BAD).*\r\n/m; let n = 0;
const imap = async (port, secure) => { const c = await talk(port, secure, tagged.source && /^\* OK.*\r\n/); const cmd = (x) => c.cmd(`a${++n} ${x}`, new RegExp(`^a${n} (OK|NO|BAD).*\\r\\n`, "m")); return { ...c, x: cmd }; };
{ const c = await imap(cfg.imap_port); check("143 offers STARTTLS", c.hello.includes("STARTTLS"), c.hello); check("IMAP STARTTLS", (await c.x("STARTTLS")).includes("OK")); await c.upgrade(); check("IMAP sign in after STARTTLS", (await c.x(`LOGIN me@anna.localhost "${mp}"`)).includes(" OK ")); c.end(); }
const i1 = await imap(cfg.imaps_port, true);
check("IMAP commands need a sign in", (await i1.x("SELECT INBOX")).includes(" NO ")); check("IMAP wrong password", (await i1.x("LOGIN me@anna.localhost nope")).includes(" NO "));
check("IMAP AUTHENTICATE PLAIN", (await i1.x("AUTHENTICATE PLAIN " + plain("me@anna.localhost", mp))).includes(" OK "));
let t = await i1.x('LIST "" "*"'); check("IMAP folders", ["INBOX", "Drafts", "Sent", "Junk", "Trash"].every((f) => t.includes(`"${f}"`)) && t.includes("\\Sent"), t);
t = await i1.x("SELECT INBOX"); check("IMAP SELECT", t.includes("* 1 EXISTS") && t.includes("READ-WRITE") && t.includes("[UNSEEN 1]"), t);
t = await i1.x("FETCH 1 (UID FLAGS ENVELOPE BODYSTRUCTURE RFC822.SIZE)"); const u1 = /UID (\d+)/.exec(t)?.[1]; check("IMAP envelope", t.includes('"Reply one"') && t.includes('"carl" "carl.localhost"') && t.includes('("text" "plain"') && t.includes("FLAGS ()"), t);
t = await i1.x(`UID FETCH ${u1} (BODY.PEEK[HEADER.FIELDS (SUBJECT)] BODY.PEEK[TEXT]<0.5>)`); check("IMAP peek", t.includes("Subject: Reply one\r\n\r\n") && t.includes("BODY[TEXT]<0> {5}\r\nhello"), t);
t = await i1.x("FETCH 1 BODY[]"); check("IMAP full message, marked as read", t.includes("\r\n.hidden line") && t.includes("\\Seen"), t);
check("IMAP flags", (await i1.x("STORE 1 +FLAGS (\\Flagged $Label1)")).includes("\\Flagged $Label1"));
check("IMAP search", (await i1.x('SEARCH FLAGGED SUBJECT "reply"')).includes("* SEARCH 1\r\n") && (await i1.x("SEARCH UNSEEN")).includes("* SEARCH\r\n") && (await i1.x('SEARCH OR FROM nobody BODY "hidden line" SINCE 1-Jan-2020')).includes("* SEARCH 1\r\n"));
check("IMAP create folder", (await i1.x("CREATE Work")).includes(" OK ") && (await i1.x("CREATE Work")).includes(" NO "));
check("IMAP copy", /COPYUID 1 \d+ \d+/.test(await i1.x("COPY 1 Work")) && (await i1.x("STATUS Work (MESSAGES UNSEEN)")).includes("MESSAGES 1 UNSEEN 0"));
i1.write("a900 IDLE\r\n"); check("IMAP IDLE waits", (await i1.read(/^\+ .*\r\n/m)).includes("+ "));
await carl("POST", `/mailboxes/${(await carl("GET", "/mailboxes")).mailboxes[0].id}/messages`, { to: "me@anna.localhost", subject: "Push me", text: "x" });
check("IMAP IDLE reports new mail", (await i1.read(/\* 2 EXISTS/, 9000)).includes("* 2 EXISTS")); i1.write("DONE\r\n"); await i1.read(/^a900 OK/m);
t = await i1.x("UID MOVE 1:* Trash"); check("IMAP move", t.includes("EXPUNGE") && (await i1.x("STATUS INBOX (MESSAGES)")).includes("MESSAGES 0") && (await i1.x("STATUS Trash (MESSAGES)")).includes("MESSAGES 2"), t);
const draft = "From: me@anna.localhost\r\nSubject: Draft\r\n\r\nunfinished"; i1.write(`a901 APPEND Drafts (\\Draft \\Seen) "17-Dec-2026 09:00:00 +0700" {${draft.length}}\r\n`); await i1.read(/^\+ /m); i1.write(draft + "\r\n"); t = await i1.read(/^a901 .*\r\n/m);
await i1.x("SELECT Drafts"); check("IMAP append keeps flags and date", /APPENDUID 1 \d+/.test(t) && /\\Seen \\Draft.*17-Dec-2026 02:00:00|17-Dec-2026 02:00:00.*\\Seen \\Draft/s.test(await i1.x("FETCH 1 (FLAGS INTERNALDATE)")), t);
await i1.x("STORE 1 +FLAGS.SILENT (\\Deleted)"); check("IMAP expunge", (await i1.x("EXPUNGE")).includes("* 1 EXPUNGE"));
t = await i1.x("FETCH x (BODY["); check("IMAP survives nonsense", t.includes("BAD")); check("IMAP goes on afterwards", (await i1.x("NOOP")).includes(" OK "));
const box = (await anna("GET", "/mailboxes")).mailboxes[0]; let w = await anna("GET", `/mailboxes/${box.id}/messages?folder=trash`);
check("webmail shows the same folders", w.folder === "trash" && w.messages.length === 2 && w.folders.some((f) => f.name === "Work"), w);
check("webmail moves mail back", (await anna("PUT", `/messages/${w.messages[0].id}`, { folder: "inbox" })).ok && (await anna("GET", `/mailboxes/${box.id}/messages`)).messages.length === 1);
check("webmail of others stays closed", (await carl("PUT", `/messages/${w.messages[1].id}`, { folder: "inbox" })).status === 404);
await anna("PUT", `/mailboxes/${box.id}`, { password: pw(), quota_mb: 50 }); check("a new password ends open IMAP sessions", (await i1.x("LIST \"\" \"*\"")).includes("BYE"));

// ---------- Tickets ----------
const tk = (await anna("POST", "/tickets", { subject: "My site is slow", text: "Please look <b>at it</b>", priority: "high" })).id;
check("a customer opens a ticket", !!tk); check("the reseller is told", (await store("GET", "/me")).tickets === 1); check("another customer cannot see it", (await carl("GET", `/tickets/${tk}`)).status === 404 && (await carl("GET", "/tickets")).length === 0);
check("the administrator is not disturbed, but can look", (await admin("GET", "/me")).tickets === 0 && (await admin("GET", "/tickets")).length === 1);
await store("GET", `/tickets/${tk}`); check("reading clears the badge", (await store("GET", "/me")).tickets === 0);
await store("POST", `/tickets/${tk}/replies`, { text: "On it" }); check("the customer is told of the answer", (await anna("GET", "/me")).tickets === 1);
t = await anna("GET", `/tickets/${tk}`); check("the conversation is complete", t.messages?.length === 2 && t.messages[1].staff === 1 && t.status === "answered" && t.mine, t);
check("close and reopen", (await anna("PUT", `/tickets/${tk}`, { status: "closed" })).ok && (await anna("POST", `/tickets/${tk}/replies`, { text: "still slow" })).ok && (await anna("GET", `/tickets/${tk}`)).status === "open"); check("customers cannot delete tickets", (await anna("DELETE", `/tickets/${tk}`)).status === 403);

// ---------- Branding ----------
check("customers have no brand page", (await anna("GET", "/branding")).status === 403);
check("a bad colour is refused", (await store("PUT", "/branding", { name: "X", color: "red;}" })).status === 400);
check("another account's website cannot become a panel address", (await store("PUT", "/branding", { name: "X", domain: "carl.localhost" })).status === 400 && (await store("PUT", "/branding", { name: "X", domain: "panel.carl.localhost" })).status === 400);
await admin("PUT", "/branding", { name: "Main <Host>" }); await store("PUT", "/branding", { support: "help@store.test" });
check("a reseller without a name or logo shows the brand of the server", (await anna("GET", "/me")).brand.name === "Main <Host>" && (await store("GET", "/me")).brand.name === "Main <Host>");
r = { body: await (await fetch(BASE + "/")).text() }; check("the page title carries the brand, escaped", r.body.includes("<title>Main &lt;Host&gt;</title>") && !r.body.includes("SORA PANEL"), r.body.slice(0, 300));
await admin("PUT", "/branding", { name: "" });
check("brand is saved", (await store("PUT", "/branding", { name: "Anna Hosting", color: "#0a7a5c", domain: "panel.store.localhost", support: "help@store.test" })).ok);
const logo = (bytes, name) => { const f = new FormData(); f.append("file", new Blob([bytes]), name); return store("POST", "/branding/logo", f); };
check("SVG logos are refused", (await logo("<svg onload='alert(1)'/>", "a.png")).status === 400);
const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"); check("PNG logo", (await logo(png, "a.png")).ok);
const brand = (await anna("GET", "/me")).brand; check("customers see the brand of their reseller", brand.name === "Anna Hosting" && brand.color === "#0a7a5c" && (await fetch(BASE + brand.logo)).headers.get("content-type") === "image/png", brand);
check("their brand name is everywhere: assistants and authenticator apps", (await anna("GET", "/ai")).brand === "Anna Hosting" && (await store("GET", "/ai")).brand === "Anna Hosting" && (await anna("POST", "/me/totp", { action: "setup", current: P.anna })).uri?.includes("issuer=Anna%20Hosting") && (await carl("GET", "/ai")).brand === "SORA PANEL");
r = await site("panel.store.localhost"); check("the tab at their address too", r.body.includes("<title>Anna Hosting</title>") && r.body.includes('href="/api/brand/logo/'), r.body.slice(0, 300));
check("other customers do not", (await carl("GET", "/me")).brand.name !== "Anna Hosting");
r = await site("panel.store.localhost"); check("the panel answers at the reseller's address", r.status === 200 && r.body.includes("<script") && JSON.parse((await site("panel.store.localhost", "/api/brand")).body).name === "Anna Hosting", r.body.slice(0, 200));
r = await site("panel.store.localhost", "/api/login", { method: "POST", body: JSON.stringify({ username: "anna", password: P.anna }), headers: { "X-Sora": "1", "Content-Type": "application/json" } }); check("sign in works there", r.status === 200 && r.headers["set-cookie"], r);
check("nobody can take that address for a website", (await carl("POST", "/domains", { kind: "domain", name: "panel.store.localhost" })).status === 400);

// ---------- Search ----------
check("search finds websites, accounts and tickets", (await store("GET", "/search?q=anna")).map((x) => x.kind).join().includes("site,account,mail") && (await store("GET", "/search?q=slow"))[0]?.kind === "ticket");
check("search stays inside the account", (await anna("GET", "/search?q=carl")).length === 0 && (await anna("GET", "/search?q=%25")).length === 0);

// ---------- API ----------
check("API is off until it is allowed", (await anna("POST", "/me/tokens", { name: "x" })).status === 403);
await admin("PUT", `/users/${sid}`, { api_access: true }); await store("PUT", `/users/${aid}`, { api_access: true });
const ro = client("", (await anna("POST", "/me/tokens", { name: "read", readonly: true })).token), rw = client("", (await anna("POST", "/me/tokens", { name: "write", days: 30 })).token);
check("read-only token reads", (await ro("GET", "/domains", null, "/api/v1")).length === 1); check("read-only token cannot write", (await ro("POST", "/domains", { kind: "domain", name: "api.localhost" }, "/api/v1")).status === 403);
check("full token writes through /api/v1", !!(await rw("POST", "/domains", { kind: "domain", name: "api.localhost" }, "/api/v1")).id); check("a token cannot make tokens", (await rw("POST", "/me/tokens", { name: "more" })).status === 403);
await admin("PUT", `/users/${sid}`, { api_access: false }); check("taking the API from a reseller stops the customers", (await rw("GET", "/domains")).status === 403); await admin("PUT", `/users/${sid}`, { api_access: true });
check("tokens are rate limited", (await Promise.all(Array.from({ length: 130 }, () => ro("GET", "/me")))).filter((x) => x.status === 429).length >= 9);

// ---------- Google Drive, with a stand-in for Google ----------
const G = { files: new Map(), ups: new Map(), polls: 0, hiccup: 0, chunks: 0 };
const mock = http.createServer((q, s) => { const b = []; q.on("data", (d) => b.push(d)); q.on("end", () => {
  const body = Buffer.concat(b), u = new URL(q.url, "http://x"), p = u.pathname, json = (c, o, h = {}) => { s.writeHead(c, { "Content-Type": "application/json", ...h }); s.end(JSON.stringify(o)); };
  if (p === "/device/code") return new URLSearchParams(body.toString()).get("client_id") === "good" ? json(200, { device_code: "dev", user_code: "ABCD-EFGH", verification_url: "https://www.google.com/device", expires_in: 600, interval: 1 }) : json(401, { error: "invalid_client", error_description: "The OAuth client was not found." });
  if (p === "/token") { const f = new URLSearchParams(body.toString()); if (f.get("grant_type") === "refresh_token") return json(200, { access_token: "acc", expires_in: 3600 }); return G.polls++ < 1 ? json(428, { error: "authorization_pending" }) : json(200, { access_token: "acc", refresh_token: "ref", expires_in: 3600 }); }
  if (p === "/revoke") return json(200, {});
  if (p.startsWith("/session/")) { const x = G.ups.get(p.slice(9)), m = /bytes (?:(\d+)-(\d+)|\*)\/(\d+)/.exec(q.headers["content-range"]); if (m[1] && G.hiccup-- > 0) return json(503, {}); if (m[1]) { x.parts.push(body); G.chunks++; } const have = x.parts.reduce((a, c) => a + c.length, 0); if (have >= +m[3]) { const id = "f" + G.files.size; G.files.set(id, { id, ...x.meta, data: Buffer.concat(x.parts) }); return json(200, { id }); } s.writeHead(308, have ? { Range: `bytes=0-${have - 1}` } : {}); return s.end(); }
  if (q.headers.authorization !== "Bearer acc") return json(401, { error: { message: "no token" } });
  if (p === "/upload/drive/v3/files") { const id = randomBytes(5).toString("hex"); G.ups.set(id, { meta: JSON.parse(body), parts: [] }); return json(200, {}, { Location: `http://127.0.0.1:18990/session/${id}` }); }
  if (p === "/drive/v3/files" && q.method === "POST") { const id = "dir" + G.files.size; G.files.set(id, { id, ...JSON.parse(body) }); return json(200, { id }); }
  if (p === "/drive/v3/files") return json(200, { files: [...G.files.values()].filter((f) => f.appProperties).map((f) => ({ id: f.id, size: String(f.data.length), createdTime: "2026-12-01T01:02:03.000Z", appProperties: f.appProperties })) });
  const f = G.files.get(p.split("/").pop()); if (!f) return json(404, { error: { message: "File not found" } });
  if (q.method === "DELETE") { G.files.delete(f.id); s.writeHead(204); return s.end(); } if (u.searchParams.get("alt") === "media") { s.writeHead(200, { "Content-Length": f.data.length }); return s.end(f.data); } json(200, { id: f.id, trashed: false });
}); });
await new Promise((ok) => mock.listen(18990, "127.0.0.1", ok));
check("only the administrator connects Google Drive", (await store("POST", "/cloud/connect", { client_id: "good", client_secret: "s" })).status === 403);
r = await admin("POST", "/cloud/connect", { client_id: "bad", client_secret: "s" }); check("a wrong client is explained", r.status === 400 && r.error.includes("OAuth client was not found"), r);
r = await admin("POST", "/cloud/connect", { client_id: "good", client_secret: "s" }); check("Google gives a code to type in", r.code === "ABCD-EFGH", r);
check("the connection completes by itself", await until(async () => (await admin("GET", "/cloud")).connected, 20));
await save(anna, "keep.txt", "before"); writeFileSync(`${DATA}/homes/anna/big.bin`, randomBytes(20 << 20)); if (process.platform !== "win32") { const o = statSync(`${DATA}/homes/anna`); chownSync(`${DATA}/homes/anna/big.bin`, o.uid, o.gid); } G.hiccup = 2;
await anna("POST", "/backups", {}); const copy = await until(async () => (await anna("GET", "/cloud/backups")).list.find((b) => b.status !== "uploading"), 60);
check("a backup is copied to Drive in pieces, over a bad connection", copy?.status === "ready" && G.chunks >= 3, [copy, G.chunks]);
const stored = [...G.files.values()].find((f) => f.data); check("Google sees only encrypted data", stored.data.subarray(0, 8).toString() === "SORABAK1" && !stored.data.includes("keep.txt") && stored.data.indexOf("PK\x03\x04") !== 15);
check("other customers do not see it", (await carl("GET", "/cloud/backups")).list.length === 0 && (await carl("POST", `/cloud/backups/${copy.id}/restore`)).status === 404);
check("the recovery key needs the password", (await admin("POST", "/cloud/key", { current: "wrong" })).status === 400); const key = (await admin("POST", "/cloud/key", { current: PASS })).key; check("recovery key", key?.length === 43);
await save(anna, "keep.txt", "after"); await anna("POST", `/cloud/backups/${copy.id}/restore`); const job = await until(async () => { const j = (await anna("GET", "/cloud/backups")).list.find((b) => b.id === copy.id).job; return j && j.state !== "running" && j; }); check("restore from Drive", job?.state === "done" && (await anna("GET", "/files/read?path=keep.txt")).text === "before", job);
writeFileSync(`${DATA}/copy.sora`, stored.data); writeFileSync(`${DATA}/key.txt`, key);
check("a broken time is refused", (await admin("PUT", "/cloud", { on: true, keep: 1, backup_at: "25:99" })).status === 400);
{ const soon = new Date(Date.now() + 60000), at = `${String(soon.getHours()).padStart(2, "0")}:${String(soon.getMinutes()).padStart(2, "0")}`; await admin("PUT", "/cloud", { on: true, keep: 1, backup_at: at });
  const done = await until(async () => { const l = (await anna("GET", "/cloud/backups")).list; return l.length === 1 && l[0].status === "ready" && l[0].id !== copy.id && l; }, 130); check("the automatic backup runs, and old copies go", !!done && (await admin("GET", "/backups")).some((b) => b.note === "Automatic" && b.owner === "carl"), await anna("GET", "/cloud/backups")); await admin("PUT", "/cloud", { on: true, keep: 1, backup_at: "" }); }

// ---------- Schedules of automatic backups ----------
{ const plan = { every: "day", at: "03:00", day: 1, keep: 2 }, look = async (c) => c("GET", "/backups/schedule");
  check("an account sets its own backup schedule", (await anna("PUT", "/backups/schedule", plan)).ok);
  const a = (await look(anna)).accounts; check("the next backup is at that time", a.length === 1 && a[0].next > Date.now() / 1000 && a[0].next < Date.now() / 1000 + 86460 && a[0].keep === 2, a);
  check("schedules of other accounts are hidden", (await look(carl)).accounts.length === 0 && (await look(admin)).accounts.length === 1);
  check("nobody sets a schedule for another account", (await carl("PUT", "/backups/schedule", { ...plan, user_id: aid })).status >= 400 && (await carl("PUT", "/backups/schedule", { ...plan, all: true })).status === 403);
  check("wrong schedules are refused", (await anna("PUT", "/backups/schedule", { ...plan, at: "9" })).status === 400 && (await anna("PUT", "/backups/schedule", { ...plan, every: "month", day: 31 })).status === 400 && (await anna("PUT", "/backups/schedule", { ...plan, keep: 5000 })).status === 400);
  const before = (await anna("GET", "/backups")).map((b) => b.id), soon = new Date(Date.now() + 60000), at = soon.toTimeString().slice(0, 5);
  await anna("PUT", "/backups/schedule", { ...plan, every: "6h", at });
  const ran = await until(async () => { const l = await anna("GET", "/backups"), n = l.find((b) => !before.includes(b.id)); return n?.status === "ready" && l; }, 130);
  check("the backup runs at the chosen time and only the wanted number is kept", !!ran && ran[0].note === "Automatic" && ran.length <= 2, ran);
  check("the schedule tells how it went", (await until(async () => (await look(anna)).accounts[0].status === "ok", 5)) === true);
  check("a schedule can be turned off", (await anna("PUT", "/backups/schedule", { every: "" })).ok && (await look(anna)).accounts.length === 0);
  check("the administrator sets one for all", (await admin("PUT", "/backups/schedule", { all: true, every: "week", at: "04:30", day: 0, keep: 5 })).ok && (await look(anna)).server?.every === "week"); await admin("PUT", "/backups/schedule", { all: true, every: "" }); check("and turns it off", (await look(anna)).server === null); }

// ---------- File manager ----------
{ const post = (p, b) => anna("POST", "/files/" + p, b), list = async (p) => (await anna("GET", "/files?path=" + encodeURIComponent(p))), names = async (p) => { const l = await list(p); return (l.items || l.list || l).map((f) => f.name); };
  await post("create", { path: "", name: "work", dir: true }); await post("create", { path: "work", name: "in", dir: true }); await save(anna, "work/a.txt", "needle one"); await save(anna, "work/in/b.txt", "second");
  const gone = await post("delete", { path: "work", names: ["a.txt"], trash: true }); check("a deleted file goes to the trash", gone.ok && gone.ids?.length === 1 && !(await names("work")).includes("a.txt"), gone);
  check("the trash is private", (await anna("GET", "/files/trash")).items.length === 1 && (await carl("GET", "/files/trash")).items.length === 0 && (await carl("GET", "/files/trash?user_id=" + aid)).status >= 400);
  check("and it comes back", (await post("restore", { ids: gone.ids })).ok && (await anna("GET", "/files/read?path=work/a.txt")).text === "needle one");
  await post("delete", { path: "work", names: ["a.txt"], trash: true }); await save(anna, "work/a.txt", "newer"); const again = (await anna("GET", "/files/trash")).items; await post("restore", { ids: again.map((i) => i.id) });
  check("a newer file with the same name is kept", (await anna("GET", "/files/read?path=work/a.txt")).text === "newer" && (await names("work")).filter((n) => n.startsWith("a")).length === 2, await names("work"));
  await post("delete", { path: "work", names: ["in"], trash: true }); check("the trash can be emptied", (await post("purge", { all: true })).ok && (await anna("GET", "/files/trash")).items.length === 0);
  check("a trash id cannot lead elsewhere", (await post("purge", { ids: ["../../carl"] })).status >= 400 || (await carl("GET", "/files")).status === 200);
  await post("create", { path: "work", name: "in", dir: true }); await save(anna, "work/in/a.txt", "other");
  await post("copy", { path: "work", names: ["a.txt"], to: "work/in", clash: "keep" }); check("a copy keeps both", (await names("work/in")).length === 2 && (await anna("GET", "/files/read?path=work/in/a.txt")).text === "other", await names("work/in"));
  await post("copy", { path: "work", names: ["a.txt"], to: "work/in", clash: "replace" }); check("or replaces", (await anna("GET", "/files/read?path=work/in/a.txt")).text === "newer");
  const s1 = await anna("GET", "/files/search?path=&q=a.txt"), s2 = await anna("GET", "/files/search?path=work&q=needle&content=1"); check("search finds names and contents", s1.items.length >= 2 && s2.items.length >= 1, [s1, s2]);
  if (process.platform !== "win32") { await post("chmod", { path: "work", names: ["a.txt"], mode: "600" }); check("rights can be changed", (statSync(`${DATA}/homes/anna/work/a.txt`).mode & 0o777) === 0o600); check("special rights are refused", (await post("chmod", { path: "work", names: ["a.txt"], mode: "4755" })).status === 400); }
  const f = await anna("GET", "/files/read?path=work/a.txt"); await sleep(1100); const w = await post("save", { path: "work/a.txt", text: "x1", time: f.time }), old = await post("save", { path: "work/a.txt", text: "x2", time: f.time });
  check("two people do not overwrite each other", w.ok && old.conflict === true && (await anna("GET", "/files/read?path=work/a.txt")).text === "x1", [w, old]); }

// ---------- Start page and database workspace ----------
{ const d = await anna("GET", "/dashboard"), s = await admin("GET", "/dashboard"), l = await admin("GET", "/system/load?range=24h");
  check("the start page shows only the own account", d.status === 200 && !(d.accounts?.length) && s.accounts.length >= 3 && JSON.stringify(d).includes("anna.localhost") && !JSON.stringify(d).includes("carl"), d);
  check("load of the server is for administrators", l.status === 200 && (await anna("GET", "/system/load?range=24h")).status === 403);
  const b = await carl("POST", "/databases", { name: "studio", username: "studio", password: pw() }), run = (sql, params, o) => carl("POST", `/databases/${b.id}/query`, { sql, params, ...o });
  await run("CREATE TABLE `odd \`\`name`(id INT AUTO_INCREMENT PRIMARY KEY, `t` LONGTEXT, n INT NULL, UNIQUE KEY u(n))"); const i = await run("INSERT INTO `odd \`\`name`(t,n) VALUES(?,?)", ["it's ' OR 1=1 -- ไทย", null]);
  check("values travel apart from the SQL", i.status === 200 && (await run("SELECT t,n FROM `odd \`\`name` WHERE t=?", ["it's ' OR 1=1 -- ไทย"])).rows?.[0]?.[1] === null, i);
  await run("UPDATE `odd \`\`name` SET t=? WHERE id=?", ["y".repeat(9000), "1"]); check("long cells are cut, and complete on request", (await run("SELECT t FROM `odd \`\`name`")).rows[0][0].length < 2100 && (await run("SELECT t FROM `odd \`\`name`", undefined, { whole: true })).rows[0][0].length === 9000);
  const t = await carl("GET", `/databases/${b.id}/schema`); check("the structure is complete", t.length === 1 && t[0].columns.length === 3 && t[0].indexes.length === 2 && t[0].columns[0].key === "PRI", t);
  check("databases of others stay closed", (await anna("GET", `/databases/${b.id}/schema`)).status === 404 && (await anna("POST", `/databases/${b.id}/query`, { sql: "SELECT 1" })).status === 404); }

// ---------- Notifications ----------
{ const added = (await anna("GET", "/notes")).items;
  check("adding a website is reported under the bell", added.some((n) => n.title === "Website anna.localhost was added" && n.kind === "good" && n.link === `site/${dom}`), added);
  const r = await store("POST", "/notes/send", { to: "customers", title: "Maintenance tonight", body: "Short break", kind: "warn" });
  check("a reseller sends to own customers only", r.sent >= 1 && (await anna("GET", "/notes")).items[0]?.title === "Maintenance tonight" && (await anna("GET", "/notes")).items[0]?.sender === "store" && !(await carl("GET", "/notes")).items.some((n) => n.title === "Maintenance tonight"), r);
  check("a reseller cannot message everybody", (await store("POST", "/notes/send", { to: "everyone", title: "x" })).status === 400);
  check("or a customer of somebody else", (await store("POST", "/notes/send", { to: "user", user_id: cid, title: "x" })).status >= 400);
  check("customers cannot send", (await anna("POST", "/notes/send", { to: "user", user_id: cid, title: "x" })).status === 403);
  const e = await admin("POST", "/notes/send", { to: "everyone", title: "Hello all" });
  check("an administrator sends to everybody", e.sent >= 3 && (await carl("GET", "/notes")).items.some((n) => n.title === "Hello all"), e);
  check("a link must be a page of the panel", (await admin("POST", "/notes/send", { to: "everyone", title: "x", link: "https://evil.example" })).status === 400);
  const before = (await anna("GET", "/notes")).unread, last = (await anna("GET", "/notes")).items[0];
  check("new ones are unread", before >= 2, before);
  check("only newer ones come when asked", (await anna("GET", `/notes?after=${last.id}`)).items.length === 0);
  await anna("POST", "/notes/read", { all: true }); check("all can be marked read", (await anna("GET", "/notes")).unread === 0);
  check("nobody deletes the notes of others", (await carl("DELETE", `/notes/${last.id}`)).ok && (await anna("GET", "/notes")).items.some((n) => n.id === last.id));
  await anna("DELETE", `/notes/${last.id}`); check("a notification can be deleted", !(await anna("GET", "/notes")).items.some((n) => n.id === last.id));
  const k = await anna("GET", "/notes/push"); check("the panel has a key for device notifications", k.key.length === 87, k);
  check("only push services of browsers are accepted", (await anna("POST", "/notes/push", { endpoint: "https://127.0.0.1/x", keys: { p256dh: "B".repeat(87), auth: "A".repeat(22) } })).status === 400);
  check("a browser can sign up", (await anna("POST", "/notes/push", { endpoint: "https://fcm.googleapis.com/fcm/send/test-" + pw(), keys: { p256dh: "B".repeat(87), auth: "A".repeat(22) } })).ok && (await anna("GET", "/notes/push")).devices === 1);
  check("the sound is remembered", (await anna("PUT", "/me/prefs", { sound: "pop", lang: "en" })).ok && JSON.stringify((await anna("GET", "/me")).prefs).includes("\"sound\":\"pop\"")); }

// ---------- Clean up ----------
const x1 = await store("DELETE", `/users/${aid}`); check("deleting an account ends well", x1.ok && !x1.warning, x1); check("and removes its copies from Drive", await until(async () => ![...G.files.values()].some((f) => f.appProperties?.account === "anna"), 10));
check("Google Drive can be disconnected", (await admin("DELETE", "/cloud")).ok && !(await admin("GET", "/cloud")).connected);
for (const id of [cid, sid]) await admin("DELETE", `/users/${id}`); check("the reseller's address is free again", (await site("panel.store.localhost")).status === 404 && !readdirSync(`${DATA}/brands`).some((f) => f.startsWith(`${sid}.`)));
mock.close();
console.log(`\n${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
