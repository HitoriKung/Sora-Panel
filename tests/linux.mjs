// Tests what only exists on Linux: a user per account, links that lead out of a home, mail() and limits.
// Runs as root on the server itself, against a panel that is set up or fresh.
// Usage: node tests/linux.mjs <panel url> <admin password> <data folder>
import { randomBytes } from "node:crypto";
import { readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import http from "node:http";

const BASE = process.argv[2], PASS = process.argv[3], DATA = process.argv[4];
const pw = () => randomBytes(12).toString("base64url"), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const check = (n, ok, info) => { ok ? pass++ : fail++; console.log(`${ok ? "ok  " : "FAIL"} ${n}${ok ? "" : "  -> " + JSON.stringify(info)?.slice(0, 500)}`); };
const until = async (fn, secs = 30) => { for (let i = 0; i < secs * 4; i++) { const x = await fn(); if (x) return x; await sleep(250); } return null; };
const client = (cookie = "") => async (m, p, b) => {
  const form = b instanceof FormData;
  const r = await fetch(BASE + "/api" + p, { method: m, headers: { "X-Sora": "1", Cookie: cookie, ...(!form && b && { "Content-Type": "application/json" }) }, body: form ? b : b && JSON.stringify(b) });
  const c = r.headers.get("set-cookie"); if (c) cookie = c.split(";")[0];
  const text = await r.text(); let j; try { j = JSON.parse(text); } catch { j = { text }; }
  return Array.isArray(j) ? j : { http: r.status, raw: text, ...j };
};
const signIn = async (username, password) => { const c = client(); const r = await c("POST", "/login", { username, password }); if (!r.ok) throw new Error(JSON.stringify(r)); return c; };
{
  const c = client(), q = await c("GET", "/setup");
  if (q.needed) {
    await c("POST", "/setup", { username: "admin", password: PASS, components: ["php-8.4", "mariadb"] });
    await until(async () => Object.values(await c("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900);
  }
}
const admin = await signIn("admin", PASS), cfg = (await admin("GET", "/settings")).config;
const site = (host, path = "/") => new Promise((ok, no) => { http.get({ host: "127.0.0.1", port: cfg.http_port, path, headers: { Host: host } }, (x) => { let b = ""; x.on("data", (d) => (b += d)); x.on("end", () => ok({ status: x.statusCode, body: b })); }).on("error", no); });

const plan = (await admin("POST", "/plans", { name: "Linux test", disk_mb: 500, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 2, max_mailboxes: 5, max_ftp: 5, max_cron: 50, max_users: 0, cpu_pct: 50, ram_mb: 256, allow_apps: true })).id;
const make = async (name) => {
  const p = pw(), id = (await admin("POST", "/users", { username: name, role: "user", password: p, plan_id: plan })).id, api = await signIn(name, p);
  const dom = (await api("POST", "/domains", { kind: "domain", name: `${name}.localhost` })).id;
  return { name, id, api, dom, home: `${DATA}/homes/${name}`, www: `domains/${name}.localhost/public_html`, host: `${name}.localhost` };
};
const a = await make("lina"), b = await make("lino");
const save = (u, path, text) => u.api("POST", "/files/save", { path, text });
const run = async (u, command) => {
  await u.api("POST", "/cron", { name: "t", schedule: "0 0 1 1 *", kind: "command", command });
  const j = (await u.api("GET", "/cron")).at(-1);
  await u.api("POST", `/cron/${j.id}/run`, {});
  const r = await until(async () => { const x = (await u.api("GET", "/cron")).find((x) => x.id === j.id); return x.last_status && x.last_status !== "running" && x; });
  await u.api("DELETE", `/cron/${j.id}`);
  return r;
};
const sh = (u, script) => save(u, "job.sh", script).then(() => run(u, "sh job.sh"));

// ---------- One user per account ----------
const sa = statSync(a.home), sb = statSync(b.home);
check("each home has an owner of its own", sa.uid !== sb.uid && sa.uid > 60000 && sb.uid > 60000, [sa.uid, sb.uid]);
check("homes are closed to others", (sa.mode & 0o777) === 0o700);
await save(a, `${a.www}/who.php`, `<?php file_put_contents("made.txt","x"); echo posix_geteuid()." ".get_current_user()." ".count(posix_getgroups());`);
let r = await site(a.host, "/who.php");
check("PHP runs as the customer", r.body.startsWith(`${sa.uid} `), r);
check("files made by PHP and by the panel have the same owner", statSync(`${a.home}/${a.www}/made.txt`).uid === sa.uid && statSync(`${a.home}/${a.www}/who.php`).uid === sa.uid);
await save(b, "private.txt", "secret of lino"); await save(b, `${b.www}/ok.txt`, "fine");
r = await sh(a, `id -u; cat ${b.home}/private.txt; ls ${b.home}; ls ${DATA}/homes; ls ${DATA}; cat ${DATA}/panel.db; cat ${DATA}/secret.key; ls ${DATA}/run ${DATA}/ssl ${DATA}/backups ${DATA}/mail ${DATA}/logs; cat /etc/shadow; echo end`);
check("a program runs as the customer", r.last_output.startsWith(`${sa.uid}\n`), r);
check("it sees nothing of others or of the panel", r.last_output.includes("end") && (r.last_output.match(/Permission denied/g) || []).length >= 12 && !r.last_output.includes("secret of") && !r.last_output.includes("root:"), r);
r = await sh(a, `ls -l /run/*.sock 2>/dev/null; echo 0 > /sys/fs/cgroup/cgroup.procs || echo stays; chown 0:0 job.sh || echo own; kill -0 $(pidof mariadbd) || echo nokill; touch /usr/x /etc/x || echo ro; env`);
check("it can neither leave its limits nor touch the system", ["stays", "own", "nokill", "ro"].every((w) => r.last_output.includes(`${w}\n`)), r);
check("nothing of the panel is in its environment", !/INVOCATION|NOTIFY|JOURNAL/.test(r.last_output) && r.last_output.includes(`HOME=${a.home}`), r);

// ---------- Links ----------
r = await sh(a, `cd ${a.www}; ln -s /etc/shadow s.txt; ln -s ${DATA}/secret.key k.txt; ln -s ${b.home}/private.txt p.txt; ln -s ${b.home} other; ln -s /etc etc; ln -s /etc conf; ln -s /etc/passwd w.txt; mkdir pack; ln -s ${b.home}/private.txt pack/p.txt; ln -s ${DATA}/panel.db pack/d.txt; echo in > pack/in.txt; ls`);
for (const f of ["s.txt", "k.txt", "p.txt", "w.txt", "other/private.txt", "conf/hostname", "conf/fstab", "etc/shadow", "etc/passwd"]) {
  const x = await site(a.host, "/" + f), y = await a.api("GET", `/files/read?path=${encodeURIComponent(`${a.www}/${f}`)}`), z = await a.api("GET", `/files/download?path=${encodeURIComponent(`${a.www}/${f}`)}`);
  check(`a link out of the home gives nothing: ${f}`, (x.status === 404 || (f.startsWith("etc/") && x.status === 403)) && y.http >= 400 && z.http >= 400, [x, y, z]);
}
for (const [p, n] of [["other", "x.txt"], ["etc", "cron.d"], ["etc", "x"]]) check(`nothing is written through ${p}`, (await save(a, `${a.www}/${p}/${n}`, "hacked")).http >= 400 && !existsSync(`/etc/x`) && !existsSync(`${b.home}/x.txt`));
{ const f = new FormData(); f.append("file", new Blob(["* * * * * root id\n"]), "evil"); check("no upload through a link", (await a.api("POST", `/files/upload?path=${encodeURIComponent(`${a.www}/etc`)}`, f).catch(() => ({ http: 400 }))).http >= 400 && !existsSync("/etc/evil")); }
{ const f = new FormData(); f.append("file", new Blob(["hello"]), "up.txt"); r = await a.api("POST", `/files/upload?path=${encodeURIComponent(a.www)}`, f); check("an upload belongs to the customer", r.files === 1 && statSync(`${a.home}/${a.www}/up.txt`).uid === sa.uid && (await site(a.host, "/up.txt")).body === "hello", r); }
await a.api("POST", "/files/zip", { path: a.www, names: ["pack"], name: "pack.zip" }); await a.api("POST", "/files/create", { path: a.www, name: "out", dir: true });
r = await a.api("POST", "/files/unzip", { file: `${a.www}/pack.zip`, path: `${a.www}/out` });
check("an archive leaves links out", existsSync(`${a.home}/${a.www}/out/pack/in.txt`) && !existsSync(`${a.home}/${a.www}/out/pack/p.txt`) && statSync(`${a.home}/${a.www}/out/pack/in.txt`).uid === sa.uid, r);
// A folder that keeps changing between a real one and a link, while the panel reads and writes.
await sh(a, `cd ${a.www}; mkdir real; echo mine > real/shadow; (while [ ! -e stop ]; do rm -f flip; ln -s real flip; rm -f flip; ln -s /etc flip; done) >/dev/null 2>&1 & sleep 0.1; echo`).catch(() => {});
let leaked = 0, i = 0;
const racer = (await a.api("POST", "/apps", { name: "race", cwd: a.www, command: "sh race.sh", env: "" }));
await save(a, `${a.www}/race.sh`, "while :; do rm -f flip; ln -s real flip; rm -f flip; ln -s /etc flip; done");
await sleep(2500);
for (; i < 400; i++) { const x = await Promise.all([site(a.host, "/flip/shadow"), a.api("GET", `/files/read?path=${encodeURIComponent(`${a.www}/flip/shadow`)}`), save(a, `${a.www}/flip/sora-race.txt`, "x")]); if (x[0].body.includes("root:") || x[1].raw.includes("root:")) leaked++; }
check("no race wins the rights of the panel", leaked === 0 && !existsSync("/etc/sora-race.txt"), { leaked });
await a.api("POST", `/apps/${racer.id}/stop`, {});

// ---------- Programs and limits ----------
await save(a, "two.sh", "sleep 98765 & sleep 98766"); const ap = await a.api("POST", "/apps", { name: "two", cwd: "", command: "sh two.sh", env: "" });
const mine = () => readdirSync("/proc").filter((p) => /^\d+$/.test(p)).filter((p) => { try { return statSync(`/proc/${p}`).uid === sa.uid; } catch { return false; } });
const sleeper = () => mine().filter((p) => { try { return readFileSync(`/proc/${p}/cmdline`, "utf8").includes("9876"); } catch { return false; } });
await until(() => sleeper().length === 2);
const group = readFileSync(`/proc/${sleeper()[0]}/cgroup`, "utf8").trim().split("::")[1];
check("programs sit in the group of their account", new RegExp(`/u${a.id}/a\\d+$`).test(group), group);
const lim = (f) => readFileSync(`/sys/fs/cgroup${group}/../${f}`, "utf8").trim(), cores = (await admin("GET", "/system")).now.cores;
check("the plan sets the limits", lim("memory.max") === String(256 << 20) && lim("cpu.max") === `${50 * cores * 1000} 100000`, [lim("memory.max"), lim("cpu.max")]);
const plans = (await admin("GET", "/plans")).find((p) => p.id === plan); await admin("PUT", `/plans/${plan}`, { ...plans, ram_mb: 300 });
check("a changed plan counts at once", lim("memory.max") === String(300 << 20), lim("memory.max"));
await a.api("POST", `/apps/${ap.id}/stop`, {}); check("stopping a program ends what it started", await until(() => sleeper().length === 0, 5), sleeper());

// ---------- PHP around it ----------
await a.api("POST", "/mailboxes", { local: "me", domain_id: a.dom, password: pw(), quota_mb: 5 });
await save(a, `${a.www}/mail.php`, `<?php var_dump(mail("me@${a.host}","Hi there","Line one\\n.dot","From: Web <web@${a.host}>\\r\\nBcc: nobody-else@${a.host}"));`);
r = await site(a.host, "/mail.php");
const box = (await a.api("GET", "/mailboxes")).mailboxes[0].id;
await save(a, `${a.www}/mail2.php`, `<?php var_dump(mail("me@${a.host}","Second","Text"));`); const r2 = await site(a.host, "/mail2.php");
const got = await until(async () => { const m = (await a.api("GET", `/mailboxes/${box}/messages`)).messages; return m?.length && m; }, 8);
check("PHP mail() reaches a mailbox", r2.body.includes("true") && got?.some((m) => m.subject === "Second"), [r, r2, got]);
await a.api("POST", "/databases", { name: "db", username: "db", password: "Secret-123456" });
await save(a, `${a.www}/db.php`, `<?php $m=new mysqli("localhost","lina_db","Secret-123456","lina_db"); echo $m->query("SELECT 7 AS n")->fetch_assoc()["n"]; $p=new PDO("mysql:host=localhost;dbname=lina_db","lina_db","Secret-123456"); echo $p->query("SELECT 8")->fetchColumn();`);
r = await site(a.host, "/db.php"); check("websites reach the database as localhost", r.body === "78", r);
await save(a, `${a.www}/bad.php`, `<?php error_log("note to self"); undefined_thing();`); await site(a.host, "/bad.php");
r = await until(async () => { const l = (await a.api("GET", `/domains/${a.dom}/logs?kind=error`)).text; return l?.includes("undefined_thing") && l; }, 5); check("PHP errors are in the log of the website", !!r && r.includes("note to self"), r);
await save(a, `${a.www}/out.php`, `<?php echo @file_get_contents("/etc/passwd") ? "read" : "closed";`); check("PHP stays in the home", (await site(a.host, "/out.php")).body === "closed");

// ---------- The end ----------
for (const u of [a, b]) await admin("DELETE", `/users/${u.id}`);
check("deleting an account ends its programs and files", await until(() => mine().length === 0 && !existsSync(a.home), 5), mine());
await admin("DELETE", `/plans/${plan}`);
console.log(`\n${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
