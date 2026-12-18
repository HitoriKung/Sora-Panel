"""Your Discord bot. The page "Discord bot" in the panel writes bot.json, and this file carries it out.
The token comes from the variable DISCORD_TOKEN. Never write it into a file."""
import json
import os
import pathlib
import sys

import discord
from discord import app_commands

bot = json.loads(pathlib.Path(__file__).with_name("bot.json").read_text(encoding="utf-8"))
welcome, replies, status = bot.get("welcome") or {}, bot.get("replies") or [], bot.get("status") or {}

# Only ask for the special rights that are needed. They are switched on at Discord.
intents = discord.Intents(guilds=True)
intents.members = bool(welcome.get("on"))
intents.guild_messages = intents.message_content = bool(replies)


def activity():
    text, kind = status.get("text"), status.get("type")
    if not text:
        return None
    if kind == "custom":
        return discord.CustomActivity(name=text)
    return discord.Activity(name=text, type=getattr(discord.ActivityType, kind or "playing", discord.ActivityType.playing))


# The bot never calls everybody, whatever an answer says.
client = discord.Client(
    intents=intents, activity=activity(), status=discord.Status(status.get("presence") or "online"),
    allowed_mentions=discord.AllowedMentions(everyone=False, roles=False, users=True, replied_user=False),
)
tree = app_commands.CommandTree(client)


# ---- Your own commands ----
# Add more here. The guide of discord.py: https://discordpy.readthedocs.io
@tree.command(description="Show how fast the bot answers")
async def ping(interaction: discord.Interaction):
    await interaction.response.send_message(f"Pong! {round(client.latency * 1000)} ms")


@tree.command(name="help", description="List all commands")
async def show_help(interaction: discord.Interaction):
    lines = [f"**/{c.name}**: {c.description}" for c in tree.get_commands()]
    await interaction.response.send_message("\n".join(lines)[:2000], ephemeral=True)


# ---- What was designed in the panel ----
def fill(text, user, guild):
    return text.replace("{user}", user.mention).replace("{server}", guild.name if guild else "").replace("{members}", str(guild.member_count) if guild else "")


def designed(c):
    async def answer(interaction: discord.Interaction):
        text = fill(c["reply"], interaction.user, interaction.guild)
        if c.get("title"):
            card = discord.Embed(title=c["title"], description=text, color=discord.Color.from_str(c.get("color") or "#7c3aed"))
            await interaction.response.send_message(embed=card, ephemeral=bool(c.get("private")))
        else:
            await interaction.response.send_message(text[:2000], ephemeral=bool(c.get("private")))

    return app_commands.Command(name=c["name"], description=c.get("description") or c["name"], callback=answer)


for c in bot.get("commands") or []:
    tree.add_command(designed(c), override=True)


@client.event
async def setup_hook():
    await tree.sync()


@client.event
async def on_ready():
    names = ", ".join("/" + c.name for c in tree.get_commands())
    print(f"Signed in as {client.user}, on {len(client.guilds)} servers. Commands: {names}")


@client.event
async def on_member_join(member):
    if welcome.get("on"):
        channel = client.get_channel(int(welcome["channel"]))
        if channel:
            await channel.send(fill(welcome.get("text") or "", member, member.guild)[:2000])
        else:
            print("Welcome message: the bot does not see this channel", file=sys.stderr)


@client.event
async def on_message(message):
    if message.author.bot:
        return
    said = message.content.strip().lower()
    for r in replies:
        words, how = r["words"].lower(), r.get("match")
        if said == words if how == "exact" else said.startswith(words) if how == "starts" else words in said:
            await message.reply(fill(r["reply"], message.author, message.guild)[:2000])
            break


if __name__ == "__main__":
    token = os.environ.get("DISCORD_TOKEN")
    if not token:
        sys.exit('The token is missing. Enter it on the page "Discord bot" in the panel.')
    try:
        client.run(token)
    except discord.LoginFailure:
        sys.exit('Discord does not accept the token. Enter a new one on the page "Discord bot" in the panel.')
    except discord.PrivilegedIntentsRequired:
        sys.exit('Switch on "Server Members Intent" or "Message Content Intent" on the page Bot of your application at Discord, then start the bot again.')
