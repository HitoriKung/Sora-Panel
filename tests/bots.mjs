// Programs without visitors, Discord bots (with a stand-in for Discord's answers), scheduled tasks and
// the walls around applications. Needs the internet for discord.js and discord.py. Run as root on a
// fresh panel that was started with SORA_TEST_DISCORD=http://127.0.0.1:18992 (debug build):
// node tests/bots.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import http from "node:http";
const [BASE, PASS, DATA] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 900))); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 400) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "") {
  return async (method, path, body) => {
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(body && { "Content-Type": "application/json" }) }, body: body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = await r.json().catch(() => ({})); Object.defineProperty(j, "status", { value: r.status, configurable: true }); return j;
  };
}
const admin = client();
if ((await admin("GET", "/setup")).needed) await admin("POST", "/setup", { username: "admin", password: PASS, components: [] });
await admin("POST", "/login", { username: "admin", password: PASS });
const pass = "T" + crypto.randomUUID(), tag = Date.now().toString(36).slice(-5);
const plan = (await admin("POST", "/plans", { name: "Bots " + tag, disk_mb: -1, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 1, max_mailboxes: 2, max_ftp: 2, max_cron: 9, max_users: 0, cpu_pct: 100, ram_mb: 1500, max_apps: 12, allow_apps: true })).id;
const user = async (name) => { const r = await admin("POST", "/users", { username: name, password: pass, role: "user", plan_id: plan }); const c = client(); await c("POST", "/login", { username: name, password: pass }); return { id: r.id, api: c, name }; };
const a = await user("bta" + tag), b = await user("btb" + tag);
for (const l of ["python"]) if (!(await admin("GET", "/runtimes")).runtimes.find((r) => r.name === l).version) { await admin("POST", "/components", { name: l }); await until(async () => { const r = (await admin("GET", "/runtimes")).runtimes.find((r) => r.name === l); return r.version || r.job?.state === "failed"; }, 300); }
const app = async (id, who = a) => (await who.api("GET", "/apps")).find((x) => x.id === id);
const log = async (id, who = a) => (await who.api("GET", `/apps/${id}/log`)).text || "";

// ---- The languages, through the administrator ----
const first = await admin("POST", "/apps", { name: "First", kind: "worker-js" });
check("a program without an address starts", (await until(async () => (await admin("GET", "/apps")).find((x) => x.id === first.id && /running|failed/.test(x.state)), 240))?.state === "running", first);
const py = await a.api("POST", "/apps", { name: "Py", kind: "worker-py" });
check("the same in Python", (await until(async () => /The program is running/.test(await log(py.id)), 120)) && (await app(py.id)).web === 0 && (await app(py.id)).open === 0, [py, await log(py.id)]);
await a.api("DELETE", `/apps/${py.id}?files=1`); await admin("DELETE", `/apps/${first.id}?files=1`);

