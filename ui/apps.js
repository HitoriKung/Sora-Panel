// Applications: your instances as cards, and a store of templates to start new ones.
import { state, h, t, icon, get, post, put, del, upload, size, count, siteUrl, toast, act, btn, quiet, tag, dialog, head, panel, staff, page, every, go, refresh } from "./core.js";

/** [name, letters on the tile, colour, what it is for] */
const KINDS = {
  node: ["Node.js", "JS", "#37753a", "Plain web server"],
  express: ["Express", "ex", "#4a4a55", "Websites and APIs"],
  next: ["Next.js", "N", "#16161d", "React websites"],
  flask: ["Flask", "Fl", "#2a7286", "Small Python websites"],
  fastapi: ["FastAPI", "FA", "#05796d", "APIs in Python"],
  bun: ["Bun", "Bu", "#8d5640", "Fast TypeScript server"],
  go: ["Go", "Go", "#00708d", "Compiled programs"],
  hub: ["GitHub", "", "#24292f", "Updates itself on every push"],
  own: ["Your own project", "", "", "Upload a ZIP file"],
};
const LANG = { node: "Node.js", python: "Python", bun: "Bun", go: "Go" };
export const kindName = (a) => (KINDS[a.kind] && a.kind !== "own" ? KINDS[a.kind][0] : LANG[a.runtime] || t("Your own project"));
export function stateTag(a) {
  const s = a.state, broken = /^(installation )?failed|^stopped \(/.test(s);
  return tag(...(s === "running" ? ["Running", "good"] : s === "installing" ? ["Installing"] : s === "stopped" ? ["Stopped"] : s === "starting" ? ["Starting"] : s === "no start command" ? ["Waiting for files", "warn"] : broken ? ["Failed", "bad"] : ["Blocked", "warn"]));
}
export const tile = (kind, lang) => {
  if (kind === "hub") return h("span", { class: "apptile", "aria-hidden": "true", style: `background:${KINDS.hub[2]}` }, icon("branch"));
  const k = KINDS[kind] && kind !== "own" ? KINDS[kind] : lang && KINDS[{ python: "flask" }[lang] || lang];
  const own = KINDS[kind] && kind !== "own";
  return h("span", { class: "apptile", "aria-hidden": "true", style: k ? `background:${k[2]}` : null }, k ? (own ? k[1] : { node: "JS", python: "Py", bun: "Bu", go: "Go" }[lang]) : icon(kind === "own" ? "up" : "app"));
};
const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40) || "app";
const pick = (name, label, value, list, unit, hint) => {
  const v = value ?? -1, all = v > 0 && !list.some((x) => x[0] === v) ? [...list, [v, unit(v)]].sort((a, b) => a[0] - b[0]) : list;
  return { name, label, type: "select", value: v, options: [[-1, "As much as the plan allows"], ...all], hint };
};
export const limits = (a) => ({ pair: [
  pick("cpu_pct", "Processor", a?.cpu_pct, [10, 25, 50, 75].map((n) => [n, `${n}%`]), (n) => `${n}%`),
  pick("ram_mb", "Memory", a?.ram_mb, [128, 256, 512, 1024, 2048].map((n) => [n, size(n * 1048576)]), (n) => size(n * 1048576)),
] });
export const numbers = (v) => ({ ...v, cpu_pct: Number(v.cpu_pct), ram_mb: Number(v.ram_mb) });
const versions = (rt, lang) => rt.runtimes.filter((r) => r.lang === lang && (r.version || rt.can_install));

