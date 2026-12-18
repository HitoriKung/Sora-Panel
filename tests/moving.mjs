// Moving in from DirectAdmin and Plesk: makes backups as those panels write them, imports them as administrator,
// reseller and customer, and looks whether the websites, databases, mail and passwords work. Needs tar, zstd, openssl.
// node tests/moving.mjs http://127.0.0.1:8880 ADMIN_PASSWORD DATA_FOLDER
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, linkSync, writeFileSync, statSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
const [BASE, PASS, DATA] = process.argv.slice(2);
let good = 0, badN = 0;
const check = (n, ok, x) => { ok ? (good++, console.log("ok  ", n)) : (badN++, console.log("FAIL", n, " ->", JSON.stringify(x)?.slice(0, 1800))); return ok; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s = 60, step = 300) => { for (const end = Date.now() + s * 1000; Date.now() < end; await sleep(step)) { const x = await f(); if (x) return x; } return null; };
function client(cookie = "") {
  const c = async (method, path, body) => {
    const form = body instanceof FormData;
    const r = await fetch(BASE + "/api" + path, { method, headers: { "X-Sora": "1", ...(cookie && { Cookie: cookie }), ...(body && !form && { "Content-Type": "application/json" }) }, body: form ? body : body && JSON.stringify(body) });
    const set = r.headers.get("set-cookie"); if (set) cookie = set.split(";")[0];
    const j = (await r.json().catch(() => ({}))) ?? {}; Object.defineProperty(j, "status", { value: r.status, configurable: true, writable: true }); return j;
  };
  return c;
}
const site = (port, host, path = "/") => new Promise((ok) => http.get({ host: "127.0.0.1", port, path, headers: { Host: host } }, (r) => { let b = ""; r.on("data", (d) => (b += d)); r.on("end", () => ok({ status: r.statusCode, body: b })); }).on("error", (e) => ok({ status: 0, body: String(e) })));
const admin = client();
{ const q = await admin("GET", "/setup");
  if (q.needed) { await admin("POST", "/setup", { username: "admin", password: PASS, components: [...(q.have.php.length ? [] : ["php-8.4"]), ...(q.have.mariadb ? [] : ["mariadb"])] }); await until(async () => Object.values(await admin("GET", "/setup/jobs")).every((j) => j.state !== "running"), 900); } }
await admin("POST", "/login", { username: "admin", password: PASS });
await until(async () => (await admin("GET", "/databases")).running, 60);
const cfg = (await admin("GET", "/settings")).config, WEB = cfg.http_port, tag = Date.now().toString(36).slice(-5), pass = "T" + crypto.randomUUID();
await admin("PUT", "/settings", { server_ip: "192.0.2.77" });
const limits = { disk_mb: 500, bandwidth_mb: -1, max_domains: 5, max_subdomains: 5, max_databases: 3, max_mailboxes: 5, max_ftp: 3, max_cron: 5, max_users: 0, cpu_pct: 100, ram_mb: 1200, max_apps: 5, allow_apps: false };
const plan = (await admin("POST", "/plans", { name: "Move " + tag, ...limits })).id, big = (await admin("GET", "/plans")).find((p) => p.name === "Reseller").id;

