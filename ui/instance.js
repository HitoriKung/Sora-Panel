// One application from the inside: how it runs, its console, its repository on GitHub and its settings.
import { state, h, t, icon, get, post, put, del, size, when, siteUrl, toast, act, btn, quiet, tag, dialog, confirmDo, formPanel, panel, head, facts, staff, page, every, go, refresh, popup } from "./core.js";
import { lineChart, choice } from "./dash.js";
import { around, tile, stateTag, what, switches, share, connect, reinstall, remove, limits, numbers, repoFields, isBot, isReady } from "./apps.js";
import { bot } from "./bot.js";

/** [address, name, icon, when it makes sense] */
const SECTIONS = [["", "Overview", "home"], ["bot", "Discord bot", "bot", (a) => isBot(a) || (!a.web && a.kind === "own")], ["console", "Console", "app"], ["domains", "Addresses", "globe", (a) => a.web], ["variables", "Variables", "key"], ["github", "GitHub", "branch"], ["settings", "Settings", "gear"]];

page("app", async (id, tab = "") => {
  const [rows, c] = await Promise.all([get("/apps"), around()]);
  let a = rows.find((x) => x.id === Number(id));
  const back = h("a", { class: "back", href: "#/apps" }, icon("back"), t("Applications"));
  if (!a) return [back, head("This application does not exist"), h("a", { class: "btn", href: "#/apps" }, t("All applications"))];
  const list = SECTIONS.filter(([, , , when]) => !when || when(a));
  if (!list.some(([k]) => k === tab)) tab = "";
  const listeners = [], top = h("div", { class: "shead" });
  const more = (e) => popup(e, [["Reinstall", "box", () => reinstall(a, look)], a.web && ["Connect a website", "link", () => connect(c, a)], 0, ["Delete application", "trash", () => remove(a, () => go("apps")), { danger: true }]]);
  const draw = () => {
    const first = a.sites[0], f = top.contains(document.activeElement) && [...top.querySelectorAll("a,button")].indexOf(document.activeElement);
    top.replaceChildren(tile(a.kind, a.runtime.split("-")[0]),
      h("div", { class: "sname" }, h("h1", null, a.name),
        h("div", { class: "row" }, first && h("a", { class: "surl", href: siteUrl(first.name, first.ssl_type), target: "_blank", rel: "noopener" }, icon(first.ssl_type ? "lock" : "globe"), first.name),
          stateTag(a), tag(what(a, c.rt)), !a.web && tag("No visitors"), staff() && h("span", { class: "muted small" }, t(`Account: ${a.owner}`)))),
      h("div", { class: "row sacts" }, switches(a, look), h("a", { class: "btn", href: `#/files/${a.user_id}/${encodeURIComponent(a.cwd)}` }, icon("folder"), t("Files")), btn("More", more, { icon: "dots", iconOnly: true })));
    if (f !== false) top.querySelectorAll("a,button")[f]?.focus();
  };
  async function look() {
    const now = (await get("/apps")).find((x) => x.id === a.id);
    if (!now) return go("apps");
    const changed = now.state !== a.state || now.enabled !== a.enabled || now.command !== a.command || now.env !== a.env || JSON.stringify(now.sites) !== JSON.stringify(a.sites);
    a = now;
    if (changed) draw();
    listeners.forEach((f) => f(a));
  }
  draw();
  every(2500, () => document.querySelector("dialog[open],.drop.ctx") || look().catch(() => {}));
  const body = await PARTS[tab]({ a, c, look, watch: (f) => listeners.push(f) });
  return [back, top, h("div", { class: "site" },
    h("nav", { class: "snav", "aria-label": t("Application") }, list.map(([k, l, ic]) => h("a", { href: `#/app/${a.id}${k ? "/" + k : ""}`, "aria-current": k === tab ? "page" : null }, icon(ic), h("span", null, t(l))))),
    h("div", { class: "smain" }, body))];
});