/** Upload a ZIP file into the folder of an application, unpack it and work out how to start it. */
async function send(a, file, note) {
  const path = a.cwd.split("/").slice(0, 2).join("/"), q = new URLSearchParams({ user_id: a.user_id, path });
  await upload(`/files/upload?${q}`, [file], (p) => note(`Uploading, ${p}%`));
  note("Unpacking");
  await post("/files/unzip", { user_id: a.user_id, path, file: `${path}/${file.name}` });
  await post("/files/delete", { user_id: a.user_id, path, names: [file.name] });
  note("Looking at the project");
  return post(`/apps/${a.id}/install`, { detect: true });
}
/** A place to choose or drop one ZIP file. */
function zipField() {
  let file = null;
  const name = h("span", null, t("Choose a ZIP file or drop it here")), input = h("input", { type: "file", accept: ".zip", class: "sr", onchange: () => take(input.files[0]) });
  const take = (f) => { if (!f) return; if (!/\.zip$/i.test(f.name)) return toast("Please choose a ZIP file", true); file = f; name.textContent = `${f.name} (${size(f.size)})`; };
  const box = h("label", { class: "zipdrop", ondragover: (e) => { e.preventDefault(); box.classList.add("drop-here"); }, ondragleave: () => box.classList.remove("drop-here"), ondrop: (e) => { e.preventDefault(); box.classList.remove("drop-here"); take(e.dataTransfer.files[0]); } }, icon("up"), name, input);
  return { box: h("div", { class: "field" }, box, h("p", { class: "hint" }, t("Leave out node_modules and .venv. Libraries are installed on the server."))), file: () => file, note: (m) => (name.textContent = t(m)) };
}

/** Everything the dialogs for applications need to know. */
export async function around() {
  const [rt, doms, users] = await Promise.all([get("/runtimes"), get("/domains"), staff() ? get("/users") : []]);
  return { rt, users, me: state.me.user.id, ip: state.me.server.ip || location.hostname, mains: doms.filter((d) => d.kind === "domain"), sites: doms.filter((d) => d.kind !== "alias") };
}
const accounts = (c) => c.users.map((u) => [u.id, u.id === c.me ? `${u.username} (you)` : u.username]);

async function create(c, kind, site) {
  const { rt, mains, sites, me } = c, hub = kind === "hub", own = kind === "own" || hub, named = (d) => (staff() ? `${d.name} (${d.owner})` : d.name);
  const lang = rt.templates.find((x) => x.id === kind)?.lang, vs = lang === "node" ? versions(rt, lang) : [], zip = kind === "own" && zipField();
  const wheres = [mains.length && ["sub", "A new subdomain"], sites.length && ["site", "One of my websites"], ["new", "A new domain"], ["", "Choose later"]].filter(Boolean);
  const hint = `If the DNS of this name is managed elsewhere, such as Cloudflare, add an A record that points to ${c.ip}.`;
  const r = await dialog({
    title: hub ? "New application from GitHub" : own ? "Add your own project" : `Create ${KINDS[kind][0]} application`, label: hub ? "Create and deploy" : own ? "Create application" : "Create and install",
    text: own ? "Node.js, Python, Bun and Go projects are recognised by their files." : "The panel installs everything and starts it. You can replace the files with your own at any time.",
    body: zip && zip.box,
    fields: [
      ...(hub ? repoFields() : []),
      { name: "name", label: "Name", value: own ? "My app" : KINDS[kind][0], required: true },
      { name: "where", label: "Address", type: "select", value: site ? "site" : wheres[0][0], options: wheres },
      mains.length && { pair: [
        { name: "sub", label: "Subdomain", value: slug(own ? "app" : KINDS[kind][0].replace(".", "")), required: true, show: (v) => v.where === "sub" },
        { name: "parent", label: "Of the domain", type: "select", value: mains.find((d) => d.user_id === me)?.id, options: mains.map((d) => [d.id, named(d)]), show: (v) => v.where === "sub", hint },
      ] },
      sites.length && { name: "domain_id", label: "Website", type: "select", value: site?.id, options: sites.map((d) => [d.id, named(d)]), show: (v) => v.where === "site", hint: "Visitors see the application instead of the files of this website. The files are kept." },
      { name: "domain", label: "Domain", placeholder: "example.com", required: true, show: (v) => v.where === "new", hint },
      staff() && { name: "user_id", label: "Account", type: "select", value: me, options: accounts(c), show: (v) => v.where === "new" || !v.where },
      vs.length > 1 && { name: "runtime", label: "Version", type: "select", value: (vs.find((r) => r.version) || vs[1] || vs[0]).name, options: vs.map((r) => [r.name, r.title]) },
      limits(),
    ].filter(Boolean),
    submit: async (v) => {
      const b = numbers({ kind: hub ? "own" : kind, name: v.name, cpu_pct: v.cpu_pct, ram_mb: v.ram_mb, runtime: v.runtime || "" });
      if (v.user_id) b.user_id = Number(v.user_id);
      if (v.where === "sub") { const p = mains.find((d) => d.id === Number(v.parent)); b.domain = `${v.sub.trim()}.${p.name}`; b.user_id = p.user_id; }
      if (v.where === "site") { const d = sites.find((d) => d.id === Number(v.domain_id)); b.domain_id = d.id; b.user_id = d.user_id; }
      if (v.where === "new") b.domain = v.domain.trim();
      if (!staff()) delete b.user_id;
      const x = await post("/apps", b);
      // The application exists from here on, so a failed step must not make a second one.
      if (zip?.file()) try { await send({ id: x.id, cwd: x.cwd, user_id: b.user_id || me }, zip.file(), zip.note); } catch (e) { toast(e.message, true); }
      if (hub) try { await put("/deploys", { app: x.id, repo: v.repo, branch: v.branch, token: v.token, run: true }); } catch (e) { toast(e.message, true); x.retry = true; }
      return x;
    },
  });
  if (r) { if (!r.retry) toast(r.domain ? `The application will open at ${r.domain}` : "Application created"); go(`app/${r.id}${hub ? "/github" : ""}`); }
}
export const repoFields = (d) => [
  { name: "repo", label: "Repository", required: true, value: d ? `https://github.com/${d.repo}` : "", placeholder: "https://github.com/name/project" },
  { pair: [{ name: "branch", label: "Branch", value: d?.branch, placeholder: t("Main branch") }, { name: "token", label: "Access token", type: "password", generate: false, placeholder: d?.has_token ? "••••••••" : t("Only for private repositories"), autocomplete: "off" }] },
];

