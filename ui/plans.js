// Plans: what an account may use. A list of cards and one page to create or change a plan.
import { state, h, t, icon, get, post, put, del, size, count, toast, btn, tag, confirmDo, panel, head, page, go, refresh } from "./core.js";

const MB = 1048576;
const isAdmin = () => state.me.user.role === "admin";
/** Sizes instead of exact processor and memory numbers: a share of what the owner of the plan has. */
const LEVELS = {
  small: ["Small", "1/8", "For blogs and small company websites."],
  medium: ["Medium", "1/4", "For busier websites and small online shops."],
  large: ["Large", "1/2", "For online shops, Laravel and applications."],
  full: ["Everything", "all", "Up to everything the owner of the plan has."],
};
/** Counted things of a plan: [column, label, icon]. */
const COUNTS = [["max_domains", "Websites", "globe"], ["max_subdomains", "Subdomains", "branch"], ["max_databases", "Databases", "db"], ["max_mailboxes", "Mailboxes", "mail"], ["max_ftp", "FTP accounts", "ftp"], ["max_cron", "Scheduled tasks", "clock"]];
const USE = { max_domains: "domains", max_subdomains: "subdomains", max_databases: "databases", max_mailboxes: "mailboxes", max_ftp: "ftp", max_cron: "cron", max_apps: "apps", max_users: "users", disk_mb: "disk", bandwidth_mb: "bandwidth" };
const PRESETS = [
  ["Starter", { disk_mb: 2048, bandwidth_mb: 51200, max_domains: 1, max_subdomains: 5, max_databases: 2, max_mailboxes: 5, max_ftp: 2, max_cron: 2, max_apps: 0, allow_apps: false, max_users: 0, level: "small" }],
  ["Business", { disk_mb: 10240, bandwidth_mb: 204800, max_domains: 5, max_subdomains: 25, max_databases: 10, max_mailboxes: 25, max_ftp: 10, max_cron: 10, max_apps: 2, allow_apps: true, max_users: 0, level: "medium" }],
  ["Pro", { disk_mb: 51200, bandwidth_mb: -1, max_domains: 20, max_subdomains: 100, max_databases: 50, max_mailboxes: 100, max_ftp: 25, max_cron: 25, max_apps: 10, allow_apps: true, max_users: 0, level: "large" }],
  ["Reseller", { disk_mb: 102400, bandwidth_mb: -1, max_domains: 100, max_subdomains: 500, max_databases: 100, max_mailboxes: 500, max_ftp: 100, max_cron: 100, max_apps: 20, allow_apps: true, max_users: 50, level: "large" }, true],
];
const mb = (v) => (v === -1 ? t("Unlimited") : size(v * MB));
const num = (v) => (v === -1 ? t("Unlimited") : count(v));
const cores = (c) => (c >= 1 ? t(c === 1 ? "1 core" : `${+c.toFixed(1)} cores`) : t(`${+c.toFixed(2)} of a core`));
/** What a level means in numbers, for the administrator's own plans. */
const real = (room, level) => { const s = room.sized?.find((x) => x.name === level); return s && `${cores(s.cores)}, ${size(s.ram_mb * MB)}`; };
function perf(p, admin) {
  if (p.level) return [t(LEVELS[p.level]?.[0] || p.level), admin && p.effective ? `${cores(p.effective.cores)}, ${size(p.effective.ram_mb * MB)}` : null];
  if (!admin) return [t("Set by the server"), null];
  const e = p.effective || p;
  return [t("Exact numbers"), e.cpu_pct > 0 || e.ram_mb > 0 ? [e.cpu_pct > 0 ? cores(e.cores) : t("any processor"), e.ram_mb > 0 ? size(e.ram_mb * MB) : t("any memory")].join(", ") : t("No limit")];
}

