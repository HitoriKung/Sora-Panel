// Security: attacks on websites that were stopped, dangerous files that were found, and how strict the filter is.
import { state, h, t, get, post, put, count, when, toast, act, btn, tag, dialog, formPanel, listPanel, table, panel, head, staff, page, every, refresh, dayName, scale, svg } from "./core.js";

/** Both parts of the security pages. */
export const parts = (now, files) => h("nav", { class: "tabs", "aria-label": t("Security") }, [["", "Incidents"], ["files", "File check"]].map(([p, l]) => h("a", { href: `#/security${p && "/" + p}`, "aria-current": p === now ? "page" : null }, t(l), p === "files" && files > 0 && h("b", { class: "badge" }, count(files)))));

const DONE = { stopped: ["Blocked", "good"], seen: ["Only recorded", "warn"], found: ["Needs a look", "bad"], quarantine: ["In quarantine", "good"], cleaned: ["Cleaned", "good"] };
const MODE = { on: "Block attacks", watch: "Only record them", off: "Off" };

function perDay(days) {
  const m = new Map(days.map((d) => [d.day, d.requests])), rows = [];
  for (let i = 13; i >= 0; i--) { const day = new Date(Date.now() - i * 864e5).toISOString().slice(0, 10); rows.push({ day, n: m.get(day) || 0 }); }
  const box = h("div", { class: "chart" }), tip = h("div", { class: "tip" });
  const draw = () => {
    const W = box.clientWidth || 600, H = 180, L = 46, B = 24, T = 8, { max, step } = scale(Math.max(...rows.map((r) => r.n))), y = (v) => T + (H - T - B) * (1 - v / max), bw = (W - L) / rows.length, w = Math.min(24, bw - 2), skip = Math.ceil(rows.length / Math.max(2, Math.floor((W - L) / 70)));
    const s = svg("svg", { viewBox: `0 0 ${W} ${H}`, height: H, role: "img", "aria-label": t("Blocked requests per day") });
    for (let v = 0; v <= max; v += step) s.append(svg("line", { x1: L, x2: W, y1: y(v), y2: y(v), class: v ? "gl" : "gl base" }), svg("text", { x: L - 8, y: y(v) + 4, "text-anchor": "end" }, v >= 1000 ? `${v / 1000}k` : String(v)));
    rows.forEach((r, i) => {
      const x = L + i * bw + (bw - w) / 2, top = y(r.n), q = Math.min(4, w / 2, y(0) - top), hide = () => (tip.style.opacity = 0);
      const show = () => { tip.replaceChildren(h("b", null, dayName(r.day)), t(`${count(r.n)} attacks`)); tip.style.left = Math.min(W - 90, Math.max(90, x + w / 2)) + "px"; tip.style.top = Math.max(44, top - 8) + "px"; tip.style.opacity = 1; };
      s.append(svg("rect", { class: "hit", x: L + i * bw, y: T, width: bw, height: H - T - B, tabindex: 0, "aria-label": `${dayName(r.day)}: ${r.n}`, onmouseenter: show, onmouseleave: hide, onfocus: show, onblur: hide }));
      s.append(svg("path", { class: "b", d: r.n ? `M${x} ${y(0)}V${top + q}q0 ${-q} ${q} ${-q}H${x + w - q}q${q} 0 ${q} ${q}V${y(0)}z` : "" }));
      if (i % skip === 0) s.append(svg("text", { x: x + w / 2, y: H - 6, "text-anchor": "middle" }, dayName(r.day)));
    });
    box.replaceChildren(s, tip);
  };
  new ResizeObserver(() => box.clientWidth && box.dataset.w !== String(box.clientWidth) && ((box.dataset.w = box.clientWidth), draw())).observe(box);
  return h("div", null, box, h("details", { class: "data" }, h("summary", null, t("Show as table")), table([...rows].reverse(), [{ label: "Day", cell: (r) => dayName(r.day) }, { label: "Attacks", num: 1, cell: (r) => count(r.n) }], {}, "")));
}
async function tune(s, add) {
  const now = s.shield || {}, skip = [...(now.skip || []), ...(add && !(now.skip || []).includes(add) ? [add] : [])];
  const r = await dialog({ title: `Filter of ${s.name}`, label: "Save", text: "Attacks are turned away before they reach the website. If something of your website is blocked by mistake, let its path through.",
    fields: [{ name: "on", label: "Check requests to this website", type: "check", value: !now.off }, { name: "skip", label: "Paths that are not checked", type: "area", rows: 4, value: skip.join("\n"), placeholder: "/api/search", hint: "One per line. End with / for a whole folder. Nothing protects these paths, so add only what you need." }],
    submit: (v) => put(`/domains/${s.id}/shield`, { off: !v.on, skip: v.skip.split("\n").map((x) => x.trim()).filter(Boolean) }) });
  if (r) { toast("Saved"); refresh(); }
}