// ---------- Making backups ----------
const work = mkdtempSync(join(tmpdir(), "sora-moving-"));
const tree = (name, files) => { const d = join(work, name); mkdirSync(d, { recursive: true }); for (const [p, t] of Object.entries(files)) { mkdirSync(dirname(join(d, p)), { recursive: true }); writeFileSync(join(d, p), t); } return d; };
const tar = (dir, out, how = "z") => { const t = out + ".t"; execFileSync("tar", ["-C", dir, "-cf", t, "--owner=0", "--group=0", "."]); if (how === "z") execFileSync("sh", ["-c", `gzip -c "$0" > "$1"`, t, out]); else if (how === "zst") execFileSync("zstd", ["-q", "-f", t, "-o", out]); else writeFileSync(out, readFileSync(t)); rmSync(t); return out; };
const crypt = (p, kind = "-6") => execFileSync("openssl", ["passwd", kind, p]).toString().trim();
const native = (p) => "*" + createHash("sha1").update(createHash("sha1").update(p).digest()).digest("hex").toUpperCase();
const sql = (n) => `-- MySQL dump\nCREATE DATABASE /*!32312 IF NOT EXISTS*/ \`old\`;\nUSE \`old\`;\nDROP TABLE IF EXISTS \`t\`;\nCREATE TABLE \`t\` (\`a\` varchar(200)) DEFAULT CHARSET=utf8mb4;\nINSERT INTO \`t\` VALUES ('${n} สวัสดี');\n/*!50001 CREATE ALGORITHM=UNDEFINED */\n/*!50013 DEFINER=\`nobody_x\`@\`localhost\` SQL SECURITY INVOKER */\n/*!50001 VIEW \`v\` AS select \`a\` from \`t\` */;\nDELIMITER ;;\nCREATE DEFINER=\`nobody_x\`@\`localhost\` TRIGGER tr BEFORE INSERT ON t FOR EACH ROW SET NEW.a=NEW.a ;;\nDELIMITER ;\n`;
const wp = (db, u, p) => `<?php\ndefine( 'DB_NAME', '${db}' );\ndefine( 'DB_USER', '${u}' );\ndefine( 'DB_PASSWORD', '${p}' );\ndefine( 'DB_HOST', 'localhost' );\n`;
const show = `<?php require __DIR__.'/wp-config.php'; $m = new mysqli(DB_HOST, DB_USER, DB_PASSWORD, DB_NAME); $m->set_charset('utf8mb4'); echo 'DB:', $m->query('select a from v')->fetch_row()[0];`;
const letter = (s) => `From: Ann <ann@example.org>\r\nTo: info@x\r\nSubject: ${s}\r\nDate: Mon, 14 Sep 2020 10:00:00 +0000\r\n\r\nHello`;