// ---- The list ----
page("plans", async (sub, id) => {
  if (sub === "new") return editor();
  if (sub === "copy") return editor(Number(id), true);
  if (sub) return editor(Number(sub));
  const [rows, room] = await Promise.all([get("/plans"), get("/plans/room")]), admin = isAdmin();
  const mine = rows.filter((p) => p.owner_id === state.me.user.id), others = rows.filter((p) => p.owner_id !== state.me.user.id);
  const s = room.server;
  return [
    h("div", { class: "head" }, h("div", null, h("h1", null, t("Plans")), h("p", null, t(admin ? "A plan sets what an account may use. A reseller shares its plan with all of its customers." : "Your own plans for your customers. Together they can use as much as your plan allows."))),
      h("div", { class: "row" }, btn("Create plan", () => go("plans/new"), { class: "main", icon: "plus" }))),
    admin && s && h("div", { class: "srvline" }, icon("chip"), h("span", null, t("This server")), h("b", null, cores(s.cores)), h("b", null, size(s.ram_mb * MB), " ", t("memory")), s.disk_total && h("b", null, size(s.disk_free), " ", t(`free of ${size(s.disk_total)}`)), h("b", null, t(`${count(s.accounts)} accounts`))),
    !admin && h("div", { class: "srvline" }, icon("plan"), h("span", null, t("Your own plan")), ...["disk", "bandwidth", "users"].filter((k) => room.own[k]).map((k) => h("b", null, k === "users" ? t(`${num(room.own[k].limit)} customers`) : `${mb(room.own[k].limit === -1 ? -1 : room.own[k].limit / MB)} ${t(k === "disk" ? "disk" : "traffic")}`))),
    mine.length || !others.length ? cards(mine, admin, room) : null,
    others.length > 0 && [h("h2", { class: "groupname" }, t("Plans of resellers")), cards(others, admin, room)],
  ];
});
function cards(list, admin, room) {
  if (!list.length) return h("div", { class: "panel" }, h("div", { class: "empty" }, h("b", null, t("No plans yet")), t("Create a plan before you add customers."), h("div", null, btn("Create plan", () => go("plans/new"), { class: "main", icon: "plus" }))));
  return h("div", { class: "plancards" }, list.map((p) => {
    const [lv, lvn] = perf(p, admin);
    return h("article", { class: "plancard" },
      h("header", null, h("div", null, h("h2", null, p.name), h("div", { class: "row" }, p.max_users > 0 && tag("For resellers"), !!p.allow_apps && tag("Applications"), p.owner_id !== state.me.user.id && h("span", { class: "muted small" }, t(`Owner: ${p.owner}`)))),
        h("span", { class: "pcount", title: t("Accounts on this plan") }, icon("users"), count(p.accounts))),
      h("div", { class: "pbig" }, h("div", null, h("small", { class: "muted" }, t("Disk space")), h("b", null, mb(p.disk_mb))), h("div", null, h("small", { class: "muted" }, t("Traffic per month")), h("b", null, mb(p.bandwidth_mb)))),
      h("ul", { class: "plist" }, [...COUNTS, ...(p.allow_apps ? [["max_apps", "Applications", "app"]] : []), ...(p.max_users > 0 ? [["max_users", "Customers", "users"]] : [])].map(([k, l, ic]) => h("li", null, icon(ic), h("span", null, t(l)), h("b", null, num(p[k]))))),
      h("div", { class: "pperf" }, icon("pulse"), h("span", null, t("Performance")), h("b", null, lv), lvn && h("small", { class: "muted" }, lvn)),
      h("footer", null,
        h("a", { class: "btn main", href: `#/plans/${p.id}` }, icon("edit"), t("Edit")),
        h("a", { class: "btn", href: `#/plans/copy/${p.id}` }, icon("copy"), t("Duplicate")),
        btn(`Delete ${p.name}`, async () => { if (await confirmDo(`Delete ${p.name}?`, p.accounts ? "Accounts still use this plan. Move them to another plan first." : "The plan is deleted. Accounts are not affected.", "Delete plan", () => del(`/plans/${p.id}`), "Plan deleted")) refresh(); }, { class: "quiet danger", icon: "trash", iconOnly: true, disabled: p.accounts > 0 })));
  }));
}

