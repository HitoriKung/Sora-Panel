// Connect an AI of one's own (MCP): the page with all connections, and the question an AI asks before it may come in.
import { state, h, t, icon, get, post, put, del, when, count, toast, act, btn, quiet, tag, dialog, confirmDo, listPanel, panel, head, page, go, refresh } from "./core.js";
import { action } from "./shell.js";

const copy = (text) => act(async () => { try { await navigator.clipboard.writeText(text); } catch { throw new Error("The browser did not allow copying. Select the text and press Ctrl+C."); } }, "Copied");
const snip = (text) => h("div", { class: "snipbox" }, h("pre", { class: "snip" }, text), quiet("Copy", "copy", () => copy(text)));
const LEVELS = [["read", "Look only"], ["write", "Look and change"]];
const level = (l) => tag(l === "write" ? "Look and change" : "Look only", l === "write" ? "warn" : "plain");

/** How to connect each program: [name, steps, text to copy]. */
const ways = (url) => [
  ["Claude", ["Open claude.ai or the Claude app and go to Settings, then Connectors.", "Choose Add custom connector and paste the address above.", "Choose Connect, sign in to this panel and decide what Claude may do."]],
  ["ChatGPT", ["Open ChatGPT in the browser and go to Settings, then the page for apps and connectors. Developer mode may have to be turned on there.", "Create a new connection, paste the address above and choose OAuth.", "Sign in to this panel and decide what ChatGPT may do."]],
  ["Claude Code", ["Run this command in a terminal.", "Start Claude Code, type /mcp, choose the connection and sign in."], `claude mcp add --transport http panel ${url}`],
  ["Cursor", ["Open Settings, then MCP, and add a new server with this text.", "Choose Connect and sign in to this panel."], JSON.stringify({ mcpServers: { panel: { url } } }, null, 2)],
  ["VS Code", ["Create the file .vscode/mcp.json in your project with this text.", "Choose Start above the entry and sign in to this panel."], JSON.stringify({ servers: { panel: { type: "http", url } } }, null, 2)],
  ["Other programs", ["Programs that can sign in only need the address above.", "For all others, create a key and send it as a header with every request."], "Authorization: Bearer YOUR_KEY"],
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

/** Tools as a list with a mark. */
const can = (tools, write) => h("ul", { class: "cans" }, tools.filter((x) => x.write === write).map((x) => h("li", null, icon("check"), t(x.title))));

page("mcp", async () => {
  const x = await get("/ai"), admin = state.me.user.role === "admin", locked = !!state.me.acting_for;
  const top = (...more) => head("MCP", "Connect an AI such as Claude or ChatGPT, and it can look after your websites for you.", admin && btn("Who may use this", () => settings(x), { icon: "gear", disabled: locked }), ...more);
  if (!x.allowed) return [top(), h("div", { class: "note" }, t("AI connections are turned off for this account."))];
  const open = location.protocol !== "https:" || /^[\d.:[\]]+$/.test(location.hostname) || location.hostname === "localhost";
  const list = ways(x.address), box = h("div", { class: "way" });
  const tabs = h("div", { class: "seg wrap", role: "group", "aria-label": t("Program") }, list.map(([name], i) => h("button", { type: "button", "aria-pressed": String(i === way), onclick: () => { way = i; draw(); } }, t(name))));
  const draw = () => {
    [...tabs.children].forEach((b, i) => b.setAttribute("aria-pressed", String(i === way)));
    const [name, steps, text] = list[way];
    box.replaceChildren(h("ol", { class: "steps" }, steps.map((s) => h("li", null, t(s)))), text ? snip(text) : "", name === "Other programs" ? btn("Create a key", newKey, { icon: "key", disabled: locked }) : "");
  };
  draw();
  return [top(),
    open && h("div", { class: "note warn" }, t("An AI on the internet can only connect through a domain with a valid HTTPS certificate. Open the panel through its own domain first.")),
    locked && h("div", { class: "note" }, t("Only the account owner can add or remove AI connections.")),
    h("div", { class: "cols aic" },
      h("div", null, panel("Connect your AI", [h("p", { class: "muted" }, t("Address for your AI")), snip(x.address), tabs, box]),
        panel("Good to know", h("ul", { class: "never" }, [
          "It only reaches the things of this account, also when the account belongs to an administrator.",
          "It cannot delete websites, databases or backups, or change the passwords of the panel.",
          "Files it replaces or deletes stay in the trash for 30 days.",
          "What it reads goes to the company behind your AI. That includes passwords in files such as wp-config.php."].map((s) => h("li", null, t(s)))))),
      panel("What an AI can do", [h("h3", null, t("Look only")), can(x.tools, false), h("h3", null, t("Look and change")), can(x.tools, true)])),
    listPanel("Connected AIs", x.links, [
      { label: "Name", cell: (l) => h("div", null, h("span", { class: "name" }, l.name), h("div", { class: "small muted" }, l.signed_in ? l.host || t("A program on your computer") : t("With a key"))) },
      { label: "May", cell: (l) => level(l.level) },
      { label: "Requests", num: 1, cell: (l) => count(l.calls) },
      { label: "Last used", cell: (l) => (l.used_at ? when(l.used_at) : t("Not yet")) },
      { label: "Ends", cell: (l) => (l.ends ? when(l.ends) : t("After 90 days without use")) },
      { acts: 1, cell: (l) => !locked && [
        btn(l.level === "write" ? "Only let it look" : "Allow changes", async () => {
          const up = l.level !== "write";
          if (up ? await confirmDo(`Let ${l.name} make changes?`, "It can then build websites, write files, change databases and DNS, and install and run programs on this account.", "Allow changes", () => put(`/ai/${l.id}`, { level: "write" }), "Changes saved") : await act(() => put(`/ai/${l.id}`, { level: "read" }), "Changes saved")) refresh();
        }, { class: "quiet" }),
        quiet(`Disconnect ${l.name}`, "trash", async () => { if (await confirmDo(`Disconnect ${l.name}?`, "It loses its access at once.", "Disconnect", () => del(`/ai/${l.id}`), "Disconnected")) refresh(); }, 1)] },
    ], { title: "No AI is connected yet", text: "Follow the steps above. The connection then appears here." }),
    x.done.length > 0 && listPanel("What AIs have changed", x.done, [
      { label: "When", cell: (d) => h("span", { class: "nowrap" }, when(d.at)) },
      { label: "AI", cell: (d) => d.actor.replace(/^.*? with AI \((.*)\)$/, "$1") },
      { label: "Change", cell: (d) => { const i = d.detail.indexOf(": "); return h("div", null, t(d.detail.slice(0, i)), h("div", { class: "small muted wrapany" }, d.detail.slice(i + 2))); } },
    ], {})];
});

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