function directadmin(user, dom, { creator = "admin", reseller = false, home = false, extra = {}, dbpass = "Db-pass-1" } = {}) {
  const b = `backup/${dom}/`, web = {
    [`domains/${dom}/public_html/index.php`]: show, [`domains/${dom}/public_html/wp-config.php`]: wp(`${user}_wp`, `${user}_wp`, dbpass), [`domains/${dom}/public_html/.user.ini`]: `auto_append_file = '/home/${user}/domains/${dom}/public_html/tail.php'\n`,
    [`domains/${dom}/public_html/tail.php`]: "<?php echo '|tail';", [`domains/${dom}/public_html/blog/index.html`]: "the blog", [`domains/${dom}/public_html/ภาพ ก.txt`]: "thai", [`domains/${dom}/logs/a.log`]: "x", [`domains/${dom}/public_html/cron.php`]: "<?php" };
  const files = { "backup/user.conf": `username=${user}\nname=Old ${user}\nemail=${user}@example.org\ndomain=${dom}\ncreator=${creator}\nusertype=${reseller ? "reseller" : "user"}\n`, "backup/.shadow": crypt("Old-Panel-Pass-1"),
    [b + "domain.conf"]: "php1_select=1\n", [b + "subdomain.list"]: "blog\n", [b + "domain.pointers"]: `alias-${dom}=type=alias\n`,
    [b + "email/passwd"]: `info:${crypt("Old-Mail-Pass-1")}:8:12::/home/${user}/imap/${dom}/info:/bin/false\nslow:$6$rounds=999999999$abcdefgh$${"a".repeat(86)}:8:12::/x:/bin/false\n`, [b + "email/quota"]: `info:52428800\n`, [b + "email/aliases"]: `sales: info, boss@example.org\n${user}: ${user}\n*: :blackhole:\n`,
    [b + `${dom}.db`]: `$TTL 14400\n@ IN SOA ns1.old.net. h.old.net. (\n 2020 14400 3600 1209600 86400 )\n${dom}. 14400 IN NS ns1.old.net.\n${dom}. 14400 IN A 198.51.100.9\nwww 14400 IN A 198.51.100.9\nshop 14400 IN A 198.51.100.9\nfar 300 IN A 203.0.113.50\n${dom}. 14400 IN MX 1 aspmx.l.google.com.\n${dom}. 14400 IN TXT "v=spf1 a mx ip4:198.51.100.9 include:_spf.google.com ~all"\nx._domainkey 14400 IN TXT "v=DKIM1; p=abc"\n_dmarc IN TXT "v=DMARC1; p=none"\n`,
    [`backup/${user}_wp.sql`]: sql(user), [`backup/${user}_wp.conf`]: `accesshosts=0=localhost\n${user}_wp=alter_priv=Y&passwd=${encodeURIComponent(native(dbpass))}&select_priv=Y\n`,
    "backup/crontab.conf": `1=*/5 * * * * /usr/local/bin/php /home/${user}/domains/${dom}/public_html/cron.php >/dev/null 2>&1\n2=0 1 * * * /home/${user}/x.sh\n`,
    [`imap/${dom}/info/Maildir/cur/1600077600.M1P1.host:2,S`]: letter("Seen one"), [`imap/${dom}/info/Maildir/new/1600077700.M1P1.host`]: letter("New one"), [`imap/${dom}/info/Maildir/.Sent/cur/1600077800.x:2,S`]: letter("Sent one"), [`imap/${dom}/info/Maildir/.Projects.2020/cur/1600077900.x:2,`]: letter("Folder one"), ...extra };
  const d = tree(`da-${user}`, home ? files : { ...files, ...web });
  const root = home ? tree(`home-${user}`, web) : d;
  symlinkSync("./public_html", join(root, `domains/${dom}/private_html`)); symlinkSync("/etc", join(root, `domains/${dom}/public_html/evil`)); symlinkSync("../../../../../etc", join(root, `domains/${dom}/public_html/evil2`));
  linkSync(join(root, `domains/${dom}/public_html/tail.php`), join(root, `domains/${dom}/public_html/zcopy.php`));
  if (home) tar(root, join(d, "backup/home.tar.zst"), "zst");
  return tar(d, join(work, `user.${creator}.${user}.tar.${home ? "zst" : "gz"}`), home ? "zst" : "z");
}
function plesk(name, { reseller, client: cust, dom }) {
  const sub = (n, files, how) => { const f = join(work, n); tar(tree(`p-${n}`, files), f, how); return readFileSync(f); }, at = `resellers/${reseller}/clients/${cust}/domains/${dom}`;
  const xml = `<?xml version="1.0" encoding="UTF-8"?>
<migration-dump xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" content-included="true" agent-name="PleskX" dump-format="panel" dump-version="18.0.60"><admin guid="a"><resellers>
<reseller name="${reseller}" contact="Rita &amp; Co"><preferences><pinfo name="email">${reseller}@example.org</pinfo></preferences><properties><password type="plain">Reseller-Pass-1</password><status><enabled/></status></properties>
<clients><client name="${cust}" contact="Joe"><preferences><pinfo name="email">not an address</pinfo></preferences><properties><password type="sym">$AES-128-CBC$abc$def</password><status><enabled/></status></properties>
<domains><domain name="${dom}" www="true"><preferences><domain-alias name="alias-${dom}" web="true" dns="true"/></preferences>
<properties><ip><ip-type>shared</ip-type><ip-address>198.51.100.9</ip-address></ip><status><enabled/></status><dns-zone type="master"><dnsrec type="A" src="${dom}." dst="198.51.100.9"/><dnsrec type="MX" src="${dom}." dst="mail.${dom}." opt="10"/><dnsrec type="TXT" src="google._domainkey.${dom}." dst="v=DKIM1; p=xyz"/></dns-zone></properties>
<mailsystem><properties><status><enabled/></status></properties><mailusers><mailuser name="info" mailbox-quota="-1"><properties><password type="plain">Plesk-Mail-1</password></properties><preferences><alias>kontakt</alias><mailbox type="mdir" enabled="true"><content><cid type="mailbox" path="${at}/mailnames/info"><content-file size="1">backup_mailbox_2012181200.tgz</content-file></cid></content></mailbox></preferences></mailuser>
<mailuser name="fwd"><preferences><redirect enabled="true">boss@example.org</redirect><mailbox enabled="false"/></preferences></mailuser></mailusers></mailsystem>
<databases><database name="Shop-DB" type="mysql" version="10.6"><content><cid type="sqldump" path="${at}/databases/Shop-DB"><content-file size="1">backup_sqldump_2012181200.tzst</content-file></cid></content><dbuser name="shop_u"><password type="sym">$AES-128-CBC$a$b</password></dbuser></database><database name="pg" type="postgresql"/></databases>
<phosting www-root="httpdocs"><content><cid type="user-data" path=""><content-file size="1">backup_user-data_2012181200.tzst</content-file></cid></content><properties><scripting php="true" php_handler_id="plesk-php83-fpm"/></properties><preferences><sysuser name="joe_sys"><password type="plain">x</password></sysuser></preferences>
<sites><site name="dev.${dom}"><phosting www-root="httpdocs/dev"/></site><site name="second-${dom}"><phosting www-root="second-${dom}"/></site></sites></phosting></domain></domains></client></clients></reseller></resellers></admin></migration-dump>`;
  const d = tree(name, { "backup_info_2012181200.xml": xml, [`${at}/backup_info_2012181200.xml`]: xml.replace(/<admin.*?<clients>/s, "<clients>").replace(/<\/clients>.*<\/admin>/s, "</clients>"),
    [`${at}/backup_user-data_2012181200.tzst`]: sub("web.tzst", { "httpdocs/index.php": show, "httpdocs/wp-config.php": wp("Shop-DB", "shop_u", "it's \\ a pass").replace("it's \\ a pass", "it\\'s a pass1"), "httpdocs/dev/index.html": "dev site", [`second-${dom}/index.html`]: "second site", "private/data.txt": "private", "logs/access_log": "x" }, "zst"),
    [`${at}/mailnames/info/backup_mailbox_2012181200.tgz`]: sub("mail.tgz", { "Maildir/cur/1600077600.M1.h:2,S": letter("From plesk"), "Maildir/.Spam/new/1600077601.M1.h": letter("Spam") }),
    [`${at}/databases/Shop-DB/backup_sqldump_2012181200.tzst`]: sub("db.tzst", { backup_sqldump_2012181200: sql("plesk") }, "zst") });
  return tar(d, join(work, name + ".tar"), "");
}
const bring = async (who, file) => { const f = new FormData(); f.append("file", new Blob([readFileSync(file)]), file.split("/").pop()); const r = await who("POST", "/moves", f); if (!r.id) return r; return until(async () => { const m = await who("GET", `/moves/${r.id}`); return m.status && m.job?.state !== "running" && (typeof m.look === "object" || m.note) && m; }, 60); };
const WHOLE = { files: true, databases: true, mail: true, dns: true, tasks: true };
const start = async (who, id, body) => { const r = await who("POST", `/moves/${id}`, { ...WHOLE, ...body }); if (r.status !== 200 && r.error) return r; return until(async () => { const m = await who("GET", `/moves/${id}`); return m.result && m; }, 120); };
const troubles = (m) => m?.result?.lines?.filter((l) => l.level === "bad");
const can = async (u, p) => { const c = client(); return (await c("POST", "/login", { username: u, password: p })).status === 200 && c; };
const pop = (user, pw) => new Promise((ok) => { const s = net.connect(cfg.pop3_port, "127.0.0.1"); let b = "", n = 0; const say = [`USER ${user}`, `PASS ${pw}`, "STAT", "QUIT"]; s.on("data", (d) => { b += d; if (n < say.length) s.write(say[n++] + "\r\n"); }); s.on("close", () => ok(b)); s.on("error", (e) => ok(String(e))); setTimeout(() => s.destroy(), 8000); });

