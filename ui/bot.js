// The page for a Discord bot: its token, its rights, an invitation, and a design without code.
import { h, t, icon, get, put, count, toast, act, btn, quiet, tag, dialog, formPanel, panel, refresh, field } from "./core.js";
import { PORTAL, tokenSteps } from "./apps.js";

/** Rights a bot can ask for when it joins a server: [bit, name, chosen at first] */
const RIGHTS = [[1024, "See channels", 1], [2048, "Send messages", 1], [16384, "Embed links", 1], [65536, "Read message history", 1], [32768, "Attach files"], [64, "Add reactions"], [8192, "Manage messages"], [268435456, "Manage roles"], [16, "Manage channels"], [1099511627776, "Time out members"], [2, "Kick members"], [4, "Ban members"], [1048576, "Join voice channels"], [2097152, "Speak"]];
const PLAYS = { playing: "Playing", listening: "Listening to", watching: "Watching", competing: "Competing in", custom: "Own text" };
const MATCH = { contains: "Contains", exact: "Is exactly", starts: "Begins with" };
const FILL = "{user} is the member, {server} the server and {members} the number of members.";

export async function bot({ a }) {
  const x = await get(`/apps/${a.id}/bot`);
  const save = async (v) => { const r = await put(`/apps/${a.id}/bot`, v); toast(r.bot ? `Connected as ${r.bot.name}. The bot is starting.` : "Saved"); refresh(); };
  const tokenForm = () => formPanel("Connect your bot", [{ name: "token", label: "Token of the bot", type: "password", generate: false, required: true, autocomplete: "off", hint: "It is checked at Discord, then stored as a variable of this application." }], save, "Check and start");
  if (!x.has_token) return h("div", { class: "addgrid" }, tokenForm(), panel("Where to get the token", tokenSteps()));
  const change = async () => { if (await dialog({ title: "Enter a new token", text: "The bot starts again with it.", label: "Check and start", fields: [{ name: "token", label: "Token of the bot", type: "password", generate: false, required: true, autocomplete: "off" }], submit: async (v) => { await save(v); return true; } })) refresh(); };
  const b = x.bot, d = x.design;
  const head = h("section", { class: "panel botcard" }, h("span", { class: "botface", "aria-hidden": "true" }, icon("bot")),
    h("div", { class: "what" }, h("b", null, b ? b.name : t("Not connected")), h("span", { class: b ? "muted" : "wrong" }, b ? (b.servers == null ? t("Token accepted by Discord") : t(b.servers === 1 ? "On 1 server" : `On ${count(b.servers)} servers`)) : t(x.error))),
    h("div", { class: "row" }, b && h("a", { class: "btn", href: `${PORTAL}/${b.id}/bot`, target: "_blank", rel: "noopener noreferrer" }, icon("link"), t("Settings at Discord")), btn("Change token", change, { icon: "key" })));
  return h("div", { class: "pile" }, head, b && h("div", { class: "addgrid" }, invite(b), rights(b, d)), d ? design(d, save) : h("div", { class: "note" }, t("This bot runs your own code. It reads the token from the variable DISCORD_TOKEN.")));
}

/** A link with which the owner of a server lets the bot in. */
function invite(b) {
  const on = new Set(RIGHTS.filter((r) => r[2]).map((r) => r[0])), link = h("code"), open = h("a", { class: "btn main", target: "_blank", rel: "noopener noreferrer" }, icon("link"), t("Add to a server"));
  const draw = () => { const u = `https://discord.com/oauth2/authorize?client_id=${b.id}&permissions=${[...on].reduce((n, x) => n + x, 0)}&scope=bot+applications.commands`; link.textContent = u; open.href = u; };
  draw();
  return panel("Invite the bot", [
    h("p", { class: "muted", style: "margin-bottom:0.8rem" }, t("Choose what the bot may do on a server. Less is safer: it can be invited again with more.")),
    h("div", { class: "toggles" }, RIGHTS.map(([bit, name]) => h("button", { type: "button", class: "toggle", "aria-pressed": String(on.has(bit)), onclick: (e) => { on.has(bit) ? on.delete(bit) : on.add(bit); e.currentTarget.setAttribute("aria-pressed", String(on.has(bit))); draw(); } }, t(name)))),
    h("div", { class: "copyline", style: "margin:1rem 0" }, link, quiet("Copy", "copy", () => act(() => navigator.clipboard.writeText(link.textContent), "Copied"))), open,
  ]);
}
/** Special rights (intents) are switched on at Discord. Here is which ones this design needs. */
function rights(b, d) {
  const need = { members: !!d?.welcome?.on, messages: !!d?.replies?.length };
  const row = (name, about, on, must) => h("li", null, h("div", { class: "what" }, h("b", null, t(name)), h("div", { class: "small muted" }, t(about))), must && !on ? tag("Needed, but off", "bad") : tag(on ? "On" : "Off", on ? "good" : ""));
  return panel("Special rights", [
    h("ul", { class: "runs flat" },
      row("Message Content Intent", "To read messages, for automatic replies.", b.messages, need.messages),
      row("Server Members Intent", "To see who joins, for welcome messages.", b.members, need.members),
      row("Presence Intent", "To see who is online. Rarely needed.", b.presence)),
    h("p", { class: "small muted", style: "margin:0.9rem 0 0" }, t("They are switched on at Discord, on the page Bot of your application."), " ", h("a", { href: `${PORTAL}/${b.id}/bot`, target: "_blank", rel: "noopener noreferrer" }, t("Open Discord")))]);
}

