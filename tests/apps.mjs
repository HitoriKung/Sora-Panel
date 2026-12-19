// Applications from templates, languages, domains, limits and rights on a Linux server, plus the
// way FTP programs reuse a TLS session. Needs the internet. Run as root on a fresh panel:
// node tests/apps.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER [quick]
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import tls from "node:tls";
const [BASE, PASS, DATA, QUICK] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 700))); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 400) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "") {
  const c = async (method, path, body) => {
    const form = body instanceof FormData;
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(body && !form && { "Content-Type": "application/json" }) }, body: form ? body : body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = await r.json().catch(() => ({})); Object.defineProperty(j, "status", { value: r.status, configurable: true }); return j;
  };
  return c;
}
const admin = client();
if ((await admin("GET", "/setup")).needed) await admin("POST", "/setup", { username: "admin", password: PASS, components: [] });
await admin("POST", "/login", { username: "admin", password: PASS });
const cfg = (await admin("GET", "/settings")).config;
const site = (host, path = "/") => new Promise((ok) => http.get({ host: "127.0.0.1", port: cfg.http_port, path, headers: { Host: host } }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok({ status: r.statusCode, body: b })); }).on("error", (e) => ok({ status: 0, body: String(e) })));
const pass = "T" + crypto.randomUUID(), tag = Date.now().toString(36).slice(-5);
const plan = (await admin("POST", "/plans", { name: "Apps " + tag, disk_mb: -1, bandwidth_mb: -1, max_domains: 5, max_subdomains: 20, max_databases: 1, max_mailboxes: 1, max_ftp: 2, max_cron: 2, max_users: 0, cpu_pct: 100, ram_mb: 1800, max_apps: 12, allow_apps: true })).id;
const user = async (name) => { const r = await admin("POST", "/users", { username: name, password: pass, role: "user", plan_id: plan }); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { id: r.id, api: c, name }; };
const a = await user("apa" + tag), b = await user("apb" + tag), dom = `${a.name}.test`;
await a.api("POST", "/domains", { kind: "domain", name: dom });
const app = async (id, who = a) => (await who.api("GET", "/apps")).find((x) => x.id === id);
const log = async (id) => (await a.api("GET", `/apps/${id}/log`)).text?.slice(-600);

// ---- Languages and templates ----
const rt = await a.api("GET", "/runtimes");
check("languages are listed", ["node", "python", "bun", "go"].every((l) => rt.runtimes.some((r) => r.lang === l)) && rt.runtimes.filter((r) => r.lang === "node").length === 3 && rt.can_install === false, rt);
if (!rt.runtimes.some((r) => r.lang === "bun" && r.version)) check("a customer cannot install a language", (await a.api("POST", "/apps", { name: "x", kind: "bun" })).status === 400 && !existsSync(`${DATA}/homes/${a.name}/apps`));
const own = await admin("POST", "/apps", { name: "Admin Node", kind: "node", cpu_pct: 20, ram_mb: 200 });
check("the administrator gets the language with the first application", !!own.id, own);
const first = await until(async () => { const x = await app(own.id, { api: admin }); return /running|failed/.test(x.state) && x; }, 240);
check("it starts by itself", first?.state === "running" && /^node-\d+$/.test(first.runtime), first);
for (const l of ["python", ...(QUICK ? [] : ["bun", "go"])]) if (!rt.runtimes.find((r) => r.name === l).version) { await admin("POST", "/components", { name: l }); await until(async () => { const j = (await admin("GET", "/runtimes")).runtimes.find((r) => r.name === l).job; return j?.state !== "running"; }, 300); }
const words = { node: "Node.js", express: "Express", next: "Next.js", nuxt: "Nuxt", flask: "Flask", fastapi: "FastAPI", bun: "Bun", go: "Go" }, ids = {};
for (const kind of QUICK ? ["node", "flask"] : Object.keys(words)) {
  const r = await a.api("POST", "/apps", { name: "My " + kind, kind, domain: `${kind}.${dom}` });
  ids[kind] = r.id;
  const x = r.id && await until(async () => { const x = await app(r.id); return /running|failed/.test(x.state) && x; }, 420);
  const page = await until(async () => { const p = await site(`${kind}.${dom}`); return p.status === 200 && p.body.includes(words[kind] + " is running") && p; }, 30);
  check(`${kind} runs behind a new subdomain`, x?.state === "running" && page, [r, x, page, await log(r.id)]);
}
const node = await until(async () => { const x = await app(ids.node); return x.ram > 0 && x; }, 10);
check("memory and processor are measured", node.ram > 5e6 && node.ram < 2e8 && node.cpu >= 0 && node.sites[0].name === `node.${dom}`, node);
check("its files belong to the customer", statSync(`${DATA}/homes/${a.name}/${node.cwd}/server.js`).uid === 70000 + a.id);
check("it is reached only through the website", (() => { const o = execFileSync("ss", ["-ltnH", `sport = :${node.port}`]).toString(); return o.includes("127.0.0.1:") && !/0\.0\.0\.0:|\*:\d+ .*\*|\[::\]/.test(o.split(/\s+/)[3]); })());

