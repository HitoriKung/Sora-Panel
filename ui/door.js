// Everything before the panel itself: signing in, a forgotten password and an invitation. All of it
// stands in one frame, with the sky of the logo beside it.
import { state, h, svg, t, icon, api, get, post, btn, toast, field, formPanel, brandName } from "./core.js";
import { logo, themeButton, saveLook } from "./shell.js";
import { canKey, useKey } from "./keys.js";
import { rightList } from "./helpers.js";

const root = document.getElementById("app");
/** Set by admin.js: what happens once somebody is in, and how the brand of this address is loaded. */
export const next = { boot: null, brand: null };
export const brand = () => h("a", { class: "brand", href: "#/" }, logo(), h("span", null, brandName()));
/** Language and theme, for pages without the frame. */
export const looks = (again) => h("div", { class: "looks" }, h("button", { type: "button", class: "tool", onclick: async () => { await saveLook({ lang: Look.get().lang === "th" ? "en" : "th" }); again(); } }, icon("globe"), h("span", null, Look.get().lang === "th" ? "English" : "ไทย")), themeButton());

// ---- The picture: the sun of the logo over calm water. It stands as high as the sun does now. ----
export function art() {
  const now = new Date(), hour = now.getHours() + now.getMinutes() / 60, high = Math.max(0, Math.sin(((hour - 6) / 12) * Math.PI));
  const Y = 720, cy = Y + 70 - high * 210, r = 190;
  const s = svg("svg", { viewBox: "0 0 800 1000", preserveAspectRatio: "xMidYMid slice", "aria-hidden": "true", class: "skyart" });
  const add = (to, tag, p) => { const e = svg(tag, p); to.append(e); return e; };
  const defs = add(s, "defs", {}), clip = add(defs, "clipPath", { id: "above" });
  add(clip, "rect", { x: -400, y: -400, width: 1600, height: Y + 400 });
  const g = add(defs, "linearGradient", { id: "disc", x1: 0, y1: 0, x2: 0, y2: 1 });
  add(g, "stop", { offset: "0.15", class: "d1" }); add(g, "stop", { offset: "1", class: "d2" });
  const sky = add(s, "g", { "clip-path": "url(#above)" });
  for (const [x, y, k] of [[110, 140, 2], [215, 300, 1.4], [330, 95, 1.6], [470, 210, 1.3], [590, 120, 2.1], [690, 290, 1.5], [735, 70, 1.4], [60, 420, 1.5], [400, 360, 1.2]]) add(sky, "circle", { cx: x, cy: y, r: k, class: "star" });
  [540, 420, 305].forEach((x, i) => add(sky, "circle", { cx: 400, cy, r: x, class: "ring r" + i }));
  add(sky, "circle", { cx: 400, cy, r, class: "disc" });
  for (const [x, y, w, c] of [[70, 470, 190, "a"], [150, 500, 120, "a"], [560, 380, 170, "b"], [520, 410, 110, "b"]]) add(sky, "rect", { x, y, width: w, height: 9, rx: 4.5, class: "cloud " + c });
  add(s, "rect", { x: -400, y: Y, width: 1600, height: 700, class: "water" });
  [[430, 34], [320, 70], [230, 106], [150, 142], [80, 178]].forEach(([w, y], i) => add(s, "rect", { x: 400 - w / 2, y: Y + y, width: w, height: 10 - i, rx: 5, class: "glint", style: `--n:${i}` }));
  return s;
}

let again = () => {};
/** One view of this frame. `o.back` goes to the view before it. */
function gate(title, kids, o = {}) {
  const main = h("main", { class: "gin" + (o.wide ? " wide" : "") },
    o.back && h("button", { type: "button", class: "gback", onclick: o.back }, icon("back"), t("Back to sign in")),
    title && h("h1", null, t(title)), o.text && h("p", { class: "lead" }, o.text), kids);
  root.replaceChildren(h("div", { class: "gate" },
    h("div", { class: "gside" }, h("header", null, brand(), looks(() => again())), main),
    h("div", { class: "gart", "aria-hidden": "true" }, art())));
  document.title = `${title ? t(title) : brandName()} - ${brandName()}`;
  if (innerWidth > 800 || o.focus) main.querySelector("input")?.focus();
}
const eyed = (f) => {
  const c = f.querySelector("input"), box = h("div", { class: "eyed" });
  const eye = h("button", { type: "button", class: "eye", "aria-pressed": "false", "aria-label": t("Show password"), title: t("Show password"), onclick: () => { const on = c.type === "password"; c.type = on ? "text" : "password"; eye.setAttribute("aria-pressed", String(on)); } }, icon("eye"));
  c.replaceWith(box); box.append(c, eye);
  return f;
};
/** A form whose button waits for the answer. */
function form(kids, label, submit, after) {
  const err = h("p", { class: "form-error", role: "alert" }), b = h("button", { class: "btn main", type: "submit" }, t(label));
  const f = h("form", { onsubmit: async (e) => {
    e.preventDefault(); b.disabled = true; err.textContent = "";
    try { await submit(Object.fromEntries(new FormData(f)), err); } catch (x) { err.textContent = t(x.message); err.scrollIntoView({ block: "nearest" }); }
    b.disabled = false;
  } }, kids, err, b, after);
  f.say = (m) => { err.textContent = t(m); };
  return f;
}
const CODE = { name: "code", label: "Code from your authenticator app", required: true, autocomplete: "one-time-code", placeholder: "123456" };
const codeField = () => { const f = field(CODE), c = f.querySelector("input"); c.inputMode = "numeric"; c.maxLength = 7; c.classList.add("otp"); return f; };
const newPassword = () => field({ name: "password", label: "New password", type: "password", required: true, hint: "At least 10 characters." });
const clean = () => history.replaceState(null, "", "#/");

