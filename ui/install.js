// The first visit: choose a look, create the administrator, pick what to install, then watch it happen.
import { h, t, icon, api, get, post, field, values, btn, toast, act } from "./core.js";

const KEY = "sora-installing";
/** True while this browser still shows the progress of the first installation. */
export const installing = () => { try { return !!sessionStorage.getItem(KEY); } catch { return false; } };
const flag = (on) => { try { on ? sessionStorage.setItem(KEY, "1") : sessionStorage.removeItem(KEY); } catch { /* storage is turned off */ } };
const partName = (n) => (n === "mariadb" ? "MariaDB" : n === "phpmyadmin" ? "phpMyAdmin" : n.replace("php-", "PHP "));

function page(root, o, at, body) {
  const steps = ["Language and look", "Administrator", "Server", "Programs", "Installation"];
  root.replaceChildren(h("div", { class: "door setup" },
    h("div", { class: "art" }, o.art(), o.brand(), h("ol", { class: "trail" }, steps.map((s, i) => h("li", { class: i < at ? "done" : i === at ? "now" : null, "aria-current": i === at ? "step" : null }, h("span", { class: "n" }, i < at ? icon("check") : String(i + 1)), t(s))))),
    h("main", { class: "in" }, body)));
  document.title = `${t("Install")} - SORA PANEL`;
}