// ---- Start over, change, limits ----
await a.api("POST", "/files/save", { path: `${node.cwd}/server.js`, text: "throw 1" });
await a.api("POST", `/apps/${ids.node}/restart`);
check("a broken program shows an error page", await until(async () => (await site(`node.${dom}`)).status >= 500, 10));
await a.api("POST", `/apps/${ids.node}/install`, { clean: true });
check("starting over brings the first files back", await until(async () => (await site(`node.${dom}`)).body.includes("Node.js is running"), 60), await log(ids.node));
const hog = 'const l=[];require("http").createServer((q,s)=>{if(q.url==="/eat"){for(let i=0;i<40;i++)l.push(Buffer.alloc(8<<20,1))}if(q.url==="/spin"){const e=Date.now()+4000;while(Date.now()<e);}s.end("up "+l.length)}).listen(process.env.PORT,"127.0.0.1")';
await a.api("POST", "/files/save", { path: `${node.cwd}/server.js`, text: hog });
check("limits are saved", (await a.api("PUT", `/apps/${ids.node}`, { cpu_pct: 10, ram_mb: 128 })).status === 200 && (await app(ids.node)).ram_mb === 128);
check("a silly limit is refused", (await a.api("PUT", `/apps/${ids.node}`, { ram_mb: 5 })).status === 400);
await until(async () => (await site(`node.${dom}`)).body.startsWith("up"), 20);
await app(ids.node); const spin = site(`node.${dom}`, "/spin"); await sleep(3200);
const busy = (await app(ids.node)).cpu; await spin;
check("the processor limit holds", busy > 4 && busy < 14, busy);
await site(`node.${dom}`, "/eat");
check("too much memory ends only this application", await until(async () => /memory was full/.test((await app(ids.node)).state) || /memory was full/.test(await log(ids.node)), 10) && (await app(ids.flask)).state === "running", await app(ids.node));

// ---- Domains ----
const extra = await a.api("POST", "/domains", { kind: "subdomain", parent_id: (await a.api("GET", "/domains")).find((d) => d.name === dom).id, name: "two" });
check("another website is connected", (await a.api("POST", `/apps/${ids.flask}/domain`, { domain_id: extra.id })).domain === `two.${dom}` && (await site(`two.${dom}`)).body.includes("Flask"));
await a.api("DELETE", `/apps/${ids.flask}/domain/${extra.id}`);
check("and goes back to its own files", !(await site(`two.${dom}`)).body.includes("Flask is running") && (await site(`two.${dom}`)).status === 200);
check("nobody connects the website of another account", (await b.api("POST", "/apps", { name: "thief", kind: "node", domain: dom })).status === 400 && (await b.api("GET", "/apps")).length === 0 && !existsSync(`${DATA}/homes/${b.name}/apps/thief`));
check("nobody touches the application of another account", (await b.api("POST", `/apps/${ids.flask}/install`, { clean: true })).status === 404 && (await b.api("DELETE", `/apps/${ids.flask}?files=1`)).status === 404);

// ---- A project of the customer's own ----
const mine = await a.api("POST", "/apps", { name: "Upload me", kind: "own", domain: `mine.${dom}` });
check("an own project waits for its files", (await app(mine.id)).state === "stopped");
const save = (path, text) => a.api("POST", "/files/save", { path: `${mine.cwd}/${path}`, text });
await a.api("POST", "/files/create", { path: mine.cwd, name: "proj", dir: true });
await save("proj/package.json", JSON.stringify({ scripts: { start: "node index.js" } })); await save("proj/index.js", 'require("http").createServer((q,s)=>s.end("mine")).listen(process.env.PORT,"127.0.0.1")');
const det = await a.api("POST", `/apps/${mine.id}/install`, { detect: true });
check("the commands are found", det.command === "npm run start" && det.setup === "npm install" && (await app(mine.id)).cwd.endsWith("/proj"), det);
check("the project runs", await until(async () => (await site(`mine.${dom}`)).body === "mine", 60), await log(mine.id));

