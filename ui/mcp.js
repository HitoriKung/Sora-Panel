// Connect an AI of one's own (MCP): the page with all connections, and the question an AI asks before it may come in.
import { state, h, t, icon, get, post, put, del, when, count, clock, toast, act, btn, quiet, dialog, confirmDo, panel, head, page, go, refresh, popup, byDay, dayOf, parts } from "./core.js";
import { action } from "./shell.js";

const copy = (text) => act(async () => { try { await navigator.clipboard.writeText(text); } catch { throw new Error("The browser did not allow copying. Select the text and press Ctrl+C."); } }, "Copied");
const snip = (text) => h("div", { class: "snipbox" }, h("pre", { class: "snip" }, text), quiet("Copy", "copy", () => copy(text)));
const LEVELS = [["read", "Look only"], ["write", "Look and change"]];

/** How to connect each program: [name, kind, steps, text to copy]. */
const ways = (url) => [
  ["Claude", "Website and app", ["Open claude.ai or the Claude app and go to Settings, then Connectors.", "Choose Add custom connector and paste the address above.", "Choose Connect, sign in to this panel and decide what Claude may do."]],
  ["ChatGPT", "Website", ["Open ChatGPT in the browser and go to Settings, then the page for apps and connectors. Developer mode may have to be turned on there.", "Create a new connection, paste the address above and choose OAuth.", "Sign in to this panel and decide what ChatGPT may do."]],
  ["Claude Code", "Terminal", ["Run this command in a terminal.", "Start Claude Code, type /mcp, choose the connection and sign in."], `claude mcp add --transport http panel ${url}`],
  ["Cursor", "Code editor", ["Open Settings, then MCP, and add a new server with this text.", "Choose Connect and sign in to this panel."], JSON.stringify({ mcpServers: { panel: { url } } }, null, 2)],
  ["VS Code", "Code editor", ["Create the file .vscode/mcp.json in your project with this text.", "Choose Start above the entry and sign in to this panel."], JSON.stringify({ servers: { panel: { type: "http", url } } }, null, 2)],
  ["Other programs", "With a key", ["Programs that can sign in only need the address above.", "For all others, create a key and send it as a header with every request."], "Authorization: Bearer YOUR_KEY"],
];
let way = 0;

async function newKey() {
  const r = await dialog({ title: "Create a key", text: "For programs that cannot open a sign-in page. Whoever has the key can use this connection, so keep it secret.", label: "Create key", fields: [
    { name: "name", label: "Which program is it for?", required: true, placeholder: "n8n" },
    { name: "level", label: "What may the AI do?", type: "select", value: "read", options: LEVELS },
    { name: "days", label: "Valid for", type: "select", value: "90", options: [["30", "30 days"], ["90", "90 days"], ["365", "1 year"]] }], submit: (v) => post("/ai", { ...v, days: Number(v.days) }) });
  if (!r) return;
  await dialog({ title: "Copy your key now", text: "It is shown only once.", body: [h("code", { class: "secret" }, r.key), h("p", { style: "margin-bottom:1rem" }, btn("Copy", () => copy(r.key), { icon: "copy" }))] });
  refresh();
}
async function settings(x) {
  if (await dialog({ title: "Who may connect an AI?", text: "Every AI only reaches the account it was connected with. Connections of accounts that lose the right stop at once.", label: "Save changes", fields: [
    { name: "access", label: "Allowed for", type: "select", value: x.access, options: [["all", "All accounts"], ["staff", "Only administrators and resellers"], ["off", "Nobody"]] }], submit: (v) => put("/ai", v) })) {
    toast("Changes saved"); state.me.ai = (await get("/me")).ai; refresh();
  }
}
action("Connect an AI", "spark", () => go("mcp"), () => state.me.ai);

/** The same kind of change to the same thing several times in a row counts as one line. */
function changes(done) {
  const out = [];
  for (const d of done) {
    const i = d.detail.indexOf(": "), x = { at: Date.parse(d.at.replace(" ", "T") + "Z") / 1000, ai: d.actor.replace(/^.*? with AI \((.*)\)$/, "$1"), what: i < 0 ? d.detail : d.detail.slice(0, i), thing: i < 0 ? "" : d.detail.slice(i + 2), n: 1 }, l = out.at(-1);
    if (l && l.ai === x.ai && l.what === x.what && l.thing === x.thing && dayOf(l.at) === dayOf(x.at)) l.n++; else out.push(x);
  }
  return out;
}
const AREA = { Websites: "globe", "Files": "folder", "Databases": "db", "Applications and bots": "app", "Email": "mail", "Security": "shield", "Backups and tasks": "clock", "General": "spark" };

