// SQL backups, the import of .zip files and the connections of an AI (MCP with OAuth).
// node tests/mcp.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { createHash, randomBytes } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { crc32, deflateRawSync } from "node:zlib";
const [BASE, PASS, DATA] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 900))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 300) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(token) {
  let cookie = "";
  return async (method, path, body) => {
    const form = body instanceof FormData;
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(token && { Authorization: "Bearer " + token }), ...(body && !form && { "Content-Type": "application/json" }) }, body: form ? body : body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = (await r.json().catch(() => ({}))) ?? {}; Object.defineProperty(j, "status", { value: r.status, configurable: true }); return j;
  };
}
const admin = client(); admin.api = admin;
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values((await admin("GET", "/setup")).jobs || {}).every((j) => j.state !== "running"), 300, 1000); } }
await admin("POST", "/login", { username: "admin", password: PASS });
const pass = "T" + crypto.randomUUID(), mark = Date.now().toString(36).slice(-5);
const plan = (await admin("POST", "/plans", { name: "Mcp " + mark, disk_mb: 300, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 9, max_mailboxes: 1, max_ftp: 2, max_cron: 2, max_users: 0, cpu_pct: 100, ram_mb: 600, max_apps: 2, allow_apps: true })).id;
const join = async (name) => { const r = await admin("POST", "/users", { username: name, password: pass, role: "user", plan_id: plan }); if (!r.id) throw new Error(JSON.stringify(r)); const api = client(); await api("POST", "/login", { username: name, password: pass }); return { id: r.id, name, api }; };
const a = await join("mca" + mark), b = await join("mcb" + mark);
const dom = `${a.name}.localhost`, d = (await a.api("POST", "/domains", { kind: "domain", name: dom })).id, www = `domains/${dom}/public_html`;
const bd = (await b.api("POST", "/domains", { kind: "domain", name: `${b.name}.localhost` })).id;
const save = (path, text, who = a) => who.api("POST", "/files/save", { path, text }), read = async (path, who = a) => (await who.api("GET", "/files/read?path=" + encodeURIComponent(path))).text;
const base = async (who, name) => { await who.api("POST", "/databases", { name, username: name, password: pass }); return (await who.api("GET", "/databases")).databases.find((x) => x.name.endsWith("_" + name)); };
const shop = await base(a, "shop"), blog = await base(a, "blog"), other = await base(b, "shop");
const sql = (db, q, who = a) => who.api("POST", `/databases/${db.id}/query`, { sql: q, params: [] });
const cell = async (db, q, who = a) => { const r = await sql(db, q, who); return r.rows?.[0] && String(Object.values(r.rows[0])[0]); };
await sql(shop, "CREATE TABLE t(id INT PRIMARY KEY, w TEXT)"); await sql(shop, "INSERT INTO t VALUES(1,'one'),(2,'สอง')"); await sql(blog, "CREATE TABLE p(id INT)"); await sql(blog, "INSERT INTO p VALUES(7)");

// ---------- SQL backups ----------
const ready = (who = a) => until(async () => { const l = await who.api("GET", "/backups"); return l.length && l[0].status !== "running" && l[0]; });
await save(`${www}/one.txt`, "one");
await a.api("POST", "/backups", { kind: "sql" }); const s1 = await ready();
check("an SQL backup is made", s1?.status === "ready" && s1.kind === "sql" && s1.file.endsWith("-sql.zip"), s1);
let c = await a.api("GET", `/backups/${s1.id}/content?path=`);
check("it holds both databases and no files", c.databases?.length === 2 && !c.items?.length, c);
await sql(shop, "DELETE FROM t"); await save(`${www}/one.txt`, "changed"); let back = await a.api("POST", `/backups/${s1.id}/restore`, {});
check("its data comes back and files stay", (await cell(shop, "SELECT w FROM t WHERE id=2")) === "สอง" && (await read(`${www}/one.txt`)) === "changed", [back, await sql(shop, "SELECT * FROM t"), await read(`${www}/one.txt`)]);
await a.api("POST", "/backups", { kind: "sql", database: blog.name }); const s2 = await ready(); c = await a.api("GET", `/backups/${s2.id}/content?path=`);
check("one database alone", c.databases?.length === 1 && c.databases[0].name === blog.name, c);
check("the database of another account is refused", (await a.api("POST", "/backups", { kind: "sql", database: other.name })).status === 400 && (await a.api("POST", "/backups", { kind: "everything" })).status === 400, [await a.api("POST", "/backups", { kind: "sql", database: other.name }), (await a.api("POST", "/backups", { kind: "everything" })).status]);
await a.api("POST", "/backups", { kind: "files" }); const f1 = await ready(); c = await a.api("GET", `/backups/${f1.id}/content?path=domains`);
check("a backup of the files alone", f1.kind === "files" && c.items?.length === 1 && !c.databases?.length, c);
await a.api("POST", "/backups", {}); const whole = await ready(); check("a complete backup is still the normal one", whole.kind === "all", whole);
for (let i = 0; i < 6; i++) { await a.api("POST", "/backups", { kind: "sql" }); await ready(); await sleep(1100); }
{ const l = await a.api("GET", "/backups"); check("old SQL backups go, the complete one stays", l.filter((x) => x.kind === "sql").length === 5 && l.some((x) => x.id === whole.id) && l.some((x) => x.id === f1.id), l.map((x) => x.kind)); }
check("the schedule can be for databases only", (await a.api("PUT", "/backups/schedule", { every: "day", at: "03:00", day: 1, keep: 3, kind: "sql" })).ok && (await a.api("GET", "/backups/schedule")).accounts[0].kind === "sql" && (await a.api("PUT", "/backups/schedule", { every: "day", at: "03:00", day: 1, keep: 3, kind: "x" })).status === 400);
await a.api("PUT", "/backups/schedule", { every: "" });

