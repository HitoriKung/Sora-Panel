// Applications: the list of what runs, and a page to start something new.
import { state, h, t, icon, get, post, put, del, upload, size, count, siteUrl, toast, act, btn, quiet, tag, dialog, head, panel, formPanel, staff, page, every, go, refresh, popup } from "./core.js";

/** [name, letters on the tile, colour, what it is for] */
const KINDS = {
  node: ["Node.js", "JS", "#37753a", "Plain web server"],
  express: ["Express", "ex", "#4a4a55", "Websites and APIs"],
  next: ["Next.js", "N", "#16161d", "React websites"],
  nuxt: ["Nuxt", "Nu", "#0b7a4b", "Vue websites"],
  flask: ["Flask", "Fl", "#2a7286", "Small Python websites"],
  fastapi: ["FastAPI", "FA", "#05796d", "APIs in Python"],
  bun: ["Bun", "Bu", "#8d5640", "Fast TypeScript server"],
  go: ["Go", "Go", "#00708d", "Compiled programs"],
  "discord-js": ["Discord bot (Node.js)", "", "#5865f2", "With discord.js"],
  "discord-py": ["Discord bot (Python)", "", "#5865f2", "With discord.py"],
  "worker-js": ["Node.js program", "JS", "#37753a", "Runs in the background"],
  "worker-py": ["Python program", "Py", "#2a7286", "Runs in the background"],
  hub: ["GitHub", "", "#24292f", "Updates itself on every push"],
  own: ["Your own project", "", "", "Upload a ZIP file"],
};
/** Templates without visitors. */
const QUIET = ["discord-js", "discord-py", "worker-js", "worker-py"];
export const isBot = (a) => /^discord-/.test(a.kind) || /^DISCORD_TOKEN=/m.test(a.env || "");
const LANG = { node: "Node.js", python: "Python", bun: "Bun", go: "Go" };
export const kindName = (a) => (KINDS[a.kind] && a.kind !== "own" ? t(KINDS[a.kind][0]) : LANG[a.runtime] || t("Your own project"));
export function stateTag(a) {
  const s = a.state, broken = /^(installation )?failed|^stopped \(/.test(s);
  return tag(...(s === "running" ? ["Running", "good"] : s === "installing" ? ["Installing"] : s === "stopped" ? ["Stopped"] : s === "starting" ? ["Starting"] : s === "no start command" ? ["Waiting for files", "warn"] : broken ? ["Failed", "bad"] : ["Blocked", "warn"]));
}
export const tile = (kind, lang) => {
  if (kind === "hub") return h("span", { class: "apptile", "aria-hidden": "true", style: `background:${KINDS.hub[2]}` }, icon("branch"));
  if (/^discord-/.test(kind)) return h("span", { class: "apptile", "aria-hidden": "true", style: `background:${KINDS[kind][2]}` }, icon("bot"));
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
    submit: async (v) => (zip && zip.file() ? send(a, zip.file(), zip.note) : empty ? post(`/apps/${a.id}/install`, { detect: true }) : post(`/apps/${a.id}/install`, { clean: v.how === "clean", detect: v.how === "detect" })) });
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
/** A bot can start once its token is there. */
export const isReady = (a) => !/^discord-/.test(a.kind) || /^DISCORD_TOKEN=./m.test(a.env || "");
/** Start, stop and restart, as far as each makes sense now. */
export function switches(a, after, small) {
  const run = (x, m) => act(() => post(`/apps/${a.id}/${x}`), m, after), b = (l, ic, fn, main) => (small ? quiet(`${l} ${a.name}`, ic, fn) : btn(l, fn, { icon: ic, class: main ? "main" : "" }));
  return a.enabled ? [b("Restart", "redo", () => run("restart", "Application restarted")), b("Stop", "stop", () => run("stop", "Application stopped"))]
    : /^discord-/.test(a.kind) && !isReady(a) ? small ? null : btn("Enter the token", () => go(`app/${a.id}/bot`), { icon: "key", class: "main" })
    : a.command ? b("Start", "play", () => run("start", "Application started"), 1) : a.deploy ? null : b("Upload project", "up", () => reinstall(a, after), 1);
}
/** Share of what the application may use, for a bar. */
export const share = (a) => ({ cpu: ((a.cpu ?? 0) * 100) / (a.cpu_pct > 0 ? a.cpu_pct : 100), ram: ((a.ram || 0) * 100) / ((a.ram_mb > 0 ? a.ram_mb * 1048576 : state.me.server.memory) || 1) });
export const what = (a, rt) => rt.runtimes.find((r) => r.name === a.runtime)?.title || (KINDS[a.kind] ? kindName(a) : t("Command"));

