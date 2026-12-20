// People who help: inviting them, choosing what they may do, and the page of somebody who was invited.
import { state, h, t, icon, get, post, put, del, when, toast, act, btn, quiet, dialog, confirmDo, page, every, go, refresh, head, parts, field, values, popup, quietList, listRow, letter, face, copyText, table } from "./core.js";

/** What can be given away: [key, name, icon, text] */
export const RIGHTS = [
  ["files", "Files", "folder", "Open, change, upload and delete files of the website. Whoever can change files can also run programs with the rights of your account, so give this only to people you trust."],
  ["settings", "Website settings", "gear", "HTTPS, PHP version, redirects, protected folders, error pages and logs."],
  ["databases", "Databases", "db", "Look into the databases you choose, change rows and run SQL."],
  ["email", "Email", "mail", "Mailboxes and forwarders of the domain. That includes reading the mail in them."],
  ["dns", "DNS", "dns", "Records that decide where the domain and its mail go."],
];
export const rightList = (keys) => h("ul", { class: "rlist" }, RIGHTS.filter(([k]) => keys.includes(k)).map(([, l, ic]) => h("li", null, icon(ic), t(l))));
const back = () => h("a", { class: "back", href: "#/helpers" }, icon("back"), t("Helpers"));
const names = (l) => l.map((x) => x.name).join(", ");

/** The link is shown once. It is also in the email, when the panel sends any. */
const showLink = (r, email) => dialog({ title: r.mailed ? "The invitation was sent" : "Send this link", text: r.mailed ? `An email with the link went to ${email}. You can also pass the link on yourself.` : `Send this link to ${email}, for example in a chat. Whoever opens it first can accept it.`, wide: "mid",
  body: [h("div", { class: "copyrow" }, h("code", { class: "wrap" }, r.link), quiet("Copy", "copy", () => copyText(r.link))), h("p", { class: "small muted", style: "margin-top:.8rem" }, t("It works once, for 7 days, and is not shown again."))] });

async function sheet(x, o) {
  const now = o || { email: "", sites: x.sites.length === 1 ? x.sites : [], rights: ["files"], dbs: [] };
  const has = (l, id) => l.some((y) => y.id === id), err = h("p", { class: "form-error", role: "alert" });
  const pick = (name, list, chosen) => h("div", { class: "picks" }, list.map((y) => h("label", { class: "pick" }, h("input", { type: "checkbox", name: `${name}:${y.id}`, checked: has(chosen, y.id) }), h("span", null, y.name))));
  const dbs = h("div", { class: "sub" }, x.dbs.length ? [h("p", { class: "small muted" }, t("Which databases?")), pick("db", x.dbs, now.dbs)] : h("p", { class: "small muted" }, t("This account has no databases yet.")));
  const show = () => { dbs.hidden = !f.elements["right:databases"].checked; };
  const f = h("form", { class: "panel helpform", oninput: () => show(), onsubmit: async (e) => {
    e.preventDefault();
    const v = values(f), ids = (p) => Object.keys(v).filter((k) => k.startsWith(p + ":") && v[k]).map((k) => Number(k.slice(p.length + 1))), b = f.querySelector("[type=submit]");
    const body = { email: v.email, sites: ids("site"), dbs: ids("db"), rights: RIGHTS.map(([k]) => k).filter((k) => v["right:" + k]) };
    b.disabled = true; err.textContent = "";
    try {
      if (o) { await put(`/helpers/${o.id}`, body); toast("Saved"); } else { const r = await post("/helpers", body); await showLink(r, body.email); }
      go("helpers");
    } catch (z) { err.textContent = t(z.message); b.disabled = false; }
  } },
    h("div", { class: "body" },
      !o && field({ name: "email", label: "Email address", type: "email", required: true, placeholder: "anna@example.com", hint: "The person signs in with an account of their own. You never share your password." }),
      h("h3", null, t("Websites")), pick("site", x.sites, now.sites),
      h("h3", null, t("What may this person do?")),
      h("div", { class: "rights" }, RIGHTS.map(([k, l, ic, text]) => h("div", { class: "right" }, h("label", null, face(ic), h("span", null, h("b", null, t(l)), h("span", { class: "small muted" }, t(text))), h("input", { type: "checkbox", class: "switch", name: "right:" + k, checked: now.rights.includes(k) })), k === "databases" && dbs))),
      h("p", { class: "small muted" }, t("Nobody you invite can see your other websites, your backups, your profile or your API access, delete the website, or invite others.")), err),
    h("footer", null, h("a", { class: "btn", href: "#/helpers" }, t("Cancel")), h("button", { class: "btn main", type: "submit" }, t(o ? "Save changes" : "Create invitation"))));
  show();
  return f;
}

// What the log calls things, in words.
const DID = [[/^files\.upload/, "Uploaded files"], [/^files\.save/, "Changed a file"], [/^files\.delete/, "Deleted files"], [/^files\./, "Changed files"], [/^database\./, "Worked in a database"], [/^(mailbox|alias|mail)\./, "Changed email"], [/^dns\./, "Changed DNS"], [/^(domain|ssl|php|redirect|protect|site|shield|hotlink|pages|maintenance|laravel)/, "Changed the website"]];
const did = (a) => t(DID.find(([r]) => r.test(a))?.[1] || a);