export async function install(root, o) {
  root.replaceChildren(h("p", { class: "load", style: "padding:3rem" }, t("Looking up the newest versions")));
  const info = await get("/setup").catch((e) => ({ error: e.message }));
  if (info.error) return root.replaceChildren(h("div", { style: "padding:3rem;max-width:40rem" }, h("div", { class: "note bad" }, t(info.error)), btn("Try again", () => install(root, o))));
  if (!info.needed) return o.boot();
  const php = (info.versions?.php || []).filter((v) => !/^(7|8\.[01]$)/.test(v.branch));
  // Many programs are not ready for a PHP branch in its first weeks, so a younger one is offered but not chosen.
  const best = php.find((p) => Number(p.version.split(".")[2]) >= 3) || php[0];
  const v = { username: "admin", components: [...(best ? [`php-${best.branch}`] : []), "mariadb", "phpmyadmin"] };
  let at = 0;

  const show = () => {
    const err = h("p", { class: "form-error", role: "alert" }), next = h("button", { class: "btn main" }, t(at === 3 ? "Install now" : "Continue"));
    const keep = () => { for (const [k, x] of Object.entries(values(form))) if (!k.startsWith("part:") && k !== "again") v[k] = x; };
    const form = h("form", { onsubmit: async (e) => {
      e.preventDefault(); err.textContent = ""; next.disabled = true;
      try { keep(); await STEPS[at].check?.(form); if (at < 3) { at++; return show(); } await start(); } catch (x) { err.textContent = t(x.message); }
      next.disabled = false;
    } }, h("h1", null, t(STEPS[at].title)), h("p", { class: "lead" }, t(STEPS[at].text)), STEPS[at].body(), err, h("div", { class: "row ends" }, at > 0 && btn("Back", () => { keep(); at--; show(); }), next));
    page(root, o, at, form);
    (form.querySelector("input:not([type=radio]):not([type=checkbox])") || next).focus();
  };
  const choice = (name, list) => h("div", { class: "opts", role: "radiogroup" }, list.map(([k, l, extra]) => h("label", { class: "opt" }, h("input", { type: "radio", name: "look-" + name, checked: (Look.get()[name] || "violet") === k, onchange: () => { Look.set({ [name]: k }); if (name === "lang") show(); } }), extra, h("span", null, h("b", null, name === "lang" ? l : t(l))))));
  const part = (id, name, text, right, o = {}) => h("label", { class: "part" }, h("input", { type: o.radio ? "radio" : "checkbox", name: "part:" + (o.radio || id), checked: v.components.includes(id), onchange: (e) => {
    if (o.radio) v.components = v.components.filter((c) => !c.startsWith("php-"));
    v.components = v.components.filter((c) => c !== id); if (e.target.checked) v.components.push(id);
  } }), h("span", null, h("b", null, name), h("small", { class: "muted" }, t(text))), h("span", { class: "muted small nowrap" }, right));

  const STEPS = [
    { title: "Welcome to SORA PANEL", text: "A few questions, then the panel installs what websites need. You can change all of this later.", body: () => [
      h("div", { class: "label" }, t("Language")), choice("lang", [["en", "English"], ["th", "ไทย"]]),
      h("div", { class: "label" }, t("Light or dark")), choice("theme", [["light", "Light", h("span", { class: "half light" })], ["dark", "Dark", h("span", { class: "half dark" })], ["auto", "Same as this device", h("span", { class: "half auto" })]]),
      h("div", { class: "label" }, t("Colour")), choice("accent", Object.entries(Look.accents).map(([k, c]) => [k, k[0].toUpperCase() + k.slice(1), h("span", { class: "dot", style: `background:${c}` })])),
    ] },
    { title: "Create the administrator", text: "This account has full control over the server. Write the password down.", body: () => [
      info.code && field({ name: "code", label: "Setup code", required: true, value: v.code, hint: info.linux ? "Because you are not on the server itself, enter the code that the installer showed. It is also in the file /var/lib/sorapanel/setup-code.txt." : "Because you are not on the server itself, enter the code from the file data\\setup-code.txt on the server." }),
      field({ name: "username", label: "Username", value: v.username, required: true, autocomplete: "username", hint: "3 to 16 lowercase letters or digits. It cannot be changed later." }),
      field({ name: "password", label: "Password", type: "password", value: v.password, required: true, hint: "At least 10 characters." }),
      field({ name: "again", label: "Password again", type: "password", generate: false, value: v.password, required: true }),
      h("div", { class: "two" }, field({ name: "name", label: "Full name", value: v.name }), field({ name: "email", label: "Email", type: "email", value: v.email })),
    ], check: (f) => {
      if (!/^[a-z][a-z0-9]{2,15}$/.test(v.username.trim())) throw new Error("The username needs 3 to 16 lowercase letters or digits and starts with a letter");
      if (v.password.length < 10) throw new Error("The password needs at least 10 characters");
      if (f.querySelector("[name=again]").value !== v.password) throw new Error("The two passwords are not the same");
    } },
    { title: "Your server", text: "Both can stay empty for now.", body: () => [
      field({ name: "panel_name", label: "Panel name", value: v.panel_name, placeholder: "SORA PANEL", hint: "Shown at the top of the menu and on the sign in page." }),
      field({ name: "hostname", label: "Server host name", value: v.hostname, placeholder: "server.example.com", hint: "A name that points to this server on the internet." }),
    ] },
    { title: "What should be installed?", text: info.linux ? "PHP and MariaDB are packages of the system, so they are updated together with it." : "The programs come from php.net, mariadb.org and phpmyadmin.net and are checked against their published checksums.", body: () => [
      info.runtime === false && h("div", { class: "note warn" }, t("This server lacks the Microsoft Visual C++ Redistributable (x64). PHP and MariaDB cannot start without it."), " ", h("a", { href: "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist", target: "_blank", rel: "noopener noreferrer" }, t("Download it from Microsoft"))),
      info.versions?.error && h("div", { class: "note warn" }, t(info.versions.error)),
      php.length > 0 && [h("div", { class: "label" }, "PHP"), h("div", { class: "parts" }, php.map((p) => part(`php-${p.branch}`, `PHP ${p.branch}`, p === best ? "Recommended for new websites" : php.indexOf(p) < php.indexOf(best) ? "Very new, some programs may not work yet" : "For older websites", info.have.php.includes(p.branch) ? t("Already there") : [p.version, p.size].filter(Boolean).join(", "), { radio: "php" })))],
      h("div", { class: "label" }, t("Databases")), h("div", { class: "parts" }, part("mariadb", info.linux ? "MariaDB" : "MariaDB 11.8", "Database server, works like MySQL", info.have.mariadb ? t("Already there") : ""), part("phpmyadmin", "phpMyAdmin", "Look into databases in the browser", info.have.phpmyadmin ? t("Already there") : "")),
    ], check: () => { if (v.components.includes("phpmyadmin") && !v.components.some((c) => c.startsWith("php-"))) throw new Error("phpMyAdmin needs a PHP version"); } },
  ];
  const start = async () => {
    const r = await api("POST", "/setup", { username: v.username.trim(), password: v.password, email: v.email, name: v.name, hostname: v.hostname?.trim(), panel_name: v.panel_name?.trim(), code: v.code, prefs: Look.get(), components: v.components.sort((a, b) => b.startsWith("php-") - a.startsWith("php-")) });
    flag(true);
    v.password = "";
    progress(root, o);
    return r;
  };
  show();
}