// ---- Walls ----
await a.api("POST", "/domains", { kind: "domain", name: `${a.name}.test` });
await a.api("POST", "/files/save", { path: `domains/${a.name}.test/public_html/secret.php`, text: "top secret" });
await b.api("POST", "/domains", { kind: "domain", name: `${b.name}.test` });
const other = await b.api("POST", "/apps", { name: "Other", kind: "node" });
await until(async () => (await app(other.id, b)).state === "running", 60);
const own = await a.api("POST", "/apps", { name: "Probe", kind: "worker-js" });
await until(async () => (await app(own.id)).state === "running", 60);
const PROBE = `
const fs = require("fs"), cp = require("child_process"), net = require("net"), os = require("os");
const can = (f) => { try { const x = f(); return x === undefined ? true : x; } catch (e) { return e.code || String(e.message).split("\\n")[0]; } };
const run = (c) => { const r = cp.spawnSync("/bin/sh", ["-c", c], { encoding: "utf8" }); return r.status === 0 ? "yes" : "no"; };
const dial = (port, host = "127.0.0.1") => new Promise((ok) => { const s = net.connect(port, host, () => { s.destroy(); ok("yes"); }); s.on("error", (e) => ok(e.code)); setTimeout(() => ok("slow"), 2500); });
const H = ${JSON.stringify(DATA)} + "/homes/";
(async () => {
  const o = {
    own: can(() => { fs.writeFileSync("mine.txt", "x"); fs.mkdirSync("sub", { recursive: true }); fs.renameSync("mine.txt", "sub/mine.txt"); return fs.readFileSync("sub/mine.txt", "utf8"); }),
    tmp: can(() => fs.writeFileSync(os.tmpdir() + "/t", "x")), home: can(() => fs.writeFileSync(os.homedir() + "/t", "x")),
    site: can(() => fs.readFileSync(H + "${a.name}/domains/${a.name}.test/public_html/secret.php", "utf8")), sitewrite: can(() => fs.writeFileSync(H + "${a.name}/domains/${a.name}.test/public_html/evil.php", "x")),
    link: can(() => { try { fs.unlinkSync("l"); } catch {} fs.symlinkSync(H + "${a.name}/domains/${a.name}.test/public_html/secret.php", "l"); return fs.readFileSync("l", "utf8"); }),
    others: can(() => fs.readdirSync(H + "${b.name}").length), list: can(() => fs.readdirSync(H).length), data: can(() => fs.readFileSync(${JSON.stringify(DATA)} + "/panel.db").length), key: can(() => fs.readFileSync(${JSON.stringify(DATA)} + "/secret.key").length),
    root: can(() => fs.readdirSync("/root").length), shared: can(() => fs.writeFileSync("/tmp/sora-probe", "x")), log: can(() => fs.readdirSync("/var/log").length), conf: can(() => fs.readFileSync("/etc/shadow").length),
    cpus: os.cpus().length > 0, procs: can(() => fs.readdirSync("/proc").filter((p) => /^\\d+$/.test(p)).filter((p) => { try { return fs.readFileSync("/proc/" + p + "/environ").length > 0 && !fs.readlinkSync("/proc/" + p + "/cwd").includes("/probe"); } catch { return false; } }).length),
    space: run("unshare -U true"), mount: run("unshare -m true"), suid: run("su -c true"), kill: can(() => process.kill(${"$OTHER"}, 0)),
    neighbour: await dial(${"$PORT2"}), meta: await dial(80, "169.254.169.254"), self: await new Promise((ok) => { const s = net.createServer().listen(process.env.PORT, "127.0.0.1", async () => { ok(await dial(Number(process.env.PORT))); s.close(); }); }), net: await dial(443, "1.1.1.1"),
  };
  // Something that tries to live on after its program.
  const c = cp.spawn("setsid", ["sh", "-c", "exec sleep 98765"], { detached: true, stdio: "ignore" }); c.unref();
  console.log("PROBE " + JSON.stringify(o));
  setInterval(() => {}, 1000);
})();`;
const o2 = await app(other.id, b);
await a.api("POST", "/files/save", { path: `${own.cwd}/index.js`, text: PROBE.replace("$OTHER", o2.pid).replace("$PORT2", o2.port) });
await a.api("POST", `/apps/${own.id}/restart`);
const said = await until(async () => /PROBE (\{.*\})/.exec(await log(own.id)), 30), o = said ? JSON.parse(said[1]) : {};
check("it works in its own folder, with a home and temporary files of its own", o.own === "x" && o.tmp === true && o.home === true && o.cpus === true, [o, await log(own.id)]);
check("not in the websites of the same account, also not through a link", o.site === "EACCES" && o.sitewrite === "EACCES" && o.link === "EACCES" && !existsSync(`${DATA}/homes/${a.name}/domains/${a.name}.test/public_html/evil.php`), o);
check("not with other customers, the panel or the system", o.others === "EACCES" && o.list === "EACCES" && o.data === "EACCES" && o.key === "EACCES" && o.root === "EACCES" && o.shared === "EACCES" && o.log === "EACCES" && o.conf === "EACCES", o);
check("other programs stay out of reach", o.procs === 0 && /EPERM|ESRCH/.test(o.kill) && o.neighbour === "ECONNREFUSED" && o.meta !== "yes", o);
check("no way around through the kernel", o.space === "no" && o.mount === "no" && o.suid === "no", o);
check("the internet and itself stay reachable", o.net === "yes" && o.self === "yes", o);
const alive = () => { try { return execFileSync("pgrep", ["-u", String(70000 + a.id), "-f", "sleep 98765"]).toString().trim().length > 0; } catch { return false; } };
check("a hidden helper runs beside it", alive());
await a.api("POST", `/apps/${own.id}/stop`);
check("and ends together with the program", await until(async () => !alive(), 5));
await a.api("PUT", `/apps/${own.id}`, { open: true }); await a.api("POST", `/apps/${own.id}/start`);
check("the owner can open it to the files of the account, not further", await until(async () => { const m = [...(await log(own.id)).matchAll(/PROBE (\{.*\})/g)].at(-1), x = m && JSON.parse(m[1]); return x?.site === "top secret" && x.others === "EACCES" && x.shared === "EACCES"; }, 30), (await log(own.id)).slice(-900));
await a.api("POST", `/apps/${own.id}/stop`); await a.api("PUT", `/apps/${own.id}`, { open: false });
const cmd = async (who, body) => { const r = await who.api("POST", "/commands", body); if (r.status !== 200) return r; return until(async () => { const x = await who.api("GET", "/commands"); return x.job?.state !== "running" && x; }, 120); };
let c = await cmd(a, { app: own.id, command: `cat ${DATA}/homes/${a.name}/domains/${a.name}.test/public_html/secret.php` });
check("commands of an application follow the same rule", c.job?.state === "failed" && !c.text.includes("top secret"), c);
c = await cmd(a, { app: own.id, command: "npm --version" });
check("and npm works there", c.job?.state === "done", c);
c = await cmd(a, { app: own.id, command: "node -e require('child_process').spawn('setsid',['sleep','98765'],{detached:true,stdio:'ignore'}).unref()" });
check("a command leaves nothing behind", await until(async () => !alive(), 5), c);