// ---- Creating and changing a plan ----
async function editor(id, copy) {
  const [rows, room] = await Promise.all([get("/plans"), get("/plans/room")]), admin = isAdmin();
  const old = id ? rows.find((p) => p.id === id) : null;
  if (id && !old) throw new Error("Plan not found");
  const ownerMe = !old || copy || old.owner_id === state.me.user.id;
  const p = old ? { ...old, name: copy ? `${old.name} 2` : old.name } : { name: "", ...PRESETS[0][1] };
  if (!p.level && !admin) p.level = "";
  if (old && !old.level && admin) p.custom = true;
  const reseller = () => p.max_users > 0;
  const err = h("p", { class: "form-error", role: "alert" });
  const side = h("div", { class: "pile psum" }), formBody = h("div", { class: "pform" });

  // A number with "no limit". Sizes are typed in GB and kept in MB.
  const amount = (k, label, ic, gb, hint) => {
    const free = p[k] === -1, box = h("input", { type: "number", min: 0, step: gb ? "0.5" : "1", value: free ? "" : gb ? +(p[k] / 1024).toFixed(2) : p[k], disabled: free, "aria-label": t(label),
      oninput: () => { p[k] = box.value === "" ? 0 : Math.max(0, Math.round(gb ? Number(box.value) * 1024 : Number(box.value))); summary(); } });
    const none = h("input", { type: "checkbox", checked: free, onchange: () => { box.disabled = none.checked; p[k] = none.checked ? -1 : gb ? Math.round(Number(box.value || 1) * 1024) : Number(box.value || 0); if (!none.checked && !box.value) box.value = gb ? 1 : 1; summary(); } });
    return h("div", { class: "amount" }, h("label", { class: "al" }, h("span", { class: "gi" }, icon(ic)), h("span", null, t(label), hint && h("small", { class: "muted" }, t(hint)))),
      h("div", { class: "ain" }, h("div", { class: "join" }, box, gb && h("span", { class: "add" }, "GB")), h("label", { class: "check nolimit" }, none, h("span", null, t("No limit")))));
  };
  const presets = h("div", { class: "presets" }, h("span", { class: "muted small" }, t("Start from")), PRESETS.filter((x) => !x[2] || admin).map(([n, v]) => h("button", { type: "button", class: "chip", onclick: () => { Object.assign(p, v, { custom: false }); if (!p.name || PRESETS.some((x) => x[0] === p.name || t(x[0]) === p.name)) p.name = t(n); draw(); } }, t(n))));
  const levelCards = () => {
    const box = h("div", { class: "levels", role: "radiogroup", "aria-label": t("Processor and memory") });
    const pick = (k) => { p.level = k; p.custom = false; draw(); };
    for (const [k, [l, share, text]] of Object.entries(LEVELS)) {
      const n = admin && ownerMe && real(room, k);
      box.append(h("button", { type: "button", class: "level", role: "radio", "aria-checked": String(!p.custom && p.level === k), onclick: () => pick(k) },
        h("span", { class: "lbar" }, ...[0, 1, 2, 3].map((i) => h("i", { class: i < { small: 1, medium: 2, large: 3, full: 4 }[k] ? "on" : "" }))),
        h("b", null, t(l)), h("small", { class: "share" }, share === "all" ? t(admin && ownerMe ? "The whole server" : ownerMe ? "All of your share" : "All of the owner's share") : t(admin && ownerMe ? `${share} of the server` : ownerMe ? `${share} of your share` : `${share} of the owner's share`)),
        n && h("small", { class: "nums" }, n), h("span", { class: "muted small" }, t(k === "full" ? (admin && ownerMe ? "Up to the whole server. Use for your own websites." : "Up to everything you have. Use for your most important customer.") : text))));
    }
    if (admin) box.append(h("button", { type: "button", class: "level", role: "radio", "aria-checked": String(!!p.custom), onclick: () => { p.custom = true; p.level = ""; draw(); } },
      h("span", { class: "lbar" }, h("i", { class: "on" }), h("i"), h("i", { class: "on" }), h("i")), h("b", null, t("Exact numbers")), h("small", { class: "share" }, t("Administrators only")), h("span", { class: "muted small" }, t("Processor in percent of the server and memory in MB."))));
    return box;
  };
  const exact = () => {
    const c = h("input", { type: "number", min: 1, max: 100, value: p.cpu_pct > 0 ? p.cpu_pct : "", placeholder: t("No limit"), oninput: () => { p.cpu_pct = c.value ? Math.min(100, Math.max(1, Number(c.value))) : -1; summary(); } });
    const r = h("input", { type: "number", min: 128, step: 128, value: p.ram_mb > 0 ? p.ram_mb : "", placeholder: t("No limit"), oninput: () => { p.ram_mb = r.value ? Number(r.value) : -1; summary(); } });
    return h("div", { class: "two" }, h("div", { class: "field" }, h("label", null, t("Processor (% of the server)")), h("div", { class: "join" }, c, h("span", { class: "add" }, "%")), h("div", { class: "hint" }, t(`100% is all ${room.server?.cores || ""} cores. Empty means no limit.`))),
      h("div", { class: "field" }, h("label", null, t("Memory")), h("div", { class: "join" }, r, h("span", { class: "add" }, "MB")), h("div", { class: "hint" }, t("At least 128. Empty means no limit."))));
  };
  const section = (title, sub, ...body) => h("section", { class: "panel" }, h("header", null, h("div", null, h("h2", null, t(title)), sub && h("p", { class: "muted small" }, t(sub)))), h("div", { class: "body" }, ...body));
  const draw = () => {
    const name = h("input", { value: p.name, required: true, maxlength: 60, placeholder: t("For example: Business"), oninput: () => { p.name = name.value; summary(); } });
    formBody.replaceChildren(...[
      section("Name", null, h("div", { class: "field" }, h("label", null, t("Name of the plan")), name, h("div", { class: "hint" }, t("Customers see this name on their overview."))), !old && presets),
      section("Storage and traffic", "Files, databases and mail count together toward the disk space.",
        h("div", { class: "amounts two-col" }, amount("disk_mb", "Disk space", "box", true, "Files, mail and databases"), amount("bandwidth_mb", "Traffic per month", "upward", true, "Starts again on the first of the month"))),
      section("Websites and services", null,
        h("div", { class: "amounts two-col" }, COUNTS.map(([k, l, ic]) => amount(k, l, ic, false, k === "max_domains" ? "Domains and aliases" : null))),
        h("div", { class: "apps-opt" },
          h("label", { class: "check" }, h("input", { type: "checkbox", checked: !!p.allow_apps, onchange: (e) => { p.allow_apps = e.target.checked; draw(); } }), h("span", null, t("Allow applications and commands"), h("span", { class: "hint muted small" }, t("Node.js, Python and other programs, Composer and artisan. They run as the account's own Linux user.")))),
          p.allow_apps && amount("max_apps", "Applications", "app", false))),
      section("Processor and memory", admin && ownerMe ? "Choose a size. The numbers follow the server, also when it gets bigger." : "Choose a size. It is a share of your own plan, so you do not need to know the server.",
        levelCards(), p.custom && exact(),
        h("p", { class: "muted small plnote" }, icon("spark"), t("A size is a ceiling, not a reservation: accounts only use processor and memory while they work, and a busy website cannot slow down all the others."))),
      admin && section("Reseller", "A reseller creates its own customers and plans. They all share this plan together.",
        h("label", { class: "check" }, h("input", { type: "checkbox", checked: reseller(), onchange: (e) => { p.max_users = e.target.checked ? 10 : 0; draw(); } }), h("span", null, t("This plan is for resellers"))),
        reseller() && amount("max_users", "Customers it may create", "users", false)),
      err].filter(Boolean));
    summary();
  };
  const summary = () => {
    const own = room.own, over = [];
    if (!admin) for (const [k, u] of Object.entries(USE)) { const lim = own[u]?.limit; if (lim == null || lim === -1 || p[k] == null) continue; const mine = k.endsWith("_mb") ? lim / MB : lim; if (p[k] === -1 || p[k] > mine) over.push(k); }
    const lv = p.custom ? t("Exact numbers") : LEVELS[p.level] ? t(LEVELS[p.level][0]) : t("Choose a size");
    const items = [["box", "Disk space", mb(p.disk_mb)], ["upward", "Traffic per month", mb(p.bandwidth_mb)], ...COUNTS.map(([k, l, ic]) => [ic, l, num(p[k])]),
      ["app", "Applications", p.allow_apps ? num(p.max_apps) : t("Not allowed")], reseller() && ["users", "Customers", num(p.max_users)],
      ["pulse", "Performance", lv + (admin && ownerMe && p.level ? ` · ${real(room, p.level) || ""}` : "")]].filter(Boolean);
    side.replaceChildren(...[
      panel(p.name || "New plan", h("ul", { class: "gets" }, items.map(([ic, l, v]) => h("li", null, h("span", { class: "gi" }, icon(ic)), h("div", null, h("span", { class: "muted small" }, t(l)), h("b", null, v)))))),
      old && !copy && h("div", { class: "note" + (old.accounts ? " warn" : "") }, t(old.accounts ? (old.accounts === 1 ? "1 account uses this plan. Changes apply to it right away." : `${old.accounts} accounts use this plan. Changes apply to them right away.`) : "No account uses this plan yet.")),
      over.length > 0 && h("div", { class: "note warn" }, t("Some limits are higher than your own plan. That is allowed, but all your customers together can never use more than your plan has.")),
      admin && room.server && panel("This server", h("ul", { class: "gets" },
        h("li", null, h("span", { class: "gi" }, icon("chip")), h("div", null, h("span", { class: "muted small" }, t("Processor")), h("b", null, cores(room.server.cores)))),
        h("li", null, h("span", { class: "gi" }, icon("pulse")), h("div", null, h("span", { class: "muted small" }, t("Memory")), h("b", null, size(room.server.ram_mb * MB)))),
        room.server.disk_total && h("li", null, h("span", { class: "gi" }, icon("box")), h("div", null, h("span", { class: "muted small" }, t("Free disk space")), h("b", null, `${size(room.server.disk_free)} / ${size(room.server.disk_total)}`)))))].filter(Boolean));
  };
  const save = async (e) => {
    e?.preventDefault();
    err.textContent = "";
    if (!p.name.trim()) return (err.textContent = t("Give the plan a name"));
    if (!p.custom && !p.level) return (err.textContent = t("Choose how much processor and memory the plan gets"));
    const body = { name: p.name.trim(), level: p.custom ? "" : p.level, allow_apps: !!p.allow_apps, cpu_pct: p.custom ? p.cpu_pct ?? -1 : -1, ram_mb: p.custom ? p.ram_mb ?? -1 : -1 };
    for (const k of ["disk_mb", "bandwidth_mb", "max_domains", "max_subdomains", "max_databases", "max_mailboxes", "max_ftp", "max_cron", "max_apps", "max_users"]) body[k] = p[k] ?? 0;
    if (!p.allow_apps) body.max_apps = 0;
    try {
      if (old && !copy) await put(`/plans/${old.id}`, body); else await post("/plans", body);
      toast(old && !copy ? "Plan saved" : "Plan created"); go("plans");
    } catch (x) { err.textContent = t(x.message); err.scrollIntoView({ block: "nearest" }); }
  };
  draw();
  return [h("a", { class: "back", href: "#/plans" }, icon("back"), t("Plans")),
    h("div", { class: "head" }, h("div", null, h("h1", null, old && !copy ? t(`Edit ${old.name}`) : t("Create plan")), h("p", null, t("Everything an account on this plan may use. Changes apply to its accounts right away.")))),
    h("form", { class: "addgrid planedit", onsubmit: save }, h("div", { class: "pile" }, formBody,
      h("div", { class: "row pactions" }, h("a", { class: "btn", href: "#/plans" }, t("Cancel")), h("button", { class: "btn main", type: "submit" }, icon("check"), t(old && !copy ? "Save plan" : "Create plan")))), side)];
}