// ---- Sign in ----
export async function door(msg) {
  again = () => door();
  // After an ended session the brand of the account is still here, without what this page can offer.
  if (!state.brand?.forgot) await next.brand?.();
  if (state.me) return;
  let code = false;
  const ways = state.brand?.forgot || {}, pass = field({ name: "password", label: "Password", type: "password", generate: false, required: true, autocomplete: "current-password" });
  if (ways.mail || ways.code) pass.querySelector("label").after(h("button", { type: "button", class: "forgot", onclick: () => forgot(f.elements.username.value) }, t("Forgot your password?")));
  const fields = h("div", null, field({ name: "username", label: "Username", required: true, autocomplete: "username" }), eyed(pass));
  const key = canKey() && state.brand?.passkeys !== false && h("div", { class: "orkey" }, h("span", { class: "or" }, t("or")), h("button", { type: "button", class: "btn", onclick: async (e) => {
    const b = e.currentTarget; b.disabled = true; f.say("");
    try { await useKey(); next.boot(); } catch (x) { f.say(x.message); }
    b.disabled = false;
  } }, icon("finger"), t("Sign in with a passkey")));
  const f = form(fields, "Sign in", async (v) => {
    const r = await api("POST", "/login", v);
    if (r.need_code && !code) {
      code = true; fields.hidden = true; if (key) key.hidden = true;
      fields.after(h("p", { class: "lead" }, t("Open the authenticator app on your phone and type the six digits it shows.")), codeField());
      const c = f.elements.code, swap = h("button", { type: "button", class: "btn quiet", onclick: () => {
        const on = c.maxLength === 7; c.maxLength = on ? 12 : 7; c.inputMode = on ? "text" : "numeric"; c.placeholder = on ? "ABCDE-FGHJK" : "123456"; c.value = "";
        c.closest(".field").querySelector("label").textContent = t(on ? "Recovery code" : "Code from your authenticator app"); swap.textContent = t(on ? "Use the code from the app" : "Lost your phone? Use a recovery code"); c.focus();
      } }, t("Lost your phone? Use a recovery code"));
      c.closest(".field").after(swap);
      c.focus();
    } else if (r.ok) next.boot();
  }, key);
  gate("Sign in", f, { text: invited() ? t("Sign in to accept your invitation.") : null });
  if (msg) f.say(msg);
}

// ---- Forgotten password ----
function forgot(name = "", way) {
  const ways = state.brand?.forgot || {}, both = ways.mail && ways.code;
  way = way || (ways.mail ? "mail" : "code");
  again = () => forgot(name, way);
  const keep = (f) => { name = f.elements.who?.value ?? f.elements.username?.value ?? name; };
  let f;
  const pick = both && h("div", { class: "seg gseg", role: "group", "aria-label": t("How do you want to get in?") }, [["mail", "By email", "mail"], ["code", "With a two-step code", "shield"]].map(([k, l, ic]) =>
    h("button", { type: "button", "aria-pressed": String(k === way), onclick: () => { keep(f); forgot(name, k); } }, icon(ic), t(l))));
  f = way === "mail"
    ? form(field({ name: "who", label: "Username or email address", value: name, required: true, autocomplete: "username" }), "Send the link", async (v) => { await post("/forgot", v); sent(v.who); })
    : form([field({ name: "username", label: "Username", value: name, required: true, autocomplete: "username" }), codeField(), newPassword()], "Save and sign in", async (v) => { await post("/forgot/code", v); toast("Password changed"); next.boot(); });
  gate("Forgot your password?", [pick, f], { back: () => door(), text: t(way === "mail" ? "We send a link to the email address of your account. It works for 30 minutes." : "For accounts with two-step sign in. Use the code in your authenticator app to choose a new password, no email needed.") });
}
function sent(who) {
  again = () => sent(who);
  gate("Check your email", [h("p", null, t("If this account exists and has an email address, the link is on its way. Look in the spam folder too.")),
    h("div", { class: "gacts" }, btn("Back to sign in", () => door(), { class: "main" }), btn("Try another way", () => forgot(who, state.brand?.forgot?.code ? "code" : "mail")))], { text: null });
}
async function reset(token) {
  again = () => reset(token);
  let who;
  try { who = await post("/forgot/look", { token }); } catch (x) { return gate("This link does not work", [h("p", null, t(x.message)), h("div", { class: "gacts" }, btn("Ask for a new link", () => { clean(); forgot(); }, { class: "main" }), btn("Back to sign in", () => { clean(); door(); }))]); }
  const user = h("input", { type: "text", name: "username", value: who.username, autocomplete: "username", hidden: true, readonly: true });
  gate("Choose a new password", form([user, newPassword()], "Save password", async (v) => {
    await post("/forgot/reset", { token, password: v.password });
    clean(); state.me = null;
    await door();
    toast("Your new password is ready. Sign in with it.");
    const u = root.querySelector("[name=username]"); if (u) { u.value = who.username; root.querySelector("[name=password]")?.focus(); }
  }), { text: t(`For the account ${who.username}. All devices are signed out.`) });
}