// ---- A Discord bot ----
const T = `${"M".repeat(24)}.Gabcde.${"x".repeat(38)}`, T2 = `${"N".repeat(24)}.Gabcde.${"y".repeat(38)}`;
let asked = 0;
const fake = http.createServer((q, s) => {
  asked++;
  if (q.headers.authorization !== `Bot ${T}`) { s.writeHead(401); return s.end("{}"); }
  s.setHeader("content-type", "application/json");
  s.end(JSON.stringify(q.url === "/users/@me" ? { id: "111222333444555666", username: "Testbot" } : { id: "111222333444555666", approximate_guild_count: 3, flags: 1 << 19, bot_public: true }));
}).listen(18992, "127.0.0.1");
const js = await a.api("POST", "/apps", { name: "Discord", kind: "discord-js" });
check("a bot waits for its token", js.id && (await app(js.id)).state === "stopped" && (await a.api("POST", `/apps/${js.id}/start`)).status === 400, js);
let x = await a.api("GET", `/apps/${js.id}/bot`);
check("its page shows the first design", x.has_token === false && x.design?.commands?.[0]?.name === "hello", x);
check("what is no token is refused before Discord hears of it", (await a.api("PUT", `/apps/${js.id}/bot`, { token: "hello" })).status === 400 && asked === 0);
check("a token Discord does not know is not stored", (await a.api("PUT", `/apps/${js.id}/bot`, { token: T2 })).status === 400 && !(await app(js.id)).env.includes("DISCORD_TOKEN"));
x = await a.api("PUT", `/apps/${js.id}/bot`, { token: `Bot ${T}` });
check("a good one is, and the bot starts", x.bot?.name === "Testbot" && (await app(js.id)).enabled === 1, x);
x = await a.api("GET", `/apps/${js.id}/bot`);
check("the page knows servers and rights, not the token", x.bot?.servers === 3 && x.bot.messages === true && x.bot.members === false && !JSON.stringify(x).includes(T), x);
check("another account sees nothing of it", (await b.api("GET", `/apps/${js.id}/bot`)).status === 404 && (await b.api("PUT", `/apps/${js.id}/bot`, { token: T })).status === 404);
const D = { status: { presence: "idle", type: "watching", text: "you" }, welcome: { on: true, channel: "123456789012345678", text: "Hi {user}, {server} has {members}" }, commands: [{ name: "/Rules", description: "Our rules", reply: "Be kind {user} on {server}", title: "Rules", color: "#112233", private: true }, { name: "plain", reply: "just text" }], replies: [{ words: "hello", match: "contains", reply: "Hey {user}" }] };
check("a design is saved", (await a.api("PUT", `/apps/${js.id}/bot`, { design: D })).status === 200 && (await a.api("GET", `/apps/${js.id}/bot`)).design.commands[0].name === "rules");
check("a wrong one is not", (await a.api("PUT", `/apps/${js.id}/bot`, { design: { commands: [{ name: "a b", reply: "x" }] } })).status === 400 && (await a.api("PUT", `/apps/${js.id}/bot`, { design: { welcome: { on: true, channel: "general" } } })).status === 400);
check("the program tells in plain words that the token is wrong", await until(async () => /Discord does not accept the token/.test(await log(js.id)), 180), await log(js.id));
// The real library, with only the connection to Discord replaced.
const JS = `const d=require("discord.js");d.Client.prototype.login=async function(){const c=this;const i={wait:1};
const u={id:"9",toString:()=>"<@9>",bot:false},g={name:"Home",memberCount:7};c.channels={fetch:async()=>({send:async(t)=>console.log("WELCOME "+t)})};
c.emit("interactionCreate",{isChatInputCommand:()=>true,commandName:"rules",user:u,guild:g,client:c,reply:async(r)=>console.log("CARD "+JSON.stringify({t:r.embeds[0].data,f:r.flags}))});
c.emit("interactionCreate",{isChatInputCommand:()=>true,commandName:"help",user:u,guild:g,client:c,reply:async(r)=>console.log("HELP "+r.content.replace(/\\n/g,"|"))});
c.emit("messageCreate",{author:u,content:"oh HELLO there",guild:g,reply:async(t)=>console.log("REPLY "+t)});c.emit("messageCreate",{author:{...u,bot:true},content:"hello",guild:g,reply:async()=>console.log("LOOP")});
c.emit("guildMemberAdd",{toString:()=>"<@5>",guild:g});console.log("INTENTS "+c.options.intents.bitfield);setTimeout(()=>process.exit(0),300)};require("./index.js");`;
await a.api("POST", "/files/save", { path: `${js.cwd}/check.js`, text: JS });
c = await cmd(a, { app: js.id, command: "node check.js" });
check("the bot in Node.js carries the design out", /CARD \{"t":\{"title":"Rules","description":"Be kind <@9> on Home","color":1122867\},"f":64\}/.test(c.text) && /HELP .*\/ping.*\/rules.*\/plain/.test(c.text) && c.text.includes("REPLY Hey <@9>") && !c.text.includes("LOOP") && c.text.includes("WELCOME Hi <@5>, Home has 7") && /INTENTS 33283\b/.test(c.text), c);
await a.api("POST", `/apps/${js.id}/stop`);
const pb = await a.api("POST", "/apps", { name: "Discord Py", kind: "discord-py", token: T });
check("a bot in Python starts with its token at once", (await app(pb.id)).enabled === 1, pb);
check("and says the same", await until(async () => /Discord does not accept the token/.test(await log(pb.id)), 240), await log(pb.id));
await a.api("PUT", `/apps/${pb.id}/bot`, { design: D });
const PY = `import asyncio, types, discord
u=types.SimpleNamespace(mention="<@9>",bot=False);g=types.SimpleNamespace(name="Home",member_count=7)
import bot
async def go():
    class R:
        async def send_message(self,t=None,embed=None,ephemeral=False): print("CARD",embed.title if embed else t,embed.description if embed else "",ephemeral)
    i=types.SimpleNamespace(user=u,guild=g,response=R())
    for c in bot.tree.get_commands(): await c._callback(i)
    class M:
        author=u;guild=g;content="oh HELLO there"
        async def reply(self,t): print("REPLY",t)
    await bot.on_message(M())
    class C:
        async def send(self,t): print("WELCOME",t)
    bot.client.get_channel=lambda n: C()
    await bot.on_member_join(types.SimpleNamespace(mention="<@5>",guild=g)); print("INTENTS",bot.client.intents.value,bot.client.activity.name)
type(bot.client).latency=property(lambda s:0.05)
asyncio.run(go())`;
await a.api("POST", "/files/save", { path: `${pb.cwd}/check.py`, text: PY });
c = await cmd(a, { app: pb.id, command: ".venv/bin/python check.py" });
check("the bot in Python carries the design out", c.text.includes("CARD Rules Be kind <@9> on Home True") && c.text.includes("CARD just text  False") && c.text.includes("Pong! 50 ms") && c.text.includes("REPLY Hey <@9>") && c.text.includes("WELCOME Hi <@5>, Home has 7") && /INTENTS 33283 you/.test(c.text), c);
await a.api("POST", `/apps/${pb.id}/stop`); fake.close();
const mine = await a.api("POST", "/apps", { name: "Mine", kind: "own", web: false });
check("an own project can be a bot too", (await app(mine.id)).web === 0 && (await a.api("GET", `/apps/${mine.id}/bot`)).design === null);
const con = await a.api("POST", `/apps/${mine.id}/domain`, { domain: `bot.${a.name}.test` });
check("and can get an address later", con.domain === `bot.${a.name}.test` && (await app(mine.id)).web === 1 && (await a.api("PUT", `/apps/${mine.id}`, { web: false })).status === 400, con);

// ---- Scheduled tasks ----
const times = await a.api("GET", "/cron/times?schedule=" + encodeURIComponent("30 4 * * 1-5"));
check("the next times of a schedule are told", times.next?.length === 3 && times.next.every((t, i) => t % 1800 === 0 && (!i || t > times.next[i - 1])) && /^\d\d:\d\d$/.test(times.clock), times);
check("a wrong one is refused", (await a.api("GET", "/cron/times?schedule=nonsense")).status === 400);
await a.api("POST", "/files/save", { path: "task.php", text: "<?php echo 'args:'.($argv[1]??'');" });
check("a script may have arguments", (await a.api("POST", "/cron", { name: "t", kind: "php", command: "task.php one", schedule: "*/5 * * * *" })).status === 200);
const task = (await a.api("GET", "/cron"))[0];
check("the list tells the next run", task.next > Date.now() / 1000 && task.next < Date.now() / 1000 + 301, task);
await a.api("PUT", `/cron/${task.id}`, { enabled: false });
check("a task that is off has none", (await a.api("GET", "/cron"))[0].next === null);

for (const u of [a, b]) await admin("DELETE", `/users/${u.id}?files=1`);
console.log(`\n${good} passed, ${badN} failed`);
process.exit(badN ? 1 : 0);