export async function incidents() {
  const x = await get("/incidents"), many = staff(), admin = state.me.user.role === "admin", week = x.days.slice(-7).reduce((n, d) => n + d.requests, 0), off = x.settings.mode === "off";
  every(30000, () => document.querySelector("dialog[open],details[open]") || refresh());
  const site = (id) => x.sites.find((s) => s.id === id), path = (p) => p.split("?")[0];
  const tile = (n, label, href, kind) => h(href ? "a" : "div", { class: "kpi" + (kind ? " " + kind : ""), href }, h("span", { class: "kt" }, t(label)), h("b", { class: "num" }, count(n)));
  return [head("Security", "Attacks on websites and dangerous files, newest first."), parts("", x.files),
    off && h("div", { class: "note bad" }, t("The filter for dangerous requests is off. Attacks reach the websites.")),
    h("div", { class: "kpis" }, tile(week, "Attacks in 7 days"), tile(x.files, "Files that need a look", "#/security/files"), admin && x.blocked != null && tile(x.blocked, "Addresses blocked now", "#/firewall")),
    week > 0 && panel("Blocked requests per day", perDay(x.days)),
    listPanel("What happened", x.rows, [
      { label: "Incident", cell: (r) => h("div", null, h("span", { class: "name" }, t(r.what)), h("div", { class: "small muted oneline" }, r.path)) },
      { label: "Website", cell: (r) => r.site || "" }, ...(many ? [{ label: "Account", cell: (r) => r.owner }] : []),
      { label: "From", cell: (r) => r.ip && h("code", null, r.ip) }, { label: "Times", num: 1, cell: (r) => count(r.n) }, { label: "Last", cell: (r) => h("span", { class: "nowrap" }, when(r.at)) },
      { label: "Result", cell: (r) => tag(...(DONE[r.done] || [r.done, ""])) },
      { acts: 1, cell: (r) => (r.kind === "request" ? site(r.domain_id) && path(r.path) !== "/" && btn("Not an attack", () => tune(site(r.domain_id), path(r.path)), { class: "quiet" }) : h("a", { class: "btn quiet", href: "#/security/files" }, t("Open"))) },
    ], { title: "Nothing has happened", text: "Blocked attacks and dangerous files appear here." }, { find: (r) => `${r.path} ${r.site} ${r.owner} ${r.ip} ${t(r.what)}` }),
    x.sites.length > 0 && listPanel("Websites", x.sites, [
      { label: "Website", cell: (s) => h("a", { class: "name", href: `#/site/${s.id}` }, s.name) }, ...(many ? [{ label: "Account", cell: (s) => s.owner }] : []),
      { label: "Attacks in 7 days", num: 1, cell: (s) => count(s.stopped) }, { label: "Filter", cell: (s) => [tag(off || s.shield.off ? "Off" : x.settings.mode === "watch" ? "Only recorded" : "On", off || s.shield.off ? "bad" : "good"), (s.shield.skip || []).length > 0 && h("span", { class: "small muted" }, " ", t(`${s.shield.skip.length} paths not checked`))] },
      { acts: 1, cell: (s) => btn("Settings", () => tune(s), { class: "quiet" }) },
    ], { title: "", text: "" }, { find: (s) => s.name + s.owner }),
    admin && formPanel("Protection of all websites", [
      { name: "shield", label: "Dangerous requests", type: "select", value: x.settings.mode, options: Object.entries(MODE), hint: "Finds SQL injection, scripts in addresses, access to files outside of the website, known attacks on WordPress, uploads of programs for attackers and attack tools." },
      { name: "upload", label: "Check new files right away", type: "check", value: x.settings.upload, hint: "Files from the file manager, FTP, websites and imports." },
      { name: "auto", label: "Put dangerous files in quarantine by themselves", type: "check", value: x.settings.auto, hint: "Only files that are surely dangerous. The owner is told and can put them back." },
    ], async (v) => { await put("/scans", v); toast("Settings saved"); refresh(); })];
}

/** Show what cleaning takes out, then do it. */
export async function cleanFile(i) {
  const x = await act(() => get(`/scans/${i.id}/preview`));
  if (!x) return false;
  if (!x.removes.length) { await dialog({ title: "This file cannot be cleaned", text: "The foreign code cannot be told apart from the rest of this file. Put it in quarantine, or bring the file back from a backup." }); return false; }
  return dialog({ title: "Take the foreign code out?", text: `This is removed from ${i.path}. The file as it is now stays in quarantine, so you can bring it back.`, label: "Clean file", wide: "wide", body: x.removes.map((r) => h("pre", { class: "log" }, r)), submit: () => post(`/scans/${i.id}/clean`) });
}