// ---------- Import of a .zip ----------
function zip(files, deflate) {
  const parts = [], dir = []; let at = 0, count = 0;
  for (const [name, text] of Object.entries(files)) {
    const n = Buffer.from(name), raw = Buffer.from(text), t = deflate ? deflateRawSync(raw) : raw, crc = crc32(raw), h = Buffer.alloc(30), e = Buffer.alloc(46), m = deflate ? 8 : 0;
    h.writeUInt32LE(0x04034b50, 0); h.writeUInt16LE(20, 4); h.writeUInt16LE(0x800, 6); h.writeUInt16LE(m, 8); h.writeUInt32LE(crc, 14); h.writeUInt32LE(t.length, 18); h.writeUInt32LE(raw.length, 22); h.writeUInt16LE(n.length, 26);
    e.writeUInt32LE(0x02014b50, 0); e.writeUInt16LE(0x0314, 4); e.writeUInt16LE(20, 6); e.writeUInt16LE(0x800, 8); e.writeUInt16LE(m, 10); e.writeUInt32LE(crc, 16); e.writeUInt32LE(t.length, 20); e.writeUInt32LE(raw.length, 24); e.writeUInt16LE(n.length, 28); e.writeUInt32LE(name.startsWith("LINK") ? 0o120777 * 65536 : 0o100644 * 65536, 38); e.writeUInt32LE(at, 42);
    parts.push(h, n, t); dir.push(e, n); at += 30 + n.length + t.length; count++;
  }
  const c = Buffer.concat(dir), z = Buffer.alloc(22); z.writeUInt32LE(0x06054b50, 0); z.writeUInt16LE(count, 8); z.writeUInt16LE(count, 10); z.writeUInt32LE(c.length, 12); z.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, c, z]);
}
const send = (buf, who = a, q = "", name = "my site.zip") => { const f = new FormData(); f.append("file", new Blob([buf]), name); return who.api("POST", "/backups/import" + q, f); };
const place = (id, o, who = a) => who.api("POST", `/backups/${id}/place`, o);
let up = await send(zip({ "mysite/index.php": "<?php echo 'in';", "mysite/img/a b.txt": "pic", "mysite/dump.sql": "CREATE TABLE imp(id INT, w TEXT);\nINSERT INTO imp VALUES(1,'hello');\n", "__MACOSX/x": "1" }));
let inn = await a.api("GET", `/backups/${up.id}/inside`);
check("a foreign .zip is understood", !inn.own && inn.files === 2 && inn.sql?.length === 1 && inn.sites?.length === 1 && inn.databases?.length === 2, [up, inn]);
let pl = await place(up.id, { to: "site", domain_id: d, databases: [{ path: inn.sql[0].path, id: blog.id }], safe: true });
check("its files land in the website without the outer folder", pl.status === 200 && (await read(`${www}/index.php`)) === "<?php echo 'in';" && (await read(`${www}/img/a b.txt`)) === "pic" && (await read(`${www}/one.txt`)) === "changed", pl);
check("its database is imported, and the dump is not left in the website", (await cell(blog, "SELECT w FROM imp")) === "hello" && (await read(`${www}/dump.sql`)) === undefined && (await cell(blog, "SELECT id FROM p")) === "7");
check("a backup was made first", (await a.api("GET", "/backups")).some((x) => x.note === "Before an import" && x.kind === "all" && x.status === "ready"));
check("not into the website, database or backup of another account", (await place(up.id, { to: "site", domain_id: bd, databases: [] })).status === 404 && (await place(up.id, { to: "", databases: [{ path: inn.sql[0].path, id: other.id }] })).status === 404 && (await place(up.id, { to: "site", domain_id: bd }, b)).status === 404 && (await b.api("GET", `/backups/${up.id}/inside`)).status === 404);
check("a foreign .zip never goes over the whole account", (await place(up.id, { to: "home", databases: [] })).status === 400 && (await a.api("POST", `/backups/${up.id}/restore`, {})).status === 400, [await place(up.id, { to: "home", databases: [] }), await a.api("POST", `/backups/${up.id}/restore`)]);
check("nothing chosen, nothing done", (await place(up.id, { to: "", databases: [] })).status === 400);
// A dump that names another database must not get there.
await sql(other, "CREATE TABLE keep(id INT)", b); await sql(other, "INSERT INTO keep VALUES(1)", b);
up = await send(zip({ "x.sql": `USE \`${other.name}\`;\nDROP TABLE keep;\n` })); pl = await place(up.id, { to: "", databases: [{ path: "x.sql", id: blog.id }] });
check("a dump cannot reach another account's database", pl.status >= 400 && (await cell(other, "SELECT id FROM keep", b)) === "1", pl);
// Own backups, from the file that was downloaded.
{ const r = await fetch(`${BASE}/api/login`, { method: "POST", headers: { "X-Sora": "1", "Content-Type": "application/json" }, body: JSON.stringify({ username: a.name, password: pass }) });
  const file = Buffer.from(await (await fetch(`${BASE}/api/backups/${whole.id}/download`, { headers: { Cookie: r.headers.get("set-cookie").split(";")[0] } })).arrayBuffer());
  await save(`${www}/one.txt`, "later"); await sql(shop, "DELETE FROM t"); up = await send(file); inn = await a.api("GET", `/backups/${up.id}/inside`);
  check("a backup of this panel is recognised", inn.own === true && inn.sql?.length === 2, inn);
  pl = await place(up.id, { to: "home", databases: inn.sql.filter((s) => s.path.includes("shop")).map((s) => ({ path: s.path, id: shop.id })) });
  check("it goes back to where it was", pl.status === 200 && (await read(`${www}/one.txt`)) === "changed" && (await cell(shop, "SELECT w FROM t WHERE id=1")) === "one", [pl, inn, await read(`${www}/one.txt`), await sql(shop, "SELECT * FROM t")]); }