// ---------- DirectAdmin, by the administrator ----------
const rn = "rr" + tag, un = "uu" + tag, rdom = `r${tag}.test`, udom = `u${tag}.test`;
let m = await bring(admin, directadmin(rn, rdom, { reseller: true }));
check("a DirectAdmin backup is understood", m.status_ !== 0 && m.look?.from === "DirectAdmin" && m.look.accounts[0].reseller && m.look.accounts[0].sites.length === 3, m);
check("no password or hash is shown", !/\$6\$|\$1\$|\*[0-9A-F]{40}|Old-/.test(JSON.stringify(m)), m);
check("somebody else cannot see it", (await (async () => { const x = await admin("POST", "/users", { username: "ad" + tag, password: pass, role: "admin" }); const c = client(); await c("POST", "/login", { username: "ad" + tag, password: pass }); return c("GET", `/moves/${m.id}`); })()).error);
let r = await start(admin, m.id, { accounts: [{ i: 0, to: "new", username: rn, plan_id: big }] });
check("the reseller arrives without trouble", r.result && troubles(r).length === 0, r);
let s = await site(WEB, rdom);
check("the website works with its database, old login and old password", s.body === `DB:${rn} สวัสดี`, [s, r.result.lines]);
const home = (u) => `${DATA}/homes/${u}`;
check("settings name the new folder", readFileSync(`${home(rn)}/domains/${rdom}/public_html/.user.ini`, "utf8").includes(`/homes/${rn}/domains/${rdom}/public_html/tail.php`));
check("the subdomain shows its folder", (await site(WEB, "blog." + rdom)).body === "the blog");
check("links out of the account are left out, good ones kept", !existsSync(`${home(rn)}/domains/${rdom}/public_html/evil`) && !existsSync(`${home(rn)}/domains/${rdom}/public_html/evil2`) && lstatSync(`${home(rn)}/domains/${rdom}/private_html`).isSymbolicLink());
check("a second name of a file becomes a file", readFileSync(`${home(rn)}/domains/${rdom}/public_html/zcopy.php`, "utf8") === "<?php echo '|tail';");
check("names in Thai and the time of files stay", existsSync(`${home(rn)}/domains/${rdom}/public_html/ภาพ ก.txt`) && !existsSync(`${home(rn)}/domains/${rdom}/logs`));
check("files belong to the account", statSync(`${home(rn)}/domains/${rdom}/public_html/index.php`).uid === statSync(home(rn)).uid && statSync(home(rn)).uid >= 70000);
const rita = await can(rn, "Old-Panel-Pass-1");
check("the old password of the account works", !!rita);
const boxes = (await rita("GET", "/mailboxes")).mailboxes;
check("the mailbox is here", boxes.some((b) => b.local === "info" && b.quota_mb >= 50), boxes);
check("the old password of the mailbox works", /\+OK 2 /.test(await pop(`info@${rdom}`, "Old-Mail-Pass-1")));
check("a hash that asks for endless work is replaced", r.result.logins.some((l) => l.what === "Mailbox" && l.name === `slow@${rdom}`), r.result.logins);
const info = boxes.find((b) => b.local === "info"), inbox = await rita("GET", `/mailboxes/${info.id}/messages`);
check("mail keeps its time and whether it was read", inbox.messages?.length === 2 && inbox.messages.every((x) => x.created_at.startsWith("2020-09-14")) && inbox.messages.some((x) => x.seen) && inbox.messages.some((x) => !x.seen), inbox);
check("sent mail and own folders came along", (await rita("GET", `/mailboxes/${info.id}/messages?folder=sent`)).messages?.length === 1 && (await rita("GET", `/mailboxes/${info.id}/messages?folder=${encodeURIComponent("Projects/2020")}`)).messages?.length === 1);
check("forwarders came along", (await rita("GET", "/mailboxes")).aliases.filter((a) => a.local === "sales").length === 2);
const zone = (await rita("GET", `/domains/${(await rita("GET", "/domains")).find((d) => d.name === rdom).id}/dns`)).records, rec = (n, t) => zone.filter((x) => x.name === n && x.type === t).map((x) => x.value);
check("DNS points here and keeps what is elsewhere", rec("@", "A").join() === "192.0.2.77" && rec("shop", "A").join() === "192.0.2.77" && rec("far", "A").join() === "203.0.113.50" && rec("@", "MX").join() === "aspmx.l.google.com" && !JSON.stringify(zone).includes("198.51.100.9") && rec("@", "TXT").filter((v) => v.startsWith("v=spf1")).length === 1 && rec("@", "TXT").some((v) => v.includes("_spf.google.com")) && !zone.some((x) => x.name.startsWith("x._domainkey")) && rec("_dmarc", "TXT").length === 1, zone);
const cron = await rita("GET", "/cron");
check("tasks arrive turned off, programs need the right", cron.length === 1 && cron[0].kind === "php" && !cron[0].enabled && r.result.lines.some((l) => l.what === "Scheduled task" && l.level === "warn"), cron);
check("the uploaded file is gone afterwards", !readdirSync(`${DATA}/moves`).includes(String(m.id)) && !readdirSync(`${DATA}/cache`).some((f) => /^(move-|up-)/.test(f)));
check("it cannot run twice", (await admin("POST", `/moves/${m.id}`, { ...WHOLE, accounts: [{ i: 0, to: "new", username: "x" + rn.slice(1), plan_id: big }] })).error);

