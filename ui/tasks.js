// Scheduled tasks: the list, and one page to make or change a task.
import { state, h, t, icon, get, post, put, del, when, toast, act, btn, tag, dialog, confirmDo, head, panel, staff, page, every, go, refresh, field, values, popup } from "./core.js";
import { ownerField } from "./pages.js";

/** [id, title, icon, what it does] */
const KINDS = [
  ["php", "PHP script", "code", "Runs a .php file of your account"],
  ["url", "Open a page", "globe", "Calls an address of your website"],
  ["backup", "Backup", "box", "Saves files and databases"],
  ["command", "Command", "app", "Starts a program in your account"],
];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"], SHORT = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const STATE = { ok: ["Succeeded", "good"], failed: ["Failed", "bad"], running: ["Running", ""], interrupted: ["Interrupted", "warn"] };
const two = (n) => String(n).padStart(2, "0"), num = (s) => /^\d+$/.test(s);

/** A cron expression as the choices of the form, "own" when it says more than those can. */
export function read(expr) {
  const f = String(expr || "").trim().split(/\s+/), [m, hh, d, mo, w] = f, v = { every: "own", step: 15, minute: 0, at: "03:00", days: [1], day: 1, expr };
  if (f.length !== 5 || mo !== "*") return v;
  if (/^\*(\/\d+)?$/.test(m) && hh === "*" && d === "*" && w === "*") return { ...v, every: "minutes", step: Number(m.split("/")[1] || 1) };
  if (!num(m)) return v;
  if (hh === "*" && d === "*" && w === "*") return { ...v, every: "hour", minute: Number(m) };
  if (!num(hh)) return v;
  const at = `${two(hh)}:${two(m)}`;
  if (d === "*" && w === "*") return { ...v, every: "day", at };
  if (d === "*" && /^\d(,\d)*$/.test(w)) return { ...v, every: "week", at, days: [...new Set(w.split(",").map((x) => Number(x) % 7))] };
  if (num(d) && w === "*") return { ...v, every: "month", at, day: Number(d) };
  return v;
}
export function write(v) {
  const [hh, mm] = (v.at || "03:00").split(":").map(Number);
  return { minutes: `${v.step > 1 ? `*/${v.step}` : "*"} * * * *`, hour: `${v.minute} * * * *`, day: `${mm} ${hh} * * *`, week: `${mm} ${hh} * * ${[...v.days].sort().join(",")}`, month: `${mm} ${hh} ${v.day} * *`, own: String(v.expr || "").trim() }[v.every];
}
/** A schedule as a sentence. */
export function words(expr) {
  const v = read(expr);
  if (v.every === "own") return null;
  if (v.every === "week") return v.days.length === 7 ? t(`Every day at ${v.at}`) : `${[...v.days].sort().map((d) => t(v.days.length > 1 ? SHORT[d] : DAYS[d])).join(", ")} ${t(`at ${v.at}`)}`;
  return t({ minutes: v.step === 1 ? "Every minute" : `Every ${v.step} minutes`, hour: `Every hour at minute ${v.minute}`, day: `Every day at ${v.at}`, month: `Day ${v.day} of every month at ${v.at}` }[v.every]);
}
const glyph = (kind) => h("span", { class: "lface" }, icon(KINDS.find((k) => k[0] === kind)?.[2] || "clock"));
const output = (j) => dialog({ title: `Output of ${j.name}`, text: when(j.last_run), wide: "wide", body: h("pre", { class: "log", style: "max-height:55vh" }, j.last_output || t("No output")) });
const run = (j) => act(() => post(`/cron/${j.id}/run`), "Task started", refresh);
const drop = async (j, after) => { if (await confirmDo(`Delete ${j.name}?`, "The task will not run again.", "Delete task", () => del(`/cron/${j.id}`), "Task deleted")) after(); };
const toggle = (j) => h("input", { type: "checkbox", class: "sw", role: "switch", checked: !!j.enabled, "aria-label": t(`${j.name} is on`), onchange: (e) => act(() => put(`/cron/${j.id}`, { enabled: e.target.checked }), e.target.checked ? "Task turned on" : "Task turned off", refresh) });