// Bad files.
up = await send(zip({ "../../evil.txt": "x", "/etc/evil.txt": "x", "ok.txt": "fine", "LINK": "/etc/passwd" })); pl = await place(up.id, { to: "site", domain_id: d, databases: [] });
check("names that lead outside and links are left out", !existsSync(`${DATA}/homes/evil.txt`) && !existsSync(`${DATA}/homes/${a.name}/evil.txt`) && !existsSync("/etc/evil.txt") && !((await read(`${www}/LINK`)) || "").includes("root:"), pl);
check("something that is not a .zip is refused", (await send(Buffer.from("hello"))).status === 400 && (await send(zip({}))).status === 400);
{ const before = readdirSync(`${DATA}/backups/${a.name}`).length; up = await send(zip(Object.fromEntries([..."abcdef"].map((x) => [x + ".bin", Buffer.alloc(80 << 20)])), true)); pl = up.id ? await place(up.id, { to: "site", domain_id: d, databases: [] }) : up;
  check("a .zip that unpacks to more than the plan allows is stopped", pl.status >= 400 && !existsSync(`${DATA}/homes/${a.name}/${www}/f.bin`), [pl, before]); }
check("nobody imports for another account", (await send(zip({ "a.txt": "a" }), b, "?user_id=" + a.id)).status >= 400 && (await send(zip({ "a.txt": "a" }), admin, "?user_id=" + a.id)).id > 0);

// ---------- Sign-in of an AI ----------
const call = (path, o = {}) => fetch(BASE + path, { redirect: "manual", ...o });
let r = await call("/mcp", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" });
check("without a key the AI is told where to sign in", r.status === 401 && r.headers.get("www-authenticate").includes(`resource_metadata="${BASE}/.well-known/oauth-protected-resource/mcp"`), r.headers.get("www-authenticate"));
const res = await (await call("/.well-known/oauth-protected-resource/mcp")).json(), srv = await (await call("/.well-known/oauth-authorization-server")).json();
check("the addresses fit together", res.resource === BASE + "/mcp" && res.authorization_servers[0] === srv.issuer && srv.issuer === BASE && srv.code_challenge_methods_supported[0] === "S256", [res, srv]);
const reg = async (redirect_uris, client_name = "Claude") => { const r = await call("/oauth/register", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ client_name, redirect_uris }) }); return { status: r.status, ...(await r.json()) }; };
const CB = "https://claude.ai/api/mcp/auth_callback", app1 = await reg([CB]), app2 = await reg(["http://localhost/callback"], "Claude Code");
check("a program can introduce itself", app1.status === 201 && app1.client_id.startsWith("mcp_") && app2.status === 201, app1);
check("dangerous answer addresses are refused", (await reg(["javascript:alert(1)"])).status === 400 && (await reg(["http://evil.example/"])).status === 400 && (await reg([])).status === 400);
const pkce = () => { const v = randomBytes(32).toString("base64url"); return [v, createHash("sha256").update(v).digest("base64url")]; };
const query = (o) => new URLSearchParams({ response_type: "code", client_id: app1.client_id, redirect_uri: CB, code_challenge_method: "S256", state: "st&1", resource: BASE + "/mcp", scope: "panel.read panel.write", ...o }).toString();
r = await call("/oauth/authorize?" + query({ code_challenge: "x" })); const to = r.headers.get("location");
check("the browser goes to the page of the panel", r.status === 303 && to.startsWith("/#/connect/") && decodeURIComponent(to.slice(11)) === query({ code_challenge: "x" }), to);
let [v, ch] = pkce(), q = query({ code_challenge: ch }), askd = await a.api("POST", "/ai/ask", { query: q });
check("the page shows who asks", askd.name === "Claude" && askd.host === "claude.ai" && askd.known === true, askd);
{ const e = await reg(["https://evil.example/cb"], "Claude"); const x = await a.api("POST", "/ai/ask", { query: query({ client_id: e.client_id, redirect_uri: "https://evil.example/cb", code_challenge: ch }) }); check("an unknown service is marked as such", x.known === false && x.host === "evil.example", x); }
check("a changed answer address is refused", (await a.api("POST", "/ai/ask", { query: query({ code_challenge: ch, redirect_uri: "https://evil.example/" }) })).status === 400 && (await a.api("POST", "/ai/ask", { query: query({ code_challenge: ch, client_id: "mcp_abc" }) })).status === 400);
check("requests without proof or for another server are refused", (await a.api("POST", "/ai/ask", { query: query({ code_challenge: ch, code_challenge_method: "plain" }) })).status === 400 && (await a.api("POST", "/ai/ask", { query: query({ code_challenge: ch, resource: "https://other.example/mcp" }) })).status === 400);
check("only a signed in person can agree", (await client()("POST", "/ai/answer", { query: q, yes: true, level: "write" })).status === 401);
{ const c = client(); await c("POST", "/login", { username: "admin", password: PASS }); await c("POST", `/login-as/${a.id}`, {}); const x = await c("POST", "/ai/answer", { query: q, yes: true, level: "write" }); check("nobody agrees in the name of somebody else", (await c("GET", "/me")).user?.username === a.name && x.status === 403, x); }
const deny = new URL((await a.api("POST", "/ai/answer", { query: q, yes: false })).to); check("no means no", deny.searchParams.get("error") === "access_denied" && !deny.searchParams.get("code") && deny.searchParams.get("iss") === BASE && deny.searchParams.get("state") === "st&1", deny);
const agree = async (who, level, o = {}) => { const [v, ch] = pkce(); const x = await who.api("POST", "/ai/answer", { query: query({ code_challenge: ch, ...o }), yes: true, level }); return { v, code: x.to && new URL(x.to).searchParams.get("code"), x }; };
const token = async (o) => { const r = await call("/oauth/token", { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams(o) }); return { status: r.status, ...(await r.json()) }; };
let g = await agree(a, "read"); const first = { grant_type: "authorization_code", client_id: app1.client_id, redirect_uri: CB, code_verifier: g.v, code: g.code };
check("a wrong proof gets nothing", (await token({ ...first, code_verifier: "x".repeat(43) })).error === "invalid_grant" && (await token(first)).error === "invalid_grant");
g = await agree(a, "read"); let k = await token({ ...first, code: g.code, code_verifier: g.v });
check("the code becomes a key", k.status === 200 && k.access_token?.startsWith("sora_ai_") && k.refresh_token && k.expires_in === 3600 && k.scope === "panel.read", k);
check("a code works only once", (await token({ ...first, code: g.code, code_verifier: g.v })).error === "invalid_grant");
const k2 = await token({ grant_type: "refresh_token", client_id: app1.client_id, refresh_token: k.refresh_token });
check("the key can be renewed", k2.status === 200 && k2.access_token !== k.access_token, k2);
check("another program cannot renew it", (await token({ grant_type: "refresh_token", client_id: app2.client_id, refresh_token: k2.refresh_token })).error === "invalid_grant");
g = await agree(a, "write", { client_id: app2.client_id, redirect_uri: "http://localhost:3118/callback" }); const kw = await token({ grant_type: "authorization_code", client_id: app2.client_id, redirect_uri: "http://localhost:3118/callback", code_verifier: g.v, code: g.code });
check("a program on one's own computer may use any port", kw.status === 200 && kw.scope.includes("panel.write"), [kw, g.x]);

