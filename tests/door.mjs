// The ways into an account and what others may do in it: a forgotten password, two-step sign in with a
// QR code, passkeys, helpers, slow queries and the monthly report. Needs the debug build on the server
// itself, python3 with sqlite3, and SORA_TEST_REPORTS=1 so that reports do not wait for a new month.
// node tests/door.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { createHash, createHmac, createSign, generateKeyPairSync, randomBytes } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import http from "node:http";
const [BASE, PASS, DATA] = process.argv.slice(2), PORT = +new URL(BASE).port;
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 900))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 400) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
/** A browser with its own cookies, host name and address. */
function client({ host = `localhost:${PORT}`, ip = "127.0.0.1" } = {}) {
  let cookie = "";
  const call = (method, path, body, extra) => new Promise((ok, no) => {
    const text = body && JSON.stringify(body);
    const q = http.request({ host: "127.0.0.1", port: PORT, localAddress: ip, method, path: "/api" + path, agent: false, headers: { Host: host, "X-Sora": "1", "User-Agent": "Mozilla/5.0 (Windows NT 10.0) Chrome/130 Safari/537", ...(cookie && { Cookie: cookie }), ...(text && { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(text) }), ...extra } }, (r) => {
      let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => { const set = r.headers["set-cookie"]?.[0]; if (set) cookie = set.split(";")[0]; let j = {}; try { j = JSON.parse(b) ?? {}; } catch { /* no JSON */ } Object.defineProperty(j, "status", { value: r.statusCode, configurable: true }); ok(j); });
    }); q.on("error", no); q.end(text);
  });
  return Object.assign(call, { cookie: () => cookie });
}
const sql = (q, ...p) => JSON.parse(execFileSync("python3", ["-c", "import sqlite3,sys,json\nc=sqlite3.connect(sys.argv[1],timeout=20)\nr=c.execute(sys.argv[2],json.loads(sys.argv[3])).fetchall()\nc.commit()\nprint(json.dumps(r))", `${DATA}/panel.db`, q, JSON.stringify(p)], { encoding: "utf8" }));

const admin = client();
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values(await admin("GET", "/setup/jobs")).every((x) => x.state !== "running"), 400); } }
await admin("POST", "/login", { username: "admin", password: PASS });
const pass = "T" + crypto.randomUUID(), tag = Date.now().toString(36).slice(-5), plan = (await admin("GET", "/plans")).find((p) => p.name !== "Reseller").id;
const join = async (name, email) => { const r = await admin("POST", "/users", { username: name, password: pass, role: "user", plan_id: plan, email }); if (!r.id) throw new Error(JSON.stringify(r)); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { api: c, id: r.id, name }; };
const post = await join("drp" + tag, ""), mdom = `${post.name}.localhost`, mid = (await post.api("POST", "/domains", { kind: "domain", name: mdom })).id;
for (const local of ["me", "anna", "panel"]) await post.api("POST", "/mailboxes", { local, domain_id: mid, password: pass, quota_mb: 50 });
const boxes = (await post.api("GET", "/mailboxes")).mailboxes, box = (local) => boxes.find((m) => m.local === local).id;
const inbox = (local) => post.api("GET", `/mailboxes/${box(local)}/messages?folder=inbox`);
/** The newest message of a mailbox whose subject fits. */
const letter = (local, re, s = 15) => until(async () => { const m = (await inbox(local)).messages?.find((x) => re.test(x.subject)); return m && post.api("GET", `/messages/${m.id}?peek=1`); }, s);
const letters = async (local) => (await inbox(local)).total;
const bob = await join("drb" + tag, `me@${mdom}`), eve = await join("dre" + tag, "");

// ---------- A forgotten password, by email ----------
check("the sign-in page offers no email while none can be sent", (await client()("GET", "/brand")).forgot.mail === false && (await client()("POST", "/forgot", { who: bob.name })).status === 400);
await admin("PUT", "/settings", { mail_from: `panel@${mdom}` });
check("and offers it once a sender is set", (await client()("GET", "/brand")).forgot.mail === true);
{ const a = await client()("POST", "/forgot", { who: "nobody" + tag }), b = await client()("POST", "/forgot", { who: bob.name }), c = await client()("POST", "/forgot", { who: eve.name });
  check("the answer says nothing about accounts", a.status === 200 && JSON.stringify(a) === JSON.stringify(b) && JSON.stringify(b) === JSON.stringify(c), [a, b, c]); }
const mail = await letter("me", /new password/i), link = /http:\/\/([^/]+)\/#\/reset\/([A-Za-z0-9]{48})/.exec(mail?.text || "") || [];
check("the link arrives and leads to this panel", link[1] === `localhost:${PORT}`, mail);
check("the email also comes as a page with a button", /href="http[^"]+#\/reset\//.test(mail?.html || ""), mail && Object.keys(mail));
check("only the trace of the link is kept", !JSON.stringify(sql("SELECT * FROM resets")).includes(link[2]));
{ await client({ host: "evil.example" })("POST", "/forgot", { who: bob.name }); await sleep(1500); let leak = 0; for (const m of (await inbox("me")).messages) if (JSON.stringify(await post.api("GET", `/messages/${m.id}?peek=1`)).includes("evil.example")) leak++;
  check("a made-up host never gets into a link", !leak); }