m = await bring(admin, directadmin(un, udom, { creator: rn, home: true }));
check("a backup with the files packed inside is counted", m.look?.accounts[0].sites[0].files > 5, m.look);
r = await start(admin, m.id, { accounts: [{ i: 0, to: "new", username: un, plan_id: plan }] });
check("a customer lands below the reseller of the same name", troubles(r)?.length === 0 && (await admin("GET", "/users")).find((u) => u.username === un)?.parent === rn, r);
check("its website works", (await site(WEB, udom)).body === `DB:${un} สวัสดี`);

// ---------- Plesk ----------
const pr = "pr" + tag, pc = "pc" + tag, pdom = `p${tag}.test`;
const pfile = plesk("backup_info_" + tag, { reseller: pr, client: pc, dom: pdom });
m = await bring(admin, pfile);
check("a Plesk backup is understood", m.look?.from === "Plesk" && m.look.accounts.length === 2 && m.look.accounts[1].parent === pr && m.look.accounts[1].sites.map((x) => x.kind).join() === "domain,alias,subdomain,domain" && m.look.accounts[1].sites[0].mails === 2, m);
r = await start(admin, m.id, { accounts: [{ i: 1, to: "new", username: pc, plan_id: plan }, { i: 0, to: "new", username: pr, plan_id: big }] });
check("reseller and customer arrive without trouble", troubles(r)?.length === 0 && (await admin("GET", "/users")).find((u) => u.username === pc)?.parent === pr, r);
s = await site(WEB, pdom);
check("the Plesk website works, its password read from its settings", s.body === "DB:plesk สวัสดี", [s, r.result?.lines]);
check("websites inside the subscription work", (await site(WEB, "dev." + pdom)).body === "dev site" && (await site(WEB, "second-" + pdom)).body === "second site" && (await site(WEB, "alias-" + pdom)).body.startsWith("DB:"));
check("private folders stay out of reach of visitors", existsSync(`${home(pc)}/domains/${pdom}/private/data.txt`) && (await site(WEB, pdom, "/private/data.txt")).body !== "private");
check("a plain password works, an encrypted one is replaced", !!(await can(pr, "Reseller-Pass-1")) && !!(await can(pc, r.result.logins.find((l) => l.what === "Panel" && l.name === pc)?.password)), r.result?.logins);
check("Plesk mail works", /\+OK 1 /.test(await pop(`info@${pdom}`, "Plesk-Mail-1")));
check("the PHP version is taken over", (await admin("GET", "/domains")).find((d) => d.name === pdom)?.php_version === "8.3");
check("what cannot come along is said", r.result.lines.some((l) => l.text.includes("postgresql")));
check("the result says no password again in the activity log", !JSON.stringify(await admin("GET", "/audit")).includes(r.result.logins[0].password));