page("tasks", async (sub) => {
  if (sub) return edit(sub === "new" ? null : Number(sub));
  const rows = await get("/cron");
  if (rows.some((r) => r.last_status === "running")) every(2500, refresh);
  const add = () => btn("Add task", () => go("tasks/new"), { class: "main", icon: "plus" });
  const row = (j) => h("article", { class: "lrow task" + (j.enabled ? "" : " dim"), onclick: (e) => e.target.closest("a,button,input") || go(`tasks/${j.id}`) },
    glyph(j.kind),
    h("div", { class: "lmain" }, h("a", { class: "name", href: `#/tasks/${j.id}` }, j.name), h("div", { class: "small muted oneline" }, [staff() && j.owner, t(KINDS.find((k) => k[0] === j.kind)?.[1] || j.kind), j.command].filter(Boolean).join(" · "))),
    h("div", { class: "lmid" }, h("span", null, words(j.schedule) || h("code", null, j.schedule)), h("div", { class: "small muted" }, j.enabled ? (j.next ? t(`Next: ${when(j.next)}`) : t("Never due")) : t("Turned off"))),
    h("div", { class: "lstate" }, j.last_status ? h("button", { type: "button", class: "plainbtn", title: t("Show the output"), onclick: () => output(j) }, tag(...(STATE[j.last_status] || STATE.failed)), h("span", { class: "small muted" }, when(j.last_run))) : h("span", { class: "small muted" }, t("Has not run yet"))),
    h("div", { class: "lacts" }, toggle(j), btn(`Run ${j.name} now`, () => run(j), { icon: "play", iconOnly: true, class: "quiet", disabled: j.last_status === "running" }),
      btn(`More for ${j.name}`, (e) => popup(e, [["Edit", "edit", () => go(`tasks/${j.id}`)], j.last_status && ["Show the output", "lines", () => output(j)], 0, ["Delete task", "trash", () => drop(j, refresh), { danger: true }]]), { icon: "dots", iconOnly: true, class: "quiet" })));
  return [head("Scheduled tasks", "Scripts, pages and backups that run by themselves.", rows.length > 0 && add()),
    rows.length ? h("div", { class: "llist" }, rows.map(row))
      : h("div", { class: "lempty" }, h("span", { class: "lface big" }, icon("clock")), h("h2", null, t("No tasks yet")), h("p", { class: "muted" }, t("Let the server do things at fixed times, such as a nightly backup or a script every five minutes.")), add())];
});