// ---- Rights ----
const set = (v) => admin("PUT", `/users/${a.id}`, { apps_access: v });
await set(-1);
check("one account can be refused", (await a.api("GET", "/me")).apps_allowed === false && (await a.api("POST", "/apps", { name: "x", kind: "node" })).status === 403);
check("its applications stop", await until(async () => (await app(ids.flask)).pid === 0, 5) && (await site(`flask.${dom}`)).status === 502);
await set(0);
check("and come back with the right", await until(async () => (await site(`flask.${dom}`)).status === 200, 30));
const closed = (await admin("POST", "/plans", { name: "No apps " + tag, disk_mb: -1, bandwidth_mb: -1, max_domains: 1, max_subdomains: 1, max_databases: 1, max_mailboxes: 1, max_ftp: 1, max_cron: 1, max_users: 0, max_apps: 1, allow_apps: false })).id;
await admin("PUT", `/users/${b.id}`, { plan_id: closed });
check("a plan without applications refuses them", (await b.api("POST", "/apps", { name: "x", kind: "node" })).status === 403);
await admin("PUT", `/users/${b.id}`, { apps_access: 1 });
check("one account can be let in", !!(await b.api("POST", "/apps", { name: "one", kind: "node" })).id);
check("the number of applications is limited", (await b.api("POST", "/apps", { name: "two", kind: "node" })).status === 403);
check("a language in use stays", (await admin("DELETE", `/components/${(await app(ids.node)).runtime}`)).status === 400);

// ---- Delete ----
const dir = `${DATA}/homes/${a.name}/${node.cwd}`;
check("deleting takes the files along when asked", (await a.api("DELETE", `/apps/${ids.node}?files=1`)).status === 200 && !existsSync(dir));
check("its website shows its own folder again", (await site(`node.${dom}`)).status === 200);
const plain = await a.api("POST", "/apps", { name: "plain", cwd: "", command: "sleep 100" });
check("a folder the panel did not make is never deleted", (await a.api("DELETE", `/apps/${plain.id}?files=1`)).status === 400 && existsSync(`${DATA}/homes/${a.name}/apps`));

// ---- FTP: every transfer takes up the TLS session of the control connection ----
await a.api("POST", "/ftp", { username: "web", password: pass, path: "" });
{
  const raw = net.connect(cfg.ftp_port, "127.0.0.1"); let buf = "", sock = raw, seen = [];
  const listen = (s) => s.on("data", (d) => (buf += d)); listen(raw);
  const reply = () => until(async () => { const m = /^(\d{3}) .*\r\n/m.exec(buf); if (m) { buf = buf.slice(m.index + m[0].length); return m[0]; } }, 5, 20);
  const cmd = (c) => (sock.write(c + "\r\n"), reply());
  await reply(); await cmd("AUTH TLS"); raw.removeAllListeners("data");
  let session; sock = tls.connect({ socket: raw, servername: "ftp.test", rejectUnauthorized: false }); sock.on("session", (s) => (session ||= s)); listen(sock); await new Promise((r) => sock.on("secureConnect", r));
  await cmd(`USER ${a.name}_web`); const inn = await cmd(`PASS ${pass}`); await cmd("PBSZ 0"); await cmd("PROT P");
  for (let i = 0; i < 5; i++) {
    const port = Number(/\|\|\|(\d+)\|/.exec(await cmd("EPSV"))?.[1]); sock.write("MLSD\r\n");
    await new Promise((done) => { const d = tls.connect({ host: "127.0.0.1", port, session, servername: "ftp.test", rejectUnauthorized: false }, () => seen.push(d.isSessionReused())); d.on("data", () => 0); d.on("close", done); d.on("error", done); setTimeout(done, 4000); });
    await reply(); await until(async () => /^226/m.test(buf), 3, 20); buf = "";
  }
  sock.destroy();
  check("FTP programs can reuse their TLS session for every transfer", inn?.startsWith("230") && seen.length === 5 && seen.every(Boolean), [inn, seen]);
}

for (const u of [a, b]) await admin("DELETE", `/users/${u.id}`);
await admin("DELETE", `/apps/${own.id}?files=1`); for (const p of [plan, closed]) await admin("DELETE", `/plans/${p}`);
check("nothing keeps running after the accounts are gone", await until(async () => { try { return !execFileSync("ps", ["-eo", "uid"]).toString().split("\n").some((l) => [a, b].some((u) => Number(l) === 70000 + u.id)); } catch { return false; } }, 10));
console.log(`\n${good} passed, ${badN} failed`); process.exit(badN ? 1 : 0);
