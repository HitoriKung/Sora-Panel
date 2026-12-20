// Websites: the list, adding one, and everything about one website in clear sections.
import { state, h, t, icon, get, post, put, del, size, count, when, siteUrl, toast, act, btn, quiet, tag, statusTag, dialog, confirmDo, formPanel, listPanel, panel, facts, staff, ownerCol, days, barChart, page, widget, wlist, hueOf, letter, every, go, refresh, field, values, may, folderLink, openEditor, popup, quietList, listRow } from "./core.js";
import { action } from "./shell.js";
import { github } from "./instance.js";
import { health, maintenance } from "./care.js";
import { ownerField } from "./pages.js";

const own = () => (staff() ? [ownerCol] : []);
const link = (href, text, cls) => h("a", { href, class: cls }, text);
const back = (href, text) => h("a", { class: "back", href }, icon("back"), t(text));
const phpOptions = () => [["", `Newest installed${state.me.php[0] ? ` (${state.me.php[0]})` : ""}`], ...state.me.php.map((v) => [v, `PHP ${v}`])];
const MODE = { php: "PHP", static: "Static files", proxy: "Application", redirect: "Redirect" };

// ---- The list ----
action("Add website", "plus", () => addSite());
export const addSite = () => go("sites/new");
function siteList(rows) {
  // A subdomain stands below its domain.
  const ids = new Set(rows.map((d) => d.id)), below = (d) => d.parent && ids.has(d.parent_id), root = (d) => (below(d) ? d.parent : d.name);
  const list = [...rows].sort((a, b) => root(a).localeCompare(root(b)) || !!below(a) - !!below(b) || a.name.localeCompare(b.name));
  const menu = (d) => (e) => popup(e, [["Open website", "link", () => window.open(siteUrl(d.name, d.ssl_type), "_blank", "noopener")], d.kind !== "alias" && ["Check and repair", "pulse", () => go(`site/${d.id}/security`)], d.kind !== "alias" && ["Visitors and logs", "eye", () => go(`site/${d.id}/stats`)], 0, ["Delete", "trash", () => removeSite(d), { danger: true }]]);
  return quietList(list, (d) => listRow({ href: `#/site/${d.id}`, cls: below(d) ? "child" : "", face: letter(d.name), name: d.name,
    sub: [d.kind === "subdomain" && t("Subdomain"), d.kind === "alias" && t(`Alias of ${d.parent}`), staff() && d.owner].filter(Boolean).join(" · "),
    mid: d.kind !== "alias" && [t(MODE[d.mode]) + (d.mode === "php" && d.php_version ? ` ${d.php_version}` : ""), h("div", { class: "small safe" + (d.ssl_type ? " on" : "") }, d.ssl_type && icon("lock"), t(d.ssl_type ? "HTTPS" : "Without HTTPS"))],
    state: [h("span", { class: "cond " + (d.status !== "active" ? "bad" : d.closed ? "" : "on") }, t(d.status !== "active" ? "Suspended" : d.closed ? "Maintenance" : "Online")), h("span", { class: "small muted num" }, t(`${count(d.hits)} requests`), " · ", size(d.bytes))],
    acts: [h("a", { class: "btn quiet", href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener", title: t("Open website"), "aria-label": t(`Open ${d.name}`) }, icon("link")), btn(`More for ${d.name}`, menu(d), { icon: "dots", iconOnly: true, class: "quiet" })] }),
  { find: (d) => d.name + " " + d.owner, empty: ["globe", "No websites yet", "Add a domain to get its folder, DNS zone and website.", btn("Add website", addSite, { class: "main", icon: "plus" })] });
}
async function removeSite(d, after) {
  if (await confirmDo(`Delete ${d.name}?`, "Its settings, DNS records, mailboxes with all mail, certificate and subdomains are deleted for good. Files in the account folder are kept.", "Delete website", () => del(`/domains/${d.id}`), `${d.name} was deleted`)) after ? after() : refresh();
}
page("sites", async (sub) => {
  if (sub === "new") return addPage();
  return [h("div", { class: "head" }, h("div", null, h("h1", null, t("Websites")), h("p", null, t("Requests and traffic are for the current month."))),
    h("div", { class: "row" }, h("a", { class: "btn", href: "#/guide" }, icon("lines"), t("Guides")), btn("Add website", addSite, { class: "main", icon: "plus" }))), siteList(await get("/domains"))];
});

// ---- Adding a website ----
const KINDS = [
  ["domain", "New domain", "globe", "A domain you own, such as example.com. It gets its own folder, DNS zone, www name and email addresses."],
  ["subdomain", "Subdomain", "branch", "A part of one of your domains, such as shop.example.com, with a folder of its own."],
  ["alias", "Alias", "link", "Another name for a website you already have. Visitors see the same website."],
];
const STARTS = [["empty", "Empty website", "folder", "Upload your own files"], ["wordpress", "WordPress", "brush", "Install it in the next step"], ["laravel", "Laravel", "code", "Create a project in the next step"]];
async function addPage() {
  const [owner, doms] = [await ownerField(), (await get("/domains")).filter((d) => d.kind === "domain")];
  const s = state.me.server;
  let kind = "domain", start = "empty";
  const cards = h("div", { class: "kinds", role: "radiogroup", "aria-label": t("What do you want to add?") });
  const form = h("form", { class: "panel addform" });
  const side = h("div", { class: "pile" });
  const err = h("p", { class: "form-error", role: "alert" });
  const shown = () => {
    const v = values(form), main = doms.find((x) => String(x.id) === String(v.parent_id))?.name || "example.com";
    const name = (v.name || "").trim().toLowerCase();
    return kind === "subdomain" ? `${name || "shop"}.${main}` : name || (kind === "alias" ? "example.net" : "example.com");
  };
  const draw = () => {
    cards.replaceChildren(...KINDS.map(([k, l, ic, text]) => {
      const off = k !== "domain" && !doms.length;
      return h("button", { type: "button", class: "kind", role: "radio", "aria-checked": String(k === kind), disabled: off, onclick: () => { kind = k; draw(); } },
        h("span", { class: "ki" }, icon(ic)), h("b", null, t(l)), h("span", { class: "small muted" }, t(off ? "Add a domain first" : text)));
    }));
    const main = { name: "parent_id", label: kind === "alias" ? "Shows the website of" : "Main domain", type: "select", options: doms.map((d) => [d.id, d.name]) };
    const fields = kind === "domain" ? [{ name: "name", label: "Domain name", required: true, placeholder: "example.com", hint: "Without www and without https://. www works by itself." }, ...owner]
      : kind === "subdomain" ? [main, { name: "name", label: "Subdomain", required: true, placeholder: "shop", hint: "Only the first part. Letters, digits and dashes." }]
      : [{ name: "name", label: "Alias name", required: true, placeholder: "example.net" }, main];
    const addr = h("div", { class: "addr" }, icon("globe"), h("span"));
    const startPick = h("div", { class: "starts", role: "radiogroup", "aria-label": t("Start with") }, STARTS.map(([k, l, ic, text]) => h("button", { type: "button", class: "start", role: "radio", "aria-checked": String(k === start), onclick: (e) => { start = k; e.currentTarget.parentNode.querySelectorAll(".start").forEach((b) => b.setAttribute("aria-checked", String(b === e.currentTarget))); } }, icon(ic), h("span", null, h("b", null, t(l)), h("small", { class: "muted" }, t(text))))));
    form.replaceChildren(
      h("header", null, h("h2", null, t(KINDS.find((k) => k[0] === kind)[1]))),
      h("div", { class: "body" },
        ...fields.flatMap((f) => (f.name === "name" ? [field(f), addr] : [field(f)])),
        kind !== "alias" && [field({ name: "php_version", label: "PHP version", type: "select", options: phpOptions(), hint: "You can change it at any time." }), h("div", { class: "field" }, h("label", null, t("Start with")), startPick)],
        err),
      h("footer", null, h("a", { class: "btn", href: "#/sites" }, t("Cancel")), h("button", { class: "btn main", type: "submit" }, icon("plus"), t(kind === "alias" ? "Add alias" : "Add website"))));
    const update = () => { addr.lastChild.textContent = shown(); summary(); };
    form.oninput = update;
    update();
  };
  const summary = () => {
    const n = shown(), v = values(form), main = doms.find((x) => String(x.id) === String(v.parent_id))?.name;
    const items = kind === "domain" ? [
      ["folder", "Website folder", `domains/${n}/public_html`],
      ["dns", "DNS zone", s.ip ? `${n} and www.${n} point to ${s.ip}` : `${n} and www.${n} point to this server`],
      ["mail", "Email", "MX, SPF, DKIM and DMARC records are added for you"],
      ["lock", "HTTPS", "Free certificate once the domain points here"],
    ] : kind === "subdomain" ? [
      ["folder", "Website folder", `domains/${n}/public_html`],
      ["dns", "DNS record", main ? `Added to the zone of ${main}` : "Added to the zone of the main domain"],
      ["lock", "HTTPS", "Free certificate once the name points here"],
    ] : [
      ["link", "Same website", `${n} and www.${n} show ${main || "the chosen website"}`],
      ["dns", "DNS zone", s.ip ? `A zone of its own that points to ${s.ip}` : "A zone of its own that points to this server"],
    ];
    side.replaceChildren(...[
      panel("What you get", h("ul", { class: "gets" }, items.map(([ic, k, txt]) => h("li", null, h("span", { class: "gi" }, icon(ic)), h("div", null, h("b", null, t(k)), h("span", { class: "muted small" }, t(txt))))))),
      kind !== "subdomain" && panel("Then point the domain here", [
        h("p", { class: "muted small" }, t("At the company where you bought the domain, use one of these two ways:")),
        h("ol", { class: "ways" },
          h("li", null, h("b", null, t("Name servers")), h("span", { class: "muted small" }, t("Change them to:")), h("code", null, s.ns1 || "ns1.example.com"), h("code", null, s.ns2 || "ns2.example.com")),
          h("li", null, h("b", null, t("Or an A record")), h("span", { class: "muted small" }, t("for the domain and for www, pointing to:")), s.ip ? h("code", null, s.ip) : h("span", null, t("the IP address of this server")))),
        h("a", { class: "btn", href: "#/guide/domain" }, icon("lines"), t("Step by step guide")),
      ])].filter(Boolean));
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    const b = form.querySelector("[type=submit]");
    b.disabled = true; err.textContent = "";
    try {
      const v = values(form), r = await post("/domains", { ...v, kind, name: (v.name || "").trim() });
      toast(`${r.name} was added`);
      go(kind !== "alias" && start !== "empty" ? `site/${r.id}/addons/${start}` : `site/${r.id}`);
    } catch (x) { err.textContent = t(x.message); b.disabled = false; }
  };
  draw();
  return [back("#/sites", "Websites"), h("div", { class: "head" }, h("div", null, h("h1", null, t("Add website")), h("p", null, t("Choose what you want to add. Everything else is set up for you.")))),
    cards, h("div", { class: "addgrid" }, form, side)];
}

// ---- One website ----
const SECTIONS = [
  ["", "Overview", "home"], ["domain", "Domain and HTTPS", "lock"], ["php", "PHP", "code", (d) => d.mode === "php"], ["settings", "Type and folder", "gear"],
  ["security", "Security", "shield"], ["errors", "Error pages", "warn", (d) => d.mode === "php" || d.mode === "static"], ["stats", "Visitors and logs", "pulse"], ["addons", "Add-ons", "spark", (d) => d.mode === "php" || d.mode === "static"],
];
/** Sections that somebody who was invited may open. */
const allowed = (k) => !state.me.help || k === "" || (k === "stats" ? may("files") || may("settings") : k === "addons" ? false : may("settings"));
const MOVED = { https: "domain", redirects: "domain", protect: "security", health: "security", traffic: "stats", logs: "stats", github: "addons", wordpress: "addons", laravel: "addons" };
const ADDONS = [
  ["wordpress", "WordPress", "W", "#21759b", "A website or blog you edit in the browser. Installed with a database of its own.", (d) => d.mode === "php"],
  ["laravel", "Laravel", "L", "#f05340", "Create a new Laravel project or make an uploaded one ready, then run artisan without a terminal.", (d) => d.mode === "php"],
  ["github", "GitHub", null, "#24292f", "Places the files of a repository here and updates them on every push.", (d) => d.mode === "php" || d.mode === "static"],
];
page("site", async (id, tab = "", sub) => {
  if (MOVED[tab]) { sub = ["github", "wordpress", "laravel"].includes(tab) ? tab : tab === "logs" ? sub : undefined; tab = MOVED[tab]; }
  const x = await get(`/domains/${id}`), d = x.domain, alias = d.kind === "alias", addons = ADDONS.filter((a) => a[5](d));
  const list = alias ? [] : SECTIONS.filter(([, , , when]) => !when || when(d)).filter(([k]) => allowed(k));
  if (!list.some(([k]) => k === tab)) tab = "";
  const body = alias ? h("div", { class: "note" }, t("This alias shows the website of its main domain and follows its settings.")) : await SITE[tab](d, x, sub, addons);
  const url = siteUrl(d.name, d.ssl_type);
  const more = (e) => popup(e, [
    staff() && [d.status === "active" ? "Suspend" : "Activate", d.status === "active" ? "stop" : "play", () => act(() => put(`/domains/${id}`, { status: d.status === "active" ? "suspended" : "active" }), d.status === "active" ? "Website suspended" : "Website is active again", refresh)],
    ["Delete website", "trash", () => removeSite(d, () => go("sites")), { danger: true }],
  ]);
  return [
    !state.me.help && back("#/sites", "Websites"),
    h("div", { class: "shead" },
      h("span", { class: "sav", style: `--hue:${hueOf(d.name)}`, "aria-hidden": "true" }, d.name[0].toUpperCase()),
      h("div", { class: "sname" }, h("h1", null, d.name),
        h("div", { class: "row" },
          h("a", { class: "surl", href: url, target: "_blank", rel: "noopener" }, icon(d.ssl_type ? "lock" : "globe"), url.replace(/\/$/, "")),
          d.closed ? tag("Maintenance", "warn") : statusTag(d.status),
          !alias && (d.ssl_type ? tag("HTTPS", "good") : tag("No HTTPS", "warn")),
          !alias && tag(d.mode === "php" ? `PHP ${d.php_version || state.me.php[0] || ""}`.trim() : MODE[d.mode]),
          staff() && h("span", { class: "muted small" }, t(`Account: ${d.owner}`)))),
      h("div", { class: "row sacts" },
        h("a", { class: "btn main", href: url, target: "_blank", rel: "noopener" }, icon("link"), t("Open website")),
        !alias && may("files") && h("a", { class: "btn", href: folderLink(d.user_id, d.docroot) }, icon("folder"), t("Files")),
        !state.me.help && btn("More", more, { icon: "dots", iconOnly: true }))),
    list.length ? h("div", { class: "site" },
      h("nav", { class: "snav", "aria-label": t("Website") }, list.map(([k, l, ic]) => h("a", { href: `#/site/${id}${k ? "/" + k : ""}`, "aria-current": k === tab ? "page" : null }, icon(ic), h("span", null, t(l))))),
      h("div", { class: "smain" }, body)) : body,
  ];
});
const LEVEL = { bad: 0, warn: 1 };
const tile = (label, value, sub, kind) => h("div", { class: "stile " + (kind || "") }, h("span", { class: "muted small" }, t(label)), h("b", null, value), sub && h("small", { class: "muted" }, sub));
/** How the website is doing and where to go next. */
async function overview(d, x) {
  const stats = days(await get(`/domains/${d.id}/stats`).catch(() => []), 14), hits = stats.reduce((a, r) => a + r.hits, 0), bytes = stats.reduce((a, r) => a + r.bytes, 0);
  const check = h("div", { class: "wb-wait muted" }, t("Checking the website"));
  get(`/domains/${d.id}/check`).then((c) => {
    const found = c.items.filter((i) => i.level in LEVEL).sort((a, b) => LEVEL[a.level] - LEVEL[b.level]), bad = found.filter((i) => i.level === "bad").length;
    check.replaceWith(found.length ? h("div", null, h("p", { class: "verdict " + (bad ? "bad" : "warn") }, t(bad ? (bad === 1 ? "1 problem found" : `${bad} problems found`) : found.length === 1 ? "1 thing can be improved" : `${found.length} things can be improved`)),
      wlist(found.slice(0, 4).map((i) => [settings && `#/site/${d.id}/security`, h("span", { class: "flag " + i.level }, icon(i.level === "bad" ? "warn" : "spark")), t(i.title), null, icon("right")]), ""))
      : h("div", { class: "empty calm" }, h("span", { class: "flag good" }, icon("check")), h("b", null, t("Everything looks fine")), t("Domain, HTTPS, files, PHP and the start page were checked.")));
  }, (e) => check.replaceWith(h("p", { class: "muted" }, t(e.message))));
  const dns = d.kind === "domain" ? d.id : d.parent_id;
  const files = folderLink(d.user_id, d.docroot), all = !state.me.help, settings = may("settings");
  return [
    h("div", { class: "stiles" },
      tile("Status", t(d.closed ? "Maintenance" : d.status === "active" ? "Online" : "Suspended"), null, d.closed ? "warn" : d.status === "active" ? "good" : "bad"),
      tile("HTTPS", t(d.ssl_type ? "On" : "Off"), d.ssl_type ? t(`Until ${d.ssl_expires}`) : settings && h("a", { href: `#/site/${d.id}/domain` }, t("Turn on")), d.ssl_type ? "good" : "warn"),
      tile(d.mode === "php" ? "PHP version" : "Type", d.mode === "php" ? d.php_version || state.me.php[0] || "-" : t(MODE[d.mode]), d.mode === "php" && settings && h("a", { href: `#/site/${d.id}/php` }, t("Settings"))),
      tile("Visitors, 14 days", count(hits), t(`${size(bytes)} transferred`))),
    h("div", { class: "bento" },
      widget("w8", "Visitors, last 14 days", "pulse", 170, barChart(stats, "Requests", { key: "hits", height: 190 }), allowed("stats") && h("a", { class: "more", href: `#/site/${d.id}/stats` }, t("Details"))),
      widget("w4", "Health", "shield", 150, check, settings && h("a", { class: "more", href: `#/site/${d.id}/security` }, t("Details"))),
      widget("w8", "About this website", "list", 255, facts([
        ["Address", h("a", { href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener" }, d.name)],
        d.mode === "redirect" ? ["Sends visitors to", d.redirect_url] : d.mode === "proxy" ? ["Application", x.apps.find((a) => a.id === d.app_id)?.name || t("None chosen")] : ["Website folder", may("files") ? h("a", { href: files }, h("code", null, d.docroot)) : h("code", null, d.docroot)],
        ["Type", t(MODE[d.mode])],
        ["HTTPS", d.ssl_type ? t(`Valid until ${d.ssl_expires}`) : settings ? h("a", { href: `#/site/${d.id}/domain` }, t("Turn on HTTPS")) : t("Off")],
        x.children.length > 0 && ["Other names", x.children.map((c) => c.name).join(", ")],
        staff() && ["Account", d.owner],
        ["Added", when(d.created_at)],
      ])),
      widget("w4", "Shortcuts", "spark", 305, h("div", { class: "quick" }, [
        may("files") && ["Files", "folder", 75, files], may("databases") && ["Databases", "db", 160, "#/databases"], may("email") && ["Email", "mail", 235, "#/email"],
        may("dns") && ["DNS", "dns", 190, `#/dns/${dns}`], all && ["Backups", "box", 20, "#/backups"], allowed("stats") && ["Logs", "list", 265, `#/site/${d.id}/stats`],
      ].filter(Boolean).map(([l, ic, hue, href]) => h("a", { href, style: `--hue:${hue}` }, h("span", { class: "q" }, icon(ic)), h("span", null, t(l))))))),
  ];
}

const SITE = {
  "": overview,
  domain: (d, x) => [...https(d, x),
    listPanel("Redirects", x.redirects, [
      { label: "From", cell: (r) => h("code", null, r.path) }, { label: "To", cell: (r) => h("span", { style: "overflow-wrap:anywhere" }, r.target) },
      { label: "Type", cell: (r) => t(r.code === 301 || r.code === 308 ? "Permanent" : "Temporary") + ` (${r.code})` },
      { acts: 1, cell: (r) => quiet(`Delete redirect ${r.path}`, "trash", () => act(() => del(`/redirects/${r.id}`), "Redirect deleted", refresh), 1) },
    ], { title: "No redirects", text: "Send an old page to a new address." }, { actions: btn("Add redirect", async () => {
      if (await dialog({ title: "Add redirect", label: "Add redirect", fields: [{ name: "path", label: "From path", required: true, placeholder: "/old-page" }, { name: "target", label: "To address", required: true, placeholder: "/new-page or https://example.com/page" }, { name: "code", label: "Type", type: "select", options: [["301", "Permanent (301)"], ["302", "Temporary (302)"]] }], submit: (v) => post(`/domains/${d.id}/redirects`, v) })) { toast("Redirect added"); refresh(); }
    }, { icon: "plus" }) }),
    x.children.length > 0 && panel("Subdomains and aliases", h("ul", { class: "wl" }, x.children.map((c) => h("li", null, h("a", { class: "wr", href: `#/site/${c.id}` }, letter(c.name), h("span", { class: "wn" }, h("span", { class: "wt" }, c.name), h("small", { class: "muted" }, t(c.kind === "alias" ? "Alias" : "Subdomain"))), icon("right")))))),
    h("p", { class: "muted small helpline" }, icon("lines"), h("a", { href: "#/guide/domain" }, t("How to point a domain at this server"))),
  ],
  php: async (d, x) => h("div", { class: "pile" }, phpPanel(d, x), await extensions(d)),
  settings: (d, x) => h("div", { class: "cols wide" }, formPanel("Website type and folder", [
    { name: "mode", label: "Website type", type: "select", value: d.mode, options: [["php", "PHP website"], ["static", "Static files only"], ["proxy", "Application (Node.js, Python and others)"], ["redirect", "Redirect to another address"]] },
    { name: "app_id", label: "Application", type: "select", value: d.app_id || "", options: [["", x.apps.length ? "Choose one" : "No applications yet"], ...x.apps.map((a) => [a.id, a.name])], show: (v) => v.mode === "proxy" },
    { name: "redirect_url", label: "Redirect to", value: d.redirect_url, placeholder: "https://example.com", show: (v) => v.mode === "redirect" },
    { name: "docroot", label: "Website folder", value: d.docroot, hint: "Inside the account folder. Frameworks such as Laravel need their public folder here.", show: (v) => v.mode === "php" || v.mode === "static" },
    { name: "rewrite", label: "Send unknown addresses to index.php", type: "check", value: d.rewrite, hint: "Needed for clean links in WordPress, Laravel and similar. This server does not read .htaccess files.", show: (v) => v.mode === "php" },
    { name: "listing", label: "Show a file list when a folder has no index page", type: "check", value: d.listing, show: (v) => v.mode === "php" || v.mode === "static" },
  ], async (v) => { await put(`/domains/${d.id}`, v); toast("Settings saved"); refresh(); }), maintenance(d)),
  security: async (d, x) => [health(d), await hotlink(d), listPanel("Password protected folders", x.protected, [
    { label: "Folder", cell: (r) => h("code", null, r.path) }, { label: "Username", cell: (r) => r.username },
    { acts: 1, cell: (r) => quiet(`Remove ${r.username} from ${r.path}`, "trash", () => act(() => del(`/protected/${r.id}`), "Access removed", refresh), 1) },
  ], { title: "No protected folders", text: "Ask visitors for a username and password before they can open a folder." }, { actions: btn("Protect a folder", async () => {
    if (await dialog({ title: "Protect a folder", text: "Use / for the whole website. To change a password, enter the same folder and username again.", label: "Protect folder", fields: [{ name: "path", label: "Folder", value: "/", required: true }, { name: "username", label: "Username", required: true }, { name: "password", label: "Password", type: "password", required: true }], submit: (v) => post(`/domains/${d.id}/protected`, v) })) { toast("Folder protected"); refresh(); }
  }, { icon: "plus" }) })],
  errors: (d) => errorPages(d),
  stats: async (d, _, kind = "access") => {
    const [rows, { text }] = await Promise.all([get(`/domains/${d.id}/stats`).then((r) => days(r, 30)), get(`/domains/${d.id}/logs?kind=${kind}`)]), sum = (k) => rows.reduce((a, r) => a + r[k], 0);
    const p = h("pre", { class: "log", tabindex: 0 }, text || t(kind === "error" ? "No PHP errors have been logged." : "No requests yet."));
    setTimeout(() => (p.scrollTop = p.scrollHeight));
    const pick = h("select", { "aria-label": t("Log"), onchange: (e) => go(`site/${d.id}/stats/${e.target.value}`) }, h("option", { value: "access" }, t("Requests")), h("option", { value: "error" }, t("PHP errors")));
    pick.value = kind;
    return [panel("Requests per day, last 30 days", barChart(rows, "Requests"), h("span", { class: "muted" }, t(`${count(sum("hits"))} requests, ${size(sum("bytes"))} transferred`))),
      h("section", { class: "panel" }, h("header", null, h("h2", null, t("Latest log entries")), h("div", { class: "row" }, h("div", null, pick), btn("Reload", refresh, { icon: "redo" }))), p)];
  },
  addons: async (d, x, which, addons) => {
    const back2 = h("a", { class: "back", href: `#/site/${d.id}/addons` }, icon("back"), t("All add-ons"));
    if (which === "wordpress" && addons.some((a) => a[0] === which)) return [back2, wordpress(d, x)];
    if (which === "laravel" && addons.some((a) => a[0] === which)) return [back2, await laravel(d)];
    if (which === "github" && addons.some((a) => a[0] === which)) return [back2, await github({ domain: d.id })];
    const gh = addons.some((a) => a[0] === "github") && (await get(`/deploys?domain=${d.id}`).catch(() => ({}))).deploy;
    const lv = addons.some((a) => a[0] === "laravel") && (await get(`/domains/${d.id}/laravel`).catch(() => ({}))).project;
    const on = { wordpress: x.wordpress && "Installed", github: gh && t(`Connected to ${gh.repo}`), laravel: lv && "Project found" };
    return h("div", { class: "addons" }, addons.map(([k, name, mark, color, text]) => h("a", { class: "addon", href: `#/site/${d.id}/addons/${k}` },
      h("span", { class: "apptile", style: `background:${color}`, "aria-hidden": "true" }, mark || icon("branch")),
      h("b", null, name), h("p", { class: "muted" }, t(text)),
      h("span", { class: "foot" }, on[k] ? tag(on[k], "good") : tag("Not set up"), h("span", { class: "btn" + (on[k] ? "" : " main") }, t(on[k] ? "Manage" : k === "github" ? "Connect" : k === "laravel" ? "Set up" : "Install"))))));
  },
};

// ---- PHP ----
/** Every time zone, as "(UTC+07:00) Asia/Bangkok", ordered by its offset from UTC today. */
function zones(current) {
  const now = new Date(), list = new Set(["UTC", ...(Intl.supportedValuesOf?.("timeZone") || []), current].filter(Boolean));
  return [...list].map((z) => {
    let off = "+00:00";
    try { const n = new Intl.DateTimeFormat("en-US", { timeZone: z, timeZoneName: "longOffset" }).formatToParts(now).find((p) => p.type === "timeZoneName")?.value || ""; off = n.replace("GMT", "") || "+00:00"; } catch { /* a name this browser does not know */ }
    const [hh, mm] = off.slice(1).split(":").map(Number), min = (off[0] === "-" ? -1 : 1) * (hh * 60 + (mm || 0));
    return { z, min, label: `(UTC${off}) ${z.replaceAll("_", " ")}` };
  }).sort((a, b) => a.min - b.min || a.z.localeCompare(b.z)).map((x) => [x.z, x.label]);
}
function phpPanel(d, x) {
  const s = d.php_settings || {}, def = Object.fromEntries(x.php_defaults), val = (k) => s[k] || def[k];
  return formPanel("PHP version and limits", [
    { name: "php_version", label: "PHP version", type: "select", value: d.php_version, options: phpOptions(), hint: state.me.php.length ? "Each version has its own extensions. Check them below after a change." : "An administrator needs to install PHP first." },
    { pair: [{ name: "memory_limit", label: "Memory limit", value: val("memory_limit") }, { name: "max_execution_time", label: "Longest run time (seconds)", type: "number", min: 1, max: 3600, value: val("max_execution_time") }] },
    { pair: [{ name: "upload_max_filesize", label: "Largest uploaded file", value: val("upload_max_filesize") }, { name: "post_max_size", label: "Largest form submission", value: val("post_max_size") }] },
    { pair: [{ name: "max_input_vars", label: "Form fields per request", type: "number", min: 1, max: 100000, value: val("max_input_vars") }, { name: "date.timezone", label: "Time zone", type: "select", value: val("date.timezone"), options: zones(val("date.timezone")), hint: "Used by PHP for dates and times, such as date() and now() in Laravel. Thailand is UTC+07:00 Asia/Bangkok." }] },
    { name: "display_errors", label: "Show PHP errors on the page", type: "check", value: val("display_errors") === "On", hint: "Turn on only while you are developing. Errors are always written to the log." },
  ], async (v) => {
    const { php_version, ...o } = v;
    o.display_errors = o.display_errors ? "On" : "Off";
    for (const k in o) o[k] = String(o[k]).trim();
    await put(`/domains/${d.id}`, { php_version, php_settings: o });
    toast("PHP settings saved"); refresh();
  });
}
/** What each extension is for, in a few words. */
const ABOUT = {
  bcmath: "Exact maths with big numbers", bz2: "bzip2 compression", calendar: "Calendar conversions", ctype: "Checks types of characters", curl: "Calls other websites and APIs",
  dom: "Reads and edits HTML and XML", exif: "Reads photo details", ffi: "Calls C libraries. Rarely needed", fileinfo: "Recognises the type of a file", ftp: "Connects to FTP servers",
  gd: "Resizes and draws pictures", gettext: "Translations", gmp: "Maths with very big numbers", iconv: "Converts text encodings", intl: "Dates, numbers and sorting per language",
  json: "Reads and writes JSON", mbstring: "Text in Thai and other languages", mysqli: "Connects to MySQL and MariaDB", mysqlnd: "Driver for MySQL and MariaDB", opcache: "Keeps compiled code in memory. Much faster",
  pdo: "Database access layer", pdo_mysql: "PDO for MySQL and MariaDB", pdo_sqlite: "PDO for SQLite", pdo_pgsql: "PDO for PostgreSQL", phar: "Runs PHP archives such as Composer",
  posix: "Information about processes", readline: "Command line input", shmop: "Shared memory", simplexml: "Simple XML reading", soap: "SOAP web services", sockets: "Network sockets",
  sqlite3: "SQLite databases", sysvmsg: "System V messages", sysvsem: "System V semaphores", sysvshm: "System V shared memory", tokenizer: "Reads PHP code. Needed by Laravel",
  xml: "XML parser", xmlreader: "Streams large XML files", xmlwriter: "Writes XML", xsl: "XSL transformations", zip: "Opens and creates ZIP files",
  apcu: "Fast memory cache inside PHP", redis: "Connects to Redis", memcached: "Connects to Memcached", imagick: "Pictures with ImageMagick", mongodb: "Connects to MongoDB",
  pgsql: "Connects to PostgreSQL", igbinary: "Compact storage of PHP data", msgpack: "MessagePack format", ldap: "Signs in against LDAP and Active Directory", imap: "Reads mailboxes over IMAP",
  yaml: "Reads and writes YAML", uuid: "Creates UUIDs", ssh2: "Connects to other servers over SSH", tidy: "Cleans up HTML", xdebug: "Debugger for developers. Makes websites slower",
};
const NEEDS = { mysqli: ["mysqlnd"], pdo_mysql: ["pdo", "mysqlnd"], pdo_sqlite: ["pdo"], pdo_pgsql: ["pdo"], dom: ["xml"], simplexml: ["xml"], xmlreader: ["xml"], xmlwriter: ["xml"], xsl: ["xml", "dom"], soap: ["xml"], redis: ["igbinary", "msgpack"], memcached: ["igbinary", "msgpack"] };
const FUNCS = { exec: "Runs a program and returns its output", shell_exec: "Runs a command in a shell", system: "Runs a program and shows its output", passthru: "Runs a program and passes its raw output on",
  proc_open: "Starts programs and talks to them. Composer, Laravel and some image tools need it", popen: "Opens a pipe to a program", putenv: "Sets environment variables", symlink: "Creates links between folders, such as Laravel's storage:link", link: "Creates hard links between files" };
async function extensions(d) {
  const x = await get(`/domains/${d.id}/php`), admin = state.me.user.role === "admin";
  if (x.job?.state === "running") every(3000, refresh);
  if (!x.extensions.length) return panel("PHP extensions", h("p", { class: "muted" }, t("The extensions of this PHP version cannot be chosen here.")));
  const on = Object.fromEntries(x.extensions.map((e) => [e.name, e.on]));
  const grid = h("div", { class: "exts" });
  const find = h("input", { type: "search", placeholder: t("Find an extension"), "aria-label": t("Find an extension"), oninput: () => draw() });
  const counter = h("span", { class: "muted small" });
  const needed = (n) => Object.entries(NEEDS).filter(([k, deps]) => on[k] && deps.includes(n)).map(([k]) => k);
  const draw = () => {
    const q = find.value.trim().toLowerCase();
    grid.replaceChildren(...x.extensions.filter((e) => !q || e.name.includes(q) || t(ABOUT[e.name] || "").toLowerCase().includes(q)).map((e) => {
      const by = needed(e.name), locked = by.length > 0, checked = on[e.name] || locked;
      return h("label", { class: "ext" + (checked ? " on" : "") }, h("input", { type: "checkbox", checked, disabled: locked, onchange: (ev) => { on[e.name] = ev.target.checked; draw(); } }),
        h("span", null, h("b", null, e.name, e.default ? null : h("em", { class: "tag small" }, t("Off by default"))), h("small", { class: "muted" }, locked ? t(`Needed by ${by.join(", ")}`) : t(ABOUT[e.name] || ""))));
    }));
    counter.textContent = t(`${x.extensions.filter((e) => on[e.name] || needed(e.name).length).length} of ${x.extensions.length} turned on`);
  };
  draw();
  const funcs = new Set(x.functions.filter((f) => f.on).map((f) => f.name));
  const fgrid = h("div", { class: "exts" }, x.functions.map((f) => h("label", { class: "ext" + (f.on ? " on" : "") }, h("input", { type: "checkbox", checked: f.on, disabled: !x.may_run, onchange: (ev) => { ev.target.checked ? funcs.add(f.name) : funcs.delete(f.name); ev.target.closest(".ext").classList.toggle("on", ev.target.checked); } }),
    h("span", null, h("b", null, f.name + "()"), h("small", { class: "muted" }, t(FUNCS[f.name] || ""))))));
  return h("div", { class: "pile" },
    h("section", { class: "panel" },
      h("header", null, h("h2", null, t(`Extensions of PHP ${x.version}`)), h("div", { class: "row" }, counter, find)),
      h("div", { class: "body" },
        h("p", { class: "muted", style: "margin:0 0 1rem" }, t("Turn off what the website does not use: PHP starts faster and needs less memory. Extensions that others need stay on by themselves.")),
        x.job && x.job.state !== "done" && h("div", { class: "note " + (x.job.state === "failed" ? "bad" : "") }, x.job.state === "running" ? `${t(x.job.msg)} (${x.job.pct}%)` : t(x.job.msg)),
        grid,
        admin && x.extra.length > 0 && h("div", { class: "extra" }, h("h3", null, t("More extensions for this server")), h("p", { class: "muted small" }, t("Installed once for this PHP version. Every website can then turn them on.")),
          h("div", { class: "exts" }, x.extra.map((e) => h("div", { class: "ext add" }, h("span", null, h("b", null, e.name), h("small", { class: "muted" }, t(e.about))), btn("Install", () => act(() => post("/php-extensions", { version: x.version, name: e.name }), `Installing ${e.name}`, refresh), { class: "quiet", disabled: x.job?.state === "running" })))))),
      h("footer", null, btn("Back to the defaults", () => { for (const e of x.extensions) on[e.name] = e.default; draw(); }), btn("Save extensions", () => act(() => put(`/domains/${d.id}/php`, { ext: on }), "Extensions saved", refresh), { class: "main" }))),
    h("section", { class: "panel" },
      h("header", null, h("h2", null, t("Functions that start programs"))),
      h("div", { class: "body" },
        h("p", { class: "muted", style: "margin:0 0 1rem" }, t("These are off for safety: a hole in a website could otherwise run any program. Turn on only what your software asks for.")),
        !x.may_run && h("div", { class: "note warn" }, t("On this server only an administrator can turn these on.")),
        fgrid,
        admin && h("label", { class: "check", style: "margin-top:1.1rem" }, h("input", { type: "checkbox", checked: !!x.policy, onchange: (e) => act(() => put("/php-policy", { allow: e.target.checked }), "Saved", refresh) }),
          h("span", null, t("Customers may turn these on for their websites"), h("span", { class: "hint muted small" }, t("Applies to every account on this server. Administrators can always."))))),
      h("footer", null, btn("Save functions", () => act(() => put(`/domains/${d.id}/php`, { funcs: [...funcs] }), "Functions saved", refresh), { class: "main", disabled: !x.may_run }))));
}

// ---- Error pages ----
const STYLES = [["soft", "Soft"], ["minimal", "Minimal"], ["dark", "Dark"], ["bold", "Bold"]];
const COLORS = ["#6a3bd1", "#2563eb", "#0f9d74", "#e0592a", "#d6336c", "#1f2430"];
async function errorPages(d) {
  const x = await get(`/domains/${d.id}/pages`), e = { home: true, ...x.errors };
  let code = 404, lang = state.me.user.prefs?.lang === "th" || document.documentElement.lang === "th" ? "th" : "en", timer;
  const frame = h("iframe", { class: "eframe", sandbox: "", title: t("Preview") });
  const preview = () => { clearTimeout(timer); timer = setTimeout(async () => { try { frame.srcdoc = (await post(`/domains/${d.id}/pages/preview`, { ...e, code, lang })).html; } catch {} }, 250); };
  const seg = (list, cur, set) => h("div", { class: "seg" }, list.map(([v, l]) => h("button", { type: "button", "aria-pressed": String(v === cur()), onclick: (ev) => { set(v); ev.currentTarget.parentNode.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b === ev.currentTarget))); preview(); } }, t(l))));
  const styles = h("div", { class: "tpls" }, STYLES.map(([k, l]) => h("button", { type: "button", class: "tpl " + k, "aria-pressed": String(e.style === k), onclick: (ev) => { e.style = k; styles.querySelectorAll(".tpl").forEach((b) => b.setAttribute("aria-pressed", String(b === ev.currentTarget))); preview(); } }, h("span", { class: "mini" }, h("i"), h("i"), h("i")), h("span", null, t(l)))));
  const colour = h("input", { type: "color", class: "colour", value: e.color || "#6a3bd1", "aria-label": t("Colour"), oninput: (ev) => { e.color = ev.target.value; preview(); } });
  const swatches = h("div", { class: "row" }, colour, COLORS.map((c) => h("button", { type: "button", class: "swatch", style: `--c:${c}`, title: c, "aria-label": c, onclick: () => { e.color = c; colour.value = c; preview(); } })));
  const logoBox = h("div", { class: "row" });
  const pick = h("input", { type: "file", accept: "image/png,image/jpeg,image/webp,image/gif", hidden: true, onchange: () => {
    const f = pick.files[0]; if (!f) return;
    if (f.size > 200 * 1024) return toast("The logo can have 200 KB", true);
    const r = new FileReader(); r.onload = () => { e.logo = r.result; drawLogo(); preview(); }; r.readAsDataURL(f);
  } });
  const drawLogo = () => logoBox.replaceChildren(e.logo ? h("img", { class: "elogo", src: e.logo, alt: "" }) : h("span", { class: "muted small" }, t("No logo")), btn(e.logo ? "Replace logo" : "Upload logo", () => pick.click(), { icon: "up" }), e.logo && btn("Remove", () => { e.logo = ""; drawLogo(); preview(); }, { class: "quiet" }), pick);
  drawLogo();
  const text = (k, label, area) => field({ name: k, label, type: area ? "area" : "text", rows: 2, value: e[k] || "", placeholder: "" });
  const form = h("div", { class: "eform", oninput: (ev) => { if (ev.target.name) { e[ev.target.name] = ev.target.type === "checkbox" ? ev.target.checked : ev.target.value; preview(); } } },
    field({ name: "on", label: "Show these pages to visitors", type: "check", value: e.on, hint: "Instead of the plain pages of the server when a page is missing or the website has a problem." }),
    h("div", { class: "field" }, h("label", null, t("Template")), styles),
    h("div", { class: "field" }, h("label", null, t("Colour")), swatches),
    h("div", { class: "field" }, h("label", null, t("Logo")), logoBox, h("div", { class: "hint" }, t("PNG, JPEG, WebP or GIF up to 200 KB."))),
    h("h3", null, t("Page not found (404)")), text("t404", "Title"), text("m404", "Message", 1),
    h("h3", null, t("Website problem (500)")), text("t500", "Title"), text("m500", "Message", 1),
    field({ name: "home", label: "Show a button to the home page", type: "check", value: e.home }), text("button", "Button text"),
    h("p", { class: "muted small" }, t("Leave a text empty to use ours. It follows the language of the visitor's browser, Thai or English.")));
  preview();
  return h("div", { class: "epages" },
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Error pages"))), h("div", { class: "body" }, form),
      h("footer", null, btn("Save error pages", () => act(() => put(`/domains/${d.id}/pages`, e), "Error pages saved", refresh), { class: "main" }))),
    h("section", { class: "panel sticky" }, h("header", null, h("h2", null, t("Preview")), h("div", { class: "row" }, seg([[404, "404"], [500, "500"]], () => code, (v) => (code = v)), seg([["en", "English"], ["th", "Thai"]], () => lang, (v) => (lang = v)))), h("div", { class: "body" }, frame)));
}

// ---- Pictures ----
async function hotlink(d) {
  const hl = (await get(`/domains/${d.id}/pages`)).hotlink || {};
  return formPanel("Protect pictures and videos", [
    { name: "on", type: "check", label: "Only this website may show its pictures and videos", value: hl.on, hint: "Other websites that embed them get an error instead, so they cannot use your traffic. Opening a file directly still works." },
    { name: "engines", type: "check", label: "Allow search engines and social networks", value: hl.engines ?? true, hint: "Google, Bing, Facebook, LINE and others can still show previews." },
    { name: "allow", type: "area", rows: 2, label: "Other websites that may show them", value: hl.allow || "", placeholder: "cdn.example.com shop.example.net", hint: "Separate names with spaces. Their subdomains are included." },
  ], async (v) => { await put(`/domains/${d.id}/hotlink`, v); toast("Saved"); refresh(); });
}

// ---- Laravel ----
const COMMON = [
  ["Run migrations", "migrate --force", "db"], ["Speed up (cache config and routes)", "optimize", "spark"], ["Clear all caches", "optimize:clear", "redo"],
  ["Link the storage folder", "storage:link", "link"], ["Maintenance mode on", "down", "stop"], ["Maintenance mode off", "up", "play"],
];
async function laravel(d) {
  const x = await get(`/domains/${d.id}/laravel`), busy = x.job?.state === "running";
  if (busy) every(2500, refresh);
  const run = (b, done) => act(() => post(`/domains/${d.id}/laravel`, b), done, refresh);
  const log = (x.log || x.job) && h("section", { class: "panel" }, h("header", null, h("h2", null, t("Output")), x.job && tag(x.job.state === "running" ? `${t(x.job.msg)}` : x.job.state === "failed" ? "Failed" : "Finished", x.job.state === "failed" ? "bad" : x.job.state === "done" ? "good" : "")),
    h("pre", { class: "log", tabindex: 0 }, x.log || t("Starting")));
  if (log) setTimeout(() => { const p = log.querySelector("pre"); p.scrollTop = p.scrollHeight; });
  const blocked = !x.allowed && h("div", { class: "note warn" }, t("This plan does not allow running programs, which Composer and artisan need. Ask your hosting provider."));
  if (!x.project) {
    const folder = h("input", { value: x.folder, "aria-label": t("Folder"), spellcheck: "false" });
    return [blocked, h("div", { class: "cols" },
      panel("Create a new Laravel project", [
        h("p", null, t("Composer downloads the newest Laravel and sets it up with an SQLite database, so it works right away. The website then shows its public folder.")),
        h("div", { class: "field", style: "margin:1rem 0" }, h("label", null, t("Folder")), folder, h("div", { class: "hint" }, t("Inside the account folder. It must be new or empty."))),
        btn(busy ? "Creating the project" : "Create project", () => run({ action: "create", folder: folder.value.trim() }, "Creating the project"), { class: "main", disabled: busy || !x.allowed, icon: "plus" }),
      ]),
      panel("Already have a project?", [
        h("ol", { class: "steps" },
          h("li", null, t("Upload the project with the file manager, FTP or GitHub, into a folder beside public_html, for example "), h("code", null, x.folder), t(". The vendor folder is not needed.")),
          h("li", null, t("Come back here. The project is found by its artisan file.")),
          h("li", null, t("Press Make ready: libraries, .env, the app key and the website folder are set up for you."))),
        btn("Look again", refresh, { icon: "redo" }),
      ])), log];
  }
  const ok = (good, text, fix) => h("li", { class: good ? "good" : "warn" }, h("span", { class: "flag " + (good ? "good" : "warn") }, icon(good ? "check" : "warn")), h("span", null, t(text)), !good && fix);
  const cmd = h("input", { placeholder: "migrate:status", "aria-label": t("artisan command"), spellcheck: "false" });
  const comp = h("input", { placeholder: "require laravel/sanctum", "aria-label": t("Composer command"), spellcheck: "false" });
  return [blocked,
    h("div", { class: "cols" },
      panel(x.version ? `Laravel ${x.version}` : "Laravel project", [
        facts([["Folder", h("code", null, x.project)], ["PHP", d.php_version || state.me.php[0] || ""]]),
        h("ul", { class: "lchecks" },
          ok(x.vendor, "Libraries are installed"),
          ok(x.env, "The .env file exists"),
          ok(x.key, "The app key is set"),
          ok(x.docroot_ok, "The website shows the public folder", btn("Fix", () => run({ action: "docroot" }, "The website shows the public folder"), { class: "quiet" })),
          ok(!x.debug, "Debug mode is off", btn("Edit .env", () => openEditor(d.user_id, `${x.project}/.env`), { class: "quiet" }))),
        h("div", { class: "row", style: "margin-top:1rem" },
          btn(busy ? "Working" : "Make ready", () => run({ action: "prepare" }, "Preparing the project"), { class: "main", disabled: busy || !x.allowed, icon: "spark" }),
          btn("Edit .env", () => openEditor(d.user_id, `${x.project}/.env`), { icon: "edit" }),
          h("a", { class: "btn", href: folderLink(d.user_id, x.project) }, icon("folder"), t("Files"))),
      ]),
      panel("Scheduler", [
        h("p", null, t("Runs php artisan schedule:run every minute, so the tasks in your schedule happen on time.")),
        h("label", { class: "check", style: "margin-top:1rem" }, h("input", { type: "checkbox", checked: !!x.scheduler, onchange: (e) => run({ action: "scheduler", on: e.target.checked }, e.target.checked ? "Scheduler turned on" : "Scheduler turned off") }), h("span", null, t("Run the scheduler"))),
        h("p", { class: "muted small", style: "margin-top:1rem" }, t("Queue workers run as an application: add one under Applications with the command php artisan queue:work.")),
      ])),
    panel("Commands", [
      h("div", { class: "lcmds" }, COMMON.map(([l, a, ic]) => btn(l, () => run({ action: "artisan", args: a }, "Command started"), { icon: ic, disabled: busy || !x.allowed }))),
      h("div", { class: "two", style: "margin-top:1.2rem" },
        h("form", { class: "field", onsubmit: (e) => { e.preventDefault(); if (cmd.value.trim()) run({ action: "artisan", args: cmd.value.trim() }, "Command started"); } }, h("label", null, t("Other artisan command")), h("div", { class: "join" }, h("span", { class: "add" }, "php artisan"), cmd, h("button", { class: "btn", disabled: busy || !x.allowed }, t("Run")))),
        h("form", { class: "field", onsubmit: (e) => { e.preventDefault(); if (comp.value.trim()) run({ action: "composer", args: comp.value.trim() }, "Command started"); } }, h("label", null, t("Composer command")), h("div", { class: "join" }, h("span", { class: "add" }, "composer"), comp, h("button", { class: "btn", disabled: busy || !x.allowed }, t("Run"))))),
    ]),
    log];
}

// ---- HTTPS and WordPress ----
function https(d, x) {
  const job = x.ssl_job, run = (b, done) => act(() => post(`/domains/${d.id}/ssl`, b), done, refresh);
  if (job?.state === "running") every(3000, refresh);
  const names = { letsencrypt: "Let's Encrypt, renews by itself", "self-signed": "Self-signed, browsers show a warning", custom: "Uploaded" };
  return [
    job?.state === "running" && h("div", { class: "note" }, t("Requesting a certificate. This can take a minute.")),
    job?.state === "failed" && h("div", { class: "note bad" }, t(`Let's Encrypt did not issue a certificate: ${job.msg}`)),
    h("div", { class: "cols" },
      panel("Current certificate", d.ssl_type ? [
        facts([["Type", t(names[d.ssl_type])], ["Valid until", d.ssl_expires]]),
        h("label", { class: "check", style: "margin:1.1rem 0" }, h("input", { type: "checkbox", checked: !!d.force_https, onchange: (e) => act(() => put(`/domains/${d.id}`, { force_https: e.target.checked }), "Saved", refresh) }), h("span", null, t("Always use HTTPS"), h("span", { class: "hint muted small" }, t("Visitors on HTTP are sent to HTTPS.")))),
        btn("Remove certificate", async () => { if (await confirmDo("Remove this certificate?", "The website is then only available over HTTP.", "Remove certificate", () => post(`/domains/${d.id}/ssl`, { action: "remove" }), "Certificate removed")) refresh(); }, { class: "danger" }),
      ] : h("p", { class: "muted" }, t("No certificate yet. The website is only available over HTTP."))),
      panel("Get a certificate", [
        h("p", null, t("Let's Encrypt is free and trusted by every browser. The domain and its www name must already point to this server, and port 80 must be reachable from the internet.")),
        h("div", { class: "row", style: "margin-top:1rem" },
          btn("Get from Let's Encrypt", () => run({ action: "letsencrypt" }, "Request started"), { class: "main", disabled: job?.state === "running" }),
          btn("Upload my own", async () => { if (await dialog({ title: "Upload certificate", label: "Install certificate", fields: [{ name: "cert", label: "Certificate and chain (PEM)", type: "area", rows: 6, required: true, placeholder: "-----BEGIN CERTIFICATE-----" }, { name: "key", label: "Private key (PEM)", type: "area", rows: 6, required: true, placeholder: "-----BEGIN PRIVATE KEY-----" }], submit: (v) => post(`/domains/${d.id}/ssl`, { action: "upload", ...v }) })) { toast("Certificate installed"); refresh(); } }),
          btn("Create self-signed", () => run({ action: "self" }, "Self-signed certificate created"))),
      ])),
  ];
}
function wordpress(d, x) {
  const j = x.wp_job;
  if (j?.state === "running") every(2000, refresh);
  if (x.wordpress && j?.state !== "running") return panel("WordPress", [
    h("div", { class: "note", style: "margin-bottom:1rem" }, t("WordPress is installed in the folder of this website.")),
    h("p", { class: "muted", style: "max-width:65ch" }, t("Themes, plugins and updates are managed in WordPress itself. Keep them up to date, most attacks on WordPress go through old plugins.")),
    h("div", { class: "row", style: "margin-top:1rem" }, h("a", { class: "btn main", href: siteUrl(d.name, d.ssl_type).replace(/\/$/, "") + "/wp-admin/", target: "_blank", rel: "noopener" }, icon("link"), t("Open the WordPress dashboard")), h("a", { class: "btn", href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener" }, t("Open website"))),
  ]);
  return panel("Install WordPress", [
    j && h("div", { class: "note " + (j.state === "failed" ? "bad" : "") }, j.state === "running" ? `${t(j.msg)} (${j.pct}%)` : t(j.msg)),
    h("p", { style: "max-width:65ch" }, t("This downloads the current WordPress from wordpress.org, creates a database with its own user and connects the two. The website folder must be empty. Afterwards you choose the site title and WordPress admin on the website itself.")),
    h("div", { class: "row", style: "margin-top:1rem" },
      j?.state === "done" ? h("a", { class: "btn main", href: siteUrl(d.name, d.ssl_type), target: "_blank", rel: "noopener" }, t("Finish setup on the website"))
        : btn("Install WordPress", () => act(() => post(`/domains/${d.id}/wordpress`), null, refresh), { class: "main", disabled: j?.state === "running" })),
  ]);
}