export async function connect(c, a, site, after = refresh) {
  const mine = c.sites.filter((d) => d.user_id === a.user_id), tops = c.mains.filter((d) => d.user_id === a.user_id);
  const kinds = [tops.length && ["sub", "A new subdomain"], mine.length && ["site", "One of my websites"], ["new", "A new domain"]].filter(Boolean);
  const r = await dialog({ title: `Connect ${a.name} to a website`, label: "Connect", fields: [
    { name: "where", label: "Address", type: "select", value: site ? "site" : kinds[0][0], options: kinds },
    tops.length && { pair: [{ name: "sub", label: "Subdomain", value: slug(a.name), required: true, show: (v) => v.where === "sub" }, { name: "parent", label: "Of the domain", type: "select", options: tops.map((d) => [d.name, d.name]), show: (v) => v.where === "sub" }] },
    mine.length && { name: "domain_id", label: "Website", type: "select", value: site?.id, options: mine.map((d) => [d.id, d.name]), show: (v) => v.where === "site", hint: "Visitors see the application instead of the files of this website. The files are kept." },
    { name: "domain", label: "Domain", placeholder: "example.com", required: true, show: (v) => v.where === "new" },
  ].filter(Boolean), submit: (v) => post(`/apps/${a.id}/domain`, v.where === "site" ? { domain_id: Number(v.domain_id) } : { domain: v.where === "sub" ? `${v.sub.trim()}.${v.parent}` : v.domain.trim() }) });
  if (r) { toast(`Connected to ${r.domain}`); after(); }
}
export async function reinstall(a, after) {
  const template = KINDS[a.kind] && a.kind !== "own", zip = !template && a.kind === "own" && zipField(), empty = zip && !a.command;
  const r = await dialog({ title: empty ? `Upload the project for ${a.name}` : `Reinstall ${a.name}?`, label: empty ? "Upload and install" : "Reinstall", danger: template, body: zip && zip.box, text: zip && !empty ? "A new ZIP file replaces files with the same name." : null, fields: empty ? [] : [{ name: "how", label: "What should happen?", type: "select", options: [
    ["again", "Install the libraries again, keep my files"], template && ["clean", "Start over with the original files"], a.kind === "own" && ["detect", "Look at the files again and find the commands"]].filter(Boolean),
    hint: template ? "Starting over deletes everything in the folder of this application." : null }],
    submit: async (v) => (zip?.file() ? send(a, zip.file(), zip.note) : empty ? post(`/apps/${a.id}/install`, { detect: true }) : post(`/apps/${a.id}/install`, { clean: v.how === "clean", detect: v.how === "detect" })) });
  if (r) { toast("Installation started"); after(); }
}
export async function remove(a, after) {
  const made = a.kind && a.cwd.startsWith("apps/");
  const r = await dialog({ title: `Delete ${a.name}?`, text: "The program stops. Connected websites show their own files again.", label: "Delete application", danger: true, fields: made ? [{ name: "files", label: "Also delete its files", type: "check", hint: `Everything in ${a.cwd} is deleted for good.` }] : [], submit: (v) => del(`/apps/${a.id}${v.files ? "?files=1" : ""}`) });
  if (r) { toast("Application deleted"); after(); }
}
async function command(c) {
  const r = await dialog({ title: "Run a command as an application", text: "For programs that are already in the account. The panel starts them again if they stop.", label: "Add and start", fields: [
    staff() && { name: "user_id", label: "Account", type: "select", value: c.me, options: accounts(c) },
    { name: "name", label: "Name", required: true }, { name: "cwd", label: "Folder", placeholder: "domains/example.com/app" },
    { name: "command", label: "Start command", required: true, placeholder: "node server.js", hint: "The program must listen on the port in the PORT variable." }, limits()].filter(Boolean), submit: (v) => post("/apps", numbers(v)) });
  if (r) { toast("Application created"); go(`app/${r.id}`); }
}
/** Start, stop and restart, as far as each makes sense now. */
export function switches(a, after, small) {
  const run = (x, m) => act(() => post(`/apps/${a.id}/${x}`), m, after), b = (l, ic, fn, main) => (small ? quiet(`${l} ${a.name}`, ic, fn) : btn(l, fn, { icon: ic, class: main ? "main" : "" }));
  return a.enabled ? [b("Restart", "redo", () => run("restart", "Application restarted")), b("Stop", "stop", () => run("stop", "Application stopped"))]
    : a.command ? b("Start", "play", () => run("start", "Application started"), 1) : a.deploy ? null : b("Upload project", "up", () => reinstall(a, after), 1);
}
/** Share of what the application may use, for a bar. */
export const share = (a) => ({ cpu: ((a.cpu ?? 0) * 100) / (a.cpu_pct > 0 ? a.cpu_pct : 100), ram: ((a.ram || 0) * 100) / ((a.ram_mb > 0 ? a.ram_mb * 1048576 : state.me.server.memory) || 1) });
export const what = (a, rt) => rt.runtimes.find((r) => r.name === a.runtime)?.title || (KINDS[a.kind] ? kindName(a) : t("Command"));

