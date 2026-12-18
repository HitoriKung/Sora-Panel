// The code editor: files of an account on the left, open files as tabs, everything one key away.
import { h, t, icon, get, size, when, toast, act, btn, dialog, confirmDo, page, go, moveTo, beforeLeaving, popup, solo, state } from "./core.js";
import { editor } from "./editor.js";
import { tree, work, query, fileUrl, fileIcon, typeOf, join, folderOf, nameOf } from "./files.js";

const LANGUAGE = { html: "HTML", js: "JavaScript", css: "CSS", php: "PHP", json: "JSON", sql: "SQL", ini: "INI", yaml: "YAML", md: "Markdown", py: "Python", sh: "Shell" };
const language = (name, kind) => (/\.(php|phtml)$/i.test(name) ? "PHP" : /\.tsx?$/i.test(name) ? "TypeScript" : /\.vue$/i.test(name) ? "Vue" : LANGUAGE[kind] || t("Plain text"));
const KEYS = [["Ctrl S", "Save"], ["Ctrl P", "Open a file by name"], ["Ctrl Shift F", "Search in all files"], ["Ctrl F", "Find"], ["Ctrl H", "Find and replace"], ["Ctrl G", "Go to a line"], ["Ctrl /", "Turn lines into a comment and back"], ["Alt ↑ ↓", "Move lines"], ["Shift Alt ↑ ↓", "Copy lines"], ["Ctrl L", "Choose the whole line"], ["Ctrl Shift K", "Delete lines"], ["Ctrl B", "Show or hide the files"], ["Alt W", "Close the tab"]];
// Stays when the page is drawn again, for example in another language, so nothing typed is lost.
let live = null;
// In a tab of its own the editor has the whole window. What another tab had open stays there.
const alone = (() => { try { const mine = !!window.opener && location.hash.startsWith("#/edit"); if (mine && !sessionStorage.getItem("sora-own-tab")) { Object.keys(sessionStorage).filter((k) => k.startsWith("sora-code-")).forEach((k) => sessionStorage.removeItem(k)); sessionStorage.setItem("sora-own-tab", "1"); } return mine; } catch { return false; } })();