// ---- The list ----
export const broken = (a) => /^(installation )?failed|^stopped \(/.test(a.state);
/** One word and a dot say how it is. */
function condition(a) {
  const [word, kind] = a.state === "running" ? ["Running", "on"] : a.state === "installing" ? ["Installing", "busy"] : a.state === "starting" ? ["Starting", "busy"] : broken(a) ? ["Failed", "bad"]
    : a.state === "stopped" ? [isReady(a) ? (a.command ? "Stopped" : "Waiting for files") : "Waiting for its token", ""] : a.state === "no start command" ? ["Waiting for files", ""] : ["Blocked", "bad"];
  return h("span", { class: "cond " + kind }, t(word));
}
page("apps", async (sub, kind) => {
  if (sub === "new") return newPage(kind);
  const c = await around(), { rt } = c, ok = state.me.apps_allowed;
  let rows = await get("/apps"), show = "all", shown = "";
  const row = (a) => h("article", { class: "lrow", onclick: (e) => e.target.closest("a,button") || go(`app/${a.id}`) },
    tile(a.kind, a.runtime.split("-")[0]),
    h("div", { class: "lmain" }, h("a", { class: "name", href: `#/app/${a.id}` }, a.name), h("div", { class: "small muted oneline" }, [what(a, rt), staff() && a.owner, a.deploy && a.deploy.repo].filter(Boolean).join(" · "))),
    h("div", { class: "lmid" }, a.sites.length ? h("div", { class: "oneline" }, h("a", { href: siteUrl(a.sites[0].name, a.sites[0].ssl_type), target: "_blank", rel: "noopener" }, a.sites[0].name), a.sites.length > 1 && h("span", { class: "muted small" }, ` +${a.sites.length - 1}`)) : h("span", { class: "muted" }, t(a.web ? "No address" : "Runs in the background"))),
    h("div", { class: "lstate" }, condition(a), h("span", { class: "small muted num" }, a.state === "running" ? `${a.cpu ?? 0}% · ${size(a.ram || 0)}` : a.state === "installing" && a.step ? `${a.step.pct}%` : "")),
    h("div", { class: "lacts" }, switches(a, draw, 1), btn(`More for ${a.name}`, (e) => popup(e, [["Open", "right", () => go(`app/${a.id}`)], ["Console", "app", () => go(`app/${a.id}/console`)], ["Files", "folder", () => go(`files/${a.user_id}/${encodeURIComponent(a.cwd)}`)], a.web && ["Connect a website", "link", () => connect(c, a, null, draw)], 0, ["Delete application", "trash", () => remove(a, draw), { danger: true }]]), { icon: "dots", iconOnly: true, class: "quiet" })));
  const list = h("div", { class: "llist" }), pick = h("div", { class: "seg", role: "group", "aria-label": t("Show") });
  const want = { all: () => true, web: (a) => a.web, bots: (a) => !a.web };
  async function draw(now) {
    if (now !== true) rows = await get("/apps");
    const s = JSON.stringify([rows, show]);
    if (s === shown) return;
    const f = list.contains(document.activeElement) && [...list.querySelectorAll("a,button")].indexOf(document.activeElement);
    shown = s;
    const mixed = rows.some((a) => a.web) && rows.some((a) => !a.web);
    if (!mixed) show = "all";
    pick.hidden = !mixed;
    pick.replaceChildren(...[["all", "All"], ["web", "Websites and APIs"], ["bots", "Bots and programs"]].map(([k, l]) => h("button", { type: "button", "aria-pressed": String(k === show), onclick: () => { show = k; draw(true); } }, t(l), " ", h("span", { class: "num muted" }, rows.filter(want[k]).length))));
    list.replaceChildren(...rows.filter(want[show]).map(row));
    if (f !== false) list.querySelectorAll("a,button")[f]?.focus();
  }
  const empty = !rows.length;
  await draw(true);
  every(2500, () => document.querySelector("dialog[open],.drop.ctx") || draw().then(() => empty === !rows.length || refresh()).catch(() => {}));
  const add = () => btn("New application", () => go("apps/new"), { class: "main", icon: "plus" });
  return [
    head("Applications", "Programs that run all the time: websites, APIs and bots.", ok && !empty && btn("Run a command", () => command(c), { icon: "code" }), ok && !empty && add()),
    !ok && h("div", { class: "note" }, t("Your plan does not include applications. Ask your hosting provider to turn them on.")),
    empty ? h("div", { class: "lempty" }, h("span", { class: "lface big" }, icon("app")), h("h2", null, t("No applications yet")), h("p", { class: "muted" }, t(ok ? "Start a website, an API or a Discord bot. Everything is installed for you." : "Your plan does not include applications.")), ok && add()) : [pick, list],
  ];
});

// ---- Something new ----
const SHELF = [
  ["Website or API", "Has visitors. Opens at a domain or subdomain.", ["node", "express", "next", "nuxt", "bun", "flask", "fastapi", "go"]],
  ["Bot or background program", "Runs all the time. Needs no domain.", ["discord-js", "discord-py", "worker-js", "worker-py"]],
  ["Your own code", "A website or a bot, the panel finds out how to start it.", ["own", "hub"]],
];
const ABOUT = {
  node: "A plain Node.js server to start from. Good for small websites and webhooks.",
  express: "The most used web framework for Node.js, for websites, APIs and back ends.",
  next: "React websites with pages made on the server. Built and started for you.",
  nuxt: "Vue websites with pages made on the server. Built and started for you.",
  bun: "A fast runtime for JavaScript and TypeScript, with everything built in.",
  flask: "A small and simple Python web framework. Good for a first project.",
  fastapi: "Fast APIs in Python, with documentation made for you.",
  go: "A compiled program in Go. Very fast and light on memory.",
  "discord-js": "A ready bot. Slash commands, replies and welcome messages are made in the panel, without code.",
  "discord-py": "The same ready bot for everybody who prefers Python.",
  "worker-js": "An empty program for any other bot or for work that repeats.",
  "worker-py": "An empty Python program for any other bot or for work that repeats.",
  hub: "Connect a repository. Every push updates the application by itself.",
  own: "Upload a ZIP file with your Node.js, Python, Bun or Go project.",
};
const back = (href, text) => h("a", { class: "back", href }, icon("back"), t(text));
export const PORTAL = "https://discord.com/developers/applications";
export const tokenSteps = () => h("ol", { class: "steps" },
  h("li", null, t("Open the page for developers at Discord and press New Application."), " ", h("a", { href: PORTAL, target: "_blank", rel: "noopener noreferrer" }, t("Open Discord"))),
  h("li", null, t("Choose Bot on the left and press Reset Token.")),
  h("li", null, t("Copy the token and paste it here. Nobody else may see it: whoever has it controls the bot.")));
async function newPage(kind) {
  if (!state.me.apps_allowed) return [back("#/apps", "Applications"), head("New application"), h("div", { class: "note" }, t("Your plan does not include applications. Ask your hosting provider to turn them on."))];
  const c = await around(), { rt } = c, admin = state.me.user.role === "admin";
  const there = (k) => ["own", "hub"].includes(k) || rt.can_install || rt.runtimes.some((r) => r.version && r.lang === rt.templates.find((x) => x.id === k).lang);
  if (KINDS[kind] && there(kind)) return form(c, kind);
  return [back("#/apps", "Applications"), head("New application", "Choose what you want to run. You can replace the files with your own at any time."),
    SHELF.map(([title, text, kinds]) => h("section", { class: "shelf" }, h("header", null, h("h2", null, t(title)), h("p", { class: "muted" }, t(text))),
      h("div", { class: "shelves" }, kinds.map((k) => {
        const can = there(k), inner = [tile(k, rt.templates.find((x) => x.id === k)?.lang), h("div", null, h("b", null, t(KINDS[k][0])), h("span", { class: "small muted" }, t(can ? ABOUT[k] : "Not on this server yet")))];
        return can ? h("a", { class: "kindcard", href: `#/apps/new/${k}` }, inner) : h(admin ? "a" : "div", { class: "kindcard off", href: admin ? "#/software" : null }, inner);
      }))))];
}
function form(c, kind) {
  const { rt, mains, sites, me } = c, hub = kind === "hub", own = kind === "own" || hub, quietly = QUIET.includes(kind), discord = /^discord-/.test(kind);
  const named = (d) => (staff() ? `${d.name} (${d.owner})` : d.name), web = (v) => !quietly && v.use !== "bot";
  const lang = rt.templates.find((x) => x.id === kind)?.lang, vs = lang === "node" ? versions(rt, lang) : [], zip = kind === "own" && zipField();
  const wheres = [mains.length && ["sub", "A new subdomain"], sites.length && ["site", "One of my websites"], ["new", "A new domain"], ["", "No address for now"]].filter(Boolean);
  const hint = `If the DNS of this name is managed elsewhere, such as Cloudflare, add an A record that points to ${c.ip}.`;
  const title = KINDS[kind][0], name = { own: "My app", hub: "My app", "discord-js": "My bot", "discord-py": "My bot" }[kind] || KINDS[kind][0];
  const fields = [
    ...(hub ? repoFields() : []),
    { name: "name", label: "Name", value: name, required: true },
    own && { name: "use", label: "What is it?", type: "select", value: "web", options: [["web", "A website or API with visitors"], ["bot", "A bot or program without visitors"]] },
    !quietly && { name: "where", label: "Address", type: "select", value: wheres[0][0], options: wheres, show: web },
    !quietly && mains.length && { pair: [
      { name: "sub", label: "Subdomain", value: slug(own ? "app" : KINDS[kind][0].replace(".", "")), required: true, show: (v) => web(v) && v.where === "sub" },
      { name: "parent", label: "Of the domain", type: "select", value: mains.find((d) => d.user_id === me)?.id, options: mains.map((d) => [d.id, named(d)]), show: (v) => web(v) && v.where === "sub", hint },
    ] },
    !quietly && sites.length && { name: "domain_id", label: "Website", type: "select", options: sites.map((d) => [d.id, named(d)]), show: (v) => web(v) && v.where === "site", hint: "Visitors see the application instead of the files of this website. The files are kept." },
    !quietly && { name: "domain", label: "Domain", placeholder: "example.com", required: true, show: (v) => web(v) && v.where === "new", hint },
    discord && { name: "token", label: "Token of the bot", type: "password", generate: false, autocomplete: "off", hint: "You can also enter it later. It is stored as a variable of this application." },
    staff() && { name: "user_id", label: "Account", type: "select", value: me, options: accounts(c), show: (v) => !web(v) || v.where === "new" || !v.where },
    vs.length > 1 && { name: "runtime", label: "Version", type: "select", value: (vs.find((r) => r.version) || vs[1] || vs[0]).name, options: vs.map((r) => [r.name, r.title]) },
    limits(),
  ].filter(Boolean);
  const submit = async (v) => {
    const b = numbers({ kind: hub ? "own" : kind, name: v.name, cpu_pct: v.cpu_pct, ram_mb: v.ram_mb, runtime: v.runtime || "" }), seen = web(v);
    if (own) b.web = seen;
    if (v.user_id) b.user_id = Number(v.user_id);
    if (seen && v.where === "sub") { const p = mains.find((d) => d.id === Number(v.parent)); b.domain = `${v.sub.trim()}.${p.name}`; b.user_id = p.user_id; }
    if (seen && v.where === "site") { const d = sites.find((d) => d.id === Number(v.domain_id)); b.domain_id = d.id; b.user_id = d.user_id; }
    if (seen && v.where === "new") b.domain = v.domain.trim();
    if (!staff()) delete b.user_id;
    if (discord && v.token) b.token = v.token;
    const x = await post("/apps", b);
    // The application exists from here on, so a failed step must not make a second one.
    let part = discord ? "/bot" : "";
    if (zip && zip.file()) try { await send({ id: x.id, cwd: x.cwd, user_id: b.user_id || me }, zip.file(), zip.note); } catch (e) { toast(e.message, true); }
    if (hub) { part = "/github"; try { await put("/deploys", { app: x.id, repo: v.repo, branch: v.branch, token: v.token, run: true }); } catch (e) { toast(e.message, true); } }
    else toast(x.domain ? `The application will open at ${x.domain}` : "Application created");
    go(`app/${x.id}${part}`);
  };
  const gets = [
    !own && ["box", "Installed for you", "The language, the libraries and a first version that works"],
    own && ["spark", "Found by itself", "Node.js, Python, Bun and Go projects are recognised by their files"],
    quietly ? ["pulse", "Runs day and night", "It starts again by itself after an error or a restart of the server"] : ["lock", "HTTPS", "Free certificate once the name points here"],
    ["app", "A live console", "See what the program prints and type lines into it"],
    ["shield", "A room of its own", "The program only reaches its own folder, not your other websites or other customers"],
  ].filter(Boolean);
  return [back("#/apps/new", "New application"), h("div", { class: "head" }, h("div", { class: "row" }, tile(kind, lang), h("div", null, h("h1", null, t(title)), h("p", null, t(ABOUT[kind]))))),
    h("div", { class: "addgrid" }, formPanel("Settings", fields, submit, hub ? "Create and deploy" : own ? "Create application" : "Create and install", zip && zip.box),
      h("div", { class: "pile" }, discord && panel("Where to get the token", tokenSteps()),
        panel("What you get", h("ul", { class: "gets" }, gets.map(([ic, k, txt]) => h("li", null, h("span", { class: "gi" }, icon(ic)), h("div", null, h("b", null, t(k)), h("span", { class: "muted small" }, t(txt)))))))))];
}

/** Languages on the software page of the administrator. */
export function languages(list, used, after) {
  const install = (n) => act(() => post("/components", { name: n }), null, after);
  return list.map((r) => {
    const j = r.job, busy = j?.state === "running";
    return h("div", { class: "lang" }, tile("", r.lang), h("div", { class: "what" }, h("b", null, r.title), h("div", { class: "small " + (j?.state === "failed" ? "wrong" : "muted") }, busy || j?.state === "failed" ? t(j.msg) : r.version ? `${r.version}` : t("Not installed")), busy && h("div", { class: "bar" }, h("i", { style: `width:${j.pct}%` }))),
      !busy && (r.version ? [(r.newest ? r.newest !== r.version : r.name === "bun") && btn("Update", () => install(r.name), { class: "quiet" }), !["python", "go"].includes(r.name) && btn("Remove", async () => { if (await act(() => del(`/components/${r.name}`), `${r.title} removed`)) after(); }, { class: "quiet danger" })] : btn("Install", () => install(r.name), { class: "quiet", icon: "down" })));
  });
}