// ---------- Reseller and customer ----------
const ra = await can(pr, "Reseller-Pass-1"), rplan = (await ra("POST", "/plans", { name: "Own", ...limits })).id;
const q1 = directadmin("qa" + tag, `qa${tag}.test`, { creator: "other", reseller: true });
m = await bring(ra, q1);
check("a reseller cannot make resellers", (await ra("POST", `/moves/${m.id}`, { ...WHOLE, accounts: [{ i: 0, to: "new", username: "qa" + tag, plan_id: rplan }] })).status === 403);
check("nor use the plan of somebody else", await (async () => { const f = await bring(ra, directadmin("qb" + tag, `qb${tag}.test`)); const x = await start(ra, f.id, { accounts: [{ i: 0, to: "new", username: "qb" + tag, plan_id: plan }] }); return troubles(x)?.length > 0 && !(await admin("GET", "/users")).some((u) => u.username === "qb" + tag); })());
check("nor import into accounts of others", (await ra("POST", `/moves/${m.id}`, { ...WHOLE, accounts: [{ i: 0, to: String((await admin("GET", "/users")).find((u) => u.username === un).id) }] })).status === 404);
m = await bring(ra, directadmin("qc" + tag, `qc${tag}.test`, { creator: "other" }));
r = await start(ra, m.id, { accounts: [{ i: 0, to: "new", username: "qc" + tag, plan_id: rplan, parent_id: 1 }] });
check("a reseller imports a customer of its own", troubles(r)?.length === 0 && (await admin("GET", "/users")).find((u) => u.username === "qc" + tag)?.parent === pr && (await site(WEB, `qc${tag}.test`)).body.startsWith("DB:"), r);

