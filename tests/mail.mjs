// Mail API, sign in history, devices and the view switch. Usage: node tests/mail.mjs <panel url> <admin password> <data dir>
const [BASE, PASS, DATA] = process.argv.slice(2);
let bad = 0;
const check = (name, ok, extra) => { if (!ok) bad++; console.log(ok ? "ok" : "FAIL", name, ok ? "" : JSON.stringify(extra)?.slice(0, 400)); };
const client = (cookie = "", hdr = {}) => async (m, p, b) => { const r = await fetch(BASE + "/api" + p, { method: m, headers: { "X-Sora": "1", Cookie: cookie, "User-Agent": hdr.ua || "Mozilla/5.0 (Windows NT 10.0) Chrome/130 Safari/537", ...hdr.h, ...(b && { "Content-Type": "application/json" }) }, body: b && JSON.stringify(b) }); const c = r.headers.get("set-cookie"); if (c) cookie = c.split(";")[0]; const j = await r.json().catch(() => ({})); j.__s = r.status; return j; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const a = client(), q = await a("GET", "/setup");
await a("POST", "/setup", { username: "admin", password: PASS, components: q.have.php.length ? [] : ["php-8.4"] });
for (;;) { const j = await a("GET", "/setup/jobs"); if (Object.values(j).every((x) => x.state !== "running")) break; await sleep(500); }
// logins
const wrong = client(); await wrong("POST", "/login", { username: "admin", password: "nope-nope-nope" });
await a("POST", "/login", { username: "admin", password: PASS });
const p2 = client("", { ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Version/18.0 Mobile/15E148 Safari/604.1" }); await p2("POST", "/login", { username: "admin", password: PASS });
let logs = await a("GET", "/me/logins");
check("login history has a failure and two sign ins", logs.filter((l) => !l.ok).length === 1 && logs.filter((l) => l.ok).length === 2, logs);
let sess = await a("GET", "/me/sessions");
check("sessions carry ids", sess.length >= 2 && sess.every((s) => /^[0-9a-f]{16}$/.test(s.id)), sess);
const other = sess.find((s) => !s.current), mine = sess.find((s) => s.current);
check("own session cannot be ended here", (await a("DELETE", `/me/sessions/${mine.id}`)).__s === 400);
check("bad id refused", (await a("DELETE", `/me/sessions/zz`)).__s === 400);
check("other device signed out", (await a("DELETE", `/me/sessions/${other.id}`)).__s === 200 && (await p2("GET", "/me")).__s === 401);
// plans and accounts
const plans = await a("GET", "/plans"), plan = plans.find((p) => p.max_mailboxes !== 0) || plans[0];
const uid = (await a("POST", "/users", { username: "mailer1", role: "user", password: PASS, plan_id: plan.id })).id;
await a("POST", "/users", { username: "resel1", role: "reseller", password: PASS, plan_id: (plans.find((p) => p.name === "Reseller") || plan).id });
// view switch
const me = await a("GET", "/me");
check("me has seat", me.user.role === "admin" && me.user.seat === "admin", me.user);
const av = client(); await av("POST", "/login", { username: "admin", password: PASS });
const asUser = async (m, p, b) => { const r = await fetch(BASE + "/api" + p, { method: m, headers: { "X-Sora": "1", "X-Sora-View": "user", Cookie: av.cookie || "" } }); return r; };
const vme = await (await fetch(BASE + "/api/me", { headers: { "X-Sora": "1", "X-Sora-View": "user", Cookie: (await (async () => { const r = await fetch(BASE + "/api/login", { method: "POST", headers: { "X-Sora": "1", "Content-Type": "application/json" }, body: JSON.stringify({ username: "admin", password: PASS }) }); return r.headers.get("set-cookie").split(";")[0]; })()) } })).json();
check("user view: role user, seat admin", vme.user.role === "user" && vme.user.seat === "admin", vme.user);
const ck = (await (async () => { const r = await fetch(BASE + "/api/login", { method: "POST", headers: { "X-Sora": "1", "Content-Type": "application/json" }, body: JSON.stringify({ username: "admin", password: PASS }) }); return r.headers.get("set-cookie").split(";")[0]; })());
const vu = await fetch(BASE + "/api/users", { headers: { "X-Sora": "1", "X-Sora-View": "user", Cookie: ck } });
const vul = await vu.json().catch(() => []); check("user view lists no other accounts", vu.status === 403 || (Array.isArray(vul) && vul.every((x) => x.username === "admin")), vul);
const vs = await fetch(BASE + "/api/mail-server", { headers: { "X-Sora": "1", "X-Sora-View": "user", Cookie: ck } });
check("user view cannot open the mail server page", vs.status === 403, vs.status);
// mail
const u = client(); await u("POST", "/login", { username: "mailer1", password: PASS });
const uview = await fetch(BASE + "/api/users", { headers: { "X-Sora": "1", "X-Sora-View": "admin" } });
const dom = await u("POST", "/domains", { kind: "domain", name: "mailer1.localhost" });
check("domain created", dom.id > 0, dom);
await u("POST", "/mailboxes", { local: "info", domain_id: dom.id, password: PASS, quota_mb: 100 });
await u("POST", "/mailboxes", { local: "sales", domain_id: dom.id, password: PASS, quota_mb: 100 });
const boxes = (await u("GET", "/mailboxes")).mailboxes, mb1 = boxes.find((m) => m.local === "info"), mb2 = boxes.find((m) => m.local === "sales");
check("mailboxes", mb1.id > 0 && mb2.id > 0, [mb1, mb2]);
const att = Buffer.from("hello attachment").toString("base64");
const sent = await u("POST", `/mailboxes/${mb1.id}/messages`, { to: ["sales@mailer1.localhost"], cc: "info@mailer1.localhost", subject: "Quote 42", text: "Please see the attachment.", attachments: [{ name: "a.txt", type: "text/plain", data: att }] });
check("send with cc and attachment", sent.__s === 200 && !sent.warning, sent);
await sleep(500);
let inbox = await u("GET", `/mailboxes/${mb2.id}/messages?folder=inbox`);
check("delivered to inbox", inbox.total === 1 && inbox.messages[0].subject === "Quote 42", inbox);
const mid = inbox.messages[0].id;
const peek = await u("GET", `/messages/${mid}?peek=1`);
check("peek keeps it unread", (await u("GET", `/mailboxes/${mb2.id}/messages?unread=1`)).total === 1 && peek.attachments.length === 1 && peek.cc.includes("info@mailer1.localhost"), peek);
const full = await u("GET", `/messages/${mid}`);
check("reading marks read", (await u("GET", `/mailboxes/${mb2.id}/messages?unread=1`)).total === 0 && full.text.includes("attachment"));
check("search", (await u("GET", `/mailboxes/${mb2.id}/messages?q=Quote`)).total === 1 && (await u("GET", `/mailboxes/${mb2.id}/messages?q=zzz`)).total === 0);
await u("PUT", `/messages/${mid}`, { flagged: true });
check("star", (await u("GET", `/mailboxes/${mb2.id}/messages?flagged=1`)).total === 1);
const rep = await u("POST", `/mailboxes/${mb2.id}/messages`, { to: "info@mailer1.localhost", subject: "Re: Quote 42", text: "Thanks", reply_to: mid });
check("reply", rep.__s === 200, rep);
check("answered flag", (await u("GET", `/mailboxes/${mb2.id}/messages`)).messages[0].answered == 1);
const dr = await u("POST", `/mailboxes/${mb1.id}/messages`, { to: "", subject: "Draft one", text: "draft", draft: true });
check("save draft without recipient", dr.draft === true, dr);
const dr2 = await u("POST", `/mailboxes/${mb1.id}/messages`, { to: "sales@mailer1.localhost", subject: "Draft two", text: "draft 2", draft: true, draft_id: dr.id });
let drafts = await u("GET", `/mailboxes/${mb1.id}/messages?folder=drafts`);
check("draft replaced", drafts.total === 1 && drafts.messages[0].subject === "Draft two", drafts);
const fromDraft = await u("POST", `/mailboxes/${mb1.id}/messages`, { to: "sales@mailer1.localhost", subject: "Draft two", text: "final", draft_id: dr2.id });
check("send a draft removes it", fromDraft.__s === 200 && (await u("GET", `/mailboxes/${mb1.id}/messages?folder=drafts`)).total === 0, fromDraft);
check("sent folder", (await u("GET", `/mailboxes/${mb1.id}/messages?folder=sent`)).total === 2);
const mv = await u("PUT", `/messages/${mid}`, { folder: "junk" });
check("move to junk", (await u("GET", `/mailboxes/${mb2.id}/messages?folder=junk`)).total === 1, mv);
await u("DELETE", `/messages/${mv.id}`);
const tr = await u("GET", `/mailboxes/${mb2.id}/messages?folder=trash`);
check("delete moves to trash", tr.total === 1, tr);
await u("DELETE", `/messages/${tr.messages[0].id}`);
check("delete in trash is for good", (await u("GET", `/mailboxes/${mb2.id}/messages?folder=trash`)).total === 0);
await u("POST", `/mailboxes/${mb2.id}/read`, { folder: "inbox" });
check("read all", (await u("GET", `/mailboxes/${mb2.id}/messages?unread=1`)).total === 0);
// another account cannot see it
const r1 = client(); await r1("POST", "/login", { username: "resel1", password: PASS });
check("other account refused", (await r1("GET", `/mailboxes/${mb2.id}/messages`)).__s >= 403);
// mail records
const chk = await u("GET", `/domains/${dom.id}/mail-check`);
check("mail check lists 5 records with a DKIM key", chk.items?.length === 5 && chk.items.find((i) => i.key === "dkim").want.startsWith("v=DKIM1; k=rsa; p="), chk);
const dns = await u("GET", `/domains/${dom.id}/dns`);
const recs = dns.records || dns;
check("DKIM and DMARC in the zone", JSON.stringify(recs).includes("sora._domainkey") && JSON.stringify(recs).includes("_dmarc"), recs);
// outside mail goes to the queue when sending directly
await a("PUT", "/settings", { mail_way: "direct" });
const out = await u("POST", `/mailboxes/${mb1.id}/messages`, { to: "someone@example.invalid", subject: "Out", text: "x" });
await sleep(1500);
const ov = await a("GET", "/mail-server");
check("mail server overview", ov.way === "direct" && Array.isArray(ov.checks) && ov.checks.length === 4, ov);
check("outside mail queued or bounced", ov.queue.length >= 1 || ov.failed >= 1, { out, q: ov.queue, f: ov.failed });
if (ov.queue[0]) { check("drop from queue", (await a("DELETE", `/mail-server/queue/${ov.queue[0].id}`)).__s === 200); }
await a("PUT", "/settings", { mail_way: "off" });
// the queued file is DKIM signed
console.log(bad ? `${bad} FAILED` : "all passed");