page("mcp", async (tab = "") => {
  const x = await get("/ai"), admin = state.me.user.role === "admin", locked = !!state.me.acting_for;
  const top = head("MCP", "Let an AI such as Claude or ChatGPT look after your websites.", admin && btn("Who may use this", () => settings(x), { icon: "gear", disabled: locked }));
  if (!x.allowed) return [top, h("div", { class: "note" }, t("AI connections are turned off for this account."))];
  if (!SHEETS[tab]) tab = "";
  return [top, parts("MCP", "mcp", tab, [["", "Connected", "link", x.links.length], ["connect", "Add an AI", "plus"], ["abilities", "Abilities", "spark"], ["activity", "Activity", "clock"]]),
    locked && h("div", { class: "note" }, t("Only the account owner can add or remove AI connections.")),
    SHEETS[tab](x, locked)];
});
const SHEETS = {
  "": (x, locked) => {
    if (!x.links.length) return h("div", { class: "lempty" }, h("span", { class: "lface big" }, icon("spark")), h("h2", null, t("No AI is connected yet")), h("p", { class: "muted" }, t("Connect one, then ask it in your own words to build or repair a website.")), h("a", { class: "btn main", href: "#/mcp/connect" }, icon("plus"), t("Add an AI")));
    const menu = (l) => (e) => popup(e, [
      l.level === "write" ? ["Only let it look", "eye", async () => { if (await act(() => put(`/ai/${l.id}`, { level: "read" }), "Changes saved")) refresh(); }]
        : ["Allow changes", "edit", async () => { if (await confirmDo(`Let ${l.name} make changes?`, "It can then build websites, write files, change databases and DNS, and install and run programs on this account.", "Allow changes", () => put(`/ai/${l.id}`, { level: "write" }), "Changes saved")) refresh(); }], 0,
      ["Disconnect", "trash", async () => { if (await confirmDo(`Disconnect ${l.name}?`, "It loses its access at once.", "Disconnect", () => del(`/ai/${l.id}`), "Disconnected")) refresh(); }, { danger: true }]]);
    return h("div", { class: "llist" }, x.links.map((l) => h("div", { class: "lrow still" }, h("span", { class: "lface", "aria-hidden": "true" }, icon(l.signed_in ? "spark" : "key")),
      h("div", null, h("b", { class: "name" }, l.name), h("div", { class: "small muted" }, l.signed_in ? l.host || t("A program on your computer") : t("With a key"))),
      h("div", { class: "lmid" }, t(l.level === "write" ? "Look and change" : "Look only"), h("div", { class: "small muted" }, t(l.ends ? `Ends on ${when(l.ends)}` : "Ends after 90 days without use"))),
      h("div", { class: "lstate" }, h("span", null, l.used_at ? t(`Used ${when(l.used_at)}`) : t("Not used yet")), h("span", { class: "small muted" }, t(`${count(l.calls)} requests`))),
      h("div", { class: "lacts" }, !locked && btn(`Options for ${l.name}`, menu(l), { icon: "dots", iconOnly: true, class: "quiet" })))));
  },
  connect: (x, locked) => {
    const open = location.protocol !== "https:" || /^[\d.:[\]]+$/.test(location.hostname) || location.hostname === "localhost";
    const list = ways(x.address), box = h("div"), tiles = h("div", { class: "progs", role: "group", "aria-label": t("Program") });
    const draw = () => {
      const [name, , steps, text] = list[way];
      tiles.replaceChildren(...list.map(([n, kind], i) => h("button", { type: "button", "aria-pressed": String(i === way), onclick: () => { way = i; draw(); tiles.children[i].focus(); } }, h("b", null, t(n)), h("small", { class: "muted" }, t(kind)))));
      box.replaceChildren(panel(name === "Other programs" ? "Connect another program" : `Connect ${name}`, [
        h("p", { class: "small muted" }, t("Address for your AI")), snip(x.address),
        h("ol", { class: "steps" }, steps.map((s) => h("li", null, t(s)))), text && snip(text), name === "Other programs" && btn("Create a key", newKey, { icon: "key", disabled: locked })]));
    };
    draw();
    return [open && h("div", { class: "note warn" }, t("An AI on the internet can only connect through a domain with a valid HTTPS certificate. Open the panel through its own domain first.")), h("div", { class: "aiadd" }, tiles, box)];
  },
  abilities: (x) => {
    const groups = Object.keys(AREA).map((a) => [a, x.tools.filter((l) => l.part === a)]).filter(([, l]) => l.length);
    return h("div", { class: "cols aican" },
      h("div", { class: "llist" }, groups.map(([a, l]) => h("details", { class: "ability" }, h("summary", null, h("span", { class: "lface", "aria-hidden": "true" }, icon(AREA[a])), h("b", null, t(a)), h("span", { class: "small muted" }, t(`${l.length} abilities`)), icon("chev")),
        [[false, "Look only"], [true, "Look and change"]].map(([w, title]) => { const k = l.filter((y) => y.write === w); return k.length > 0 && h("div", { class: "abil" }, h("h3", { class: "small muted" }, t(title)), h("ul", null, k.map((y) => h("li", null, t(y.title))))); })))),
      panel("Good to know", h("ul", { class: "never" }, [
        "It only reaches the things of this account, also when the account belongs to an administrator.",
        "It cannot delete websites, databases or backups, or change the passwords of the panel.",
        "Files it replaces or deletes stay in the trash for 30 days.",
        "What it reads goes to the company behind your AI. That includes passwords in files such as wp-config.php."].map((s) => h("li", null, t(s))))));
  },
  activity: (x) => {
    const all = changes(x.done), names = [...new Set(all.map((d) => d.ai))];
    if (!all.length) return h("div", { class: "lempty" }, h("span", { class: "lface big" }, icon("clock")), h("h2", null, t("Nothing changed yet")), h("p", { class: "muted" }, t("Everything an AI changes on this account is written down here.")));
    let who = "", most = 20;
    const list = h("ul", { class: "aidone" }), seg = h("div", { class: "seg wrap", role: "group", "aria-label": t("Show") }), more = h("div", { class: "aimore" }, btn("Show more", () => { most += 20; draw(); }));
    const draw = () => {
      const rows = all.filter((d) => !who || d.ai === who);
      seg.replaceChildren(...["", ...names].map((n) => h("button", { type: "button", "aria-pressed": String(who === n), onclick: () => { who = n; most = 20; draw(); } }, n || t("All"))));
      list.replaceChildren(...byDay(rows.slice(0, most), (d) => d.at, (d) => {
        const cut = d.thing.includes(" ") ? -1 : d.thing.lastIndexOf("/");
        return h("li", null, h("div", { class: "dwhat" }, h("b", null, t(d.what), d.n > 1 && h("span", { class: "muted num" }, ` ×${d.n}`)), d.thing && h("span", { class: "dthing", title: d.thing }, d.thing.slice(cut + 1)), cut > 0 && h("small", { class: "muted oneline" }, d.thing.slice(0, cut))),
          h("div", { class: "dwhen" }, h("span", { class: "num" }, clock(d.at)), h("small", { class: "muted" }, d.ai)));
      }));
      more.hidden = rows.length <= most;
    };
    draw();
    return h("section", { class: "panel nbox" }, names.length > 1 && h("div", { class: "ntools" }, seg), list, more);
  },
};