// ---------- Talking to the panel ----------
let n = 0;
const rpc = async (key, method, params = {}, headers = {}, id = ++n) => { const r = await call("/mcp", { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream", ...(key && { Authorization: "Bearer " + key }), ...headers }, body: JSON.stringify({ jsonrpc: "2.0", ...(id && { id }), method, params }) }); const t = await r.text(); return { status: r.status, ...(t ? JSON.parse(t) : {}) }; };
const use = async (key, name, args = {}) => { const r = await rpc(key, "tools/call", { name, arguments: args }, { "MCP-Protocol-Version": "2025-11-25" }); const t = r.result?.content?.[0]?.text; let j; try { j = JSON.parse(t); } catch { /* plain text */ } return { bad: r.result?.isError, text: t, j, r }; };
const R = k2.access_token, W = kw.access_token;
check("the replaced key has ended", (await rpc(k.access_token, "ping")).status === 401);
let x = await rpc(R, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "t", version: "1" } });
check("older programs can begin", x.result?.protocolVersion === "2025-06-18" && x.result.serverInfo.name && x.result.capabilities.tools, x);
check("messages without an answer", (await rpc(R, "notifications/initialized", {}, {}, 0)).status === 202 && (await call("/mcp")).status === 405);
const look = (await rpc(R, "tools/list")).result.tools, all = (await rpc(W, "tools/list")).result.tools;
check("a connection that may only look sees only those tools", look.length >= 14 && look.every((t) => t.annotations.readOnlyHint) && all.length > look.length && all.every((t) => t.inputSchema.type === "object"), [look.length, all.length]);
const M = "2026-07-28", meta = { _meta: { "io.modelcontextprotocol/protocolVersion": M, "io.modelcontextprotocol/clientInfo": { name: "t", version: "1" }, "io.modelcontextprotocol/clientCapabilities": {} } }, hd = (m, o = {}) => ({ "MCP-Protocol-Version": M, "Mcp-Method": m, ...o });
x = await rpc(R, "server/discover", meta, hd("server/discover")); check("new programs can look around", x.result?.resultType === "complete" && x.result.supportedVersions.includes(M) && x.result._meta["io.modelcontextprotocol/serverInfo"], x);
x = await rpc(R, "tools/call", { ...meta, name: "list_websites", arguments: {} }, hd("tools/call", { "Mcp-Name": "list_websites" })); check("and use a tool", x.result?.resultType === "complete" && x.result.content[0].text.includes(dom), x);
x = await rpc(R, "tools/call", { ...meta, name: "list_websites", arguments: {} }, hd("tools/call", { "Mcp-Name": "other" })); check("headers have to fit the request", x.status === 400 && x.error?.code === -32020, x);
x = await rpc(R, "tools/list", { _meta: { "io.modelcontextprotocol/protocolVersion": "2030-01-01" } }, { "MCP-Protocol-Version": "2030-01-01", "Mcp-Method": "tools/list" }); check("an unknown version gets the list of known ones", x.status === 400 && x.error?.code === -32022 && x.error.data.supported.includes(M), x);
check("unknown methods", (await rpc(R, "nope", meta, hd("nope"))).status === 404 && (await rpc(R, "nope")).error?.code === -32601);
check("foreign websites cannot use it", (await rpc(R, "ping", {}, { Origin: "https://evil.example" })).status === 403 && (await rpc(R, "ping", {}, { Origin: BASE })).status === 200);

x = await use(R, "account_overview"); check("overview", x.j?.account === a.name, x.text);
x = await use(R, "list_websites"); check("only the own websites", x.j?.length === 1 && x.j[0].name === dom, x.text);
x = await use(R, "check_website", { website_id: d }); check("check of a website", !x.bad && x.text.length > 50, x.text);
check("the website of another account is closed", (await use(W, "check_website", { website_id: bd })).bad && (await use(W, "website_logs", { website_id: bd })).bad && (await use(W, "set_maintenance", { website_id: bd, on: true })).bad);
x = await use(R, "list_files", { path: www }); check("list of files", x.text.includes("one.txt"), x.text);
x = await use(R, "read_file", { path: `${www}/one.txt` }); check("read a file", x.j?.text === "changed", x.text);
check("not outside the account", (await use(W, "read_file", { path: "../../../panel.db" })).bad && (await use(W, "write_file", { path: `../${b.name}/x.txt`, text: "x" })).bad && (await use(W, "read_file", { path: "/etc/passwd" })).bad);
await save(`${www}/long.txt`, Array.from({ length: 500 }, (_, i) => "line " + (i + 1)).join("\n")); x = await use(R, "read_file", { path: `${www}/long.txt`, from_line: 100, lines: 2 }); check("read a part", x.j?.text === "line 100\nline 101\n" && x.j.lines_in_file === 500, x.text);
x = await use(R, "search_files", { words: "line 250", inside: true }); check("search in files", x.text.includes("long.txt"), x.text);
x = await use(R, "website_logs", { website_id: d }); check("logs", !x.bad, x.text); x = await use(R, "website_traffic", { website_id: d }); check("visits", !x.bad, x.text); x = await use(R, "list_dns_records", { website_id: d }); check("DNS records", !x.bad, x.text);
for (const t of ["list_backups", "list_applications", "security_report"]) { x = await use(R, t); check(t, !x.bad, x.text); }
x = await use(R, "list_databases"); check("list of databases", x.text.includes(shop.name) && !x.text.includes(other.name), x.text);
x = await use(R, "database_structure", { database_id: shop.id }); check("structure", !x.bad && x.text.includes('"t"'), x.text);
x = await use(R, "query_database", { database_id: shop.id, sql: "SELECT w FROM t ORDER BY id" }); check("read from a database", x.text.includes("สอง"), x.text);
let held = true; for (const s of ["DELETE FROM t", "SELECT 1; DELETE FROM t", "WITH x AS (SELECT 1) DELETE FROM t", "SELECT * FROM t INTO OUTFILE '/tmp/x1'", "EXPLAIN ANALYZE DELETE FROM t", "/*!50000 DELETE FROM t */", "CALL x()", "SET GLOBAL general_log=1"]) { const y = await use(R, "query_database", { database_id: shop.id, sql: s }); if (!y.bad || (await cell(shop, "SELECT COUNT(*) FROM t")) !== "2") { held = false; console.log("   ", s, y.text); } }
check("reading never changes data", held);
check("the database of another account is closed", (await use(W, "query_database", { database_id: other.id, sql: "SELECT 1" })).bad && (await use(W, "query_database", { database_id: shop.id, sql: `SELECT * FROM \`${other.name}\`.keep` })).bad);
let none = true; for (const t of all.filter((t) => !t.annotations.readOnlyHint)) { const y = await use(R, t.name, {}); if (!y.bad || !/only look/.test(y.text)) none = false; } check("a connection that may only look changes nothing", none);
check("wrong input is explained", /missing/.test((await use(W, "read_file")).text) && /Unknown argument/.test((await use(W, "list_backups", { user_id: b.id })).text) && /type integer/.test((await use(W, "check_website", { website_id: "1" })).text));

{ let ok = true; for (const topic of ["overview", "websites", "dns_https", "files", "databases", "email", "applications", "discord", "tasks", "backups", "security", "account", "ai"]) if ((await use(R, "how_it_works", { topic })).bad) ok = false; check("every part of the panel is explained", ok && (await use(R, "how_it_works", { topic: "virus" })).j?.topic === "security" && (await use(R, "how_to_build", { kind: "discord" })).text.includes("design_discord_bot") && (await use(R, "how_it_works", { topic: "nope" })).bad); }
await save(`${www}/shell.php`, "<?php @eval($_POST['x']);"); x = await use(W, "scan_files"); const bad1 = x.j?.findings?.find((f) => f.path.endsWith("shell.php"));
check("a virus is found", bad1?.level === "bad", x.text);
x = await use(W, "quarantine_file", { finding_id: bad1?.id ?? 0 }); check("and goes to quarantine", !x.bad && (await read(`${www}/shell.php`)) === undefined && (await use(R, "security_report")).j.quarantine.some((q) => q.path.endsWith("shell.php")), x.text);
x = await use(R, "security_incidents"); check("what was stopped", Array.isArray(x.j?.latest), x.text);
{ const rt = () => admin.api("GET", "/runtimes"), v = await rt(), l = v.runtimes.find((r) => r.lang === "node"); if (!v.runtimes.some((r) => r.lang === "node" && r.version)) { await admin.api("POST", "/components", { name: l.name }); for (let i = 0; i < 240 && !(await rt()).runtimes.some((r) => r.lang === "node" && r.version); i++) await new Promise((r) => setTimeout(r, 1000)); } }
x = await use(W, "create_application", { name: "AI bot", kind: "discord-js" }); const bot = x.j?.id; check("a bot without a website", bot > 0 && /token/.test(x.j.next), x.text);
x = await use(W, "design_discord_bot", { application_id: bot, design: JSON.stringify({ commands: [{ name: "rules", description: "Rules", reply: "Be kind" }] }) }); check("is designed, the rest stays", x.j?.design?.commands?.[0]?.name === "rules" && x.j.design.status?.text === "/help" && x.j.has_token === false, x.text);
check("wrong designs are explained", (await use(W, "design_discord_bot", { application_id: bot, design: "{" })).bad && (await use(W, "design_discord_bot", { application_id: bot, design: '{"token":"x"}' })).bad);
x = await use(W, "change_application", { application_id: bot, memory_mb: 128 }); check("limits of an application", !x.bad && (await a.api("GET", "/apps")).find((p) => p.id === bot).ram_mb === 128, x.text); await a.api("DELETE", `/apps/${bot}?files=1`);
x = await use(W, "add_scheduled_task", { name: "ai", kind: "backup", schedule: "0 3 * * *" }); x = await use(R, "list_scheduled_tasks"); const tk = x.j?.find?.((t) => t.name === "ai"); check("tasks tell their next run", tk?.next > 0, x.text);
x = await use(W, "change_scheduled_task", { task_id: tk?.id ?? 0, schedule: "0 5 * * *", on: false }); const tk2 = (await a.api("GET", "/cron")).find((t) => t.id === tk?.id); check("a task is changed", !x.bad && tk2?.schedule === "0 5 * * *" && tk2.enabled === 0 && tk2.kind === "backup", [x.text, tk2]); await use(W, "delete_scheduled_task", { task_id: tk?.id ?? 0 });
x = await use(W, "add_redirect", { website_id: d, path: "/old", target: "/new" }); check("a redirect", !x.bad, x.text); x = await use(W, "protect_folder", { website_id: d, path: "/private", username: "u", password: "secret1" }); check("a protected folder", !x.bad, x.text);
x = await use(W, "create_ftp_account", { name: "ai", password: pass, folder: www }); check("an FTP account", !x.bad && (await use(R, "list_ftp_accounts")).text.includes("_ai"), x.text);
x = await use(W, "create_mailbox", { website_id: d, name: "ai", password: pass }); const fw = await use(W, "create_forwarder", { website_id: d, name: "ai2", to: "x@example.com" }); check("a mailbox and a forwarder", !x.bad && !fw.bad && !(await use(R, "check_email_setup", { website_id: d })).bad, [x.text, fw.text]);
check("nothing of another account", (await use(W, "add_redirect", { website_id: bd, path: "/x", target: "/y" })).bad && (await use(W, "create_mailbox", { website_id: bd, name: "x", password: pass })).bad && (await use(W, "check_email_setup", { website_id: bd })).bad);

x = await use(W, "write_file", { path: `${www}/ai.txt`, text: "v1\nv2\n" }); check("write a file", !x.bad && (await read(`${www}/ai.txt`)) === "v1\nv2\n", x.text);
x = await use(W, "edit_file", { path: `${www}/ai.txt`, old_text: "v2", new_text: "$& three" }); check("change a part", !x.bad && (await read(`${www}/ai.txt`)) === "v1\n$& three\n", x.text);
check("an unclear change is refused", (await use(W, "edit_file", { path: `${www}/ai.txt`, old_text: "e", new_text: "x" })).bad && (await use(W, "edit_file", { path: `${www}/ai.txt`, old_text: "zzz", new_text: "x" })).bad);
{ const l = await a.api("GET", "/files/trash"); check("the earlier version is in the trash", JSON.stringify(l).includes("ai.txt"), l); }
x = await use(W, "create_folder", { path: www, name: "box" }); check("create a folder", !x.bad, x.text);
x = await use(W, "move_files", { path: www, names: ["ai.txt"], to: `${www}/box`, copy: true }); check("copy", !x.bad && (await read(`${www}/box/ai.txt`)) && (await read(`${www}/ai.txt`)), x.text);
x = await use(W, "rename_file", { path: `${www}/box`, from: "ai.txt", to: "b.txt" }); check("rename", !x.bad && !!(await read(`${www}/box/b.txt`)), x.text);
x = await use(W, "trash_files", { path: www, names: ["box"] }); check("delete into the trash", !x.bad && !(await read(`${www}/box/b.txt`)), x.text);
check("the trash itself is closed", (await use(W, "trash_files", { path: ".trash", names: ["x"] })).bad && (await use(W, "trash_files", { path: "", names: [".trash"] })).bad);
x = await use(W, "change_database", { database_id: shop.id, sql: "UPDATE t SET w='ai' WHERE id=1" }); check("change a database", !x.bad && (await cell(shop, "SELECT w FROM t WHERE id=1")) === "ai", x.text);
x = await use(W, "create_database", { name: "aibase" }); check("create a database", !x.bad && (await a.api("GET", "/databases")).databases.some((y) => y.name.endsWith("_aibase")), x.text);
x = await use(W, "create_website", { name: "shop", parent_id: d }); check("add a subdomain", !x.bad && (await a.api("GET", "/domains")).some((y) => y.name === "shop." + dom), x.text);
x = await use(W, "add_dns_record", { website_id: d, type: "txt", name: "ai", value: "hello" }); const rec = JSON.stringify((await use(W, "list_dns_records", { website_id: d })).j).match(/\{[^{}]*"hello"[^{}]*\}/)?.[0]; check("add a DNS record", !x.bad && !!rec, x.text);
x = await use(W, "delete_dns_record", { record_id: JSON.parse(rec || "{}").id || 0 }); check("and delete it", !x.bad && !(await use(W, "list_dns_records", { website_id: d })).text.includes("hello"), x.text);
x = await use(W, "set_maintenance", { website_id: d, on: true, title: "Soon" }); check("maintenance page", !x.bad && (await a.api("GET", "/domains")).find((y) => y.id === d).closed, x.text); await use(W, "set_maintenance", { website_id: d, on: false });
x = await use(W, "create_backup", { kind: "sql" }); check("start a backup", !x.bad, x.text); await ready();
x = await use(W, "repair_website", { website_id: d, fix: "rights" }); check("repair", !x.bad, x.text);

// ---------- Building websites ----------
// Stand-ins for Composer, WP-CLI and WordPress, so that nothing is downloaded here.
{ const put = (f, text) => { mkdirSync(f.slice(0, f.lastIndexOf("/")), { recursive: true }); writeFileSync(f, text); for (let p = f; p.length > `${DATA}/runtime`.length - 1 && p.startsWith(`${DATA}/runtime`); p = p.slice(0, p.lastIndexOf("/"))) chmodSync(p, 0o755); };
  put(`${DATA}/runtime/composer/composer.phar`, `<?php if ($argv[1] === 'create-project') { $n = $argv[3]; mkdir("$n/public", 0755, true); mkdir("$n/bootstrap/cache", 0755, true);
file_put_contents("$n/artisan", '<?php echo "artisan:" . implode(",", array_slice($argv, 1)) . " in " . basename(getcwd()) . " as " . get_current_user() . "\\n"; if (($argv[1] ?? "") === "fail") exit(3); if (($argv[1] ?? "") === "long") sleep(600);');
file_put_contents("$n/public/index.php", '<?php echo "laravel here";'); file_put_contents("$n/.env", "APP_KEY=base64:abcdefgh1234\\nDB_CONNECTION=sqlite\\n# DB_HOST=127.0.0.1\\n"); file_put_contents("$n/composer.json", "{}"); } echo "composer:" . implode(",", array_slice($argv, 1)) . "\\n";`);
  put(`${DATA}/runtime/wp-cli/wp-cli.phar`, `<?php echo "wp:" . implode("|", array_slice($argv, 1)) . "\\n" . (is_file("wp-config.php") ? "config found" : "no config") . "\\n";`);
  put(`${DATA}/cache/wordpress-latest.zip`, zip({ "wordpress/index.php": "<?php echo 'wp';", "wordpress/wp-settings.php": "<?php" })); }
x = await use(R, "how_to_build", { kind: "Laravel" }); check("the guide is open to every connection", x.j?.steps.includes("install_laravel") && x.j.steps.startsWith("1.") && x.j.may_run_programs === true, x.text);
check("a guide for every kind", (await Promise.all(["wordpress", "php", "next", "github"].map((kind) => use(R, "how_to_build", { kind })))).every((y) => y.j?.steps.length > 500) && (await use(R, "how_to_build", { kind: "cobol" })).bad);
x = await use(W, "install_laravel", { website_id: d }); check("Laravel is installed and its output comes back", x.j?.job?.state === "done" && x.j.project === `domains/${dom}/laravel` && x.j.docroot_ok && x.j.log.includes("create-project"), x.text);
x = await use(W, "connect_laravel_database", { website_id: d }); { const env = await read(`domains/${dom}/laravel/.env`), n = env.match(/DB_DATABASE=(.+)/)?.[1], l = (await a.api("GET", "/databases")).databases; check("it gets a database without telling the password", !x.bad && !x.text.includes("PASS") && /DB_CONNECTION=mysql\n/.test(env) && !env.includes("# DB_HOST") && /DB_PASSWORD=.{20,}/.test(env) && l.some((y) => y.name === n), [x.text, env]);
  const c = env.match(/DB_PASSWORD=(.+)/)[1], h = env.match(/DB_HOST=(.+)/)[1], p = env.match(/DB_PORT=(.+)/)[1]; await save(`domains/${dom}/laravel/db.php`, `<?php echo (new PDO("mysql:host=${h};port=${p};dbname=${n}", "${n}", "${c}"))->query("SELECT 41+1")->fetchColumn();`); x = await use(W, "run_command", { website_id: d, command: "php db.php" }); check("and the login works", x.j?.state === "done" && x.j.output.includes("42"), x.text); }
check("not a second one", (await use(W, "connect_laravel_database", { website_id: d })).bad);
x = await use(W, "run_command", { website_id: d, command: "php artisan migrate --force" }); check("artisan runs in the project", x.j?.state === "done" && x.j.output.includes("artisan:migrate,--force in laravel") && x.j.folder === `domains/${dom}/laravel`, x.text);
x = await use(W, "run_command", { website_id: d, command: "php artisan fail --secret=abc" }); check("a failure is told", x.j?.state === "failed" && !x.j.result.includes("abc"), x.text);
x = await use(W, "run_command", { website_id: d, command: "composer require a/b" }); check("Composer", x.j?.output.includes("composer:require,a/b"), x.text);
x = await use(W, "run_command", { website_id: d, command: "id -u" }); check("other programs run as the owner, not as root", x.j?.state === "done" && /\n[1-9]\d+$/.test(x.j.output.trim()), x.text);
x = await use(W, "run_command", { website_id: d, command: "cat /etc/shadow" }); check("and have no more rights", x.j?.state === "failed" && !x.j.output.includes("root:"), x.text);
check("no shell", (await use(W, "run_command", { website_id: d, command: "ls && id" })).bad && (await use(W, "run_command", { website_id: d, command: "" })).bad);
check("nothing outside the account", (await use(W, "run_command", { website_id: bd, command: "id" })).bad && (await use(W, "run_command", { website_id: d, command: "id", folder: "../../.." })).bad && (await use(W, "run_command", { command: "id" })).bad);
check("a connection that may only look runs nothing", (await use(R, "run_command", { website_id: d, command: "id" })).bad && (await use(R, "install_laravel", { website_id: d })).bad && !look.some((t) => t.name === "run_command"));
{ const begun = Date.now(), slow = use(W, "run_command", { website_id: d, command: "php artisan long" }); await sleep(1500);
  check("one command at a time", (await use(W, "run_command", { website_id: d, command: "id" })).bad); check("others do not see it", (await use(W, "command_status")) && !(await b.api("GET", "/commands")).text);
  check("the owner of another account cannot look", (await b.api("GET", `/commands?user_id=${a.id}`)).status >= 400 && (await b.api("DELETE", `/commands?user_id=${a.id}`)).status >= 400);
  x = await slow; check("a long command is left running", x.j?.state === "running" && Date.now() - begun < 55000, x.text);
  x = await use(W, "stop_command"); check("it can be ended", !x.bad && (await use(W, "command_status")).j.result === "Stopped", x.text); await sleep(500); check("and is gone", (await use(W, "run_command", { website_id: d, command: "pgrep -u " + a.name + " -f artisan" })).j !== undefined); x = await use(W, "run_command", { website_id: d, command: "ps x" }); check("with everything it started", x.j?.state === "done" && !x.j.output.includes("artisan long"), x.text); }
x = await use(W, "laravel_scheduler", { website_id: d, on: true }); let cr = (await use(R, "list_scheduled_tasks")).j; check("the scheduler of Laravel", !x.bad && cr.length === 1, [x.text, cr]);
x = await use(W, "delete_scheduled_task", { task_id: cr[0].id }); check("a task is deleted", !x.bad && (await use(R, "list_scheduled_tasks")).j.length === 0, x.text);
x = await use(W, "add_scheduled_task", { name: "ping", schedule: "0 3 * * *", kind: "url", command: "http://example.com/" }); check("a task is added", !x.bad && (await use(R, "list_scheduled_tasks")).j.length === 1, x.text); check("no bad task", (await use(W, "add_scheduled_task", { name: "x", schedule: "bad", kind: "url", command: "http://example.com/" })).bad);
const sd = (await use(W, "list_websites")).j.find((y) => y.name === "shop." + dom).id;
x = await use(W, "install_wordpress", { website_id: sd }); check("WordPress is installed", x.j?.installed === true && x.j.job.state === "done", x.text);
x = await use(W, "run_command", { website_id: sd, command: 'wp core install --title="My shop" --admin_user=boss' }); check("WP-CLI works in its folder", x.j?.output.includes("--title=My shop|--admin_user=boss") && x.j.output.includes("config found"), x.text);
check("not over a website that has files", (await use(W, "install_wordpress", { website_id: sd })).bad);
await save(`domains/${dom}/app/index.html`, "spa").catch(() => 0); await use(W, "create_folder", { path: `domains/${dom}`, name: "app" }); x = await use(W, "change_website", { website_id: d, docroot: `domains/${dom}/app`, clean_links: true }); check("the folder of a website is changed", !x.bad && (await a.api("GET", `/domains/${d}`)).domain.docroot === `domains/${dom}/app`, x.text);
check("bad changes are refused", (await use(W, "change_website", { website_id: d })).bad && (await use(W, "change_website", { website_id: d, php_version: "1.0" })).bad && (await use(W, "change_website", { website_id: d, https_only: true })).bad && (await use(W, "change_website", { website_id: d, docroot: "../x" })).bad && (await use(W, "change_website", { website_id: bd, clean_links: true })).bad);
x = await use(W, "create_application", { name: "Mine", kind: "own" }); const ap = x.j; check("an application is created", ap?.id > 0 && ap.cwd.startsWith("apps/"), x.text);
x = await use(W, "set_application_variables", { application_id: ap.id, variables: ["KEY=one=1", "OTHER=2"] }); await use(W, "set_application_variables", { application_id: ap.id, variables: ["OTHER=3"] }); check("variables are merged and stay hidden", !x.bad && (await a.api("GET", "/apps")).find((y) => y.id === ap.id).env === "KEY=one=1\nOTHER=3" && !(await use(R, "list_applications")).text.includes("one=1"), x.text);
x = await use(W, "run_command", { application_id: ap.id, command: "printenv KEY" }); check("commands of an application know them", x.j?.output.includes("one=1") && x.j.folder === ap.cwd, x.text);
check("GitHub wants a repository", (await use(W, "connect_github", { website_id: d, repository: "nonsense" })).bad && (await use(W, "update_from_github", { website_id: d })).bad && (await use(R, "github_status", { website_id: d })).j.deploy === null);
{ const l = (await a.api("GET", "/ai")).done.map((y) => y.detail); check("commands are written down without their options", l.some((y) => y.includes("php artisan migrate")) && l.some((y) => y.includes("wp core install")) && !l.some((y) => y.includes("--admin_user") || y.includes("secret")), l.slice(0, 8)); }

// ---------- What it may never do ----------
check("the key of an AI does not open the API", (await client(W)("GET", "/me")).status === 401 && (await client(W)("GET", "/domains")).status === 401);
await admin("PUT", `/users/${a.id}`, { api_access: true });
{ const t = await a.api("POST", "/me/tokens", { name: "x", readonly: false }); check("a token of the API does not open MCP", !!t.token && (await rpc(t.token, "ping")).status === 401, t); check("a token cannot connect an AI", (await client(t.token)("POST", "/ai", { name: "x", level: "write" })).status >= 400); }
{ const l = await a.api("GET", "/ai"); check("the page lists connections and changes", l.links?.length === 2 && l.links.every((y) => !("token" in y) && !("refresh" in y)) && l.done.some((y) => y.detail.startsWith("Run a command: ")) && l.address === BASE + "/mcp", l);
  check("others see nothing of it", (await b.api("GET", "/ai")).links.length === 0 && (await b.api("PUT", `/ai/${l.links[0].id}`, { level: "write" })).status === 404 && (await b.api("DELETE", `/ai/${l.links[0].id}`)).status === 404);
  const w = l.links.find((y) => y.level === "write"); await a.api("PUT", `/ai/${w.id}`, { level: "read" }); check("the right to change can be taken back at once", (await use(W, "write_file", { path: "x.txt", text: "x" })).bad);
  await a.api("DELETE", `/ai/${w.id}`); check("a removed connection has ended", (await rpc(W, "ping")).status === 401 && (await token({ grant_type: "refresh_token", client_id: app2.client_id, refresh_token: kw.refresh_token })).error === "invalid_grant"); }
// An administrator's AI is a customer like any other.
{ const key = (await admin("POST", "/ai", { name: "boss", level: "write", days: 30 })).key; x = await use(key, "list_websites"); check("an administrator's AI sees only its own account", !!key && !x.bad && !x.text.includes(dom), x.text);
  check("and cannot reach customers", (await use(key, "check_website", { website_id: d })).bad && (await use(key, "query_database", { database_id: shop.id, sql: "SELECT 1" })).bad && (await use(key, "change_database", { database_id: other.id, sql: "DROP TABLE keep" })).bad);
  for (const l of (await admin("GET", "/ai")).links) await admin("DELETE", `/ai/${l.id}`); }
check("only the administrator decides who may use it", (await a.api("PUT", "/ai", { access: "all" })).status === 403);
await admin("PUT", "/ai", { access: "staff" }); check("the right can be taken from customers", (await rpc(R, "ping")).status === 401 && (await a.api("POST", "/ai", { name: "x" })).status === 403 && (await a.api("GET", "/me")).ai === false); await admin("PUT", "/ai", { access: "all" });
check("and given back", (await rpc(R, "ping")).status === 200);
await admin("PUT", `/users/${a.id}`, { status: "suspended" }); check("a suspended account has no AI", (await rpc(R, "ping")).status === 401); await admin("PUT", `/users/${a.id}`, { status: "active" });
await admin("PUT", `/users/${a.id}`, { password: pass + "x" }); check("a new password from the administrator ends all connections", (await rpc(R, "ping")).status === 401);
{ const key = (await b.api("POST", "/ai", { name: "busy", level: "read", days: 1 })).key; let stop = 0; for (let i = 0; i < 140 && !stop; i++) if ((await rpc(key, "ping")).status === 429) stop = i; check("too many requests are slowed down", stop >= 100, stop); }
for (const u of [a, b]) await admin("DELETE", `/users/${u.id}`); await admin("DELETE", `/plans/${plan}`);
check("nothing is left behind", !existsSync(`${DATA}/homes/${a.name}`) && !existsSync(`${DATA}/backups/${a.name}`));
console.log(`\n${good} passed, ${badN} failed`); process.exit(badN ? 1 : 0);