await admin("POST", "/users", { username: "cu" + tag, password: pass, role: "user", plan_id: plan });
const cu = await can("cu" + tag, pass), cid = (await cu("GET", "/me")).user.id;
const cfile = directadmin("qd" + tag, `qd${tag}.test`);
m = await bring(cu, cfile);
check("a customer cannot make accounts", (await cu("POST", `/moves/${m.id}`, { ...WHOLE, accounts: [{ i: 0, to: "new", username: "qd" + tag, plan_id: plan }] })).status === 403);
check("a customer cannot open the import of others", (await cu("GET", "/moves/" + (m.id - 1))).status === 404 && (await cu("DELETE", "/moves/" + (m.id - 1))).status === 404);
r = await start(cu, m.id, { accounts: [{ i: 0, to: String(cid) }] });
s = await site(WEB, `qd${tag}.test`);
check("a customer imports into the own account, with new database names", troubles(r)?.length === 0 && s.body === `DB:qd${tag} สวัสดี` && (await cu("GET", "/databases")).databases[0].name === `cu${tag}_wp`, [s, r]);
writeFileSync(join(work, "cfile"), readFileSync(cfile));
m = await bring(cu, cfile);
r = await start(cu, m.id, { databases: false, accounts: [{ i: 0, to: String(cid) }] });
check("what is there already stays", r.result.lines.some((l) => l.level === "warn" && l.what === "Website"), r);
m = await bring(cu, cfile);
writeFileSync(`${home("cu" + tag)}/domains/qd${tag}.test/public_html/tail.php`, "changed");
r = await start(cu, m.id, { databases: false, over: true, accounts: [{ i: 0, to: String(cid) }] });
check("unless it should be replaced, and mail does not come twice", readFileSync(`${home("cu" + tag)}/domains/qd${tag}.test/public_html/tail.php`, "utf8").includes("|tail") && (await cu("GET", "/mailboxes")).mailboxes.find((b) => b.local === "info").unread === 1, r);
m = await bring(cu, directadmin("qe" + tag, rdom));
r = await start(cu, m.id, { accounts: [{ i: 0, to: String(cid) }] });
check("a domain of somebody else is refused", troubles(r)?.some((l) => l.name === rdom) && (await site(WEB, rdom)).body === `DB:${rn} สวัสดี`, r);

