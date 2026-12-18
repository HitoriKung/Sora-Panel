// File manager: folders on the left, files on the right, with the mouse and keys people know from their own computer.
import { state, h, t, icon, get, post, upload, size, count, when, toast, act, btn, dialog, confirmDo, staff, page, moveTo, go, popup, solo, openEditor } from "./core.js";
import { choice } from "./dash.js";

export const join = (a, b) => (a ? `${a}/${b}` : b);
export const folderOf = (p) => p.split("/").slice(0, -1).join("/");
export const nameOf = (p) => p.split("/").pop();
const BIN = ".trash";
const TYPES = [["image", "png jpg jpeg gif webp avif svg ico bmp"], ["code", "php js mjs cjs ts tsx jsx css scss less html htm vue twig py go rs sh bat rb java"], ["data", "json xml yml yaml ini conf env toml sql htaccess csv lock"], ["zip", "zip gz tar rar 7z tgz bz2"], ["film", "mp4 webm mov mkv avi mp3 wav ogg flac m4a"], ["text", "txt md log pdf doc docx xls xlsx ppt pptx rtf"], ["font", "woff woff2 ttf otf eot"]];
const KIND = new Map(TYPES.flatMap(([k, l]) => l.split(" ").map((e) => [e, k])));
const ext = (n) => (n.includes(".") ? n.split(".").pop().toLowerCase() : "");
export const typeOf = (i) => (i.dir ? "dir" : KIND.get(ext(i.name)) || "file");
export const fileIcon = (i) => h("span", { class: "fi fi-" + typeOf(i), "aria-hidden": "true" }, icon({ dir: "folder", code: "code", data: "braces", image: "image", zip: "box", film: "film", text: "lines", font: "lines" }[typeOf(i)] || "file"));
const isText = (i) => ["code", "data", "file", "text"].includes(typeOf(i)) && !/\.(pdf|docx?|xlsx?|pptx?|rtf|exe|bin|db|sqlite3?)$/i.test(i.name) && i.size <= 2 << 20;
export const query = (uid, p) => `user_id=${uid}&path=${encodeURIComponent(p)}`;
export const fileUrl = (uid, p, see) => `/api/files/download?${query(uid, p)}${see ? "&view=1" : ""}`;
const order = (a, b) => b.dir - a.dir || a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });

// ---- Dragging ----
let drag = []; // paths on their way
/** Let files be dropped on an element. */
function target(el, path, drop) {
  el.addEventListener("dragover", (e) => {
    if (!drag.length && !e.dataTransfer.types.includes("Files")) return;
    e.preventDefault(); e.stopPropagation();
    e.dataTransfer.dropEffect = drag.length && !(e.ctrlKey || e.altKey) ? "move" : "copy";
    document.querySelectorAll(".into").forEach((x) => x !== el && x.classList.remove("into"));
    el.classList.add("into");
  });
  el.addEventListener("dragleave", (e) => el.contains(e.relatedTarget) || el.classList.remove("into"));
  el.addEventListener("drop", (e) => { e.preventDefault(); e.stopPropagation(); el.classList.remove("into"); drop(e, path()); });
}
const startDrag = (e, list) => {
  drag = list;
  e.dataTransfer.effectAllowed = "copyMove";
  e.dataTransfer.setData("text/plain", list.join("\n"));
  const g = h("div", { class: "ghost" }, icon(list.length > 1 ? "copy" : "file"), list.length > 1 ? t(`${list.length} items`) : nameOf(list[0]));
  document.body.append(g);
  e.dataTransfer.setDragImage(g, -8, -8);
  setTimeout(() => g.remove());
};
addEventListener("dragend", () => { drag = []; document.querySelectorAll(".into").forEach((x) => x.classList.remove("into")); });
/** Files and whole folders from a drop. */
async function dropped(dt) {
  const out = [], tops = [...dt.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  if (!tops.length) return [...dt.files].map((file) => ({ file, to: "" }));
  const walk = async (e, to) => {
    if (e.isFile) return out.push({ file: await new Promise((ok, no) => e.file(ok, no)), to });
    const r = e.createReader();
    let part;
    do { part = await new Promise((ok, no) => r.readEntries(ok, no)); for (const x of part) await walk(x, join(to, e.name)); } while (part.length);
  };
  for (const e of tops) await walk(e, "");
  return out;
}

// ---- Folder tree ----
/** A tree of folders, with files when o.files is set.
 *  o: {uid, files, root: label, open: Set, onpick(item), onmenu(event, item), ondrop(event, path), ondrag(event, item)} */
export function tree(o) {
  const el = h("ul", { class: "tree", role: "tree", "aria-label": t("Folders") }), kids = new Map(), open = o.open;
  let now = "";
  const put = (p, items) => kids.set(p, items.filter((i) => i.dir || o.files).map((i) => ({ ...i, path: join(p, i.name) })).sort(order));
  const read = async (p) => put(p, (await get(`/files?${query(o.uid, p)}`)).items);
  const find = (p) => [...el.children].find((x) => x.dataset.path === p);
  const toggle = async (p) => {
    if (open.has(p)) open.delete(p); else { open.add(p); if (!kids.has(p)) await act(() => read(p)); }
    draw();
  };
  const row = (i, depth) => {
    const li = h("li", { role: "treeitem", "aria-expanded": i.dir ? String(open.has(i.path)) : null, "aria-selected": String(i.path === now), "aria-level": depth + 1, "data-path": i.path, tabindex: i.path === now ? 0 : -1, draggable: i.path && o.ondrag ? "true" : null, style: `--d:${depth}`, title: i.path || null,
      onclick: async (e) => { const arrow = e.target.closest(".tw"); if (i.dir && (o.files || arrow)) await toggle(i.path); if (!arrow) o.onpick(i); },
      oncontextmenu: (e) => { if (o.onmenu) { e.preventDefault(); o.onmenu(e, i); } },
      ondragstart: (e) => o.ondrag?.(e, i) },
      h("span", { class: "tw" }, i.dir && icon("chev")), i.root ? h("span", { class: "fi fi-dir", "aria-hidden": "true" }, icon("home")) : fileIcon(i), h("span", { class: "tn" }, i.label || i.name));
    if (i.dir && o.ondrop) target(li, () => i.path, o.ondrop);
    return li;
  };
  const draw = () => {
    const out = [], walk = (p, d) => { for (const i of kids.get(p) || []) { out.push(row(i, d)); if (i.dir && open.has(i.path)) walk(i.path, d + 1); } };
    if (o.root) out.push(row({ path: "", dir: true, root: true, label: o.root }, 0));
    if (!o.root || open.has("")) walk("", o.root ? 1 : 0);
    const had = el.contains(document.activeElement) ? document.activeElement.dataset.path : null, top = el.parentElement?.scrollTop;
    el.replaceChildren(...out);
    if (!el.querySelector("[tabindex='0']")) el.firstElementChild?.setAttribute("tabindex", 0);
    if (had != null) find(had)?.focus({ preventScroll: true });
    if (top) el.parentElement.scrollTop = top;
  };
  el.addEventListener("keydown", async (e) => {
    const at = e.target.closest("li");
    if (!at) return;
    const p = at.dataset.path, dir = at.hasAttribute("aria-expanded"), step = { ArrowDown: at.nextElementSibling, ArrowUp: at.previousElementSibling }[e.key];
    if (step) { e.preventDefault(); step.focus(); }
    else if (e.key === "Enter") { e.preventDefault(); at.click(); }
    else if (e.key === "ArrowRight" && dir && !open.has(p)) { e.preventDefault(); await toggle(p); }
    else if (e.key === "ArrowLeft") { e.preventDefault(); if (dir && open.has(p)) await toggle(p); else find(folderOf(p))?.focus(); }
  });
  return {
    el, put,
    /** Mark where the person is, with every folder above it opened. */
    async show(p, isFile) {
      now = p;
      const all = [""];
      let a = "";
      for (const x of folderOf(p).split("/").filter(Boolean)) all.push((a = join(a, x)));
      for (const x of all) { open.add(x); if (!kids.has(x)) await read(x).catch(() => kids.set(x, [])); }
      if (now !== p) return;
      draw();
      find(p)?.scrollIntoView({ block: "nearest" });
    },
    /** Read folders again after something changed in them. */
    async renew(paths) {
      const list = paths ? [...new Set(paths)].filter((p) => kids.has(p)) : [...kids.keys()];
      await Promise.all(list.map((p) => read(p).catch(() => { kids.delete(p); open.delete(p); })));
      draw();
    },
  };
}

// ---- Work on files, shared with the editor ----
const groups = (paths) => { const m = new Map(); for (const p of paths) { const f = folderOf(p); m.set(f, [...(m.get(f) || []), nameOf(p)]); } return [...m]; };
/** What to do with names that are taken. Resolves to "keep", "replace", "skip" or undefined. */
async function clash(names) {
  let r;
  await dialog({ title: names.length === 1 ? `${names[0]} already exists here` : `${names.length} items already exist here`, label: "Continue", body: names.length > 1 && h("p", { class: "small muted", style: "margin-bottom:1rem;overflow-wrap:anywhere" }, names.slice(0, 8).join(", ") + (names.length > 8 ? ", …" : "")),
    fields: [{ name: "how", label: "What should happen?", type: "select", options: [["keep", "Keep both, with a number behind the new name"], ["replace", "Replace what is here"], ["skip", "Leave these out"]] }], submit: (v) => { r = v.how; } });
  return r;
}
export function work(uid) {
  const P = (op, b) => post(`/files/${op}`, { user_id: uid, ...b });
  const there = async (p) => new Set((await get(`/files?${query(uid, p)}`)).items.map((i) => i.name));
  return {
    P,
    async place(paths, to, copy) {
      paths = paths.filter((p) => copy || folderOf(p) !== to);
      if (!paths.length) return false;
      if (paths.some((p) => to === p || to.startsWith(p + "/"))) throw new Error("A folder cannot be placed inside itself");
      const have = await there(to), taken = paths.filter((p) => have.has(nameOf(p)) && folderOf(p) !== to);
      let how = "keep";
      if (taken.length) {
        how = await clash(taken.map(nameOf));
        if (!how) return false;
        if (how === "skip") { paths = paths.filter((p) => !taken.includes(p)); if (!paths.length) return false; }
      }
      for (const [path, names] of groups(paths)) await P(copy ? "copy" : "move", { path, names, to, clash: how === "skip" ? "" : how });
      toast(copy ? "Copied" : "Moved");
      return true;
    },
    /** Into the trash, with a way back on the message. */
    async trash(paths, after) {
      const ids = [];
      for (const [path, names] of groups(paths)) ids.push(...((await P("delete", { path, names, trash: true })).ids || []));
      toast(paths.length === 1 ? `${nameOf(paths[0])} was moved to the trash` : `${paths.length} items were moved to the trash`, false, { label: "Undo", run: async () => { if (await act(() => P("restore", { ids }), "Put back")) after?.(); } });
    },
    /** Resolves to the new name, or nothing. */
    async rename(p) {
      const n = nameOf(p), dot = n.lastIndexOf(".");
      let name;
      const d = dialog({ title: "Rename", label: "Rename", fields: [{ name: "to", label: "New name", value: n, required: true }], submit: async (v) => { if (v.to !== n) { await P("rename", { path: folderOf(p), from: n, to: v.to }); name = v.to; } } });
      document.querySelector("dialog[open] input[name=to]")?.setSelectionRange(0, dot > 0 ? dot : n.length);
      await d;
      return name;
    },
    make: (path, dir) => dialog({ title: dir ? "New folder" : "New file", label: "Create", fields: [{ name: "name", label: "Name", required: true, placeholder: dir ? "images" : "index.php" }], submit: async (v) => { await P("create", { path, name: v.name, dir }); return v.name; } }),
    /** files: [{file, to: folder below path}] */
    async send(path, files, note) {
      if (!files.length) return false;
      const have = await there(path), taken = files.filter((f) => !f.to && have.has(f.file.name));
      if (taken.length) {
        const how = await clash(taken.map((f) => f.file.name));
        if (!how) return false;
        if (how === "skip") files = files.filter((f) => !taken.includes(f));
        if (how === "keep") files = files.map((f) => {
          if (!taken.includes(f)) return f;
          const n = f.file.name, i = n.lastIndexOf("."), [a, b] = i > 0 ? [n.slice(0, i), n.slice(i)] : [n, ""];
          let k = 2;
          while (have.has(`${a} (${k})${b}`)) k++;
          have.add(`${a} (${k})${b}`);
          return { ...f, file: new File([f.file], `${a} (${k})${b}`) };
        });
        if (!files.length) return false;
      }
      const dirs = new Set(), by = new Map();
      for (const f of files) { let a = ""; for (const x of f.to.split("/").filter(Boolean)) dirs.add((a = join(a, x))); by.set(f.to, [...(by.get(f.to) || []), f.file]); }
      for (const d of [...dirs].sort()) await P("create", { path: join(path, folderOf(d)), name: nameOf(d), dir: true }).catch((e) => { if (!/already exists/.test(e.message)) throw e; });
      const all = files.reduce((a, f) => a + f.file.size, 0) || 1;
      let done = 0, danger = false;
      for (const [to, list] of by) {
        const part = list.reduce((a, f) => a + f.size, 0);
        const up = await upload(`/files/upload?${query(uid, join(path, to))}`, list, (p) => note(Math.round(((done + (part * p) / 100) * 100) / all), files.length));
        done += part;
        danger ||= up.found?.length > 0;
      }
      danger ? toast("Upload finished, but a file looks dangerous. Open Security to see it.", true) : toast("Upload finished");
      return true;
    },
  };
}

// ---- The page ----
const mem = {}; // per account: opened folders and how files are shown
let whole = false; // without the menus around it
let clip = null; // {uid, paths, cut}
const COLS = [["name", "Name"], ["size", "Size"], ["time", "Changed"], ["mode", "Permissions"]];
page("files", async (u, first = "") => {
  const uid = Number(u) || state.me.user.id, m = (mem[uid] ||= { open: new Set([""]), view: "list", sort: "name", down: false }), W = work(uid), users = staff() ? await get("/users") : [];
  let path = first, items = [], shown = [], chosen = new Set(), at = -1, anchor = -1, found = null, asked = 0, barKey = "";
  const past = [], bin = () => path === BIN;
  const list = h("div", { class: "fl", role: "listbox", "aria-multiselectable": "true", tabindex: 0, "aria-label": t("Files") }), top = h("div", { class: "flh" }), crumbs = h("nav", { class: "crumbs", "aria-label": t("Folder") });
  const tools = h("div", { class: "cmds", role: "toolbar", "aria-label": t("Actions") }), foot = h("div", { class: "fstat", role: "status" }), quota = h("div", { class: "fquota" });
  const picker = h("input", { type: "file", multiple: true, hidden: true, onchange: (e) => { send([...e.target.files].map((file) => ({ file, to: "" })), path); e.target.value = ""; } });
  let later;
  const find = h("input", { type: "search", placeholder: t("Search this folder"), "aria-label": t("Search this folder"), oninput: () => { clearTimeout(later); later = setTimeout(search, 220); }, onkeydown: (e) => {
    if (e.key === "Escape" && find.value) { e.preventDefault(); find.value = ""; search(); }
    if (e.key === "ArrowDown") { e.preventDefault(); list.focus(); pick(0); }
  } });
  const T = tree({ uid, root: state.me.user.id === uid ? t("My files") : users.find((x) => x.id === uid)?.username || t("Files"), open: m.open, onpick: (i) => to(i.path), onmenu: (e, i) => folderMenu(e, i.path), ondrop: (e, p) => drop(e, p), ondrag: (e, i) => startDrag(e, [i.path]) });

  // ---- Reading ----
  const load = async (quiet) => {
    const n = ++asked;
    if (bin()) {
      const x = await get(`/files/trash?user_id=${uid}`);
      if (n !== asked) return;
      items = x.items.map((i) => ({ ...i, key: i.id, from: i.path }));
    } else {
      const x = await get(`/files?${query(uid, path)}`);
      if (n !== asked) return;
      items = x.items.map((i) => ({ ...i, path: join(path, i.name), key: join(path, i.name) }));
      T.put(path, x.items);
      quota.replaceChildren(h("span", null, t(x.quota == null ? `${size(x.used)} used` : `${size(x.used)} of ${size(x.quota)} used`)), x.quota > 0 ? h("div", { class: "bar" }, h("i", { class: x.used > x.quota * 0.9 ? "high" : "", style: `width:${Math.min(100, (x.used * 100) / x.quota)}%` })) : "");
    }
    chosen = new Set(quiet ? items.filter((i) => chosen.has(i.key)).map((i) => i.key) : []);
    if (!quiet) at = anchor = -1;
    T.show(bin() ? "\0" : path);
    trash.classList.toggle("on", bin());
    draw();
  };
  const to = async (p, back) => {
    if (p === path && !found) return load(true);
    const was = path;
    path = p; found = null; find.value = "";
    try {
      await load();
      if (!back) past.push(was);
      moveTo(`#/files/${uid}/${encodeURIComponent(p)}`);
      box.classList.remove("side-on");
      list.scrollTop = 0;
    } catch (e) { path = was; toast(e.message, true); await load(true); }
  };
  const changed = async (...dirs) => { if (found) await search(); else await load(true); await T.renew([path, ...dirs]); };
  async function search() {
    const q = find.value.trim(), n = ++asked;
    if (!q) { if (found) { found = null; await load(); } return; }
    if (bin()) { found = { items: items.filter((i) => i.name.toLowerCase().includes(q.toLowerCase())) }; return draw(); }
    try {
      const x = await get(`/files/search?${query(uid, path)}&q=${encodeURIComponent(q)}`);
      if (n !== asked) return;
      found = { more: x.more, items: x.items.map((i) => ({ ...i, name: nameOf(i.path), key: i.path })) };
      chosen = new Set(found.items.filter((i) => chosen.has(i.key)).map((i) => i.key));
      at = -1;
      draw();
    } catch (e) { toast(e.message, true); }
  }
  const sel = () => shown.filter((i) => chosen.has(i.key)), paths = () => sel().map((i) => i.path);

  // ---- Drawing ----
  const image = (i) => typeOf(i) === "image" && i.size < 3 << 20 && !bin();
  const line = (i, n) => {
    const cut = clip?.cut && clip.uid === uid && clip.paths.includes(i.path), grid = m.view === "grid", on = chosen.has(i.key);
    const el = h("div", { class: "fr" + (cut ? " cut" : ""), role: "option", id: "fr" + n, "aria-selected": String(on), draggable: bin() ? null : "true", "data-n": n, title: grid ? i.name : null },
      h("span", { class: "fc" }, h("input", { type: "checkbox", tabindex: -1, checked: on, "aria-label": t(`Select ${i.name}`) })),
      h("span", { class: "fn" }, grid && image(i) ? h("img", { class: "pic", loading: "lazy", alt: "", draggable: "false", src: fileUrl(uid, i.path, true) }) : fileIcon(i), h("span", { class: "ft" }, i.name, (found || bin()) && h("small", null, "/" + (bin() ? i.from : folderOf(i.path))))),
      !grid && [h("span", { class: "r num" }, i.dir && !bin() ? "" : size(i.size)), h("span", { class: "fw" }, when(i.time)), h("span", { class: "fm" }, i.mode || ""), h("button", { type: "button", class: "btn quiet fdots", tabindex: -1, "aria-label": t(`More for ${i.name}`) }, icon("dots"))]);
    if (i.dir && !bin()) target(el, () => i.path, drop);
    return el;
  };
  function draw() {
    const k = m.sort, sign = m.down ? -1 : 1, flat = (x) => ({ ...x, dir: 0 });
    shown = [...(found ? found.items : items)].sort((a, b) => b.dir - a.dir || sign * (k === "name" ? order(flat(a), flat(b)) : k === "mode" ? (a.mode || "").localeCompare(b.mode || "") : a[k] - b[k]) || order(a, b));
    list.className = "fl " + m.view;
    box.dataset.view = m.view;
    list.replaceChildren(...(shown.length ? shown.map(line) : [h("div", { class: "empty" }, h("b", null, t(found ? "Nothing matches" : bin() ? "The trash is empty" : "This folder is empty")), t(found ? "Try a shorter search." : bin() ? "Deleted files stay here for 30 days." : "Drop files or folders here, or choose Upload."))]));
    top.replaceChildren(h("span", { class: "fc" }, h("input", { type: "checkbox", "aria-label": t("Select all"), onchange: (e) => { chosen = new Set(e.target.checked ? shown.map((i) => i.key) : []); marks(); } })),
      ...COLS.map(([c, l]) => h("button", { type: "button", class: { size: "r", time: "fw", mode: "fm" }[c], onclick: () => { m.down = k === c ? !m.down : c === "size" || c === "time"; m.sort = c; draw(); } }, t(c === "time" && bin() ? "Deleted" : l), k === c && h("span", { class: "dirn" + (m.down ? "" : " up") }, icon("chev")))), h("span"));
    const step = (l, p) => { const b = h("button", { type: "button", onclick: () => to(p) }, l); target(b, () => p, drop); return b; }, parts = path.split("/").filter(Boolean);
    crumbs.replaceChildren(step(icon("home"), ""), ...(bin() ? [icon("right"), h("button", { type: "button" }, t("Trash"))] : parts.flatMap((p, n) => [icon("right"), step(p, parts.slice(0, n + 1).join("/"))])));
    crumbs.firstChild.setAttribute("aria-label", t("Top folder"));
    crumbs.scrollLeft = 9999;
    marks();
  }
  function marks() {
    if (shown.length) [...list.children].forEach((el, n) => {
      const on = chosen.has(shown[n].key);
      if (el.getAttribute("aria-selected") !== String(on)) el.setAttribute("aria-selected", String(on));
      el.querySelector("input").checked = on;
      el.classList.toggle("at", n === at);
    });
    if (at >= 0) list.setAttribute("aria-activedescendant", "fr" + at); else list.removeAttribute("aria-activedescendant");
    const all = top.querySelector("input"), s = sel(), weight = s.filter((i) => !i.dir).reduce((a, i) => a + i.size, 0);
    all.checked = shown.length > 0 && chosen.size === shown.length;
    all.indeterminate = chosen.size > 0 && chosen.size < shown.length;
    box.classList.toggle("some", chosen.size > 0);
    foot.replaceChildren(h("span", null, t(found?.more ? `${count(shown.length)} results, there are more` : shown.length === 1 ? "1 item" : `${count(shown.length)} items`)),
      s.length ? h("span", null, t(`${count(s.length)} selected`) + (weight ? `, ${size(weight)}` : "")) : "",
      clip?.uid === uid ? h("span", null, t(clip.cut ? `${clip.paths.length} cut, ready to paste` : `${clip.paths.length} copied, ready to paste`)) : "");
    bar();
  }
  const pick = (n, e = {}) => {
    if (n < 0 || n >= shown.length) return;
    const k = shown[n].key;
    if (e.shiftKey && anchor >= 0) { if (!e.ctrlKey) chosen.clear(); for (let i = Math.min(anchor, n); i <= Math.max(anchor, n); i++) chosen.add(shown[i].key); }
    else if (e.ctrlKey || e.metaKey) { if (chosen.has(k)) chosen.delete(k); else chosen.add(k); anchor = n; }
    else { chosen = new Set([k]); anchor = n; }
    at = n;
    marks();
    list.children[n].scrollIntoView({ block: "nearest" });
  };

  // ---- Actions ----
  const edit = (p) => openEditor(uid, p);
  const fetchOne = (i) => h("a", { href: fileUrl(uid, i.path), download: i.name }).click();
  const see = (i) => dialog({ title: i.name, body: h("div", { class: "seen" }, h("img", { src: fileUrl(uid, i.path, true), alt: i.name }), h("p", { class: "muted small" }, `${size(i.size)}, ${when(i.time)}`)) });
  const open = (i) => (bin() ? back() : i.dir ? to(i.path) : image(i) ? see(i) : isText(i) ? edit(i.path) : fetchOne(i));
  const copy = (cut) => { const p = paths(); if (p.length) { clip = { uid, paths: p, cut }; draw(); } };
  const paste = (p = path) => act(async () => {
    if (clip?.uid !== uid || bin()) return;
    const c = clip;
    if (await W.place(c.paths, p, !c.cut)) { if (c.cut) clip = null; await changed(p, ...c.paths.map(folderOf)); }
  });
  const throwAway = (p) => act(async () => { if (!p.length) return; await W.trash(p, () => changed(...p.map(folderOf))); await changed(...p.map(folderOf)); });
  const away = () => throwAway(paths());
  const gone = async (all) => {
    const s = sel();
    if (await confirmDo(all ? "Empty the trash?" : s.length === 1 ? `Delete ${s[0].name} for good?` : `Delete ${s.length} items for good?`, "This cannot be undone, except from a backup.", "Delete for good", () => W.P("purge", all ? { all: true } : { ids: s.map((i) => i.id) }), "Deleted")) load();
  };
  const back = () => act(async () => { const s = sel(); await W.P("restore", { ids: s.map((i) => i.id) }); toast(s.length === 1 ? `${s[0].name} was put back` : `${s.length} items were put back`); await load(); T.renew(); });
  const focusOn = (p) => { chosen = new Set([p]); at = anchor = shown.findIndex((x) => x.key === p); if (at < 0) chosen.clear(); marks(); list.children[at]?.scrollIntoView({ block: "nearest" }); list.focus({ preventScroll: true }); };
  const rename = async () => { const i = sel()[0]; if (!i || bin()) return; const n = await W.rename(i.path); if (n) { await changed(folderOf(i.path)); focusOn(join(folderOf(i.path), n)); } };
  const make = async (dir, p = path) => {
    const n = await W.make(p, dir);
    if (!n) return;
    if (!dir) return edit(join(p, n));
    if (p !== path) await to(p); else await changed(p);
    focusOn(join(p, n));
  };
  const pack = async () => {
    const s = sel(), [[p, names], more] = groups(paths());
    if (more) return toast("Choose items from one folder", true);
    if (await dialog({ title: "Compress", label: "Create archive", fields: [{ name: "name", label: "Archive name", value: `${s.length === 1 ? s[0].name : nameOf(p) || "archive"}.zip`, required: true }], submit: (v) => W.P("zip", { path: p, names, name: v.name }) })) { toast("Archive created"); changed(p); }
  };
  const unpack = (own) => act(async () => {
    const i = sel()[0], up = folderOf(i.path);
    let p = up;
    if (own) { const n = i.name.replace(/\.zip$/i, ""); await W.P("create", { path: p, name: n, dir: true }); p = join(p, n); }
    await W.P("unzip", { path: p, file: i.path });
    toast("Archive extracted");
    await changed(p, up);
  });
  const rights = async () => {
    const s = sel(), start = s[0].mode || "644", VAL = [4, 2, 1], NAMES = ["Read", "Write", "Run"];
    const field = h("input", { name: "mode", value: start, maxlength: 3, pattern: "[0-7]{3}", required: true, "aria-label": t("Permissions as a number"), oninput: () => { if (/^[0-7]{3}$/.test(field.value)) bits.forEach((b, n) => (b.checked = !!(Number(field.value[Math.floor(n / 3)]) & VAL[n % 3]))); } });
    const bits = ["Owner", "Group", "Everyone"].flatMap((w, r) => VAL.map((v, n) => h("input", { type: "checkbox", checked: !!(Number(start[r]) & v), "aria-label": `${t(w)}, ${t(NAMES[n])}`, onchange: () => (field.value = [0, 1, 2].map((q) => bits.slice(q * 3, q * 3 + 3).reduce((a, x, i) => a + (x.checked ? VAL[i] : 0), 0)).join("")) })));
    const grid = h("div", { class: "rights" }, h("span"), NAMES.map((x) => h("b", null, t(x))), ["Owner", "Group", "Everyone"].map((w, r) => [h("b", null, t(w)), bits.slice(r * 3, r * 3 + 3)]));
    if (await dialog({ title: "Permissions", text: s.length === 1 ? s[0].name : `${s.length} selected`, label: "Save", body: [grid, h("div", { class: "field" }, field)], submit: async (v) => { for (const [p, names] of groups(s.map((i) => i.path))) await W.P("chmod", { path: p, names, mode: v.mode }); } })) { toast("Permissions changed"); changed(); }
  };
  /** For everyone who does not drag. */
  const carry = async (copy) => {
    const p = paths(), say = h("code", null, "/" + path);
    let goal = path;
    const pickTree = tree({ uid, root: t("My files"), open: new Set([""]), onpick: (i) => { goal = i.path; say.textContent = "/" + goal; pickTree.show(goal); } });
    pickTree.show(goal);
    if (await dialog({ title: copy ? "Copy to folder" : "Move to folder", text: p.length === 1 ? nameOf(p[0]) : `${p.length} selected`, label: copy ? "Copy here" : "Move here", body: [h("div", { class: "picktree" }, pickTree.el), h("p", { class: "small", style: "margin:0 0 1rem" }, t("Target folder"), " ", say)], submit: () => true })) act(async () => { if (await W.place(p, goal, copy)) await changed(goal, ...p.map(folderOf)); });
  };
  const prog = h("div", { class: "fprog", hidden: true, role: "status" }, h("span"), h("div", { class: "bar" }, h("i")));
  const send = (files, p) => act(async () => {
    const i = prog.querySelector("i"), s = prog.querySelector("span");
    i.style.width = 0; s.textContent = t("Preparing the upload"); prog.hidden = false;
    try { if (await W.send(p, files, (n, all) => { i.style.width = n + "%"; s.textContent = t(`Uploading ${all === 1 ? files[0].file.name : all + " files"}: ${n}%`); })) await changed(p); } finally { prog.hidden = true; }
  });
  async function drop(e, p) {
    const d = drag, c = e.ctrlKey || e.altKey;
    drag = [];
    if (d.length) return p === BIN ? throwAway(d) : act(async () => { if (await W.place(d, p, c)) await changed(p, ...d.map(folderOf)); });
    if (p === BIN) return;
    const files = await dropped(e.dataTransfer);
    if (files.length) send(files, p);
  }
  const zip = (s) => s.length === 1 && /\.zip$/i.test(s[0].name), canPaste = () => clip?.uid === uid;
  const everything = () => { chosen = new Set(shown.map((i) => i.key)); marks(); };
  function rowMenu(e) {
    const s = sel(), one = s.length === 1 && s[0], files = s.filter((i) => !i.dir);
    popup(e, bin() ? [["Put back", "undo", back], ["Delete for good", "trash", () => gone(), { danger: 1 }]] : [
      one && ["Open", one.dir ? "folder" : "file", () => open(one), { key: "Enter" }],
      one && !one.dir && isText(one) && ["Edit", "edit", () => edit(one.path)],
      one?.dir && canPaste() && ["Paste into this folder", "paste", () => paste(one.path)],
      found && one && ["Show in its folder", "folder", async () => { await to(folderOf(one.path)); focusOn(one.path); }],
      files.length > 0 && ["Download", "down", () => files.forEach((i, n) => setTimeout(() => fetchOne(i), n * 300))], 0,
      ["Cut", "cut", () => copy(true), { key: "Ctrl X" }], ["Copy", "copy", () => copy(false), { key: "Ctrl C" }],
      ["Duplicate", "copy", () => act(async () => { for (const [p, names] of groups(paths())) await W.P("copy", { path: p, names, to: p, clash: "keep" }); await changed(); })],
      ["Move to folder", "folder", () => carry(false)], ["Copy to folder", "folder", () => carry(true)], 0,
      one && ["Rename", "edit", rename, { key: "F2" }],
      zip(s) && ["Extract here", "box", () => unpack(false)], zip(s) && ["Extract to its own folder", "box", () => unpack(true)],
      ["Compress", "box", pack], state.me.server.linux && ["Permissions", "lock", rights],
      one && ["Copy path", "link", () => act(() => navigator.clipboard.writeText(one.path), "Copied")], 0,
      ["Delete", "trash", away, { key: "Del", danger: 1 }]]);
  }
  const folderMenu = (e, p = path) => popup(e, bin() ? [["Empty the trash", "trash", () => gone(true), { danger: 1 }]] : [
    ["New folder", "folderplus", () => make(true, p)], ["New file", "fileplus", () => make(false, p)], ["Upload files", "up", async () => { if (p !== path) await to(p); picker.click(); }], 0,
    canPaste() && ["Paste", "paste", () => paste(p), { key: "Ctrl V" }], p === path && ["Select all", "check", everything, { key: "Ctrl A" }], ["Refresh", "redo", () => changed()]]);
  const cmd = (label, ic, fn, off, cls = "") => h("button", { type: "button", class: "cmd " + cls, disabled: !!off, onclick: fn, title: t(label) }, icon(ic), h("span", null, t(label)));
  function bar() {
    const s = sel(), n = s.length, key = [n, zip(s), canPaste(), bin(), shown.length > 0].join();
    if (key === barKey) return;
    barKey = key;
    tools.replaceChildren(...(bin() ? [cmd("Put back", "undo", back, !n), cmd("Delete for good", "trash", () => gone(), !n, "danger"), h("i", { class: "sep" }), cmd("Empty the trash", "trash", () => gone(true), !shown.length, "danger")] : [
      cmd("New folder", "folderplus", () => make(true)), cmd("New file", "fileplus", () => make(false)), cmd("Upload", "up", () => picker.click(), 0, "main"), h("i", { class: "sep" }),
      cmd("Cut", "cut", () => copy(true), !n), cmd("Copy", "copy", () => copy(false), !n), cmd("Paste", "paste", () => paste(), !canPaste()), h("i", { class: "sep" }),
      cmd("Rename", "edit", rename, n !== 1), zip(s) ? cmd("Extract here", "box", () => unpack(false)) : cmd("Compress", "box", pack, !n), cmd("Delete", "trash", away, !n, "danger")]));
  }

  // ---- Mouse and keys ----
  const touch = matchMedia("(pointer: coarse)"), rowAt = (e) => Number(e.target.closest(".fr")?.dataset.n ?? -1);
  let typed = "", typedAt = 0;
  list.addEventListener("click", (e) => {
    const n = rowAt(e);
    if (n < 0) { if (!e.ctrlKey) { chosen.clear(); at = -1; marks(); } return; }
    if (e.target.closest(".fc")) return pick(n, { ctrlKey: true, shiftKey: e.shiftKey });
    if (e.target.closest(".fdots")) { if (!chosen.has(shown[n].key)) pick(n); return rowMenu(e); }
    if (touch.matches) return chosen.size ? pick(n, { ctrlKey: true }) : (pick(n), open(shown[n]));
    pick(n, e);
  });
  list.addEventListener("dblclick", (e) => { const n = rowAt(e); if (n >= 0 && !touch.matches && !e.ctrlKey && !e.shiftKey && !e.target.closest(".fc,.fdots")) { pick(n); open(shown[n]); } });
  list.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    const n = rowAt(e);
    if (n < 0) { chosen.clear(); marks(); return folderMenu(e); }
    if (!chosen.has(shown[n].key)) pick(n);
    rowMenu(e);
  });
  list.addEventListener("dragstart", (e) => { const n = rowAt(e); if (n < 0 || bin()) return e.preventDefault(); if (!chosen.has(shown[n].key)) pick(n); startDrag(e, paths()); });
  list.addEventListener("keydown", (e) => {
    if (e.target !== list) return;
    const c = e.ctrlKey || e.metaKey, grid = m.view === "grid", wide = grid && shown.length ? [...list.children].filter((x) => x.offsetTop === list.children[0].offsetTop).length : 1;
    const n = { ArrowDown: at + wide, ArrowUp: at - wide, ArrowRight: grid ? at + 1 : null, ArrowLeft: grid ? at - 1 : null, Home: 0, End: shown.length - 1, PageDown: at + 12, PageUp: at - 12 }[e.key];
    const keys = { Enter: () => { const s = sel(); if (s.length === 1) open(s[0]); }, F2: rename, Delete: () => chosen.size && (bin() ? gone() : away()), Backspace: () => path && to(bin() ? "" : folderOf(path)), " ": () => at >= 0 && pick(at, { ctrlKey: true }), Escape: () => { if (clip?.cut) clip = null; chosen.clear(); draw(); },
      ContextMenu: () => { const r = (list.children[at] || list).getBoundingClientRect(), p = { clientX: r.left + 60, clientY: r.top + 20 }; chosen.size ? rowMenu(p) : folderMenu(p); } };
    const all = { KeyA: everything, KeyC: () => bin() || copy(false), KeyX: () => bin() || copy(true), KeyV: () => paste() };
    let f;
    if (e.altKey) f = e.key === "ArrowUp" ? keys.Backspace : null;
    else if (c && !e.shiftKey && all[e.code]) f = all[e.code];
    else if (n != null) f = () => shown.length && pick(Math.max(0, Math.min(shown.length - 1, at < 0 ? 0 : n)), { shiftKey: e.shiftKey });
    else if (e.key === "F10" && e.shiftKey) f = keys.ContextMenu;
    else if (!c && keys[e.key]) f = keys[e.key];
    else if (!c && e.key.length === 1) f = () => { typed = (Date.now() - typedAt < 800 ? typed : "") + e.key.toLowerCase(); typedAt = Date.now(); pick(shown.findIndex((i) => i.name.toLowerCase().startsWith(typed))); };
    if (f) { e.preventDefault(); f(); }
  });

  const trash = h("button", { type: "button", class: "ftrash", onclick: () => to(BIN) }, icon("trash"), t("Trash"));
  target(trash, () => BIN, drop);
  target(list, () => path, drop);
  const who = staff() && h("select", { class: "fwho", "aria-label": t("Account"), title: t("Account"), onchange: (e) => go(`files/${e.target.value}/`) }, users.map((x) => h("option", { value: x.id }, x.username)));
  if (who) who.value = uid;
  const small = (label, ic, fn, cls = "") => btn(label, fn, { class: "quiet " + cls, icon: ic, iconOnly: true });
  const full = h("button", { type: "button", class: "btn quiet ffull", "aria-pressed": String(whole), title: t("Use the whole window"), "aria-label": t("Use the whole window"), onclick: () => { whole = !whole; solo(whole); full.setAttribute("aria-pressed", String(whole)); } }, icon("expand"));
  const box = h("section", { class: "panel explorer" },
    h("div", { class: "fbar" },
      small("Folders", "menu", () => box.classList.toggle("side-on"), "fside-b"),
      who, small("Back", "back", () => past.length && to(past.pop(), true)), small("Up one folder", "upward", () => path && to(bin() ? "" : folderOf(path))), small("Refresh", "redo", () => changed()),
      h("div", { class: "fpath" }, crumbs), h("label", { class: "ffind" }, icon("search"), find), choice("View", [["list", "List"], ["grid", "Icons"]], m.view, (v) => { m.view = v; draw(); }), full),
    tools, prog,
    h("div", { class: "fbody" }, h("div", { class: "fside" }, h("div", { class: "ftree" }, T.el), trash, quota), h("div", { class: "fmain" }, top, list)), foot, picker);
  await load();
  setTimeout(() => { if (box.isConnected) solo(whole); if (!touch.matches) list.focus({ preventScroll: true }); });
  return [h("h1", { class: "sr" }, t("Files")), box];
});