const fresh = "N" + crypto.randomUUID();
check("the link names its account", (await client()("POST", "/forgot/look", { token: link[2] })).username === bob.name);
check("a short password is refused and the link stays", (await client()("POST", "/forgot/reset", { token: link[2], password: "short" })).status === 400 && (await client()("POST", "/forgot/look", { token: link[2] })).username === bob.name);
check("a new password is saved", (await client()("POST", "/forgot/reset", { token: link[2], password: fresh })).username === bob.name);
check("the link works once, and the others of the account are gone", (await client()("POST", "/forgot/reset", { token: link[2], password: fresh })).status === 400 && sql("SELECT COUNT(*) FROM resets WHERE user_id=?", bob.id)[0][0] === 0);
check("all devices are signed out", (await bob.api("GET", "/me")).status === 401);
check("the old password is gone and the new one works", (await client()("POST", "/login", { username: bob.name, password: pass })).status === 401 && (await bob.api("POST", "/login", { username: bob.name, password: fresh })).ok);
check("an email tells about the change", !!(await letter("me", /password was changed/i)));
{ const shop = await admin("POST", "/users", { username: "drs" + tag, password: pass, role: "reseller", plan_id: (await admin("GET", "/plans")).find((p) => p.name === "Reseller").id }), z = client(); await z("POST", "/login", { username: "drs" + tag, password: pass }); await z("PUT", "/branding", { name: "Blue Hosting" });
  const own = await z("POST", "/users", { username: "drc" + tag, password: pass, role: "user", plan_id: (await z("POST", "/plans", { name: "Shop" + tag, disk_mb: 100, bandwidth_mb: 100, max_domains: 1, max_subdomains: 1, max_databases: 1, max_mailboxes: 1, max_ftp: 1, max_cron: 1, max_users: 0 })).id, email: `panel@${mdom}` }); await client({ ip: "127.0.0.77" })("POST", "/forgot", { who: "drc" + tag });
  const m = await letter("panel", /new password/i); check("customers of a reseller get letters in the reseller's name", JSON.stringify(m?.from || "").includes("Blue Hosting"), [own, m]); await admin("DELETE", `/users/${own.id}`); await admin("DELETE", `/users/${shop.id}`); }
{ sql("INSERT INTO resets VALUES(?,?,?)", createHash("sha256").update("x".repeat(48)).digest("hex"), bob.id, 5); check("an old link has expired", (await client()("POST", "/forgot/look", { token: "x".repeat(48) })).status === 400); }
{ const before = await letters("me"), z = client({ ip: "127.0.0.31" }); for (let i = 0; i < 6; i++) await client({ ip: `127.0.${i}.40` })("POST", "/forgot", { who: bob.name }); await sleep(2500); check("nobody can flood a mailbox with links", (await letters("me")) - before <= 3, (await letters("me")) - before);
  let last; for (let i = 0; i < 10; i++) last = await z("POST", "/forgot", { who: "x" + i }); check("asking again and again is stopped", last.status === 429, last);
  let g; const y = client({ ip: "127.0.32.32" }); for (let i = 0; i < 10; i++) g = await y("POST", "/forgot/look", { token: "y".repeat(48) }); check("guessing links is stopped", g.status === 429, g); }
await admin("PUT", `/users/${bob.id}`, { status: "suspended" });
{ sql("DELETE FROM resets"); await client({ ip: "127.0.33.33" })("POST", "/forgot", { who: bob.name }); await sleep(800); check("a suspended account gets no link", sql("SELECT COUNT(*) FROM resets")[0][0] === 0); }
await admin("PUT", `/users/${bob.id}`, { status: "active" }); await bob.api("POST", "/login", { username: bob.name, password: fresh });

// ---------- The address ----------
check("the email address changes only with the password", (await bob.api("PUT", "/me", { name: "Bob", email: "x@example.com" })).status === 400 && (await bob.api("PUT", "/me", { name: "Bob", email: `me@${mdom}` })).ok);
check("with the password it does, and back", (await bob.api("PUT", "/me", { name: "Bob", email: "x@example.com", current: fresh })).ok && (await bob.api("PUT", "/me", { name: "Bob", email: `me@${mdom}`, current: fresh })).ok && !!(await letter("me", /email address .* was changed/i)));

// ---------- Two-step sign in ----------
const B32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const otp = (s, shift = 0) => { const bits = [...s].map((c) => B32.indexOf(c).toString(2).padStart(5, "0")).join(""), key = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2))), m = Buffer.alloc(8); m.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000) + shift)); const d = createHmac("sha1", key).update(m).digest(), o = d[19] & 15; return String((d.readUInt32BE(o) & 0x7fffffff) % 1e6).padStart(6, "0"); };
check("turning it on asks for the password", (await bob.api("POST", "/me/totp", { action: "setup" })).status === 400);
const two = await bob.api("POST", "/me/totp", { action: "setup", current: fresh });
check("a QR code and the key as text", two.qr?.[0] >= 21 && /^M\d+ \d+h\d+v1h-\d+z/.test(two.qr[1]) && two.uri.startsWith("otpauth://totp/") && two.uri.includes(two.secret) && !/ /.test(two.uri), two.qr?.[0]);
{ // Draw the picture and read the three corner marks back.
  const [n, d] = two.qr, g = Array.from({ length: n }, () => Array(n).fill(0)); for (const m of d.matchAll(/M(\d+) (\d+)h(\d+)/g)) for (let i = 0; i < +m[3]; i++) g[+m[2]][+m[1] + i] = 1;
  const mark = (x, y) => [0, 6].every((k) => [...Array(7).keys()].every((i) => g[y + k][x + i] && g[y + i][x + k])) && g[y + 3][x + 3] && !g[y + 1][x + 1]; check("the picture is a QR code", mark(0, 0) && mark(n - 7, 0) && mark(0, n - 7)); }
check("a wrong code does not turn it on", (await bob.api("POST", "/me/totp", { action: "enable", code: "000000" })).status === 400);
check("the right one does", (await bob.api("POST", "/me/totp", { action: "enable", code: otp(two.secret, -1) })).ok);
check("signing in asks for the code", (await client()("POST", "/login", { username: bob.name, password: fresh })).need_code);