// ---------- Files that are not what they seem ----------
const odd = async (name, buf) => { writeFileSync(join(work, name), buf); const x = await bring(cu, join(work, name)); const note = x?.note || x?.error; if (x?.id) await cu("DELETE", `/moves/${x.id}`); return note; };
check("other files are refused with a reason", /not a backup/.test(await odd("a.tar.gz", "hello")) && /\.zip/.test(await odd("b.tar.gz", "PK\x03\x04aaaaaaaaaaaaaaaaaaaaa")) && /password/.test(await odd("c.tar.gz", "Salted__aaaaaaaaaaaaaaaaaaaaa")));
check("a broken file is refused", !!(await odd("d.tar.gz", readFileSync(cfile).subarray(0, 900))));
{ // Names that try to climb out
  const t = tree("climb", { "backup/user.conf": "username=x\ndomain=c.test\n", "backup/c.test/domain.conf": "", "x": "PWNED" }), f = join(work, "climb.tar");
  execFileSync("tar", ["-C", t, "-cPf", f, "--transform", "s,^x$,domains/c.test/public_html/../../../../../../../../tmp/pwned" + tag + ",", "backup", "x"]);
  m = await bring(cu, f); r = m?.look && await start(cu, m.id, { accounts: [{ i: 0, to: String(cid) }] });
  check("names cannot climb out of the account", !existsSync("/tmp/pwned" + tag) && !existsSync(`${DATA}/tmp/pwned${tag}`), r);
}
{ // A small file that would fill the disk
  const t = tree("bomb", { "backup/user.conf": `username=x\ndomain=b${tag}.test\n`, [`backup/b${tag}.test/domain.conf`]: "" }); mkdirSync(join(t, `domains/b${tag}.test/public_html`), { recursive: true });
  execFileSync("truncate", ["-s", "700M", join(t, `domains/b${tag}.test/public_html/big`)]); const f = join(work, "bomb.tar.gz"); execFileSync("sh", ["-c", `tar -C "$0" -czf "$1" .`, t, f]); rmSync(t, { recursive: true });
  m = await bring(cu, f); r = await start(cu, m.id, { accounts: [{ i: 0, to: String(cid) }] });
  check("more than the plan allows is refused", troubles(r)?.some((l) => /too little disk space/.test(l.text)) && !existsSync(`${home("cu" + tag)}/domains/b${tag}.test`), r);
}
writeFileSync(`${home("cu" + tag)}/mine.tar.gz`, readFileSync(cfile));
r = await cu("POST", "/moves/file", { path: "mine.tar.gz" });
check("a file that came by FTP can be used", r.id > 0, r);
check("but none outside of the account", (await cu("POST", "/moves/file", { path: "../admin/x" })).error && (await cu("POST", "/moves/file", { path: "/etc/passwd" })).error);

rmSync(work, { recursive: true, force: true });
const users = await admin("GET", "/users");
for (const role of ["user", "reseller", "admin"]) for (const u of users.filter((u) => u.role === role && u.username.endsWith(tag))) await admin("DELETE", `/users/${u.id}`);
console.log(`\n${good} passed, ${badN} failed`);
process.exit(badN ? 1 : 0);