/** An AI has sent the browser here to ask for access. */
page("connect", async (query = "") => {
  let x;
  try { x = await post("/ai/ask", { query }); } catch (e) {
    return [h("section", { class: "panel consent" }, h("div", { class: "body" }, h("span", { class: "flag bad" }, icon("warn")), h("h1", null, t("This connection is not possible")), h("p", null, t(e.message)), h("a", { class: "btn", href: "#/mcp" }, t("Back to MCP"))))];
  }
  let pick = "read";
  const send = async (yes) => {
    const r = await act(() => post("/ai/answer", { query, yes, level: pick }));
    if (!r) return;
    box.replaceChildren(h("div", { class: "body" }, h("span", { class: "flag good" }, icon("check")), h("h1", null, t(yes ? "Connected" : "Not connected")), h("p", null, t("You can go back to your AI now.")), h("a", { class: "btn", href: "#/mcp" }, t("See all connections"))));
    location.assign(r.to);
  };
  const choice = (v, title, text) => h("label", { class: "pick" }, h("input", { type: "radio", name: "level", value: v, checked: v === pick, onchange: () => { pick = v; } }), h("span", null, h("b", null, t(title)), h("span", { class: "hint" }, t(text))));
  const box = h("section", { class: "panel consent" }, h("div", { class: "body" },
    h("span", { class: "flag" }, icon("spark")), h("h1", null, t(`Connect ${x.name} to your account?`)),
    h("p", null, t("Account"), ": ", h("b", null, state.me.user.username)),
    h("p", null, t("The answer goes to"), ": ", h("b", null, x.host || t("a program on this computer"))),
    !x.known && h("div", { class: "note warn" }, t(x.host ? "We do not know this address. Only continue if you started this connection yourself and trust it." : "Only continue if you have just started this connection in a program on this computer.")),
    h("div", { class: "picks", role: "radiogroup", "aria-label": t("What may the AI do?") },
      choice("read", "Look only", "Read websites, files, logs and databases, and find problems. It changes nothing."),
      x.write && choice("write", "Look and change", "Also build websites, write files, change databases and DNS, create backups, and install and run programs on this account.")),
    h("p", { class: "small muted" }, t("What the AI reads goes to the company behind it, including passwords in configuration files. You can end the connection at any time on the MCP page.")),
    h("div", { class: "row" }, btn("Cancel", () => send(false)), btn("Connect", () => send(true), { class: "main" }))));
  return [box];
});