page("edit", async (u, first = "", at) => {
  const uid = Number(u) || state.me.user.id, key = `sora-code-${state.me.user.id}-${uid}`, W = work(uid);
  let kept = {};
  try { kept = JSON.parse(sessionStorage.getItem(key)) || {}; } catch { /* nothing kept */ }
  const me = live?.uid === uid ? live : (live = { uid, tabs: [], now: null, open: new Set([""]), side: kept.side ?? innerWidth > 800, panel: "files", font: kept.font || 0.89 });
  const tabs = h("div", { class: "ide-tabs", role: "tablist", "aria-label": t("Open files") }), where = h("div", { class: "ide-path" }), body = h("div", { class: "ide-body" }), stat = h("div", { class: "ide-stat" }), side = h("div", { class: "ide-panel" });
  const dirty = (x) => x.ed && x.ed.value !== x.saved, remember = () => { try { sessionStorage.setItem(key, JSON.stringify({ tabs: me.tabs.map((x) => x.path), side: me.side, font: me.font })); } catch { /* storage is turned off */ } };

  // ---- Open files ----
  async function load(x) {
    const name = nameOf(x.path);
    if (typeOf({ name }) === "image") { x.el = h("div", { class: "ide-see" }, h("img", { src: fileUrl(uid, x.path, true), alt: name })); return; }
    const r = await get(`/files/read?${query(uid, x.path)}`);
    x.eol = r.text.includes("\r\n") ? "\r\n" : "\n"; // the text area only knows \n; the file keeps its own line ends
    x.saved = r.text.replaceAll("\r\n", "\n");
    x.time = r.time;
    x.ed = editor({ name, text: x.saved, onchange: () => x.changed?.(), onsave: () => x.save?.(), onmove: (p) => x.moved?.(p) });
    x.el = x.ed.el;
  }
  /** Show a file, opening it first when needed. */
  async function open(path, line, length) {
    let x = me.tabs.find((y) => y.path === path);
    if (!x) {
      x = { path };
      try { await load(x); } catch (e) {
        if (me.tabs.length) return toast(e.message, true);
        body.replaceChildren(h("div", { class: "empty" }, h("b", null, t("This file cannot be shown here")), t(e.message), h("div", null, h("a", { class: "btn", href: fileUrl(uid, path), download: nameOf(path) }, icon("down"), t("Download")))));
        return;
      }
      const twice = me.tabs.find((y) => y.path === path);
      if (twice) x = twice; else me.tabs.splice(me.now ? me.tabs.indexOf(me.now) + 1 : me.tabs.length, 0, x);
    }
    show(x);
    if (line && x.ed) x.ed.goto(line, 1, length);
    if (innerWidth <= 800 && me.side) flip(false);
  }
  function show(x) {
    if (me.now?.ed && me.now !== x) { me.now.top = me.now.el.scrollTop; me.now.left = me.now.el.scrollLeft; me.now.ed.find(null); me.now.ed.quiet(); }
    const again = me.now === x && x?.el.isConnected;
    me.now = x;
    if (!x) { body.replaceChildren(empty()); where.replaceChildren(); stat.replaceChildren(); drawTabs(); remember(); document.title = t("Editor"); return; }
    x.changed = () => { drawTabs(); status(); };
    x.save = () => save(x);
    x.moved = (p) => { x.at = p; status(); };
    if (!again) { body.replaceChildren(x.el); if (x.ed) { x.el.scrollTop = x.top || 0; x.el.scrollLeft = x.left || 0; } }
    finder.hidden = true;
    const parts = x.path.split("/");
    where.replaceChildren(h("div", { class: "ide-crumbs" }, parts.flatMap((p, i) => [i ? icon("right") : "", h("span", null, i === parts.length - 1 ? fileIcon({ name: p }) : "", p)])), x.ed && h("div", { class: "row" }, btn("Find", () => search(false), { class: "quiet", icon: "search", iconOnly: true }), btn("Shortcuts", help, { class: "quiet", icon: "list", iconOnly: true }), btn("Save", () => save(x), { class: "main small", icon: "save" })) || "");
    moveTo(`#/edit/${uid}/${encodeURIComponent(x.path)}`, true);
    document.title = nameOf(x.path);
    T.show(x.path, true);
    drawTabs(); status(); remember();
    if (x.ed && matchMedia("(pointer: fine)").matches) setTimeout(() => me.now === x && !document.querySelector("dialog[open]") && x.ed.focus());
  }
  function drawTabs() {
    const twin = (x) => me.tabs.some((y) => y !== x && nameOf(y.path) === nameOf(x.path));
    tabs.replaceChildren(...me.tabs.map((x) => {
      const n = nameOf(x.path), on = x === me.now, d = dirty(x);
      return h("div", { class: "ide-tab" + (on ? " on" : "") + (d ? " dirty" : ""), draggable: "true", title: x.path, onauxclick: (e) => e.button === 1 && close(x), onmousedown: (e) => e.button === 1 && e.preventDefault(),
        oncontextmenu: (e) => { e.preventDefault(); popup(e, [["Close", "x", () => close(x), { key: "Alt W" }], ["Close the others", "x", async () => { for (const y of [...me.tabs]) if (y !== x && !(await close(y))) return; }], ["Close all saved", "x", () => { me.tabs = me.tabs.filter(dirty); show(me.tabs.includes(me.now) ? me.now : me.tabs[0]); }], 0, ["Copy path", "link", () => act(() => navigator.clipboard.writeText(x.path), "Copied")], ["Download", "down", () => h("a", { href: fileUrl(uid, x.path), download: n }).click()]]); },
        ondragstart: (e) => { me.drag = x; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", x.path); }, ondragover: (e) => me.drag && e.preventDefault(),
        ondrop: (e) => { if (!me.drag || me.drag === x) return; e.preventDefault(); const to = me.tabs.indexOf(x); me.tabs.splice(me.tabs.indexOf(me.drag), 1); me.tabs.splice(to, 0, me.drag); me.drag = null; drawTabs(); remember(); } },
        h("button", { type: "button", role: "tab", "aria-selected": String(on), onclick: () => show(x) }, fileIcon({ name: n }), h("span", null, n, twin(x) && h("small", null, nameOf(folderOf(x.path)) || "/")), d && h("span", { class: "sr" }, t("Unsaved changes"))),
        h("button", { type: "button", class: "shut", "aria-label": t(`Close ${n}`), onclick: () => close(x) }, icon("x")));
    }));
    tabs.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  async function close(x) {
    if (dirty(x) && !(await dialog({ title: "Close without saving?", text: `Your changes to ${nameOf(x.path)} will be lost.`, label: "Close", danger: true, cancel: "Keep editing", submit: () => true }))) return false;
    const i = me.tabs.indexOf(x);
    if (i < 0) return true;
    me.tabs.splice(i, 1);
    if (me.now === x) { x.ed?.quiet(); me.now = null; show(me.tabs[Math.min(i, me.tabs.length - 1)]); } else { drawTabs(); remember(); }
    return true;
  }
  const save = (x) => act(async () => {
    if (!x?.ed) return;
    const now = x.ed.value, text = x.eol === "\n" ? now : now.replaceAll("\n", x.eol);
    let r = await W.P("save", { path: x.path, text, time: x.time });
    if (r.conflict) {
      if (!(await dialog({ title: "This file was changed somewhere else", text: "Another person or program saved it after you opened it. Saving now replaces that version with yours.", label: "Save mine", danger: true, submit: () => true }))) return;
      r = await W.P("save", { path: x.path, text });
    }
    x.saved = now; x.time = r.time;
    drawTabs(); status("Saved");
  });

  // ---- Status bar ----
  let said;
  function status(note) {
    const x = me.now;
    if (!x) return;
    const p = x.at || { line: 1, col: 1, chosen: 0, lines: 1 };
    clearTimeout(said);
    if (note) said = setTimeout(() => status(), 2500);
    stat.replaceChildren(h("span", { role: "status", class: "stay" }, note ? [icon("check"), t(note)] : x.ed && dirty(x) ? t("Unsaved changes") : ""), h("span", { class: "gap" }),
      ...(x.ed ? [h("button", { type: "button", onclick: line }, t(`Line ${p.line}, column ${p.col}`) + (p.chosen ? ` (${t(p.lines > 1 ? `${p.lines} lines, ${p.chosen} characters selected` : `${p.chosen} selected`)})` : "")),
        h("span", { class: "wideonly" }, x.ed.unit === "\t" ? t("Tabs") : t(`${x.ed.unit.length} spaces`)), h("span", { class: "wideonly" }, "UTF-8"), h("span", { class: "wideonly" }, x.eol === "\n" ? "LF" : "CRLF"), h("span", null, language(nameOf(x.path), x.ed.kind)),
        h("span", { class: "zoom" }, h("button", { type: "button", "aria-label": t("Smaller text"), onclick: () => zoom(-1) }, "A−"), h("button", { type: "button", "aria-label": t("Larger text"), onclick: () => zoom(1) }, "A+"))] : []));
  }
  const zoom = (n) => { me.font = Math.max(0.7, Math.min(1.5, me.font + n * 0.07)); ide.style.setProperty("--ed-size", me.font + "rem"); remember(); };
  const line = async () => { const x = me.now; if (!x?.ed) return; let n; await dialog({ title: "Go to a line", label: "Go there", fields: [{ name: "n", label: "Line number", type: "number", min: 1, value: x.at?.line || 1, required: true }], submit: (v) => { n = v.n; } }); if (n) x.ed.goto(n); };
  const help = () => dialog({ title: "Shortcuts", body: h("dl", { class: "keys" }, KEYS.map(([k, l]) => [h("dt", null, k.split(" ").map((c) => h("kbd", null, c))), h("dd", null, t(l))])) });
  const empty = () => h("div", { class: "ide-none" }, icon("code"), h("b", null, t("No file is open")), h("dl", { class: "keys" }, KEYS.slice(1, 3).map(([k, l]) => [h("dt", null, k.split(" ").map((c) => h("kbd", null, c))), h("dd", null, t(l))])));

  // ---- Find and replace ----
  const q = h("input", { type: "text", "aria-label": t("Find"), placeholder: t("Find"), spellcheck: "false", oninput: () => hunt(), onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); me.now?.ed.step(e.shiftKey ? -1 : 1); } } });
  const w = h("input", { type: "text", "aria-label": t("Replace with"), placeholder: t("Replace with"), spellcheck: "false", onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); me.now?.ed.replace(w.value); } } });
  const how = {}, tally = h("span", { class: "tally small", role: "status" }), opt = (k, sign, label) => h("button", { type: "button", "aria-pressed": "false", title: t(label), "aria-label": t(label), onclick: (e) => { how[k] = !how[k]; e.currentTarget.setAttribute("aria-pressed", String(how[k])); hunt(); } }, sign);
  const hunt = () => me.now?.ed?.find({ q: q.value, ...how, say: (n, all, wrong) => { tally.textContent = wrong ? t("Not a valid pattern") : !q.value ? "" : all ? t(`${n} of ${all}`) : t("Not found"); tally.classList.toggle("wrong", !!q.value && !all); } });
  const second = h("div", { class: "fr2", hidden: true }, w, btn("Replace", () => { me.now?.ed.replace(w.value); }, { class: "small" }), btn("All", () => { const n = me.now?.ed.replace(w.value, true); toast(n === 1 ? "1 place was changed" : `${n || 0} places were changed`); }, { class: "small" }));
  const finder = h("div", { class: "finder", role: "search", hidden: true, onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); done(); } } },
    h("div", { class: "fr1" }, h("div", { class: "finq" }, q, opt("case", "Aa", "Match upper and lower case"), opt("word", "ab|", "Whole words only"), opt("regex", ".*", "Use a regular expression")), tally, btn("Previous", () => me.now?.ed.step(-1), { class: "quiet", icon: "upward", iconOnly: true }), btn("Next", () => me.now?.ed.step(1), { class: "quiet", icon: "downward", iconOnly: true }), btn("Close", () => done(), { class: "quiet", icon: "x", iconOnly: true })), second);
  const done = () => { finder.hidden = true; me.now?.ed?.find(null); me.now?.ed?.focus(); };
  function search(replace) { const x = me.now; if (!x?.ed) return; const s = x.ed.chosen; finder.hidden = false; second.hidden = !replace; if (s && !s.includes("\n")) q.value = s; q.focus(); q.select(); hunt(); }

  // ---- Left side ----
  const after = async (...dirs) => T.renew(dirs);
  /** Open files follow when their file or folder gets another place. */
  const follow = (from, to) => { for (const x of me.tabs) if (x.path === from || x.path.startsWith(from + "/")) x.path = to + x.path.slice(from.length); if (me.now) show(me.now); };
  const make = async (dir, p) => { const n = await W.make(p, dir); if (!n) return; me.open.add(p); await after(p); if (!dir) open(join(p, n)); };
  const rename = async (p) => { const n = await W.rename(p); if (n) { follow(p, join(folderOf(p), n)); await after(folderOf(p)); } };
  const menu = (e, i) => popup(e, [...(i.dir ? [["New file", "fileplus", () => make(false, i.path)], ["New folder", "folderplus", () => make(true, i.path)], 0] : [["Open", "file", () => open(i.path)], ["Download", "down", () => h("a", { href: fileUrl(uid, i.path), download: i.name }).click()], ["Duplicate", "copy", () => act(async () => { await W.P("copy", { path: folderOf(i.path), names: [i.name], to: folderOf(i.path), clash: "keep" }); await after(folderOf(i.path)); })], 0]),
    i.path && ["Rename", "edit", () => rename(i.path)], i.path && ["Copy path", "link", () => act(() => navigator.clipboard.writeText(i.path), "Copied")], ["Show in the file manager", "folder", () => go(`files/${uid}/${encodeURIComponent(i.dir ? i.path : folderOf(i.path))}`)], 0,
    i.path && ["Delete", "trash", async () => { const own = me.tabs.filter((x) => x.path === i.path || x.path.startsWith(i.path + "/")); if (own.some(dirty) && !(await confirmDo("Delete it without saving?", "There are unsaved changes in it.", "Delete", () => true, "Deleted"))) return; act(async () => { await W.trash([i.path], () => after(folderOf(i.path))); me.tabs = me.tabs.filter((x) => !own.includes(x)); if (own.includes(me.now)) { me.now = null; show(me.tabs[0]); } else drawTabs(); await after(folderOf(i.path)); }); }, { danger: 1 }]]);
  let moving = null;
  const T = tree({ uid, files: true, open: me.open, onpick: (i) => { if (!i.dir) open(i.path); }, onmenu: menu,
    ondrag: (e, i) => { moving = i.path; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", i.path); },
    ondrop: (e, p) => { const from = moving; moving = null; if (from) act(async () => { if (await W.place([from], p, false)) { follow(from, join(p, nameOf(from))); await after(p, folderOf(from)); } }); else if (e.dataTransfer.files.length) act(async () => { if (await W.send(p, [...e.dataTransfer.files].map((file) => ({ file, to: "" })), () => {})) await after(p); }); } });
  const home = () => (me.now ? folderOf(me.now.path) : folderOf(first));
  const results = h("div", { class: "ide-found" }), ask = h("input", { type: "search", placeholder: t("Words in your files"), "aria-label": t("Search in all files"), spellcheck: "false", onkeydown: (e) => e.key === "Enter" && grep() });
  const scope = h("select", { "aria-label": t("Where to search") });
  async function grep() {
    const want = ask.value.trim();
    if (!want) return results.replaceChildren();
    results.replaceChildren(h("p", { class: "muted small pad" }, t("Searching")));
    const x = await get(`/files/search?${query(uid, scope.value)}&content=1&q=${encodeURIComponent(want)}`).catch((e) => ({ items: [], error: e.message })), by = new Map();
    for (const i of x.items) by.set(i.path, [...(by.get(i.path) || []), i]);
    const mark = (s) => { const i = s.toLowerCase().indexOf(want.toLowerCase()); return i < 0 ? s : [s.slice(0, i), h("mark", null, s.slice(i, i + want.length)), s.slice(i + want.length)]; };
    results.replaceChildren(h("p", { class: "muted small pad" }, t(x.error || (!x.items.length ? "Nothing found" : x.more ? `The first ${x.items.length} results` : `${x.items.length} results in ${by.size} files`))), ...[...by].map(([p, list]) => h("details", { open: true }, h("summary", { title: p }, fileIcon({ name: nameOf(p) }), h("span", null, nameOf(p)), h("small", null, folderOf(p))), list.map((i) => h("button", { type: "button", onclick: async () => { await open(p, i.line); } }, h("span", { class: "num" }, i.line), h("code", null, mark(i.text)))))));
  }
  function left() {
    if (me.panel === "files") side.replaceChildren(h("header", null, h("h2", null, t("Files")), h("div", { class: "row" }, btn("New file", () => make(false, home()), { class: "quiet", icon: "fileplus", iconOnly: true }), btn("New folder", () => make(true, home()), { class: "quiet", icon: "folderplus", iconOnly: true }), btn("Refresh", () => T.renew(), { class: "quiet", icon: "redo", iconOnly: true }))), h("div", { class: "ide-tree" }, T.el));
    else {
      const here = home(), top = /^domains\/[^/]+/.exec(here)?.[0], list = [top && [top, nameOf(top)], here && here !== top && [here, "/" + here], ["", t("All files")]].filter(Boolean), was = scope.value;
      scope.replaceChildren(...list.map(([v, l]) => h("option", { value: v }, l)));
      if (list.some(([v]) => v === was) && results.childElementCount) scope.value = was;
      side.replaceChildren(h("header", null, h("h2", null, t("Search in all files"))), h("div", { class: "ide-ask" }, ask, h("div", { class: "row" }, scope, btn("Search", grep, { class: "main" }))), results);
      setTimeout(() => ask.focus());
    }
    ide.classList.toggle("noside", !me.side);
    rail.querySelectorAll("[data-k]").forEach((b) => b.setAttribute("aria-pressed", String(me.side && b.dataset.k === me.panel)));
  }
  const flip = (on = !me.side, panel = me.panel) => { me.side = on; me.panel = panel; left(); remember(); };
  const pane = (k, ic, label) => h("button", { type: "button", "data-k": k, title: t(label), "aria-label": t(label), onclick: () => flip(!(me.side && me.panel === k), k) }, icon(ic));
  const rail = h("div", { class: "ide-rail" }, pane("files", "copy", "Files"), pane("search", "search", "Search in all files"), h("span", { class: "gap" }), h("button", { type: "button", title: t("Shortcuts"), "aria-label": t("Shortcuts"), onclick: help }, icon("list")), h("button", { type: "button", title: t("Back to the file manager"), "aria-label": t("Back to the file manager"), onclick: async () => { if (alone) { if (!(await leave())) return; window.close(); } go(`files/${uid}/${encodeURIComponent(home())}`); } }, icon("back")));

  // ---- Open by name ----
  function quick() {
    let list = [], at = 0, n = 0, timer;
    const input = h("input", { type: "text", "aria-label": t("Open a file by name"), placeholder: t("Open a file by name"), spellcheck: "false", autocomplete: "off" }), ul = h("ul", { role: "listbox" });
    const draw = () => { ul.replaceChildren(...(list.length ? list.map((p, i) => h("li", { role: "option", "aria-selected": String(i === at), onclick: () => choose(p) }, fileIcon({ name: nameOf(p) }), h("span", { class: "name" }, nameOf(p)), h("span", { class: "muted small" }, folderOf(p)))) : [h("li", { class: "none" }, t("Nothing matches"))])); ul.children[at]?.scrollIntoView({ block: "nearest" }); };
    const choose = (p) => { d.close(); if (p) open(p); };
    const look = () => { const want = input.value.trim(), m = ++n; clearTimeout(timer); at = 0; if (!want) { list = me.tabs.map((x) => x.path); return draw(); } timer = setTimeout(async () => { const x = await get(`/files/search?${query(uid, "")}&q=${encodeURIComponent(want)}`).catch(() => ({ items: [] })); if (m !== n) return; list = x.items.filter((i) => !i.dir).map((i) => i.path).sort((a, b) => nameOf(a).length - nameOf(b).length).slice(0, 40); draw(); }, 150); };
    input.addEventListener("input", look);
    input.addEventListener("keydown", (e) => { if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); if (list.length) { at = (at + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length; draw(); } } if (e.key === "Enter") { e.preventDefault(); choose(list[at]); } });
    const d = h("dialog", { class: "palette", "aria-label": t("Open a file by name"), onclose: () => { d.remove(); me.now?.ed?.focus(); }, onclick: (e) => e.target === d && d.close() }, h("div", { class: "ask" }, icon("search"), input, h("kbd", null, "Esc")), ul);
    document.body.append(d); d.showModal(); input.focus(); look();
  }

  const ide = h("section", { class: "ide", style: `--ed-size:${me.font}rem` }, rail, side, h("div", { class: "ide-main" }, tabs, where, h("div", { class: "ide-hold" }, finder, body), stat));
  const keys = (e) => {
    if (!ide.isConnected) return removeEventListener("keydown", keys, true);
    if (document.querySelector("dialog[open]") || e.isComposing) return;
    const c = e.ctrlKey || e.metaKey, k = e.code;
    const f = c && e.shiftKey && k === "KeyF" ? () => flip(true, "search") : c && !e.shiftKey && !e.altKey ? { KeyS: () => save(me.now), KeyP: quick, KeyF: () => search(false), KeyH: () => search(true), KeyG: line, KeyB: () => flip() }[k] : e.altKey && !c && k === "KeyW" ? () => me.now && close(me.now) : e.key === "F3" ? () => (finder.hidden ? search(false) : me.now?.ed?.step(e.shiftKey ? -1 : 1)) : e.key === "F1" ? help : null;
    if (f) { e.preventDefault(); e.stopPropagation(); f(); }
  };
  addEventListener("keydown", keys, true);
  const warn = (e) => { if (!ide.isConnected) return removeEventListener("beforeunload", warn); if (me.tabs.some(dirty)) e.preventDefault(); };
  addEventListener("beforeunload", warn);
  const leave = async () => {
    const n = me.tabs.filter(dirty);
    const ok = !n.length || (await dialog({ title: "Leave without saving?", text: n.length === 1 ? `Your changes to ${nameOf(n[0].path)} will be lost.` : `Your changes to ${n.length} files will be lost.`, label: "Leave", danger: true, cancel: "Keep editing", submit: () => true }));
    if (ok) { me.now?.ed?.quiet(); live = null; }
    return ok;
  };
  left();
  // Files that were open the last time come back, the wanted one in front.
  if (!me.tabs.length) for (const p of (kept.tabs || []).filter((p) => p !== first).slice(0, 12)) { const x = { path: p }; try { await load(x); me.tabs.push(x); } catch { /* deleted since */ } }
  beforeLeaving(leave);
  setTimeout(async () => { if (alone && ide.isConnected) solo(true); if (first) await open(first, Number(at) || 0); else show(me.tabs[0]); if (!me.now && me.tabs[0] && !body.childElementCount) show(me.tabs[0]); });
  return [h("h1", { class: "sr" }, t("Editor")), ide];
});