/** Commands, replies, welcome message and status, kept in bot.json beside the program. */
function design(first, save) {
  const d = structuredClone(first), err = h("p", { class: "form-error", role: "alert" });
  d.status ||= {}; d.welcome ||= {}; d.commands ||= []; d.replies ||= [];
  const dirty = () => { bar.hidden = false; };
  const commands = h("div", { class: "botlist" }), replies = h("div", { class: "botlist" });
  const item = (name, text, ed, rm) => h("div", { class: "botitem" }, h("button", { type: "button", class: "plainbtn", onclick: ed }, h("b", null, name), h("span", { class: "muted oneline" }, text)), quiet(`Delete ${name}`, "trash", rm, 1));
  const command = async (i) => {
    const c = d.commands[i] || {};
    const r = await dialog({ title: i == null ? "Add command" : `/${c.name}`, text: "Members write / in Discord and see your commands.", label: i == null ? "Add command" : "Apply", fields: [
      { name: "name", label: "Command", prefix: "/", value: c.name, required: true, placeholder: "rules" }, { name: "description", label: "Description", value: c.description, placeholder: t("What members see in the list") },
      { name: "reply", label: "Answer", type: "area", words: 1, rows: 4, value: c.reply, required: true, hint: FILL },
      { name: "card", label: "Show as a card with a heading", type: "check", value: !!c.title },
      { name: "title", label: "Heading", value: c.title, required: true, show: (v) => v.card }, { name: "color", label: "Colour", type: "color", value: c.color || "#7c3aed", show: (v) => v.card },
      { name: "private", label: "Only the member who asked sees the answer", type: "check", value: !!c.private }],
      submit: ({ card, ...v }) => {
        v.name = v.name.trim().replace(/^\/+/, "").toLowerCase();
        if (!/^[-_\p{L}\p{M}\p{N}]{1,32}$/u.test(v.name)) throw new Error("The name of a command has 1 to 32 letters, digits, - or _, without spaces");
        if (d.commands.some((x, n) => n !== i && x.name === v.name)) throw new Error(`The command /${v.name} exists twice`);
        return { ...c, ...v, title: card ? v.title : "" };
      } });
    if (r) { i == null ? d.commands.push(r) : (d.commands[i] = r); draw(); dirty(); }
  };
  const reply = async (i) => {
    const c = d.replies[i] || {};
    const r = await dialog({ title: i == null ? "Add automatic reply" : "Automatic reply", label: i == null ? "Add reply" : "Apply", fields: [
      { pair: [{ name: "match", label: "When a message", type: "select", value: c.match || "contains", options: Object.entries(MATCH) }, { name: "words", label: "these words", value: c.words, required: true }] },
      { name: "reply", label: "The bot answers", type: "area", words: 1, rows: 4, value: c.reply, required: true, hint: FILL }], submit: (v) => v });
    if (r) { i == null ? d.replies.push(r) : (d.replies[i] = r); draw(); dirty(); }
  };
  const none = (text) => h("p", { class: "muted", style: "margin:0" }, t(text));
  const draw = () => {
    commands.replaceChildren(...(d.commands.length ? d.commands.map((c, i) => item("/" + c.name, c.reply, () => command(i), () => { d.commands.splice(i, 1); draw(); dirty(); })) : [none("No commands of your own yet.")]));
    replies.replaceChildren(...(d.replies.length ? d.replies.map((c, i) => item(c.words, c.reply, () => reply(i), () => { d.replies.splice(i, 1); draw(); dirty(); })) : [none("The bot does not react to messages.")]));
  };
  draw();
  const bind = (o, f) => { const el = field({ ...f, value: o[f.name] ?? f.value }); el.addEventListener("input", (e) => { o[f.name] = e.target.type === "checkbox" ? e.target.checked : e.target.value; if (f.after) f.after(); dirty(); }); return el; };
  const more = h("div", { class: "fstack" }, bind(d.welcome, { name: "channel", label: "ID of the channel", placeholder: "123456789012345678", hint: "In Discord, switch on Developer Mode under Advanced, then right-click the channel and copy its ID." }), bind(d.welcome, { name: "text", label: "Message", type: "area", words: 1, rows: 3, hint: FILL }));
  const hide = () => { more.hidden = !d.welcome.on; };
  hide();
  const bar = h("div", { class: "savebar", hidden: true }, h("span", null, t("You have changes that are not saved.")), btn("Save and restart", async (e) => {
    const b = e.currentTarget; b.disabled = true; err.textContent = "";
    try { await save({ design: d }); } catch (x) { err.textContent = t(x.message); b.disabled = false; }
  }, { class: "main" }));
  return h("div", { class: "pile" },
    h("div", { class: "addgrid even" },
      panel("Slash commands", commands, btn("Add command", () => command(), { icon: "plus" })),
      panel("Automatic replies", replies, btn("Add reply", () => reply(), { icon: "plus" })),
      panel("Welcome message", h("div", { class: "fstack" }, bind(d.welcome, { name: "on", label: "Greet new members", type: "check", after: hide }), more)),
      panel("Status", h("div", { class: "fstack" }, bind(d.status, { name: "presence", label: "Shown as", type: "select", value: "online", options: [["online", "Online"], ["idle", "Away"], ["dnd", "Do not disturb"]] }),
        h("div", { class: "two" }, bind(d.status, { name: "type", label: "Activity", type: "select", value: "playing", options: Object.entries(PLAYS) }), bind(d.status, { name: "text", label: "Text", placeholder: "/help" }))))),
    err, bar);
}
