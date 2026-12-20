// The start pages: charts and tables for administrators, resellers and customers.
import { state, h, svg, t, icon, widget, wlist, letter, get, go, size, count, when, clock, btn, tag, table, panel, head, facts, days, dayName, barChart, scale, every, siteUrl } from "./core.js";
import { addSite } from "./site.js";
import { cards } from "./shell.js";
import { kindName, stateTag } from "./apps.js";

const link = (href, text, cls) => h("a", { href, class: cls }, text);
const pct = (n) => `${Math.round(n || 0)}%`;
const sum = (rows, k) => rows.reduce((a, r) => a + r[k], 0);
export const short = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e4 ? `${Math.round(n / 1e3)}k` : count(n));

// ---- Charts ----
/** Lines over time. rows: [{at, ...}], series: [{key, label}]; the order fixes the colour.
 *  o: {name, top: highest value, text: how a value is written, height} */
export function lineChart(rows, series, o) {
  const box = h("div", { class: "chart lines" }), tip = h("div", { class: "tip" }), say = o.text || String;
  const draw = () => {
    const W = box.clientWidth || 600, H = o.height || 200, L = o.left || 42, B = 22, T = 8, R = 6;
    if (rows.length < 2) return box.replaceChildren(h("div", { class: "empty", style: `min-height:${H}px` }, t("The first figures appear here in a few minutes.")));
    const a = rows[0].at, z = rows.at(-1).at, { max, step } = scale(o.top || Math.max(...rows.flatMap((r) => series.map((s) => r[s.key]))), o.bytes, o.top ? 4 : 4);
    const x = (v) => L + ((v - a) * (W - L - R)) / (z - a || 1), y = (v) => T + (H - T - B) * (1 - Math.min(v, max) / max);
    const s = svg("svg", { viewBox: `0 0 ${W} ${H}`, height: H, role: "img", "aria-label": t(o.name), tabindex: 0 });
    for (let v = 0; v <= max + 1e-6; v += step) s.append(svg("line", { x1: L, x2: W, y1: y(v), y2: y(v), class: v ? "gl" : "gl base" }), svg("text", { x: L - 8, y: y(v) + 4, "text-anchor": "end" }, say(v)));
    const n = Math.max(2, Math.min(6, Math.floor((W - L) / 110))), long = z - a > 172800;
    for (let i = 0; i < n; i++) { const v = a + ((z - a) * i) / (n - 1); s.append(svg("text", { x: x(v), y: H - 4, "text-anchor": i === 0 ? "start" : i === n - 1 ? "end" : "middle" }, long ? dayName(new Date(v * 1000)) : clock(v))); }
    // A pause in the figures is a gap in the line, not a slope.
    const pace = rows.slice(1).map((r, i) => r.at - rows[i].at).sort((p, q) => p - q)[Math.floor(rows.length / 2) - 1] || 1;
    series.forEach((q, i) => {
      let line = "", part = [], fill = "";
      const close = () => { if (part.length > 1) fill += `M${part[0][0]} ${y(0)}L${part.map((p) => p.join(" ")).join("L")}V${y(0)}z`; part = []; };
      rows.forEach((r, j) => { const gap = !j || r.at - rows[j - 1].at > pace * 3.5; if (gap) close(); const p = [x(r.at).toFixed(1), y(r[q.key]).toFixed(1)]; part.push(p); line += `${gap ? "M" : "L"}${p.join(" ")}`; });
      close();
      if (series.length === 1 || i === 0) s.append(svg("path", { d: fill, class: `area s${series.length > 1 ? i + 1 : ""}` }));
      s.append(svg("path", { d: line, class: `line s${series.length > 1 ? i + 1 : ""}` }));
    });
    const cross = svg("line", { y1: T, y2: H - B, class: "cross" }), dots = series.map((q, i) => svg("circle", { r: 4, class: `dotmark s${series.length > 1 ? i + 1 : ""}` }));
    s.append(cross, ...dots);
    let at = rows.length - 1;
    const show = (i) => {
      at = Math.max(0, Math.min(rows.length - 1, i));
      const r = rows[at], px = x(r.at);
      box.classList.add("on");
      cross.setAttribute("x1", px); cross.setAttribute("x2", px);
      dots.forEach((d, j) => { d.setAttribute("cx", px); d.setAttribute("cy", y(r[series[j].key])); });
      tip.replaceChildren(h("b", null, long || o.days ? when(r.at) : clock(r.at, true)), ...series.map((q, j) => h("span", { class: "tr" }, series.length > 1 && h("i", { class: "key s" + (j + 1) }), t(q.label), h("em", null, say(r[q.key], true)))));
      const w = tip.offsetWidth / 2 + 4;
      tip.style.left = Math.min(W - w, Math.max(w, px)) + "px"; tip.style.top = T + 2 + "px"; tip.style.opacity = 1;
    };
    const hide = () => { box.classList.remove("on"); tip.style.opacity = 0; };
    s.addEventListener("pointermove", (e) => { const v = a + ((e.clientX - s.getBoundingClientRect().left - L) * (z - a)) / (W - L - R); let lo = 0, hi = rows.length - 1; while (hi - lo > 1) { const m = (lo + hi) >> 1; rows[m].at < v ? (lo = m) : (hi = m); } show(v - rows[lo].at < rows[hi].at - v ? lo : hi); });
    s.addEventListener("pointerleave", hide); s.addEventListener("blur", hide); s.addEventListener("focus", () => s.matches(":focus-visible") && show(at));
    s.addEventListener("keydown", (e) => { if (e.key === "ArrowLeft" || e.key === "ArrowRight") { e.preventDefault(); show(at + (e.key === "ArrowLeft" ? -1 : 1)); } });
    box.replaceChildren(s, tip);
  };
  new ResizeObserver(() => box.clientWidth && box.dataset.w !== String(box.clientWidth) && ((box.dataset.w = box.clientWidth), draw())).observe(box);
  box.renew = (next) => { rows = next; if (!box.matches(":hover") && box.clientWidth) draw(); };
  return box;
}
const legend = (series) => h("div", { class: "legend" }, series.map((s, i) => h("span", null, h("i", { class: "key s" + (i + 1) }), t(s.label))));
/** The same figures as text, for everyone who cannot use the picture. */
const asTable = (rows, cols) => h("details", { class: "data" }, h("summary", null, t("Show as table")), h("div", { class: "datatable" }, table(rows, cols, {}, "")));
/** A part of a whole as a ring. */
export function ring(value, label, sub, href) {
  const v = Math.max(0, Math.min(100, value || 0)), c = 2 * Math.PI * 40;
  return h(href ? "a" : "div", { class: "ring", href }, h("div", { class: "dial" + (v >= 90 ? " high" : "") },
    svg("svg", { viewBox: "0 0 100 100", "aria-hidden": "true" }, svg("circle", { cx: 50, cy: 50, r: 40, class: "rt" }), svg("circle", { cx: 50, cy: 50, r: 40, class: "rv", "stroke-dasharray": `${(v * c) / 100} ${c}`, visibility: v ? "visible" : "hidden" })),
    h("b", { class: "num" }, pct(value))), h("span", null, h("strong", null, t(label)), h("small", { class: "muted" }, t(sub))));
}
/** Fourteen days in the width of a word. */
const mini = (rows) => {
  const d = days(rows, 14), top = Math.max(1, ...d.map((r) => r.hits));
  return svg("svg", { class: "mini", viewBox: "0 0 84 22", role: "img", "aria-label": t(`${count(sum(d, "hits"))} requests in 14 days`) }, ...d.map((r, i) => { const x = Math.max(r.hits ? 2 : 1, (r.hits * 20) / top); return svg("rect", { x: i * 6, y: 22 - x, width: 4, height: x, rx: 1, class: r.hits ? "" : "none" }); }));
};
/** A row of buttons of which one is on. */
export const choice = (label, list, now, fn) => {
  const box = h("div", { class: "seg", role: "group", "aria-label": t(label) }, list.map(([v, l]) => h("button", { type: "button", "aria-pressed": String(v === now), onclick: (e) => { box.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b === e.currentTarget))); fn(v); } }, t(l))));
  return box;
};
const keep = {}; // what was chosen stays while the panel is open