// ---- Overview ----
const pct = (v) => `${Math.round(v * 10) / 10}%`;
function overview({ a, c, watch }) {
  let range = "live";
  const live = [], figures = h("div", { class: "figures" }), about = h("div"), part = (rows, key, o) => lineChart(rows, [{ key, label: o.name }], { height: 170, ...o });
  const cpu = part([], "cpu", { name: "Processor", text: (v) => pct(v) }), ram = part([], "ram", { name: "Memory", bytes: 1, left: 58, text: (v) => size(v) });
  const show = (rows) => { cpu.renew(rows); ram.renew(rows); };
  const said = h("pre", { class: "log lastlines" });
  const draw = (a) => {
    const on = a.state === "running", n = share(a), figure = (label, value, of, p) => h("div", { class: "figure" }, h("span", { class: "muted" }, t(label)), h("b", { class: "num" }, value), p != null && h("div", { class: "bar" }, h("i", { class: p >= 90 ? "high" : "", style: `width:${Math.min(100, p)}%` })), h("small", { class: "muted" }, t(of)));
    figures.replaceChildren(
      figure("Processor", on ? pct(a.cpu ?? 0) : "0%", a.cpu_pct > 0 ? `of ${a.cpu_pct}% of the server` : "of the whole server", on ? n.cpu : 0),
      figure("Memory", size(on ? a.ram || 0 : 0), a.ram_mb > 0 ? `of ${size(a.ram_mb * 1048576)}` : "No own limit", on ? n.ram : 0));
    about.replaceChildren(facts([
      ["Language", what(a, c.rt)], ["Start command", h("code", null, a.command || t("None yet"))], ["Folder", h("a", { href: `#/files/${a.user_id}/${encodeURIComponent(a.cwd)}` }, a.cwd)], a.web && ["Port", h("code", null, String(a.port))],
      ["Reach", t(a.open ? "All files of the account" : "Only its own folder")],
      ["Source", a.deploy ? h("a", { href: `#/app/${a.id}/github` }, `${a.deploy.repo} (${a.deploy.branch})`) : t(a.kind === "own" ? "Uploaded" : a.kind ? "Template" : "Files of the account")],
      a.web && ["Addresses", a.sites.length ? a.sites.map((d) => h("div", null, h("a", { href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener" }, d.name))) : h("a", { href: `#/app/${a.id}/domains` }, t("Connect website"))],
    ]));
    if (!isReady(a)) figures.prepend(h("div", { class: "note warn" }, t("The bot starts as soon as it has its token."), " ", h("a", { href: `#/app/${a.id}/bot` }, t("Enter the token"))));
    if (!/^(running|stopped|installing|starting)$/.test(a.state)) figures.prepend(h("div", { class: "note bad" }, t(a.state), " ", h("a", { href: `#/app/${a.id}/console` }, t("Open the console"))));
  };
  const note = (a) => { live.push({ at: Date.now() / 1000, cpu: a.state === "running" ? a.cpu ?? 0 : 0, ram: a.state === "running" ? a.ram || 0 : 0 }); if (live.length > 240) live.shift(); if (range === "live") show([...live]); };
  const tail = async () => { const { text } = await get(`/apps/${a.id}/console`), rows = plain(text).trimEnd().split("\n").slice(-9); said.textContent = rows.join("\n") || t("Nothing logged yet"); };
  draw(a); note(a); tail().catch(() => {});
  watch((a) => { draw(a); note(a); tail().catch(() => {}); });
  const pick = async (v) => { range = v; if (v === "live") return show([...live]); const rows = await get(`/apps/${a.id}/usage?range=${v}`); if (range === v) show(rows); };
  return h("div", { class: "cols wide" },
    h("div", { class: "pile" },
      h("section", { class: "panel" }, h("header", null, h("h2", null, t("Resources")), choice("Time", [["live", "Live"], ["24h", "24 hours"], ["7d", "7 days"]], range, pick)), h("div", { class: "body" }, figures, h("h3", { class: "chart-title" }, t("Processor")), cpu, h("h3", { class: "chart-title" }, t("Memory")), ram)),
      h("section", { class: "panel" }, h("header", null, h("h2", null, t("Latest output")), h("a", { class: "btn", href: `#/app/${a.id}/console` }, icon("app"), t("Open the console"))), said)),
    h("div", { class: "pile" }, panel("Details", about)));
}

// ---- Console ----
const ESC = /\u001b\[([0-9;]*)m|\u001b(?:\[[0-?]*[ -/]*[@-~]|\][^\u0007\u001b]*(?:\u0007|\u001b\\)?|[@-Z\\-_])/g;
const plain = (s) => s.replace(ESC, "").replace(/[^\n]*\r(?!\n)/g, "").replace(/[\u0000-\u0008\u000b-\u001f]/g, "");
/** Text with terminal colours becomes spans; every other control sequence is dropped. */
function coloured(text, look) {
  const out = [], put = (s) => { s = s.replace(/[\u0000-\u0008\u000b-\u001f]/g, ""); if (s) out.push(look.fg == null && !look.bold && !look.dim ? document.createTextNode(s) : h("span", { class: [look.fg != null && "t" + look.fg, look.bold && "tb", look.dim && "td"].filter(Boolean).join(" ") }, s)); };
  let at = 0;
  for (const m of text.matchAll(ESC)) {
    put(text.slice(at, m.index)); at = m.index + m[0].length;
    if (m[1] == null) continue;
    const v = m[1].split(";").map(Number);
    for (let i = 0; i < v.length; i++) {
      const n = v[i];
      if (!n) { look.fg = null; look.bold = look.dim = false; } else if (n === 1) look.bold = true; else if (n === 2) look.dim = true; else if (n === 22) look.bold = look.dim = false; else if (n === 39) look.fg = null;
      else if (n >= 30 && n <= 37) look.fg = n - 30; else if (n >= 90 && n <= 97) look.fg = n - 90;
      else if (n === 38 || n === 48) { if (n === 38 && v[i + 1] === 5 && v[i + 2] < 16) look.fg = v[i + 2] % 8; i += v[i + 1] === 5 ? 2 : 4; }
    }
  }
  put(text.slice(at));
  return out;
}
const asked = {}; // lines sent before, per application
function terminal({ a, watch, look }) {
  let at = null, busy = false, half = "", paint = { fg: null }, hold = false, nth = -1;
  const said = (asked[a.id] ||= []);
  const out = h("pre", { class: "term-out", tabindex: 0, "aria-label": t("Output"), onscroll: () => { hold = out.scrollHeight - out.scrollTop - out.clientHeight > 40; down.hidden = !hold; } });
  const down = h("button", { type: "button", class: "btn small term-down", hidden: true, onclick: () => { hold = false; out.scrollTop = out.scrollHeight; } }, icon("downward"), t("Newest"));
  const add = (text) => {
    // A line that is written again and again, such as a progress bar, shows its last state.
    text = half + text; half = "";
    const cut = text.lastIndexOf("\u001b"); if (cut > text.length - 12 && !/[A-Za-z]/.test(text.slice(cut + 1))) { half = text.slice(cut); text = text.slice(0, cut); }
    text = text.replaceAll("\r\n", "\n").replace(/[^\n]*\r/g, "");
    for (const l of text.split(/(?<=\n)/)) if (l) out.append(h("span", { class: /^--- .* ---\n?$/.test(l) ? "term-mark" : null }, coloured(l, paint)));
    while (out.childNodes.length > 3000) out.firstChild.remove();
    if (!hold) out.scrollTop = out.scrollHeight;
  };
  const load = async () => {
    if (busy) return;
    busy = true;
    try {
      const r = await get(`/apps/${a.id}/console${at == null ? "" : `?from=${at}`}`);
      if (at != null && r.at < at) { out.replaceChildren(); half = ""; }
      if (at == null && !r.text) out.append(h("span", { class: "term-none" }, t("Nothing logged yet"))); else if (r.text) { out.querySelector(".term-none")?.remove(); add(r.text); }
      at = r.at;
      const on = r.state === "running";
      if (line.disabled === on) { line.disabled = !on; line.placeholder = t(on ? "Type a line and press Enter" : "The application is not running"); }
    } finally { busy = false; }
  };
  const line = h("input", { type: "text", disabled: true, autocomplete: "off", autocapitalize: "off", spellcheck: "false", maxlength: 4000, "aria-label": t("Line for the program"), placeholder: t("The application is not running"), onkeydown: (e) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    nth = Math.max(-1, Math.min(said.length - 1, nth + (e.key === "ArrowUp" ? 1 : -1)));
    line.value = nth < 0 ? "" : said[said.length - 1 - nth];
  } });
  const send = h("form", { class: "term-in", onsubmit: async (e) => {
    e.preventDefault();
    const text = line.value;
    if (line.disabled || !(await act(() => post(`/apps/${a.id}/input`, { text })))) return;
    if (text && said.at(-1) !== text) said.push(text);
    if (said.length > 50) said.shift();
    nth = -1; line.value = "";
    out.append(h("span", { class: "term-own" }, `› ${text}\n`));
    hold = false; out.scrollTop = out.scrollHeight;
    setTimeout(load, 250);
  } }, h("span", { "aria-hidden": "true" }, "›"), line, h("button", { class: "btn main small" }, t("Send")));
  const save = () => { const u = URL.createObjectURL(new Blob([out.textContent], { type: "text/plain" })); h("a", { href: u, download: `${a.name}.log` }).click(); setTimeout(() => URL.revokeObjectURL(u), 5000); };
  load().catch((e) => toast(e.message, true));
  every(1200, () => load().catch(() => {}));
  watch(() => {});
  setTimeout(() => matchMedia("(pointer: fine)").matches && !line.disabled && line.focus(), 400);
  return h("section", { class: "term" },
    h("header", null, h("span", { class: "term-name" }, icon("app"), a.name), h("div", { class: "row" },
      quiet("Copy", "copy", () => act(() => navigator.clipboard.writeText(out.textContent), "Copied")), quiet("Download", "down", save), quiet("Clear the view", "trash", () => { out.replaceChildren(); }))),
    h("div", { class: "term-hold" }, out, down), send,
    h("p", { class: "small" }, t("Lines go straight to your program, not to a command line of the server. Commands such as npm install belong under Settings.")));
}

// ---- GitHub, for applications and websites ----
const STEP = { done: ["Finished", "good"], failed: ["Failed", "bad"], running: ["Running", ""] };
/** q: {app} or {domain} */
export async function github(q, after = refresh) {
  const x = await get(`/deploys?${new URLSearchParams(q)}`), d = x.deploy;
  if (!d) return h("div", { class: "cols wide" },
    formPanel("Connect a repository", [...repoFields(), { name: "folder", label: "Folder in the repository", placeholder: t("Whole repository"), hint: "Only if the project is in a folder of its own, such as dist or web." }, { name: "auto", label: "Update on every push", type: "check", value: true }],
      async (v) => { await put("/deploys", { ...q, ...v, run: true }); toast("Connected. The files are on their way."); after(); }, "Connect and deploy"),
    panel("How it works", h("ol", { class: "steps" }, [
      "Enter the address of your repository. Its files are placed here right away.",
      "Add the webhook that is shown next to your repository on GitHub.",
      "From then on every push to the branch updates this place by itself.",
    ].map((s) => h("li", null, t(s))), h("li", null, t("Files that are only here, such as uploads, are kept. Files with the same name are replaced.")))));
  const running = x.job?.state === "running", url = location.origin + x.hook, copy = (v) => quiet("Copy", "copy", () => act(() => navigator.clipboard.writeText(v), "Copied"));
  const run = (sha) => act(() => post(`/deploys/${d.id}/run`, sha ? { sha } : {}), "Update started", after);
  if (running) { let was; every(1500, async () => { const n = await get(`/deploys?${new URLSearchParams(q)}`); if (n.job?.state !== "running" || n.job.msg !== was) { was = n.job?.msg; if (!document.querySelector("dialog[open]")) after(); } }); }
  const edit = async () => { if (await dialog({ title: "Change the connection", label: "Save", fields: [...repoFields(d), d.has_token && { name: "forget_token", label: "Remove the saved access token", type: "check" }, { name: "folder", label: "Folder in the repository", value: d.folder, placeholder: t("Whole repository") }, { name: "auto", label: "Update on every push", type: "check", value: !!d.auto }].filter(Boolean), submit: (v) => put("/deploys", { ...q, ...v }) })) { toast("Saved"); after(); } };
  const show = h("code", null, "•".repeat(20)), eye = quiet("Show", "eye", () => { show.textContent = show.textContent.startsWith("•") ? d.secret : "•".repeat(20); });
  return h("div", { class: "cols wide" }, h("div", { class: "pile" },
    h("section", { class: "panel" }, h("header", null, h("div", { class: "hub" }, icon("branch"), h("div", null, h("a", { class: "name", href: `https://github.com/${d.repo}`, target: "_blank", rel: "noopener noreferrer" }, d.repo), h("div", { class: "small muted" }, d.branch, d.folder && `, /${d.folder}`, d.sha && `, ${d.sha.slice(0, 7)}`))),
      h("div", { class: "row" }, btn("Change", edit), btn("Update now", () => run(), { class: "main", icon: "redo", disabled: running }))),
      h("div", { class: "body" }, running ? [h("p", { style: "margin-bottom:0.5rem" }, t(x.job.msg)), h("div", { class: "bar" }, h("i", { style: `width:${x.job.pct}%` }))]
        : x.job?.state === "failed" ? h("div", { class: "note bad", style: "margin:0" }, t(x.job.msg)) : h("p", { class: "muted" }, t(d.auto ? "Updates itself on every push, once the webhook is set." : "Updates only when you press the button.")))),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Versions"))), h("ul", { class: "runs" }, x.runs.map((r) => h("li", null, tag(...(STEP[r.status] || STEP.failed)),
      h("div", { class: "what" }, h("b", null, r.message || t("Unknown version")), h("div", { class: "small muted" }, [r.sha.slice(0, 7), r.author, when(r.started_at || r.created_at || r.at), r.starter && t(`by ${r.starter}`)].filter(Boolean).join(", ")), r.status === "failed" && h("div", { class: "small wrong" }, t(r.note))),
      r.status === "done" && r.sha && r.sha !== d.sha && btn("Go back to this", async () => { if (await dialog({ title: "Go back to this version?", text: `${r.sha.slice(0, 7)}: ${r.message}`, label: "Go back", submit: () => post(`/deploys/${d.id}/run`, { sha: r.sha }) })) { toast("Update started"); after(); } }, { class: "quiet" }), r.sha === d.sha && r.status === "done" && h("span", { class: "small muted" }, t("In use"))))))),
    h("div", { class: "pile" },
      panel("Webhook", [d.heard ? h("div", { class: "note", style: "margin-bottom:1rem" }, t(`GitHub last called ${when(d.heard)}.`)) : h("div", { class: "note warn" }, t("GitHub has not called yet. Add the webhook there, so that a push updates this place.")),
        h("ol", { class: "steps" }, h("li", null, h("a", { href: `https://github.com/${d.repo}/settings/hooks/new`, target: "_blank", rel: "noopener noreferrer" }, t("Open the webhook page of the repository"))),
          h("li", null, "Payload URL", h("div", { class: "copyline" }, h("code", null, url), copy(url))), h("li", null, "Content type: ", h("code", null, "application/json")),
          d.secret && h("li", null, "Secret", h("div", { class: "copyline" }, show, eye, copy(d.secret))), h("li", null, t("Press Add webhook. Everything else can stay as it is."))),
        location.protocol === "http:" && h("p", { class: "small muted", style: "margin-bottom:0.9rem" }, t("GitHub must be able to reach this address from the internet.")),
        btn("New secret", async () => { if (await confirmDo("Create a new secret?", "The webhook on GitHub stops working until you enter the new secret there.", "Create new secret", () => post(`/deploys/${d.id}/secret`), "New secret created")) after(); })]),
      panel("Disconnect", [h("p", { class: "muted", style: "margin-bottom:1rem" }, t("The files stay here, but no longer follow the repository.")), btn("Disconnect GitHub", async () => { if (await confirmDo("Disconnect GitHub?", "The files stay here, but no longer follow the repository.", "Disconnect", () => del(`/deploys/${d.id}`), "Disconnected")) after(); }, { class: "danger" })])));
}

// ---- Variables ----
function variables({ a }) {
  const rows = h("div", { class: "vars" }), lines = (a.env || "").split("\n").filter((l) => l.trim()), odd = lines.some((l) => !/^\s*[A-Za-z_][A-Za-z0-9_]*=/.test(l));
  let raw = odd && h("textarea", { rows: 10, spellcheck: "false", "aria-label": t("Variables") }, a.env);
  const add = (k = "", v = "", fresh) => {
    const key = h("input", { type: "text", value: k, placeholder: "NAME", spellcheck: "false", "aria-label": t("Name") }), val = h("input", { type: fresh ? "text" : "password", value: v, placeholder: t("Value"), autocomplete: "off", spellcheck: "false", "aria-label": t("Value") });
    const el = h("div", { class: "var" }, key, val, quiet("Show", "eye", () => { val.type = val.type === "password" ? "text" : "password"; }), quiet("Delete", "trash", () => el.remove(), 1));
    // A whole .env file can be pasted into the first field.
    key.addEventListener("paste", (e) => { const s = e.clipboardData.getData("text"); if (!s.includes("=")) return; e.preventDefault(); for (const l of s.split(/\r?\n/)) { const m = /^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)=(.*)$/.exec(l); if (m) add(m[1], m[2].replace(/^(["'])(.*)\1$/, "$2")); } if (!key.value) el.remove(); });
    rows.append(el);
    return key;
  };
  for (const l of odd ? [] : lines) { const i = l.indexOf("="); add(l.slice(0, i).trim(), l.slice(i + 1)); }
  if (!odd && !lines.length) add("", "", 1);
  const save = () => act(async () => {
    const env = raw ? raw.value : [...rows.children].map((r) => [...r.querySelectorAll("input")].map((i) => i.value)).filter(([k, v]) => k.trim() || v).map(([k, v]) => { if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(k.trim())) throw new Error(`"${k}" is not a valid name. Use letters, digits and _.`); return `${k.trim()}=${v}`; }).join("\n");
    await put(`/apps/${a.id}`, { env });
    toast(a.enabled ? "Saved. The application restarts." : "Saved"); refresh();
  });
  return h("section", { class: "panel" }, h("header", null, h("h2", null, t("Variables")), !raw && btn("Add variable", () => add("", "", 1).focus(), { icon: "plus" })),
    h("div", { class: "body" }, h("p", { class: "muted", style: "margin-bottom:1rem" }, t("Passwords and addresses that your program reads from its environment. PORT is always set by the panel. A whole .env file can be pasted into a name field.")), raw || rows),
    h("footer", null, btn("Save and restart", save, { class: "main" })));
}

// ---- Domains and settings ----
const domains = ({ a, c }) => h("section", { class: "panel" }, h("header", null, h("h2", null, t("Addresses of this application")), btn("Connect website", () => connect(c, a), { class: "main", icon: "plus" })),
  a.sites.length ? h("ul", { class: "runs" }, a.sites.map((d) => h("li", null, icon("globe"), h("div", { class: "what" }, h("a", { class: "name", href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener" }, d.name), h("div", { class: "small muted" }, t(d.ssl_type ? "With HTTPS" : "Without HTTPS"))),
    h("a", { class: "btn", href: `#/site/${d.id}/https` }, t(d.ssl_type ? "HTTPS" : "Turn on HTTPS")), h("a", { class: "btn quiet", href: `#/site/${d.id}` }, t("Settings")), quiet(`Disconnect ${d.name}`, "x", () => act(() => del(`/apps/${a.id}/domain/${d.id}`), "Website disconnected", refresh)))))
    : h("div", { class: "empty" }, h("b", null, t("No address yet")), t("Connect a domain or subdomain, so that visitors can reach the application.")));

function settings({ a, c }) {
  const lang = a.runtime.split("-")[0], choices = c.rt.runtimes.filter((r) => (r.version || c.rt.can_install || r.name === a.runtime) && (a.kind === "own" || !lang || r.lang === lang));
  return h("div", { class: "cols wide" },
    formPanel("Settings", [
      { name: "name", label: "Name", value: a.name, required: true }, limits(a),
      { name: "runtime", label: "Language", type: "select", value: a.runtime, options: [["", "None"], ...choices.map((r) => [r.name, r.title])] },
      { name: "command", label: "Start command", value: a.command, required: true, placeholder: "node server.js", hint: a.web ? "The program must listen on the port in the PORT variable." : null },
      { name: "setup", label: "Installation commands", type: "area", rows: 3, value: a.setup, hint: "One per line. They run before the first start and when you reinstall." },
      { name: "cwd", label: "Folder", value: a.cwd },
      { name: "web", label: "Has visitors", type: "check", value: !!a.web, hint: "Switch it off for bots and other programs that need no address." },
      { name: "open", label: "May use all files of the account", type: "check", value: !!a.open, hint: "Off is safer: the program only reaches its own folder. Commands of this application follow the same rule." },
    ], async (v) => { await put(`/apps/${a.id}`, numbers(v)); toast("Application saved"); refresh(); }, "Save and restart"),
    h("div", { class: "pile" },
      panel("Reinstall", [h("p", { class: "muted", style: "margin-bottom:1rem" }, t("Installs the libraries again, or puts the original files back.")), btn(a.command ? "Reinstall" : "Upload project", () => reinstall(a, refresh), { icon: "box" })]),
      panel("Delete application", [h("p", { class: "muted", style: "margin-bottom:1rem" }, t("The program stops. Connected websites show their own files again.")), btn("Delete application", () => remove(a, () => go("apps")), { class: "danger", icon: "trash" })])));
}
const PARTS = { "": overview, bot, console: terminal, github: ({ a }) => github({ app: a.id }), variables, domains, settings };
