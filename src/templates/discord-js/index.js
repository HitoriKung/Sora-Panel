// Your Discord bot. The page "Discord bot" in the panel writes bot.json, and this file carries it out.
// The token comes from the variable DISCORD_TOKEN. Never write it into a file.
const { ActivityType, Client, EmbedBuilder, Events, GatewayIntentBits, MessageFlags } = require("discord.js");
const bot = require("./bot.json");

// ---- Your own commands ----
// Add more here. "run" gets the interaction of discord.js: https://discordjs.guide
const own = {
  ping: {
    description: "Show how fast the bot answers",
    run: (i) => i.reply(`Pong! ${Math.max(0, Math.round(i.client.ws.ping))} ms`),
  },
  help: {
    description: "List all commands",
    run: (i) => i.reply({ content: [...all.values()].map((c) => `**/${c.name}**: ${c.description}`).join("\n").slice(0, 2000), flags: MessageFlags.Ephemeral }),
  },
};

// ---- What was designed in the panel ----
const fill = (text, user, guild) => text.replaceAll("{user}", `${user}`).replaceAll("{server}", guild?.name ?? "").replaceAll("{members}", `${guild?.memberCount ?? ""}`);
const answer = (c, i) => {
  const text = fill(c.reply, i.user, i.guild), flags = c.private ? MessageFlags.Ephemeral : undefined;
  return i.reply(c.title ? { embeds: [new EmbedBuilder().setTitle(c.title).setDescription(text).setColor(c.color)], flags } : { content: text.slice(0, 2000), flags });
};
const all = new Map();
for (const [name, c] of Object.entries(own)) all.set(name, { name, ...c });
for (const c of bot.commands ?? []) all.set(c.name, { name: c.name, description: c.description, run: (i) => answer(c, i) });

// Only ask for the special rights that are needed. They are switched on at Discord.
const intents = [GatewayIntentBits.Guilds];
if (bot.welcome?.on) intents.push(GatewayIntentBits.GuildMembers);
if (bot.replies?.length) intents.push(GatewayIntentBits.GuildMessages, GatewayIntentBits.MessageContent);

// The bot never calls everybody, whatever an answer says.
const client = new Client({ intents, allowedMentions: { parse: ["users"], repliedUser: false } });

client.once(Events.ClientReady, async (c) => {
  console.log(`Signed in as ${c.user.tag}, on ${c.guilds.cache.size} servers`);
  const { type, text, presence } = bot.status ?? {};
  const kind = { playing: ActivityType.Playing, listening: ActivityType.Listening, watching: ActivityType.Watching, competing: ActivityType.Competing, custom: ActivityType.Custom }[type];
  c.user.setPresence({ status: presence || "online", activities: text ? [type === "custom" ? { name: "status", state: text, type: kind } : { name: text, type: kind ?? ActivityType.Playing }] : [] });
  await c.application.commands.set([...all.values()].map(({ name, description }) => ({ name, description })));
  console.log(`${all.size} commands are ready: ${[...all.keys()].map((n) => "/" + n).join(", ")}`);
});
client.on(Events.InteractionCreate, async (i) => {
  if (!i.isChatInputCommand()) return;
  try { await all.get(i.commandName)?.run(i); } catch (e) { console.error(`/${i.commandName}:`, e.message); }
});
client.on(Events.GuildMemberAdd, async (m) => {
  if (!bot.welcome?.on) return;
  try { await (await client.channels.fetch(bot.welcome.channel))?.send(fill(bot.welcome.text, m, m.guild).slice(0, 2000)); } catch (e) { console.error("Welcome message:", e.message); }
});
client.on(Events.MessageCreate, async (m) => {
  if (m.author.bot) return;
  const said = m.content.trim().toLowerCase();
  const r = (bot.replies ?? []).find((r) => { const w = r.words.toLowerCase(); return r.match === "exact" ? said === w : r.match === "starts" ? said.startsWith(w) : said.includes(w); });
  if (r) try { await m.reply(fill(r.reply, m.author, m.guild).slice(0, 2000)); } catch (e) { console.error("Reply:", e.message); }
});
client.on(Events.Error, (e) => console.error("Discord:", e.message));

const stop = (why) => { console.error(why); process.exit(1); };
for (const s of ["SIGTERM", "SIGINT"]) process.on(s, () => client.destroy().finally(() => process.exit(0)));
if (!process.env.DISCORD_TOKEN) stop("The token is missing. Enter it on the page \"Discord bot\" in the panel.");
client.login(process.env.DISCORD_TOKEN).catch((e) => stop(
  e.code === "TokenInvalid" ? "Discord does not accept the token. Enter a new one on the page \"Discord bot\" in the panel."
    : /disallowed intents/i.test(e.message) ? "Switch on \"Server Members Intent\" or \"Message Content Intent\" on the page Bot of your application at Discord, then start the bot again."
      : `Could not sign in: ${e.message}`));