// ---------- A forgotten password, with the code ----------
const third = "Q" + crypto.randomUUID(), ask = (n, b) => client({ ip: `127.1.${n}.1` })("POST", "/forgot/code", b);
{ const a = await ask(50, { username: "nobody" + tag, code: "123456", password: third }), b = await ask(51, { username: eve.name, code: "123456", password: third }), c = await ask(52, { username: bob.name, code: "000000", password: third });
  check("a wrong code, no code and no account answer the same", a.status === 401 && a.error === b.error && b.error === c.error, [a, b, c]); }
{ const c = client(), r = await c("POST", "/forgot/code", { username: bob.name, code: otp(two.secret), password: third }); check("the right code opens the account with a new password", r.ok && (await c("GET", "/me")).user?.username === bob.name && (await bob.api("GET", "/me")).status === 401, r);
  const again = await client()("POST", "/forgot/code", { username: bob.name, code: otp(two.secret), password: "Z" + third }); check("the same code does not work twice", again.status === 401);
  bob.api = c; }
{ for (let i = 0; i < 4; i++) await ask(60 + i, { username: bob.name, code: "00000" + i, password: third }); sql("UPDATE users SET totp_last=0 WHERE id=?", bob.id);
  const r = await ask(70, { username: bob.name, code: otp(two.secret), password: third }); check("after five wrong codes the way is closed, from everywhere", r.status === 401, r);
  check("the owner hears about it", !!(await letter("me", /tried to change/i)));
  sql("DELETE FROM logins WHERE why='reset'"); }
await admin("PUT", "/settings", { reset_code: "0" }); check("an administrator can close this way", (await ask(71, { username: bob.name, code: otp(two.secret), password: third })).status === 400 && (await client()("GET", "/brand")).forgot.code === false); await admin("PUT", "/settings", { reset_code: "1" });
await bob.api("POST", "/me/totp", { action: "disable", current: third });

// ---------- Passkeys ----------
const b64 = (b) => Buffer.from(b).toString("base64url"), sha = (x) => createHash("sha256").update(x).digest();
const device = () => { const k = generateKeyPairSync("ec", { namedCurve: "P-256" }), j = k.publicKey.export({ format: "jwk" }); return { ...k, id: randomBytes(20), x: Buffer.from(j.x, "base64url"), y: Buffer.from(j.y, "base64url"), n: 0 }; };
const said = (type, challenge, origin = `http://localhost:${PORT}`) => Buffer.from(JSON.stringify({ type, challenge, origin, crossOrigin: false }));
const seen = (rp, flags, n) => { const b = Buffer.alloc(4); b.writeUInt32BE(n); return Buffer.concat([sha(rp), Buffer.from([flags]), b]); };
const born = (d) => { const a = Buffer.concat([seen("localhost", 0x45, d.n), Buffer.alloc(16), Buffer.from([0, d.id.length]), d.id, Buffer.from([0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32]), d.x, Buffer.from([0x22, 0x58, 32]), d.y]); return Buffer.concat([Buffer.from([0xa3, 0x63]), Buffer.from("fmt"), Buffer.from([0x64]), Buffer.from("none"), Buffer.from([0x67]), Buffer.from("attStmt"), Buffer.from([0xa0, 0x68]), Buffer.from("authData"), Buffer.from([0x58, a.length]), a]); };
const enter = async (d, c = client(), o = {}) => { const q = await c("POST", "/passkey"), cl = said("webauthn.get", o.challenge || q.challenge, o.origin), au = seen(o.rp || "localhost", o.flags ?? 5, o.n ?? ++d.n), sig = createSign("sha256").update(Buffer.concat([au, sha(cl)])).sign((o.by || d).privateKey), b = { id: b64(d.id), client: b64(cl), auth: b64(au), sig: b64(sig) }, r = await c("POST", "/passkey/enter", b); r.sent = b; return r; };
const key = device();
check("a passkey asks for the password first", (await bob.api("POST", "/me/passkeys/begin", { current: "nope" })).status === 400);
check("a bare IP address has no passkeys", (await client({ host: `127.0.0.1:${PORT}` })("POST", "/passkey")).status === 400);
{ const q = await bob.api("POST", "/me/passkeys/begin", { current: third }), made = (d, name) => ({ name, client: b64(said("webauthn.create", q.challenge)), attestation: b64(born(d)) }), r = await eve.api("POST", "/me/passkeys", made(key, "x")); check("the question belongs to one session", r.status === 400, r);
  const s = await bob.api("POST", "/me/passkeys", made(key, "Phone")); check("a passkey is added", s.ok, s);
  check("the same question does not count twice", (await bob.api("POST", "/me/passkeys", made(device(), "Two"))).status === 400); }
check("it is listed", (await bob.api("GET", "/me/passkeys")).length === 1 && (await bob.api("GET", "/me")).passkeys === 1);
{ const c = client(), r = await enter(key, c); check("signing in without a password", r.ok && (await c("GET", "/me")).user?.username === bob.name, r); const again = await client()("POST", "/passkey/enter", r.sent); check("a recorded answer does not open the door again", again.status === 401);
  check("the history knows how", (await c("GET", "/me/logins")).some((l) => l.ok && l.why === "passkey")); }