page("helpers", async (tab = "", id) => {
  if (state.me.acting_for) return [head("Helpers"), h("div", { class: "note" }, t("Only the account owner can decide who helps."))];
  const x = await get("/helpers");
  if (tab === "new") return [back(), head("Invite somebody", "Choose the websites and what this person may do there."), x.sites.length ? await sheet(x) : h("div", { class: "note" }, t("Add a website first, then invite people to help with it."))];
  const one = tab === "edit" && x.helpers.find((y) => y.id === Number(id));
  if (one) return [back(), head(one.username || one.email, one.username && one.email), await sheet(x, one)];
  if (tab !== "log") tab = "";
  const invite = () => btn("Invite somebody", () => go("helpers/new"), { class: "main", icon: "plus" });
  const remove = async (p) => { if (await confirmDo(`Remove ${p.username || p.email}?`, p.state === "active" ? "This person can no longer open your websites, from this moment on. Passwords they may have read in files stay known to them." : "The link in the invitation stops working.", "Remove", () => del(`/helpers/${p.id}`), "Removed")) refresh(); };
  const menu = (p) => (e) => popup(e, [["Change what they may do", "edit", () => go(`helpers/edit/${p.id}`)], p.state !== "active" && ["New link", "link", async () => { const r = await act(() => post(`/helpers/${p.id}/link`)); if (r) { await showLink(r, p.email); refresh(); } }], 0, ["Remove", "trash", () => remove(p), { danger: true }]]);
  const STATE = { active: ["on", "Active"], waiting: ["busy", "Invited"], expired: ["", "Link expired"] };
  const row = (p) => listRow({ href: `#/helpers/edit/${p.id}`, face: letter(p.username || p.email), name: p.name || p.username || p.email, sub: p.username ? p.email : null,
    mid: [h("div", { class: "oneline", title: names(p.sites) }, names(p.sites) || t("No website")), h("div", { class: "small muted oneline" }, p.rights.map((r) => t(RIGHTS.find(([k]) => k === r)?.[1])).join(", "))],
    state: [h("span", { class: "cond " + STATE[p.state][0] }, t(STATE[p.state][1])), h("div", { class: "small muted" }, p.state === "active" ? (p.seen_at ? t(`Last here ${when(p.seen_at)}`) : t("Not here yet")) : p.state === "waiting" ? t(`Until ${when(p.expires)}`) : "")],
    acts: btn(`More for ${p.email}`, menu(p), { icon: "dots", iconOnly: true, class: "quiet" }) });
  return [head("Helpers", "Let somebody work on your websites without giving away your password.", x.helpers.length > 0 && tab === "" && invite()),
    x.helpers.length > 0 && parts("Helpers", "helpers", tab, [["", "People", "users", x.helpers.length], ["log", "What they did", "list"]]),
    tab === "log" ? table(x.done, [{ label: "Who", cell: (r) => r.actor.split(" as ")[0] }, { label: "What", cell: (r) => did(r.action) }, { label: "Where", cell: (r) => h("span", { class: "small wrap" }, r.detail.replace(`${state.me.user.username}:/`, "")) }, { label: "Time", cell: (r) => when(r.at) }], { title: "Nothing yet", text: "What your helpers change is listed here." })
      : quietList(x.helpers, row, { find: (p) => `${p.email} ${p.username} ${p.name}`, empty: ["users", "Nobody helps you yet", "Invite a developer or a colleague. You choose the websites and what they may do, and can take it back at any time.", invite()] })];
});

// ---- For somebody who was invited ----
/** Go to work on a website. Everything else of this account waits until they come back. */
async function open(g, s) {
  if (await act(() => post(`/help/${g.id}/open`, { site: s.id }))) { location.hash = `#/site/${s.id}`; location.reload(); }
}
page("shared", async () => {
  const list = await get("/help"), rows = list.flatMap((g) => g.sites.map((s) => ({ ...s, g }))), groups = list.filter((g) => g.sites.length || 1);
  const leave = async (g) => { if (await confirmDo(`Stop helping ${g.owner}?`, "You can no longer open these websites. The owner can invite you again.", "Stop helping", () => del(`/help/${g.id}`), "Done")) { state.me = await get("/me"); refresh(); } };
  const row = (s) => listRow({ open: s.g.open && (() => open(s.g, s)), face: letter(s.name), name: s.name, sub: t(`Belongs to ${s.g.owner_name || s.g.owner}`),
    mid: h("div", { class: "small" }, s.g.rights.map((r) => t(RIGHTS.find(([k]) => k === r)?.[1])).join(", ")), state: !s.g.open && h("span", { class: "cond bad" }, t("Suspended")),
    acts: [s.g.open && btn("Open", () => open(s.g, s)), btn(`More for ${s.name}`, (e) => popup(e, [[`Stop helping ${s.g.owner}`, "out", () => leave(s.g), { danger: true }]]), { icon: "dots", iconOnly: true, class: "quiet" })] });
  return [head("Shared with me", "Websites of other people you help with. Open one to work on it."),
    quietList(rows, row, { find: (s) => `${s.name} ${s.g.owner}`, empty: ["globe", "Nothing is shared with you", "When somebody invites you to help with a website, it shows up here."] })];
});