// The shelves of the store, and what each template is good for.
const SHELF = [["js", "JavaScript", ["node", "express", "next", "bun"]], ["python", "Python", ["flask", "fastapi"]], ["other", "Other languages", ["go"]], ["code", "From your own code", ["hub", "own"]]];
const ABOUT = {
  node: "A plain Node.js server to start from. Good for small websites and webhooks.",
  express: "The most used web framework for Node.js, for websites, APIs and back ends.",
  next: "React websites with pages made on the server. Built and started for you.",
  bun: "A fast runtime for JavaScript and TypeScript, with everything built in.",
  flask: "A small and simple Python web framework. Good for a first project.",
  fastapi: "Fast APIs in Python, with documentation made for you.",
  go: "A compiled program in Go. Very fast and light on memory.",
  hub: "Connect a repository. Every push updates the application by itself.",
  own: "Upload a ZIP file with your Node.js, Python, Bun or Go project.",
};
page("apps", async () => {
  const c = await around(), { rt } = c, ok = state.me.apps_allowed;
  let rows = await get("/apps"), shelf = "all";
  const there = (kind) => ["own", "hub"].includes(kind) || rt.can_install || rt.runtimes.some((r) => r.version && r.lang === rt.templates.find((x) => x.id === kind).lang);
  const meter = (label, text, pct) => h("div", { class: "meter" }, h("span", null, t(label)), h("span", { class: "num" }, text), h("div", { class: "bar" }, h("i", { class: pct >= 90 ? "high" : "", style: `width:${Math.min(100, pct)}%` })));
  function card(a) {
    const on = a.state === "running", busy = a.state === "installing", broken = /^(installation )?failed|^stopped \(/.test(a.state), n = share(a);
    return h("article", { class: "appcard" + (on ? " on" : ""), onclick: (e) => e.target.closest("a,button") || go(`app/${a.id}`) },
      h("div", { class: "top" }, tile(a.kind, a.runtime.split("-")[0]),
        h("div", { class: "what" }, h("a", { class: "name", href: `#/app/${a.id}` }, a.name), h("div", { class: "small muted" }, [what(a, rt), staff() && a.owner].filter(Boolean).join(" · "))), stateTag(a)),
      h("div", { class: "addr" }, a.sites.length ? [...a.sites.slice(0, 2).map((s) => h("a", { href: siteUrl(s.name, s.ssl_type), target: "_blank", rel: "noopener" }, icon("globe"), h("span", null, s.name))), a.sites.length > 2 && h("span", { class: "muted small" }, `+${a.sites.length - 2}`)]
        : btn("Connect a website", () => connect(c, a, null, draw), { icon: "link", class: "quiet" }), a.deploy && h("span", { class: "src small muted", title: `github.com/${a.deploy.repo}` }, icon("branch"), a.deploy.branch)),
      busy ? h("div", { class: "use" }, h("div", { class: "bar" }, h("i", { class: a.step ? "" : "wait", style: `width:${a.step ? a.step.pct : 100}%` })), h("div", { class: "small muted" }, t(a.step?.msg || "Installing libraries")))
        : on ? h("div", { class: "use two-up" }, meter("CPU", `${a.cpu ?? 0}%`, n.cpu), meter("RAM", size(a.ram || 0), n.ram))
          : h("div", { class: "use small " + (broken ? "wrong" : "muted") }, t(a.state === "stopped" ? (a.command ? "The application is off." : "Upload your project to start.") : a.state)),
      h("div", { class: "acts" }, switches(a, draw), h("a", { class: "btn", href: `#/app/${a.id}/console` }, icon("app"), t("Console"))));
  }
  const grid = h("div", { class: "appgrid" }), stats = h("div", { class: "appstats" });
  let shown = "";
  async function draw() {
    rows = await get("/apps");
    const s = JSON.stringify(rows);
    if (s === shown) return;
    // A drawn card that holds the keyboard focus gives it to its successor.
    const f = grid.contains(document.activeElement) && [...grid.querySelectorAll("a,button")].indexOf(document.activeElement), up = rows.filter((a) => a.state === "running");
    shown = s;
    grid.replaceChildren(...(rows.length ? rows.map(card) : [h("div", { class: "appcard none" }, h("span", { class: "flag" }, icon("app")), h("b", null, t("No applications yet")), h("span", { class: "muted" }, t(ok ? "Pick one from the store below. It is installed and started for you." : "Your plan does not include applications.")))]));
    const stat = (label, value, ic, hue) => h("div", { class: "stat", style: `--hue:${hue}` }, h("span", { class: "wi" }, icon(ic)), h("span", null, h("b", { class: "num" }, value), h("small", { class: "muted" }, t(label))));
    stats.replaceChildren(...(rows.length ? [stat("Running", `${up.length} / ${rows.length}`, "play", 150), stat("Processor now", `${up.reduce((a, x) => a + (x.cpu || 0), 0).toFixed(0)}%`, "chip", 220), stat("Memory now", size(up.reduce((a, x) => a + (x.ram || 0), 0)), "pulse", 280), stat("Websites connected", count(rows.reduce((a, x) => a + x.sites.length, 0)), "globe", 255)] : []));
    if (f !== false) grid.querySelectorAll("a,button")[f]?.focus();
  }

  const shelfs = h("div", { class: "seg wrap", role: "group", "aria-label": t("Kind") }), shelfGrid = h("div");
  function drawStore() {
    shelfs.replaceChildren(...[["all", "All"], ...SHELF].map(([k, l]) => h("button", { type: "button", "aria-pressed": String(k === shelf), onclick: () => { shelf = k; drawStore(); } }, t(l))));
    shelfGrid.replaceChildren(h("div", { class: "goods" }, SHELF.filter(([k]) => shelf === "all" || shelf === k).flatMap(([, l, kinds]) => kinds.map((kind) => {
      const can = there(kind), [name] = KINDS[kind], lang = rt.templates.find((x) => x.id === kind)?.lang;
      return h("div", { class: "ware" + (can ? "" : " off") }, h("span", { class: "shelfname" }, t(l)), h("div", { class: "top" }, tile(kind, lang), h("div", null, h("b", null, kind === "own" ? t(name) : name), h("small", { class: "muted" }, t(KINDS[kind][3])))),
        h("p", null, t(ABOUT[kind])),
        h("div", { class: "foot" }, can ? btn("Create", () => create(c, kind), { class: "main", icon: "plus" }) : [tag("Not on this server yet", "warn"), state.me.user.role === "admin" && h("a", { class: "btn quiet", href: "#/software" }, t("Install language"))]));
    }))));
  }
  const store = ok && h("section", { class: "store", id: "store" }, h("header", null, h("div", null, h("h2", null, t("App store")), h("p", { class: "muted" }, t("Choose a starting point. The panel installs it, gives it an address and keeps it running."))), shelfs), shelfGrid);
  if (ok) drawStore();

  await draw();
  every(2500, () => document.querySelector("dialog[open]") || draw().catch(() => {}));
  return [
    head("Applications", "Run Node.js, Python and other web programs on your own domains.", ok && btn("Run a command", () => command(c), { icon: "code" }), ok && btn("New application", () => store.scrollIntoView({ behavior: "smooth", block: "start" }), { class: "main", icon: "plus" })),
    !ok && h("div", { class: "note" }, t("Your plan does not include applications. Ask your hosting provider to turn them on.")),
    stats, h("h2", { class: "section-title" }, t("Your applications")), grid, store,
  ];
});

/** Languages on the software page of the administrator. */
export function languages(list, used, after) {
  const install = (n) => act(() => post("/components", { name: n }), null, after);
  return list.map((r) => {
    const j = r.job, busy = j?.state === "running";
    return h("div", { class: "lang" }, tile("", r.lang), h("div", { class: "what" }, h("b", null, r.title), h("div", { class: "small " + (j?.state === "failed" ? "wrong" : "muted") }, busy || j?.state === "failed" ? t(j.msg) : r.version ? `${r.version}` : t("Not installed")), busy && h("div", { class: "bar" }, h("i", { style: `width:${j.pct}%` }))),
      !busy && (r.version ? [(r.newest ? r.newest !== r.version : r.name === "bun") && btn("Update", () => install(r.name), { class: "quiet" }), !["python", "go"].includes(r.name) && btn("Remove", async () => { if (await act(() => del(`/components/${r.name}`), `${r.title} removed`)) after(); }, { class: "quiet danger" })] : btn("Install", () => install(r.name), { class: "quiet", icon: "down" })));
  });
}