/** Every program with its own bar, until all of them are finished. */
export async function progress(root, o) {
  const list = h("ul", { class: "jobs" }), bar = h("i"), title = h("h1", null, t("Installing")), lead = h("p", { class: "lead" }, t("This takes a few minutes. You can leave this page open and watch.")), total = h("b", { class: "num pct" }, "0%"), end = h("div", { class: "row ends" });
  page(root, o, 4, h("div", { class: "form" }, title, lead, h("div", { class: "whole", role: "progressbar", "aria-label": t("Installation"), "aria-valuemin": 0, "aria-valuemax": 100 }, h("div", { class: "bar" }, bar), total), list, end));
  const row = (cls, name, text, pct) => h("li", { class: cls }, h("span", { class: "mark" }, cls === "done" ? icon("check") : cls === "failed" ? "!" : h("span", { class: "spin" })), h("div", null, h("b", null, name), h("div", { class: "small muted" }, t(text)), cls === "running" && h("div", { class: "bar" }, h("i", { style: `width:${pct}%` }))));
  const leave = async () => { flag(false); location.hash = "#/"; await o.boot(); };
  let lost = 0;
  const look = async () => {
    if (!root.contains(list)) return;
    let jobs;
    try { jobs = Object.entries(await get("/setup/jobs")); lost = 0; } catch (e) { if (++lost > 5) { toast(e.message, true); return leave(); } return setTimeout(look, 2000); }
    jobs.sort(([a], [b]) => b.startsWith("php-") - a.startsWith("php-") || a.localeCompare(b));
    const pct = jobs.length ? Math.round(jobs.reduce((s, [, j]) => s + (j.state === "running" ? j.pct : 100), 0) / jobs.length) : 100;
    const busy = jobs.some(([, j]) => j.state === "running"), bad = jobs.filter(([, j]) => j.state === "failed");
    bar.style.width = pct + "%"; total.textContent = pct + "%"; list.previousSibling.setAttribute("aria-valuenow", pct);
    list.replaceChildren(row("done", t("Administrator account"), "Ready"), ...jobs.map(([n, j]) => row(j.state, partName(n), j.msg, j.pct)));
    document.title = `${busy ? pct + "% " : ""}${t("Install")} - SORA PANEL`;
    if (busy) return setTimeout(look, 1000);
    title.textContent = t(bad.length ? "Installed, with problems" : "SORA PANEL is ready");
    lead.textContent = t(bad.length ? "You can try these programs again later under Software." : "Everything is installed. Add your first website now.");
    end.replaceChildren(...[...bad.map(([n]) => btn(`Try ${partName(n)} again`, async () => { if (await act(() => post("/components", { name: n }))) { title.textContent = t("Installing"); end.replaceChildren(); look(); } })), btn("Open the panel", leave, { class: "main" })]);
  };
  look();
}