async function edit(id) {
  const j = id ? (await get("/cron")).find((x) => x.id === id) : null;
  if (id && !j) return [h("a", { class: "back", href: "#/tasks" }, icon("back"), t("Scheduled tasks")), head("This task does not exist")];
  const owner = j ? [] : await ownerField(), kinds = KINDS.filter(([k]) => k !== "command" || state.me.apps_allowed || j?.kind === "command");
  const s = read(j?.schedule || "0 3 * * *");
  let kind = j?.kind || "php", ask = 0;
  const cards = h("div", { class: "kinds four", role: "radiogroup", "aria-label": t("What to do") });
  const what = h("div", { class: "fstack" }), times = h("div", { class: "fstack" }), next = h("div"), err = h("p", { class: "form-error", role: "alert" });
  const keep = { php: "", url: "", command: "", [kind]: j?.command || "" };
  const drawKind = () => {
    cards.replaceChildren(...kinds.map(([k, l, ic, text]) => h("button", { type: "button", class: "kind", role: "radio", "aria-checked": String(k === kind), onclick: () => { const c = form.elements.command; if (c) keep[kind] = c.value; kind = k; drawKind(); } }, h("span", { class: "ki" }, icon(ic)), h("b", null, t(l)), h("span", { class: "small muted" }, t(text)))));
    what.replaceChildren(...[
      kind === "php" && field({ name: "command", label: "Script", value: keep.php, required: true, placeholder: "domains/example.com/public_html/cron.php", hint: "The file with its folder. Words after it are handed to the script." }),
      kind === "php" && field({ name: "php_version", label: "PHP version", type: "select", value: j?.php_version || "", options: [["", `Newest installed${state.me.php[0] ? ` (${state.me.php[0]})` : ""}`], ...state.me.php.map((v) => [v, `PHP ${v}`])] }),
      kind === "url" && field({ name: "command", label: "Address", value: keep.url, required: true, placeholder: "https://example.com/cron.php", hint: "A page of one of your own websites." }),
      kind === "command" && field({ name: "command", label: "Command", value: keep.command, required: true, placeholder: "node apps/my-app/report.js", hint: "Starts in the main folder of the account. There is no shell, so && and pipes do not work." }),
      kind === "backup" && h("p", { class: "muted", style: "margin:0" }, t("A complete backup of all files and databases appears on the Backups page.")),
    ].filter(Boolean));
  };
  const EVERY = [["minutes", "Minutes"], ["hour", "Hourly"], ["day", "Daily"], ["week", "Weekly"], ["month", "Monthly"], ["own", "Custom"]];
  const drawTimes = () => {
    const set = (k, f = (x) => x) => (e) => { s[k] = f(e.target.value); show(); };
    const on = (f, k, g) => { const el = field(f); el.querySelector("input,select").addEventListener("input", set(k, g)); return el; };
    const time = () => on({ name: "", label: "Time", type: "time", value: s.at, required: true }, "at");
    times.replaceChildren(...[
      h("div", { class: "seg wrap", role: "group", "aria-label": t("How often") }, EVERY.map(([k, l]) => h("button", { type: "button", "aria-pressed": String(s.every === k), onclick: () => { if (k === "own") s.expr = write(s) || "0 3 * * *"; s.every = k; drawTimes(); } }, t(l)))),
      s.every === "minutes" && on({ name: "", label: "Every", type: "select", value: s.step, options: [...new Set([1, 5, 10, 15, 20, 30, s.step])].sort((a, b) => a - b).map((n) => [n, n === 1 ? "Every minute" : `Every ${n} minutes`]) }, "step", Number),
      s.every === "hour" && on({ name: "", label: "Minute of the hour", type: "number", min: 0, max: 59, value: s.minute, required: true }, "minute", Number),
      s.every === "week" && h("div", { class: "field" }, h("label", null, t("Days")), h("div", { class: "toggles" }, [1, 2, 3, 4, 5, 6, 0].map((d) => h("button", { type: "button", class: "toggle", "aria-pressed": String(s.days.includes(d)), "aria-label": t(DAYS[d]), onclick: (e) => { s.days = s.days.includes(d) ? (s.days.length > 1 ? s.days.filter((x) => x !== d) : s.days) : [...s.days, d]; e.currentTarget.setAttribute("aria-pressed", String(s.days.includes(d))); show(); } }, t(SHORT[d]))))),
      s.every === "month" && on({ name: "", label: "Day of the month", type: "number", min: 1, max: 31, value: s.day, required: true, hint: s.day > 28 ? "Shorter months are left out." : null }, "day", Number),
      ["day", "week", "month"].includes(s.every) && time(),
      s.every === "own" && on({ name: "", label: "Cron expression", value: s.expr, required: true, hint: "Minute, hour, day, month, weekday. For example 30 4 * * 1-5 for every weekday at 04:30." }, "expr"),
    ].filter(Boolean));
    show();
  };
  const show = async () => {
    const turn = ++ask, expr = write(s);
    try {
      const x = await get(`/cron/times?schedule=${encodeURIComponent(expr)}`);
      if (turn !== ask) return;
      next.replaceChildren(h("p", { class: "bigline" }, words(expr) || h("code", null, expr)),
        x.next.length ? h("ol", { class: "due" }, x.next.map((n) => h("li", null, icon("clock"), when(n)))) : h("p", { class: "muted" }, t("This schedule is never due.")),
        h("p", { class: "small muted", style: "margin:0.8rem 0 0" }, t(`Times above are in your time zone. The schedule follows the clock of the server, where it is ${x.clock} now (UTC${x.zone}).`)));
    } catch (e) { if (turn === ask) next.replaceChildren(h("p", { class: "muted", style: "margin:0" }, t(e.message))); }
  };
  const form = h("form", { class: "pile", onsubmit: async (e) => {
    e.preventDefault();
    const b = form.querySelector("[type=submit]"), v = values(form);
    b.disabled = true; err.textContent = "";
    try { const body = { ...v, kind, schedule: write(s) }; await (j ? put(`/cron/${j.id}`, body) : post("/cron", body)); toast("Task saved"); go("tasks"); } catch (x) { err.textContent = t(x.message); b.disabled = false; }
  } },
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("Task"))), h("div", { class: "body stack" }, owner.map(field), field({ name: "name", label: "Name", value: j?.name, required: true, placeholder: "Nightly report" }), what)),
    h("section", { class: "panel" }, h("header", null, h("h2", null, t("When"))), h("div", { class: "body" }, times, err),
      h("footer", null, h("a", { class: "btn", href: "#/tasks" }, t("Cancel")), h("button", { class: "btn main", type: "submit" }, t(j ? "Save" : "Add task")))));
  drawKind(); drawTimes();
  return [h("a", { class: "back", href: "#/tasks" }, icon("back"), t("Scheduled tasks")),
    head(j ? j.name : "Add task", j ? null : "Choose what to do and when. The server takes care of the rest.", j && btn("Run now", () => act(() => post(`/cron/${j.id}/run`), "Task started", () => go("tasks")), { icon: "play" })),
    cards, h("div", { class: "addgrid" }, form, h("div", { class: "pile" }, panel("Next runs", next),
      j?.last_status && panel("Last run", [h("div", { class: "row", style: "margin-bottom:0.8rem" }, tag(...(STATE[j.last_status] || STATE.failed)), h("span", { class: "small muted" }, when(j.last_run))), h("pre", { class: "log", style: "max-height:16rem" }, j.last_output || t("No output"))]),
      j && panel("Delete task", [h("p", { class: "muted", style: "margin-bottom:1rem" }, t("The task will not run again.")), btn("Delete task", () => drop(j, () => go("tasks")), { class: "danger", icon: "trash" })])))];
}