// ---- Parts of both pages ----
/** Requests or traffic per day, with the comparison to the time before. */
function traffic(rows, title) {
  const body = h("div"), note = h("span", { class: "muted small" });
  const draw = () => {
    const k = keep.metric || "hits", n = keep.span || 14, all = days(rows, n * 2), now = all.slice(n), was = sum(all.slice(0, n), k), is = sum(now, k), f = k === "hits" ? count : size;
    note.replaceChildren(t(k === "hits" ? `${f(is)} requests` : `${f(is)} transferred`), was > 0 && Math.round((is / was - 1) * 100) ? h("span", { class: "delta" }, t(is >= was ? `${Math.round((is / was - 1) * 100)}% more than before` : `${Math.round((1 - is / was) * 100)}% less than before`)) : "");
    body.replaceChildren(barChart(now, "Requests", { key: k, height: 200 }));
  };
  draw();
  return h("section", { class: "panel" }, h("header", null, h("div", null, h("h2", null, t(title)), note), h("div", { class: "row" }, choice("Figure", [["hits", "Requests"], ["bytes", "Traffic"]], keep.metric || "hits", (v) => { keep.metric = v; draw(); }), choice("Time", [[14, "14 days"], [30, "30 days"]], keep.span || 14, (v) => { keep.span = v; draw(); }))), h("div", { class: "body" }, body));
}
const tile = (label, ic, value, sub, href, meter) => h("a", { class: "kpi", href }, h("span", { class: "kt" }, icon(ic), t(label)), h("b", { class: "num" }, value), meter != null && h("div", { class: "bar" }, h("i", { class: meter >= 90 ? "high" : "", style: `width:${Math.min(100, meter)}%` })), h("small", { class: "muted" }, sub));
const more = (href, l = "Show all") => link(href, t(l), "small");
const listing = (title, rows, cols, empty, action) => h("section", { class: "panel dense" }, h("header", null, h("h2", null, t(title)), action), table(rows, cols, empty));
const MODE = { php: "PHP", static: "Static files", proxy: "Application", redirect: "Redirect" };
const sites = (rows, staff) => listing("Busiest websites", rows, [
  { label: "Website", cell: (d) => h("div", null, link(`#/site/${d.id}`, d.name, "name"), h("div", { class: "small muted" }, [staff && d.owner, t(MODE[d.mode]) + (d.mode === "php" && d.php_version ? ` ${d.php_version}` : ""), d.status !== "active" && t("Suspended")].filter(Boolean).join(", "))) },
  { label: "HTTPS", cell: (d) => (d.ssl_type ? tag("On", "good") : h("a", { href: `#/site/${d.id}/https`, class: "muted" }, t("Off"))) },
  { label: "14 days", cell: (d) => mini(d.days) },
  { label: "Requests", num: 1, cell: (d) => count(d.hits) }, { label: "Traffic", num: 1, cell: (d) => size(d.bytes) },
  { acts: 1, cell: (d) => h("a", { class: "btn quiet", href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener", title: t("Open website"), "aria-label": t(`Open ${d.name}`) }, icon("link")) },
], { title: "No websites yet", text: "Add a domain to get its folder, DNS zone and website.", button: btn("Add website", addSite, { class: "main", icon: "plus" }) }, h("div", { class: "row" }, h("span", { class: "muted small" }, t("Last 30 days")), more("#/sites")));
const apps = (rows, staff) => listing("Applications", rows.slice(0, 8), [
  { label: "Application", cell: (a) => h("div", null, link("#/apps", a.name, "name"), h("div", { class: "small muted" }, [staff && a.owner, kindName(a)].filter(Boolean).join(", "))) },
  { label: "Status", cell: stateTag },
  { label: "CPU", num: 1, cell: (a) => (a.cpu == null ? "" : `${a.cpu}%`) }, { label: "Memory", num: 1, cell: (a) => (a.ram == null ? "" : size(a.ram)) },
], { title: "No applications yet", text: "Node.js, Python and other programs appear here." }, more("#/apps"));
const feed = (rows, all) => h("section", { class: "panel dense" }, h("header", null, h("h2", null, t("Latest activity")), all && more("#/activity")), rows.length ? h("ul", { class: "feed" }, rows.map((r) => h("li", null, h("span", null, h("b", null, r.actor), ` ${words(r.action)} ${r.detail}`), h("span", { class: "muted nowrap small" }, when(r.at))))) : h("div", { class: "empty" }, t("Nothing has happened yet.")));
/** What somebody should look at. Every line leads to the place where it is solved. */
function attention(x, extra = []) {
  const list = problems(x, extra);
  return h("section", { class: "panel dense" }, h("header", null, h("h2", null, t("Needs attention")), list.length > 0 && h("b", { class: "badge" }, list.length)),
    list.length ? h("ul", { class: "todo" }, list.map(([k, ic, text, href]) => h("li", null, h("a", { href }, h("span", { class: "flag " + k }, icon(ic)), h("span", null, t(text)), icon("back"))))) : calm());
}
const calm = () => h("div", { class: "empty calm" }, h("span", { class: "flag good" }, icon("check")), h("b", null, t("Everything is fine")), t("Nothing needs your attention right now."));
function problems(x, extra) {
  return [...extra,
    ...x.expiring.map((d) => ["bad", "lock", `The certificate of ${d.name} ends on ${when(d.ssl_expires.slice(0, 19).replace("T", " "))}`, `#/site/${d.id}/https`]),
    x.no_https > 0 && ["warn", "lock", x.no_https === 1 ? "1 website has no HTTPS" : `${x.no_https} websites have no HTTPS`, "#/sites"],
    x.failed_tasks > 0 && ["bad", "clock", x.failed_tasks === 1 ? "1 scheduled task failed" : `${x.failed_tasks} scheduled tasks failed`, "#/tasks"],
    x.failed_backups > 0 && ["bad", "box", x.failed_backups === 1 ? "1 backup failed in the last 7 days" : `${x.failed_backups} backups failed in the last 7 days`, "#/backups"],
    !x.backup && ["warn", "box", "There is no backup yet", "#/backups"],
    x.threats > 0 && ["bad", "bug", x.threats === 1 ? "1 suspicious file" : `${x.threats} suspicious files`, "#/security/files"],
    x.suspended > 0 && ["warn", "users", x.suspended === 1 ? "1 account is suspended" : `${x.suspended} accounts are suspended`, "#/accounts"],
    state.me.tickets > 0 && ["warn", "ticket", state.me.tickets === 1 ? "1 unread ticket" : `${state.me.tickets} unread tickets`, "#/tickets"]].filter(Boolean);
}

// ---- The start page of the card layout, made for fingers ----
// Widgets of a few fixed widths on a grid of twelve columns, so the edges of every row line up.
/** A share as a bar, in the place of a ring. */
const meter = (value, label, sub, href) => { const v = Math.max(0, Math.min(100, value || 0)); return h(href ? "a" : "div", { class: "meter", href }, h("span", { class: "mt" }, h("span", null, t(label)), h("b", { class: "num" }, pct(value))), h("span", { class: "track" }, h("i", { class: v >= 90 ? "high" : "", style: `width:${v}%` })), h("small", { class: "muted" }, t(sub))); };
/** What needs a look first, then what was checked and is fine. */
const wTodo = (list, x) => {
  const fine = [x.backup && ["good", "box", `Last backup ${when(x.backup.created_at)}`, "#/backups"], !x.failed_tasks && ["good", "clock", "Scheduled tasks run without errors", "#/tasks"],
    !x.threats && ["good", "bug", "No suspicious files", "#/security/files"], !x.no_https && ["good", "lock", "Every website uses HTTPS", "#/sites"], !x.failed_backups && x.backup && ["good", "check", "No failed backups in the last 7 days", "#/backups"]].filter(Boolean);
  const all = [...list, ...fine].slice(0, Math.max(list.length, 5));
  return widget("w4", list.length ? "Needs attention" : "Everything is fine", list.length ? "warn" : "check", list.length ? 40 : 150, wlist(all.map(([k, ic, text, href]) => [href, h("span", { class: "flag " + k }, icon(ic)), t(text), null, icon("right")]), ""), list.length > 0 && h("b", { class: "badge" }, list.length));
};
const wSites = (rows, staff, span = "w4") => widget(span, "Busiest websites", "globe", 255, wlist(rows.slice(0, 5).map((d) => [`#/site/${d.id}`, letter(d.name), d.name, [staff && d.owner, d.ssl_type ? "HTTPS" : t("Without HTTPS")].filter(Boolean).join(" · "), h("span", null, h("b", { class: "num" }, short(d.hits)), h("small", { class: "muted" }, t("requests")))]), "No websites yet"), more("#/sites"));
const wApps = (rows, staff, span = "w4") => widget(span, "Applications", "app", 295, wlist(rows.slice(0, 5).map((a) => ["#/apps", letter(a.name), a.name, [staff && a.owner, kindName(a)].filter(Boolean).join(" · "), stateTag(a)]), "No applications yet"), more("#/apps"));
const wFeed = (rows, all, span = "w4") => widget(span, "Latest activity", "list", 265, wlist(rows.slice(0, 5).map((r) => [null, letter(r.actor), h("span", null, h("b", null, r.actor), ` ${words(r.action)} ${r.detail}`), when(r.at)]), "Nothing has happened yet."), all && more("#/activity"));
const wTraffic = (rows, title, span = "w8") => { const d = days(rows, 14); return widget(span, title, "pulse", 170, barChart(d, "Requests", { key: "hits", height: 200 }), h("span", { class: "muted small" }, t(`${count(sum(d, "hits"))} requests`))); };
/** A greeting, the most used actions and what needs a look, every tool as an icon, then the details. */
function board(sub, top, numbers, quick, rest) {
  const hr = new Date().getHours(), [find, tools] = cards(numbers, true), lang = Look.get().lang;
  const day = new Date().toLocaleDateString(lang === "th" ? "th-TH" : "en-GB", { weekday: "long", day: "numeric", month: "long" });
  const press = ([label, ic, hue, to]) => {
    const kids = [h("span", { class: "q" }, icon(ic)), h("span", null, t(label))];
    return typeof to === "string" ? h("a", { href: to, style: `--hue:${hue}` }, kids) : h("button", { type: "button", style: `--hue:${hue}`, onclick: to }, kids);
  };
  return h("div", { class: "board" },
    h("div", { class: "hello" }, h("div", null, h("div", { class: "eyebrow" }, h("h1", null, t("Overview")), h("span", null, day)), h("p", { class: "greet" }, t(`${hr < 12 ? "Good morning" : hr < 18 ? "Good afternoon" : "Good evening"}, ${state.me.user.username}`)), sub && h("p", { class: "muted" }, sub)), find),
    h("div", { class: "bento" }, widget("w4", "Quick actions", "spark", 305, h("div", { class: "quick" }, quick.filter(Boolean).map(press))), ...top,
      h("section", { class: "wid w12 sheet" }, tools), ...rest.filter(Boolean)));
}

// ---- Administrators ----
const LOAD = [{ key: "cpu", label: "Processor" }, { key: "mem", label: "Memory" }], NET = [{ key: "rx", label: "Received" }, { key: "tx", label: "Sent" }];
export async function adminHome() {
  const [s, x, first] = await Promise.all([get("/system"), get("/dashboard"), get(`/system/load?range=${keep.range && keep.range !== "live" ? keep.range : "24h"}`)]);
  const c = s.counts, up = s.now.uptime || 0, shown = s.services.filter((v) => v.name !== "phpmyadmin" || s.phpmyadmin), down = shown.filter((v) => !v.running && v.name !== "mysql");
  const past = (m) => m.history.map((p) => ({ at: p[0], cpu: p[1], mem: p[2], rx: p[3], tx: p[4] }));
  keep.range ||= first.length > 3 ? "24h" : "live";
  let rows = keep.range === "live" ? past(s) : first;
  const rate = (v) => `${size(v)}/s`;
  const load = lineChart(rows, LOAD, { name: "Processor and memory", top: 100, text: (v) => pct(v), height: 210 }), net = lineChart(rows, NET, { name: "Network", bytes: 1, text: (v, full) => (full ? rate(v) : size(v)), left: 56, height: 160 });
  const asRows = h("div"), draw = () => {
    load.renew(rows); net.renew(rows);
    asRows.replaceChildren(asTable([...rows].reverse().filter((_, i) => i % Math.ceil(rows.length / 60) === 0), [{ label: "Time", cell: (r) => when(r.at) }, { label: "Processor", num: 1, cell: (r) => pct(r.cpu) }, { label: "Memory", num: 1, cell: (r) => pct(r.mem) }, { label: "Received", num: 1, cell: (r) => rate(r.rx) }, { label: "Sent", num: 1, cell: (r) => rate(r.tx) }]));
  };
  draw();
  const touch = Look.get().layout === "cards", gauge = touch ? meter : ring;
  const dials = h("div", { class: touch ? "meters" : "dials" }), dial = (m) => {
    const n = m.now, used = n.disk_total - n.disk_free;
    dials.replaceChildren(gauge(n.cpu, "Processor", `${n.cores} threads`), gauge((n.mem_used * 100) / n.mem_total, "Memory", `${size(n.mem_used)} of ${size(n.mem_total)}`), gauge((used * 100) / n.disk_total, "Disk", `${size(used)} of ${size(n.disk_total)}`));
  };
  dial(s);
  every(5000, async () => { try { const m = await get("/system"); dial(m); if (keep.range === "live") { rows = past(m); load.renew(rows); net.renew(rows); } } catch { /* the next page load reports it */ } });
  const pick = async (v) => { keep.range = v; const r = v === "live" ? past(await get("/system")) : await get(`/system/load?range=${v}`); if (keep.range === v) { rows = r; draw(); } };
  const todo = [!s.php_versions.length && "PHP", !s.mariadb && state.me.server.mysql[0] === "127.0.0.1" && "MariaDB"].filter(Boolean), today = days(x.traffic, 1)[0], month = days(x.traffic, 30);
  const numbers = { sites: count(c.domains), databases: count(c.databases), email: count(c.mailboxes), accounts: count(c.users + c.resellers), apps: count(x.apps.length) };
  const now = h("section", { class: "panel" }, h("header", null, h("h2", null, t("Right now"))), dials), todoBox = attention(x, down.map((v) => ["bad", "power", `${v.label} is not running`, "#/services"]));
  const about = up > 172800 ? `${s.now.host || "Server"}, ${s.now.os || ""}. Running for ${Math.floor(up / 86400)} days.` : `${s.now.host || "Server"}, ${s.now.os || ""}. Running for ${Math.floor(up / 3600)} hours.`;
  const missing = todo.length > 0 && h("div", { class: "note row", style: "justify-content:space-between" }, h("span", null, t(`Not installed yet: ${todo.join(", ")}. Websites and databases need it.`)), h("a", { class: "btn main", href: "#/software" }, t("Install now")));
  if (touch) return [missing, board(t(about), [widget("w4", "Right now", "chip", 220, dials), wTodo(problems(x, down.map((v) => ["bad", "power", `${v.label} is not running`, "#/services"])), x)], numbers,
    [["Add website", "plus", 255, addSite], ["Accounts", "users", 275, "#/accounts"], ["Files", "folder", 75, "#/files"], ["Backups", "box", 20, "#/backups"], ["Services", "power", 25, "#/services"], ["Support tickets", "ticket", 320, "#/tickets"]], [
      widget("w8", "Server load", "pulse", 280, [legend(LOAD), load], choice("Time", [["live", "Live"], ["24h", "24 hours"], ["7d", "7 days"], ["30d", "30 days"]], keep.range, pick)),
      widget("w4", "Services", "power", 25, wlist(shown.map((v) => ["#/services", h("span", { class: "flag " + (v.running ? "good" : "bad") }, icon("power")), t(v.label), v.port ? t(`Port ${v.port}`) : "", tag(v.running ? "Running" : "Stopped", v.running ? "good" : "bad")]), ""), more("#/services")),
      wTraffic(x.traffic, "Traffic of all websites"), wSites(x.sites, true),
      widget("w4", "Largest accounts", "users", 275, wlist(x.accounts.slice(0, 5).map((u) => [u.id === state.me.user.id ? "#/profile" : `#/account/${u.id}`, letter(u.username), u.username, u.plan || t("No limit"), h("b", { class: "num" }, size(u.disk))]), "No accounts yet"), more("#/accounts")),
      wApps(x.apps, true), wFeed(x.recent, true, "w4 tfull")])];
  return [
    head("Overview", up > 172800 ? `${s.now.host || "Server"}, ${s.now.os || ""}. Running for ${Math.floor(up / 86400)} days.` : `${s.now.host || "Server"}, ${s.now.os || ""}. Running for ${Math.floor(up / 3600)} hours.`, btn("Add website", addSite, { class: "main", icon: "plus" })),
    missing,
    h("div", { class: "kpis" },
      tile("Websites", "globe", count(c.domains), t(x.no_https ? `${c.domains - x.no_https} with HTTPS` : "All with HTTPS"), "#/sites"),
      tile("Accounts", "users", count(c.users + c.resellers), t(`${c.users} customers, ${c.resellers} resellers`), "#/accounts"),
      tile("Databases", "db", count(c.databases), t(s.mariadb ? "MariaDB" : "Not installed"), "#/databases"),
      tile("Mailboxes", "mail", count(c.mailboxes), t("On all domains"), "#/email"),
      tile("Applications", "app", count(x.apps.length), t(`${x.apps.filter((a) => a.state === "running").length} running`), "#/apps"),
      tile("Requests today", "list", short(today.hits), t(`${size(sum(month, "bytes"))} in 30 days`), "#/sites")),
    h("div", { class: "cols wide" }, h("div", { class: "pile" },
      h("section", { class: "panel" }, h("header", null, h("h2", null, t("Server load")), h("div", { class: "row" }, legend(LOAD), choice("Time", [["live", "Live"], ["24h", "24 hours"], ["7d", "7 days"], ["30d", "30 days"]], keep.range, pick))), h("div", { class: "body" }, load, h("div", { class: "subhead" }, h("h3", null, t("Network")), legend(NET)), net, asRows)),
      traffic(x.traffic, "Traffic of all websites"), sites(x.sites, true), feed(x.recent, true)),
      h("div", { class: "pile" }, now, todoBox,
        listing("Services", shown, [{ label: "Service", cell: (v) => h("span", { class: "name" }, t(v.label)) }, { label: "Port", num: 1, cell: (v) => v.port || "" }, { label: "Status", cell: (v) => tag(v.running ? "Running" : "Stopped", v.running ? "good" : "bad") }], {}, more("#/services")), accounts(x.accounts), apps(x.apps, true))),
  ];
}
const accounts = (rows) => listing("Largest accounts", rows, [
  { label: "Account", cell: (u) => h("div", null, link(u.id === state.me.user.id ? "#/profile" : `#/account/${u.id}`, u.username, "name"), h("div", { class: "small muted" }, u.plan || t("No limit"))) },
  { label: "Disk space", cell: (u) => h("div", { class: "cellbar" }, h("span", { class: "num" }, size(u.disk)), u.role !== "admin" && u.disk_mb > 0 && h("div", { class: "bar" }, h("i", { class: u.disk >= u.disk_mb * 943718 ? "high" : "", style: `width:${Math.min(100, u.disk / u.disk_mb / 10485.76)}%` }))) },
  { label: "Traffic", num: 1, cell: (u) => size(u.bytes) },
], { title: "No accounts yet", text: "" }, more("#/accounts"));

// ---- Customers and resellers ----
const MORE = [["ftp", "FTP accounts"], ["cron", "Scheduled tasks"]];
export async function userHome() {
  const [me, x] = await Promise.all([get("/me"), get("/dashboard")]), u = me.user, s = me.server, use = me.usage, staff = u.role === "reseller";
  state.me = me;
  // A subdomain is a website too, although a plan counts the two apart.
  const { domains: a, subdomains: b } = use;
  use.sites = { used: a.used + b.used, limit: a.limit < 0 || b.limit < 0 ? -1 : a.limit + b.limit };
  const n = (k) => (use[k] ? (use[k].limit === -1 ? count(use[k].used) : `${count(use[k].used)} / ${count(use[k].limit)}`) : null);
  const share = ({ used, limit }) => (limit > 0 ? (used * 100) / limit : limit === 0 && used ? 100 : 0);
  const numbers = { sites: n("sites"), databases: n("databases"), email: n("mailboxes"), ftp: n("ftp"), tasks: n("cron"), apps: n("apps"), accounts: n("users"), files: size(use.disk.used) };
  const kpi = (k, label, ic, href) => { const v = use[k]; return tile(label, ic, count(v.used), t(v.limit === -1 ? "No limit" : `of ${count(v.limit)}`), href, v.limit === -1 ? null : share(v)); };
  const touch = Look.get().layout === "cards", gauge = touch ? meter : ring;
  // What the plan gives, in the terms customers buy it in. Processor and memory stay with the administrator.
  const of = (v, f = size) => (v.limit === -1 ? `${f(v.used)}, no limit` : `${f(v.used)} of ${f(v.limit)}`);
  const dials = h("div", { class: touch ? "meters" : "dials" }, gauge(share(use.disk), "Disk space", of(use.disk), "#/files"), gauge(share(use.bandwidth), "Traffic this month", of(use.bandwidth), "#/sites"),
    gauge(share(use.sites), "Websites", of(use.sites, count), "#/sites"), staff ? gauge(share(use.users), "Customers", of(use.users, count), "#/accounts") : gauge(share(use.databases), "Databases", of(use.databases, count), "#/databases"));
  const disk = x.disk.map((d) => ({ at: Date.parse(d.day + "T00:00Z") / 1000, bytes: d.bytes }));
  const near = [["disk", "Disk space is almost full", "#/files"], ["bandwidth", "The traffic of this month is almost used up", "#/sites"]].filter(([k]) => use[k].limit > 0 && share(use[k]) >= 90).map(([, l, href]) => ["bad", "chip", l, href]);
  const connection = facts([
    ["Server address", s.ip || location.hostname],
    s.ns1 && ["Name servers", [s.ns1, s.ns2].filter(Boolean).join(", ")],
    ["MySQL host", h("code", null, `${s.mysql[0]}:${s.mysql[1]}`)],
    ["FTP", t(`Port ${s.ftp_port}, with TLS`)],
    ["Incoming mail", `IMAP ${s.imaps_port}, POP3 ${s.pop3s_port} (TLS)`],
    ["Outgoing mail", `SMTP ${s.smtps_port} (TLS), ${s.submission_port} (STARTTLS)`],
    ["PHP versions", me.php.join(", ") || t("None installed yet")],
    x.backup && ["Last backup", when(x.backup.created_at)],
  ]);
  if (touch) {
    const others = staff ? x.accounts.filter((a) => a.id !== u.id) : [];
    const low = [staff && widget("w4", "Customers", "users", 275, wlist(others.slice(0, 5).map((a) => [`#/account/${a.id}`, letter(a.username), a.username, a.plan || t("No limit"), h("b", { class: "num" }, size(a.disk))]), "No customers yet"), more("#/accounts")),
      (staff || x.apps.length > 0) && "apps", "feed", "info"].filter(Boolean), span = low.length >= 3 ? "w4" : "w6";
    const made = { apps: () => wApps(x.apps, staff, span), feed: () => wFeed(x.recent, false, span), info: () => widget(span, "Connection details", "link", 200, connection) };
    return [board(u.plan && t(`Plan: ${u.plan}`), [widget("w4", "Your plan", "chip", 220, dials, u.plan && h("span", { class: "muted small" }, u.plan)), wTodo(problems(x, near), x)], numbers,
      [["Add website", "plus", 255, addSite], ["Files", "folder", 75, "#/files"], ["Databases", "db", 160, "#/databases"], staff ? ["Customers", "users", 275, "#/accounts"] : ["Email", "mail", 235, "#/email"], ["Backups", "box", 20, "#/backups"], state.me.ai ? ["Connect an AI", "spark", 305, "#/mcp"] : ["Support tickets", "ticket", 320, "#/tickets"]],
      [wTraffic(x.traffic, staff ? "Traffic of all websites" : "Traffic of your websites"), wSites(x.sites, staff), ...low.slice(0, 3).map((w) => (typeof w === "string" ? made[w]() : w))])];
  }
  const plan = h("section", { class: "panel" }, h("header", null, h("h2", null, t("Your plan")), u.plan && h("span", { class: "muted small" }, u.plan)), dials), todoBox = attention(x, near);
  return [
    head("Overview", u.plan ? `Plan: ${u.plan}` : null, h("a", { class: "btn", href: "#/files" }, icon("folder"), t("Files")), btn("Add website", addSite, { class: "main", icon: "plus" })),
    h("div", { class: "kpis" }, staff && kpi("users", "Customers", "users", "#/accounts"), kpi("sites", "Websites", "globe", "#/sites"), kpi("databases", "Databases", "db", "#/databases"), kpi("mailboxes", "Mailboxes", "mail", "#/email"), kpi("apps", "Applications", "app", "#/apps"), MORE.slice(0, staff ? 1 : 2).map(([k, l]) => kpi(k, l, k === "ftp" ? "ftp" : "clock", k === "ftp" ? "#/ftp" : "#/tasks"))),
    h("div", { class: "cols wide" }, h("div", { class: "pile" }, traffic(x.traffic, staff ? "Traffic of all websites" : "Traffic of your websites"), sites(x.sites, staff), staff && accounts(x.accounts.filter((a) => a.id !== u.id)), feed(x.recent)),
      h("div", { class: "pile" }, plan, todoBox,
        h("section", { class: "panel" }, h("header", null, h("div", null, h("h2", null, t("Disk space")), h("span", { class: "muted small" }, t("Last 30 days"))), h("b", { class: "num" }, size(use.disk.used))),
        h("div", { class: "body" }, lineChart(disk, [{ key: "bytes", label: "Disk space" }], { name: "Disk space", bytes: 1, text: (v) => size(v), left: 56, height: 170, days: 1 }))),
        (staff || x.apps.length > 0) && apps(x.apps, staff),
        panel("Connection details", connection))),
  ];
}

// ---- Names of what happened ----
const WORDS = { login: "signed in", "login.failed": "failed to sign in", "login.as": "signed in as", "user.create": "created account", "user.delete": "deleted account", "user.suspend": "suspended", "user.activate": "activated", "user.update": "changed account", "domain.create": "added website", "domain.delete": "deleted website", "domain.update": "changed website", "password.change": "changed their password", "settings.update": "changed the server settings", "component.install": "installed", "database.create": "created database", "database.delete": "deleted database", "backup.create": "started a backup of", "files.save": "edited a file in", "files.upload": "uploaded to" };
Object.assign(WORDS, {
  setup: "set up this panel", "ticket.create": "opened ticket", "ticket.reply": "answered ticket", "ticket.close": "closed ticket", "ticket.reopen": "opened again ticket", "ticket.delete": "deleted ticket",
  "brand.update": "changed the branding", "brand.logo": "changed the logo", "drive.settings": "changed the Google Drive settings", "drive.start": "started to connect Google Drive", "drive.disconnect": "disconnected Google Drive", "drive.restore": "restored from Google Drive", "drive.delete": "deleted from Google Drive", "drive.key.show": "looked at the recovery key", "drive.key.replace": "replaced the recovery key",
  "app.create": "added application", "app.update": "changed application", "app.delete": "deleted application", "app.start": "started application", "app.stop": "stopped application", "app.restart": "restarted application", "app.install": "reinstalled application", "app.connect": "connected application", "app.disconnect": "disconnected application",
  "backup.delete": "deleted backup", "backup.import": "uploaded a backup for", "backup.place": "imported files or databases from", "ai.connect": "connected an AI:", "ai.disconnect": "disconnected an AI:", "ai.change": "changed what an AI may do:", "ai.settings": "changed who may connect an AI:", "ai.reused": "ended a connection because an old key was used again:", "ai.tool": "made a change.", "backup.schedule": "changed the backup schedule of", "files.restore": "put back files in", "files.purge": "deleted for good in", "files.chmod": "changed the permissions in", "backup.download": "downloaded backup", "backup.restore": "restored backup", "component.remove": "removed", "database.export": "exported database", "database.import": "imported into database", "database.phpmyadmin": "opened in phpMyAdmin", "dbuser.create": "created database user", "dbuser.delete": "deleted database user", "dbuser.password": "changed the password of database user",
  "dns.add": "added DNS record", "dns.update": "changed DNS record", "dns.delete": "deleted DNS record", "dns.reset": "restored the DNS defaults of", "files.copy": "copied files in", "files.move": "moved files in", "files.rename": "renamed a file in", "files.delete": "deleted files in", "files.create": "created a file in", "files.zip": "compressed files in", "files.unzip": "extracted an archive in",
  "firewall.allow": "trusted", "firewall.block": "blocked", "guard.block": "blocked automatically", "guard.settings": "changed the protection", "firewall.unblock": "unblocked", "forwarder.create": "added forwarder", "forwarder.delete": "deleted forwarder", "ftp.create": "created FTP account", "ftp.update": "changed FTP account", "ftp.delete": "deleted FTP account", "mailbox.create": "created mailbox", "mailbox.update": "changed mailbox", "mailbox.delete": "deleted mailbox",
  "plan.create": "created plan", "plan.update": "changed plan", "plan.delete": "deleted plan", "protect.save": "protected a folder of", "protect.delete": "removed a protected folder of", "redirect.save": "added a redirect to", "redirect.delete": "deleted a redirect of", "sessions.end": "signed out other devices", "service.start": "started service", "service.stop": "stopped service", "service.restart": "restarted service",
  "ssl.self": "created a certificate for", "ssl.upload": "uploaded a certificate for", "ssl.remove": "removed the certificate of", "task.create": "added task", "task.update": "changed task", "task.delete": "deleted task", "task.run": "ran task", "wordpress.install": "installed WordPress on",
  "deploy.connect": "connected GitHub with", "deploy.run": "updated from GitHub", "command.run": "ran a command in", "command.stop": "ended a command", "deploy.disconnect": "disconnected GitHub from", "app.input": "sent a line to application", "scan.start": "started a security check", "scan.safe": "marked as safe", "scan.unsafe": "reported again", "scan.trash": "moved to the trash",
  "announcement.create": "published announcement", "announcement.update": "changed announcement", "announcement.delete": "deleted announcement", "domain.close": "closed for maintenance", "domain.open": "opened again", "domain.repair": "repaired", "brand.look": "changed the default look",
  "safety.change": "changed the security settings", "codes.new": "made new recovery codes", "2fa.enable": "turned on two-step sign in", "2fa.disable": "turned off two-step sign in", "passkey.add": "added a passkey", "passkey.remove": "removed a passkey", "password.reset": "set a new password", "password.forgot": "asked for a new password", "email.change": "changed the email address", "session.end": "signed out a device",
  "helper.invite": "invited helper", "helper.accept": "accepted an invitation", "helper.change": "changed helper", "helper.remove": "removed helper", "helper.leave": "stopped helping", "helper.open": "opened as a helper", "shield.site": "changed the protection of", "push.on": "turned on notifications for a device", "domain.php": "changed PHP of", "domain.hotlink": "changed the image protection of", "domain.errors": "changed the error pages of", "database.index": "added an index to",
  "token.create": "created API token", "token.delete": "deleted an API token", "ssl.letsencrypt": "requested a certificate for",
});
export const words = (a) => (WORDS[a] ? t(WORDS[a]) : a.replaceAll(".", " "));