let no = 0;
for (const [n, o] of [["another page", { origin: "http://evil.localhost" }], ["another name", { rp: "evil.example" }], ["nobody present", { flags: 0 }], ["nobody checked", { flags: 1 }], ["somebody else's key", { by: device() }], ["a made-up question", { challenge: b64(randomBytes(56)) }], ["a counter that goes back", { n: 1 }]]) { const r = await enter(key, client({ ip: `127.2.${++no}.1` }), o); check(`refused: ${n}`, r.status === 401, r); }
check("an unknown passkey", (await enter(device())).status === 401);
await admin("PUT", `/users/${bob.id}`, { status: "suspended" }); check("no passkey opens a suspended account", (await enter(key)).status === 403); await admin("PUT", `/users/${bob.id}`, { status: "active" });
await bob.api("POST", "/login", { username: bob.name, password: third });
{ const k = (await bob.api("GET", "/me/passkeys"))[0]; check("nobody removes the passkey of somebody else", (await eve.api("DELETE", `/me/passkeys/${k.id}`)).status === 404 && (await eve.api("PUT", `/me/passkeys/${k.id}`, { name: "x" })).status === 404);
  check("renamed and removed", (await bob.api("PUT", `/me/passkeys/${k.id}`, { name: "My phone" })).ok && (await bob.api("GET", "/me/passkeys"))[0].name === "My phone" && (await bob.api("DELETE", `/me/passkeys/${k.id}`)).ok && (await enter(key)).status === 401); }