/** The first sign in with a password that somebody else has chosen. */
export function firstPassword() {
  again = firstPassword;
  gate("Choose a new password", form([eyed(field({ name: "current", label: "Current password", type: "password", generate: false, required: true, autocomplete: "current-password" })), newPassword()], "Save password",
    async (v) => { await post("/me/password", v); toast("Password changed"); next.boot(); }), { text: t("This account still uses the password it was created with.") });
}

/** The administrator wants a second step, and this account has none yet. */
export function needCode(turnOn) {
  again = () => needCode(turnOn);
  gate("One more step", [h("div", { class: "gacts" }, btn("Set up two-step sign in", async () => { if (await turnOn()) next.boot(); }, { class: "main", icon: "shield" }), btn("Sign out", async () => { await post("/logout").catch(() => {}); state.me = null; next.boot(); }))],
    { text: t("This server asks for two-step sign in. Besides the password you then need a code from an app on your phone, so a stolen password opens nothing.") });
}

// ---- An invitation to help with websites ----
const invited = () => (/^#\/invite\/([A-Za-z0-9]{48})$/.exec(location.hash) || [])[1];
async function invite(token) {
  again = () => invite(token);
  let x;
  try { x = await post("/invite/look", { token }); } catch (e) { return gate("This invitation does not work", [h("p", null, t(e.message)), h("div", { class: "gacts" }, btn(state.me ? "Go to the overview" : "Back to sign in", () => { clean(); state.me ? next.boot() : door(); }, { class: "main" }))]); }
  const me = state.me && !state.me.acting_for ? state.me.user : null;
  const what = h("div", { class: "gwhat" }, h("ul", { class: "gsites" }, x.sites.map((s) => h("li", null, icon("globe"), h("b", null, s)))), h("p", { class: "small muted" }, t("You may work on")), rightList(x.rights));
  const done = () => { history.replaceState(null, "", "#/shared"); next.boot(); };
  const out = async () => { await post("/logout").catch(() => {}); state.me = null; await next.brand?.(); invite(token); };
  let body;
  if (state.me?.acting_for) body = [h("p", null, t("You are working in somebody else's account right now. Go back to your own account first, then open the link again.")), h("div", { class: "gacts" }, btn("Go to the overview", () => { clean(); next.boot(); }, { class: "main" }))];
  else if (me) body = form(null, `Accept as ${me.username}`, async () => { await post("/invite/accept", { token }); toast("You can work on these websites now"); done(); }, h("button", { type: "button", class: "btn", onclick: out }, t("Use another account")));
  else body = form([
    h("h2", null, t("Create your account")),
    field({ name: "username", label: "Username", required: true, autocomplete: "username", hint: "3 to 16 lowercase letters or digits. It cannot be changed later." }),
    field({ name: "name", label: "Full name", autocomplete: "name" }), newPassword(),
  ], "Create account and accept", async (v) => { const { lang, theme } = Look.get(); await post("/invite/join", { token, ...v, prefs: { lang, theme } }); done(); },
    h("button", { type: "button", class: "btn", onclick: () => door() }, t("I already have an account")));
  gate(`${x.owner_name || x.owner} asks for your help`, [what, body], { wide: true, text: t(`You work with an account of your own (${x.email}). Nobody has to share a password.`) });
}

/** Does the address in the browser belong to one of these pages? Then show it. */
export function special() {
  const r = /^#\/reset\/([A-Za-z0-9]{48})$/.exec(location.hash), i = invited();
  if (r) { reset(r[1]); return true; }
  if (i && !(state.me?.user.must_change && !state.me.acting_for)) { invite(i); return true; }
  return false;
}