// ---------- Helpers ----------
const own = async (n) => { const name = `${n}${bob.name}.localhost`, r = await bob.api("POST", "/domains", { kind: "domain", name }); return { ...r, id: r.id, name }; };
const base = async (n) => bob.api("POST", "/databases", { name: n, username: n, password: pass });
const one = await own("one"), other = await own("other"), db1 = await base("shop"), db2 = await base("private");
check("there is something to share", one.id && other.id && db1.id && db2.id, [one, other, db1, db2]);
const anna = `anna@${mdom}`, give = { sites: [one.id], rights: ["files", "databases"], dbs: [db1.id] };
check("only own things can be given away", (await bob.api("POST", "/helpers", { email: anna, ...give, sites: [mid] })).status === 404 && (await eve.api("POST", "/helpers", { email: anna, ...give })).status === 404 && (await bob.api("POST", "/helpers", { email: anna, sites: [one.id], rights: ["admin"] })).status === 400);
check("nothing is left behind by a refused one", (await bob.api("GET", "/helpers")).helpers.length === 0);
{ await bob.api("PUT", "/me", { name: "Bob", email: `bob@${one.name}`, current: third }); const r = await bob.api("POST", "/helpers", { email: anna, sites: [one.id], rights: ["email"] }); check("nobody gets the mailbox that resets the owner's password", r.status === 400 && /reset your password/.test(r.error), r); await bob.api("PUT", "/me", { name: "Bob", email: `me@${mdom}`, current: third }); }
const inv = await bob.api("POST", "/helpers", { email: anna, ...give }), tok = inv.link?.split("/invite/")[1];
check("an invitation with a link", /^[A-Za-z0-9]{48}$/.test(tok) && inv.mailed, inv);
check("it also comes by email", (await letter("anna", /asks you to help/))?.text.includes(tok));
check("not twice for one person", (await bob.api("POST", "/helpers", { email: anna, ...give })).status === 400);
{ const l = await client()("POST", "/invite/look", { token: tok }); check("the invitation says what it is about", l.owner === bob.name && l.sites[0] === one.name && l.rights.join() === "files,databases" && !JSON.stringify(l).includes(`me@${mdom}`), l); }
check("the owner cannot accept it", (await bob.api("POST", "/invite/accept", { token: tok })).status === 400);
const ann = { name: "dra" + tag, api: client() };
check("a taken name is refused", (await client()("POST", "/invite/join", { token: tok, username: eve.name, name: "", password: pass })).status === 400);
{ const r = await ann.api("POST", "/invite/join", { token: tok, username: ann.name, name: "Anna", password: pass }); check("a new person joins with an account of their own", r.ok, r); check("the invitation is used up", (await client()("POST", "/invite/join", { token: tok, username: "drz" + tag, name: "", password: pass })).status === 404); }
check("a helper has no folder on the server", !existsSync(`${DATA}/homes/${ann.name}`) && (await ann.api("GET", "/me")).user.helper === 1);
{ const no = []; for (const p of ["/domains", "/files", "/databases", "/dashboard", "/me/tokens", "/helpers", "/backups", "/apps"]) if ((await ann.api("GET", p)).status !== 403) no.push(p); check("the account itself has nothing else", !no.length, no); }
check("nor can it get anything", (await ann.api("POST", "/domains", { kind: "domain", name: "x.localhost" })).status === 403 && (await ann.api("POST", "/me/tokens", { name: "x" })).status === 403);
const hid = (await ann.api("GET", "/help"))[0]?.id;
check("a website that was not shared stays closed", (await ann.api("POST", `/help/${hid}/open`, { site: other.id })).status === 404 && (await eve.api("POST", `/help/${hid}/open`, { site: one.id })).status === 404);
check("the shared one opens", (await ann.api("POST", `/help/${hid}/open`, { site: one.id })).ok);
{ const m = await ann.api("GET", "/me"); check("the panel knows whose it is and hides the owner", m.help?.site === one.id && m.acting_for === ann.name && m.user.role === "user" && !m.user.email && !JSON.stringify(m).includes(`me@${mdom}`), m.help); }
{ const l = await ann.api("GET", "/domains"); check("only this website is there", l.length === 1 && l[0].id === one.id, l.map?.((x) => x.name)); }
const homes = `${DATA}/homes/${bob.name}`, write = async (dir, name, text) => { await bob.api("POST", "/files/create", { path: dir, name }); return bob.api("POST", "/files/save", { path: `${dir}/${name}`.replace(/^\//, ""), text }); };
await write("", "secret.txt", "BOBSECRET"); await write(`domains/${other.name}/public_html`, "x.txt", "OTHERSECRET");
{ await ann.api("POST", "/files/create", { path: "public_html", name: "hello.txt" }); const l = await ann.api("GET", "/files"), s = await ann.api("POST", "/files/save", { path: "public_html/hello.txt", text: "from anna" }); check("files start at the website", l.items?.some((i) => i.name === "public_html") && !JSON.stringify(l).includes("secret") && s.ok, [l, s]);
  check("the owner sees the file", (await bob.api("GET", `/files/read?path=${encodeURIComponent(`domains/${one.name}/public_html/hello.txt`)}`)).text === "from anna");
  check("the owner's own files are there", (await bob.api("GET", "/files/read?path=secret.txt")).text === "BOBSECRET");
  const out = []; for (const p of ["../../secret.txt", `../../../${bob.name}/secret.txt`, `../${other.name}/public_html/x.txt`, "/secret.txt", `domains/${other.name}/public_html/x.txt`]) { const r = await ann.api("GET", `/files/read?path=${encodeURIComponent(p)}`); if (r.status < 400) out.push(p); } check("no path leads out of it", !out.length, out);
  execFileSync("ln", ["-sfn", `${homes}/secret.txt`, `${homes}/domains/${one.name}/public_html/way.txt`]); const w = await ann.api("GET", "/files/read?path=public_html/way.txt"); check("nor does a link", !JSON.stringify(w).includes("BOBSECRET"), w);
  const f = await ann.api("GET", `/files?user_id=${eve.id}`); check("other accounts' files stay theirs", (f.status >= 400 || f.items?.some((i) => i.name === "public_html")) && (await ann.api("GET", "/files/download?path=../../secret.txt")).status >= 400, f); }
{ const l = (await ann.api("GET", "/databases")).databases; check("only the chosen database", l?.length === 1 && l[0].id === db1.id, l); const q = await ann.api("POST", `/databases/${db1.id}/query`, { sql: "SHOW DATABASES" }); check("SQL works there and sees no other", q.rows?.length && !JSON.stringify(q.rows).includes("private"), q); check("the other one is closed", (await ann.api("POST", `/databases/${db2.id}/query`, { sql: "SELECT 1" })).status === 403); }
{ const no = [], list = [["GET", `/domains/${other.id}`], ["PUT", `/domains/${one.id}`, { php_version: "" }], ["DELETE", `/domains/${one.id}`], ["DELETE", `/databases/${db1.id}`], ["POST", `/databases/${db1.id}/users`, { username: "x", password: pass }], ["GET", "/mailboxes"], ["GET", `/domains/${one.id}/dns`], ["POST", `/domains/${one.id}/ssl`, {}], ["GET", "/backups"], ["POST", "/backups", {}], ["GET", "/ftp"], ["GET", "/cron"], ["POST", "/cron", {}], ["GET", "/apps"], ["POST", "/commands", {}], ["GET", "/me/tokens"], ["POST", "/me/tokens", { name: "x" }], ["POST", "/me/password", { current: third, password: pass }], ["PUT", "/me", { name: "x", email: "x@y.zz" }], ["GET", "/me/passkeys"], ["GET", "/me/sessions"], ["DELETE", "/me/sessions"], ["GET", "/helpers"], ["POST", "/helpers", { email: "z@z.zz", ...give }], ["GET", "/ai"], ["GET", "/search?q=a"], ["GET", "/notes"], ["GET", "/reports"], ["GET", "/dashboard"], ["GET", "/tickets"], ["GET", "/help"], ["POST", `/domains/${one.id}/wordpress`, {}], ["GET", "/incidents"], ["GET", "/audit"], ["POST", "/login-as/1"]];
  for (const [m, p, b] of list) { const r = await ann.api(m, p, b); if (r.status !== 403 && r.status !== 404) no.push([m, p, r.status]); } check("everything else is closed", !no.length, no); }
check("the owner finds in the log what was done", (await bob.api("GET", "/helpers")).done.some((d) => d.action === "files.save" && d.actor === `${ann.name} as ${bob.name}`));
{ const r = await bob.api("PUT", `/helpers/${hid}`, { sites: [one.id], rights: ["settings", "email", "dns"] }); check("the owner changes the rights", r.ok, r); check("and whoever is inside has to come back in", (await ann.api("GET", "/me")).status === 401); }
await ann.api("POST", "/login", { username: ann.name, password: pass }); await ann.api("POST", `/help/${hid}/open`, { site: one.id });
check("the new rights count", (await ann.api("GET", "/files")).status === 403 && (await ann.api("GET", "/databases")).status === 403 && (await ann.api("GET", `/domains/${one.id}/dns`)).records?.length > 0 && Array.isArray((await ann.api("GET", "/mailboxes")).mailboxes));
check("settings may be changed, the folder may not", (await ann.api("PUT", `/domains/${one.id}`, { mode: "static" })).ok && (await ann.api("PUT", `/domains/${one.id}`, { docroot: `domains/${other.name}/public_html` })).status >= 400);
{ const m = await ann.api("POST", "/mailboxes", { local: "shop", domain_id: one.id, password: pass, quota_mb: 20 }), n = await ann.api("POST", "/mailboxes", { local: "shop", domain_id: other.id, password: pass, quota_mb: 20 }); check("mailboxes only at this domain", m.status === 200 && n.status >= 400, [m, n]); }
check("the owner cannot move to an address the helper looks after", (await bob.api("PUT", "/me", { name: "Bob", email: `shop@${one.name}`, current: third })).status === 400);
check("back to the own account", (await ann.api("POST", "/login-back")).ok && (await ann.api("GET", "/me")).user.username === ann.name);
{ await ann.api("POST", `/help/${hid}/open`, { site: one.id }); const r = await bob.api("DELETE", `/helpers/${hid}`); check("taken back, and out at once", r.ok && (await ann.api("GET", `/domains/${one.id}`)).status === 401); await ann.api("POST", "/login", { username: ann.name, password: pass }); check("nothing is left", (await ann.api("GET", "/help")).length === 0); }
{ const i = await bob.api("POST", "/helpers", { email: "eve@example.com", ...give }), old = i.link?.split("/invite/")[1], n = await bob.api("POST", `/helpers/${i.id}/link`); check("a new link ends the old one", (await eve.api("POST", "/invite/accept", { token: old })).status === 404 && (await eve.api("POST", "/invite/accept", { token: n.link?.split("/invite/")[1] })).ok, [i, n]);
  check("an account that is already there keeps its own things", (await eve.api("GET", "/help")).length === 1 && (await eve.api("GET", "/domains")).status === 200 && (await eve.api("GET", "/me")).shared === 1);
  await admin("PUT", `/users/${bob.id}`, { status: "suspended" }); check("a suspended owner closes the door", (await eve.api("POST", `/help/${i.id}/open`, { site: one.id })).status === 403); await admin("PUT", `/users/${bob.id}`, { status: "active" }); await bob.api("POST", "/login", { username: bob.name, password: third });
  check("helpers can stop by themselves", (await eve.api("DELETE", `/help/${i.id}`)).ok && (await bob.api("GET", "/helpers")).helpers.length === 0); }
{ const key = (await admin("POST", "/me/tokens", { name: "x" })).token, r = await client()("POST", "/helpers", { email: "q@example.com", ...give }, { Authorization: "Bearer " + key }); check("an API token cannot invite anybody", key && r.status === 403, r); }
{ const r = await admin("PUT", `/users/${(await admin("GET", "/users")).find((u) => u.username === ann.name).id}`, { plan_id: plan }); check("with a plan a helper gets hosting of their own", r.ok && existsSync(`${DATA}/homes/${ann.name}`) && Array.isArray(await ann.api("GET", "/domains")), r); }

// ---------- Slow queries ----------
const run = async (text) => { const r = await bob.api("POST", `/databases/${db1.id}/query`, { sql: text }); if (r.status !== 200) console.log("SQL", r); return r; };
await run("CREATE TABLE orders (id INT AUTO_INCREMENT PRIMARY KEY, user_id INT NOT NULL, status VARCHAR(20) NOT NULL, created_at DATETIME NOT NULL, note TEXT)");
const digits = (a) => `(SELECT 0 ${a} UNION ALL ${[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `SELECT ${n}`).join(" UNION ALL ")})`;
await run(`INSERT INTO orders (user_id,status,created_at,note) SELECT n % 900, IF(n % 7, 'done', 'new'), NOW() - INTERVAL n MINUTE, REPEAT('x', 60) FROM (SELECT a.x + 10 * b.x + 100 * c.x + 1000 * d.x AS n FROM ${digits("x")} a, ${digits("x")} b, ${digits("x")} c, ${digits("x")} d) t`);
for (const n of [7, 14]) await run(`SELECT *, SLEEP(0.3) FROM orders WHERE user_id = ${n} AND status = 'new' ORDER BY created_at DESC`);
await run("SELECT COUNT(*), SLEEP(0.7) FROM orders WHERE note LIKE '%y%'");
const list = await until(async () => { const s = await bob.api("GET", `/databases/${db1.id}/slow`); return s.queries?.length >= 2 && s; }, 100, 2000);
const bad = list?.queries.find((x) => /user_id/.test(x.sql));
check("slow queries are found and put together by their shape", bad?.n === 2 && /user_id = \?/.test(bad.sql) && !/'new'/.test(bad.sql), list);
check("the reason and the index that helps", bad?.index[0]?.columns.map((c) => c[0]).join() === "user_id,status,created_at" && bad.tips.some((x) => /whole table orders/.test(x)), bad);
check("a search from the middle of a word is named", list?.queries.some((x) => x.tips.some((y) => /starts with %/.test(y))), list?.queries);
check("values are not stored in the open", !JSON.stringify(sql("SELECT sql,sample FROM slow_queries")).includes("'new'"));
check("nobody else sees them", (await eve.api("GET", `/databases/${db1.id}/slow`)).status === 404 && (await eve.api("POST", `/databases/${db1.id}/index`, bad?.index[0])).status === 404);
check("an index needs real names", (await bob.api("POST", `/databases/${db1.id}/index`, { table: "orders", columns: [["id`) ; DROP TABLE orders; -- ", 0]] })).status === 400 && (await bob.api("POST", `/databases/${db1.id}/index`, { table: "nope", columns: [["id", 0]] })).status === 400);
{ const r = await bob.api("POST", `/databases/${db1.id}/index`, bad?.index[0]); check("one click adds it", /ADD INDEX/.test(r.sql) && !r.running, r); const s = await bob.api("GET", `/databases/${db1.id}/schema`); check("the table has it", s.find?.((t) => t.name === "orders")?.indexes.some((i) => i.columns === "user_id, status, created_at"), s); check("once is enough", (await bob.api("POST", `/databases/${db1.id}/index`, bad?.index[0])).status === 400); check("the old times are forgotten", !(await bob.api("GET", `/databases/${db1.id}/slow`)).queries.some((x) => /user_id/.test(x.sql))); }
check("the list can be emptied", (await bob.api("DELETE", `/databases/${db1.id}/slow`)).ok && (await bob.api("GET", `/databases/${db1.id}/slow`)).queries.length === 0);

// ---------- The monthly report ----------
const now = new Date(), last = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - 1, 15)), month = last.toISOString().slice(0, 7), at = last / 1000;
sql("INSERT INTO traffic(domain_id,day,hits,bytes,visitors) VALUES(?,?,?,?,?)", one.id, `${month}-15`, 4200, 5e7, 310);
sql("INSERT INTO incidents(user_id,domain_id,ip,kind,what,done,n,first,at) VALUES(?,?,?,?,?,?,?,?,?)", bob.id, one.id, "203.0.113.9", "request", "SQL injection", "stopped", 17, at, at);
const rep = await bob.api("GET", `/reports/${month}`);
check("the report adds up", rep.total?.visitors === 310 && rep.total.hits === 4200 && rep.attacks.n === 17 && rep.sites[0].name === one.name, rep);
check("only real months", (await bob.api("GET", "/reports/2999-01")).status === 404 && (await bob.api("GET", `/reports/${encodeURIComponent("2026-01' OR 1=1")}`)).status === 404);
check("everybody sees their own", (await eve.api("GET", `/reports/${month}`)).total.hits === 0);
{ const r = await bob.api("POST", `/reports/${month}/send`), m = await letter("me", /Your websites in/); check("sent on request, with the numbers", r.ok && /310/.test(m?.text) && /17/.test(m?.text) && m.text.includes(one.name) && m.text.includes(`#/report/${month}`), [r, m?.text]); }
await post.api("PUT", "/me", { name: "", email: "", reports: false }); sql("UPDATE users SET created_at='2020-01-01 00:00:00'"); sql("UPDATE domains SET created_at='2020-01-01 00:00:00'");
check("it goes out by itself, once", await until(async () => (await bob.api("GET", "/reports")).sent?.includes(month), 100, 2000) && (await sleep(35000), sql("SELECT COUNT(*) FROM reports WHERE user_id=?", bob.id)[0][0] === 1));
check("not to somebody who does not want it or has no website", sql("SELECT COUNT(*) FROM reports WHERE user_id IN (?,?)", post.id, eve.id)[0][0] === 0, sql("SELECT user_id FROM reports"));
check("there is a note under the bell", JSON.stringify(await bob.api("GET", "/notes")).includes(`report/${month}`));
{ const cfg = (await admin("GET", "/settings")).config, hit = (ua, ip) => new Promise((ok) => { const r = http.request({ host: "127.0.0.1", port: cfg.http_port, localAddress: ip, agent: false, headers: { Host: one.name, "User-Agent": ua } }, (x) => { x.resume(); x.on("end", ok); }); r.on("error", ok); r.end(); });
  const person = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130"; for (const ip of ["127.0.0.2", "127.0.0.2", "127.0.0.3"]) await hit(person, ip); await hit("Mozilla/5.0 (compatible; Googlebot/2.1)", "127.0.0.4"); await hit("curl/8", "127.0.0.5");
  const s = await until(async () => (await bob.api("GET", `/domains/${one.id}/stats`)).find?.((d) => d.hits >= 5), 30); check("visitors are counted once a day, and robots are none", s?.visitors === 2, s); }

// ---------- What people decide about their own account ----------
{ const me = await join("drs" + tag, `anna@${mdom}`), on = (ip) => client({ ip }), from = (ip, more) => on(ip)("POST", "/login", { username: me.name, password: pass, ...more }), set = (b) => me.api("PUT", "/me/safety", b), kept = async () => (await me.api("GET", "/me/safety")).set;
  check("choices about safety need the password", (await set({ one: true })).status === 428 && (await me.api("POST", "/me/sure", { current: "wrong" })).status === 400 && (await set({ one: true })).status === 428);
  check("once, for a while", (await me.api("POST", "/me/sure", { current: pass })).ok && (await set({ tell_staff: true })).ok && (await kept()).tell_staff === true);
  check("an email tells about the change", !!(await letter("anna", /security settings were changed/i)));
  check("nobody locks themselves out", (await set({ nets: "198.51.100.0/24" })).status === 400 && (await set({ nets: "0.0.0.0/0" })).status === 400 && (await set({ nets: "nonsense" })).status === 400 && (await kept()).nets.length === 0);
  check("networks are saved", (await set({ nets: "127.0.0.1\n198.51.100.0/24" })).ok && (await kept()).nets.join() === "127.0.0.1/32,198.51.100.0/24");
  check("the right password from elsewhere is turned away", (await from("127.0.31.1")).status === 403 && (await from("127.0.0.1")).ok);
  check("and its owner hears of it", JSON.stringify(await me.api("GET", "/notes")).includes("Somebody knows your password"));
  check("a stolen session does not work elsewhere", await (async () => { const c = client(); await c("POST", "/login", { username: me.name, password: pass }); const far = client({ ip: "127.0.31.2" }); return (await c("GET", "/me")).user && (await far("GET", "/me", null, { Cookie: c.cookie() })).status === 401; })());
  await set({ nets: "" });
  check("without networks every place is fine", (await from("127.0.31.3")).ok);
  const other = on("127.0.31.4"); await other("POST", "/login", { username: me.name, password: pass }); await set({ one: true });
  check("one device at a time", (await me.api("POST", "/login", { username: me.name, password: pass })).ok && (await other("GET", "/me")).status === 401 && (await me.api("GET", "/me/sessions")).length === 1);
  await me.api("POST", "/me/sure", { current: pass }); await set({ one: false, idle: 15 });
  check("only times from the list", (await set({ idle: 7 })).status === 400);
  const quiet = on("127.0.31.5"); await quiet("POST", "/login", { username: me.name, password: pass }); sql("UPDATE sessions SET seen_at=seen_at-600 WHERE user_id=? AND ip='127.0.31.5'", me.id);
  const seenAt = () => sql("SELECT seen_at FROM sessions WHERE user_id=? AND ip='127.0.31.5'", me.id)[0]?.[0], was = seenAt();
  check("what the page asks by itself does not count", (await quiet("GET", "/me", null, { "X-Sora-Idle": "1" })).user && seenAt() === was);
  sql("UPDATE sessions SET seen_at=seen_at-600 WHERE user_id=? AND ip='127.0.31.5'", me.id);
  check("a forgotten window is signed out", (await quiet("GET", "/me")).status === 401 && seenAt() === undefined);
  const gone = await me.api("POST", "/domains", { kind: "domain", name: `${me.name}.localhost` });
  await set({ ask: true, idle: 0 }); sql("UPDATE sessions SET sure_at=0 WHERE user_id=?", me.id);
  check("important steps ask for the password", (await me.api("DELETE", `/domains/${gone.id}`)).status === 428 && (await me.api("POST", "/helpers", {})).status === 428 && Array.isArray(await me.api("GET", "/domains")));
  await me.api("POST", "/me/sure", { current: pass }); check("and go on afterwards", (await me.api("DELETE", `/domains/${gone.id}`)).ok);
  // Recovery codes
  const s = await me.api("POST", "/me/totp", { action: "setup", current: pass }), e = await me.api("POST", "/me/totp", { action: "enable", code: otp(s.secret, -1) });
  check("two-step sign in comes with ten recovery codes", e.codes?.length === 10 && new Set(e.codes).size === 10 && !JSON.stringify(sql("SELECT codes FROM users WHERE id=?", me.id)).includes(e.codes[0].replace("-", "")), e);
  check("one of them opens the account, once", (await from("127.0.31.6", { code: e.codes[0].toLowerCase() })).ok && (await from("127.0.31.7", { code: e.codes[0] })).status === 401 && (await me.api("GET", "/me/safety")).codes === 9);
  check("not without the password", (await on("127.0.31.8")("POST", "/login", { username: me.name, password: "wrong", code: e.codes[1] })).status === 401 && (await me.api("GET", "/me/safety")).codes === 9);
  const again = await me.api("POST", "/me/codes", { current: pass }); check("new ones end the old ones", again.codes?.length === 10 && (await from("127.0.31.9", { code: e.codes[2] })).status === 401 && (await me.api("POST", "/me/codes", { current: "x" })).status === 400);
  check("each way to a new password can be closed", (await set({ reset_code: false, reset_mail: false })).ok && (sql("UPDATE users SET totp_last=0 WHERE id=?", me.id), (await on("127.0.31.10")("POST", "/forgot/code", { username: me.name, code: otp(s.secret), password: fresh })).status === 401));
  { const n = await letters("anna"); await on("127.0.31.11")("POST", "/forgot", { who: me.name }); await sleep(2500); check("no link is sent then", sql("SELECT COUNT(*) FROM resets WHERE user_id=?", me.id)[0][0] === 0, [n, await letters("anna")]); }
  check("only a passkey needs one that was used", (await set({ only_keys: true })).status === 400);
  sql("INSERT INTO passkeys(user_id,cred,key,rp,name,created_at,used_at) VALUES(?,?,?,?,?,1,1)", me.id, "c" + tag, "00", "localhost", "x");
  check("then the password alone is turned away", (await set({ only_keys: true })).ok && (await from("127.0.31.12", { code: again.codes[0] })).status === 403);
  check("the administrator can open the account again", (await admin("PUT", `/users/${me.id}`, { reset_totp: true })).ok && (await from("127.0.31.13")).ok && sql("SELECT safety,codes FROM users WHERE id=?", me.id)[0].join() === "{},[]");
  const list = await me.api("GET", "/me/activity"); check("everybody sees what happened in their account", list.some((x) => x.action === "codes.new" && x.by === "you") && list.every((x) => !("actor" in x)));
  const t = await me.api("POST", "/me/tokens", { name: "x" }); if (t.token) check("a token cannot change safety", (await client()("PUT", "/me/safety", { one: true }, { Authorization: "Bearer " + t.token })).status === 403); }

// ---------- Settings of the server ----------
{ const put = (b) => admin("PUT", "/settings", b), now = async () => (await admin("GET", "/settings")).settings;
  check("numbers stay within bounds", (await put({ password_min: 4 })).status === 400 && (await put({ session_hours: 100000 })).status === 400 && (await put({ php_memory: "x" })).status === 400 && `${(await now()).password_min}` === "10");
  check("a longer shortest password counts at once", (await put({ password_min: 16 })).ok && (await eve.api("POST", "/me/password", { current: pass, password: "Short1234567" })).status === 400); await put({ password_min: 10 });
  check("turned off helpers", (await put({ helpers_on: "0" })).ok && [400, 403].includes((await bob.api("POST", "/helpers", { email: "z@example.com", sites: [one.id], rights: ["files"], dbs: [] })).status)); await put({ helpers_on: "1" });
  check("turned off tickets", (await put({ tickets_on: "0" })).ok && [400, 403].includes((await bob.api("POST", "/tickets", { subject: "a", text: "b", priority: "low" })).status)); await put({ tickets_on: "1" });
  check("turned off passkeys", (await put({ passkeys_on: "0" })).ok && (await client()("POST", "/passkey")).status === 400); await put({ passkeys_on: "1" });
  check("two-step sign in for everybody", (await put({ need_2fa: "all" })).ok && (await eve.api("GET", "/domains")).status === 403 && (await eve.api("GET", "/me")).need_code === true); 
  check("who must use it can still set it up", !!(await eve.api("POST", "/me/totp", { action: "setup", current: pass })).secret);
  check("the administrator too", (await admin("GET", "/users")).status === 403); sql("DELETE FROM settings WHERE key='need_2fa'");
  check("and back", Array.isArray(await eve.api("GET", "/domains")));
  check("customers cannot change settings", (await eve.api("PUT", "/settings", { password_min: 12 })).status === 403); }

for (const u of [bob, eve, post]) for (const d of (await u.api("GET", "/databases")).databases || []) await u.api("DELETE", `/databases/${d.id}`);
for (const u of (await admin("GET", "/users")).filter((x) => x.username.endsWith(tag))) await admin("DELETE", `/users/${u.id}`);
console.log(`${good} passed, ${badN} failed`);
process.exit(badN ? 1 : 0);
