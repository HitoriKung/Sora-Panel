// Text editor with coloured code: a transparent textarea over lines that are coloured one by one.
// Only lines that changed are drawn again, so typing stays fast in long files.
import { h } from "./core.js";

const words = (s, flags = "") => new RegExp(`\\b(?:${s.trim().split(/\s+/).join("|")})\\b`, "y" + flags);
const NUM = [/\b(?:0x[\da-f_]+|\d[\d_]*\.?\d*(?:e[+-]?\d+)?)\w*/iy, "num"], WORD = [/[\p{L}_$][\p{L}\p{N}_$]*/uy, ""], SPACE = [/\s+/y, ""];
const CALL = [/[A-Za-z_$][\w$]*(?=\s*\()/y, "fn"];
/** [pattern, colour, step]. step: "name" enters a mode, "<" leaves it, "=name" replaces it. */
const string = (q, name, extra = []) => ({ [name]: [[/\\(?:.|$)/y, "str"], [new RegExp(q, "y"), "str", "<"], ...extra, [new RegExp(`[^\\\\${q}${extra.length ? "$\\{" : ""}]+|.`, "y"), "str"]] });

const js = [
  [/\/\/.*/y, "com"], [/\/\*/y, "com", "bc"], [/"/y, "str", "jdq"], [/'/y, "str", "jsq"], [/`/y, "str", "tpl"],
  [/(?<=(?:^|[(,=:[!&|?{};]|\breturn)\s*)\/(?![*/])(?:\\.|\[(?:\\.|[^\]\\])*\]|[^/\\[])+\/[a-z]*/y, "str"],
  [words("as async await break case catch class const continue debugger default delete do else enum export extends finally for from function get if implements import in instanceof interface let new of private protected public readonly return set static super switch this throw try type typeof var void while with yield"), "kw"],
  [words("true false null undefined NaN Infinity"), "num"], NUM, [/\{/y, "", "js"], CALL, WORD, SPACE,
];
const css = [
  [/\/\*/y, "com", "bc"], [/"/y, "str", "jdq"], [/'/y, "str", "jsq"], [/@[\w-]+/y, "kw"], [/#[\da-f]{3,8}\b/iy, "num"], [/-?\d*\.?\d+(?:%|[a-z]+)?/iy, "num"],
  [/--[\w-]+/y, "var"], [/[\w-]+(?=\s*:(?!:)[^{]*(?:;|$|\}))/y, "attr"], [/[.#][\w-]+/y, "fn"], [/::?[\w-]+/y, "kw"], [/![a-z]+/y, "kw"], [/[\w-]+/y, ""], SPACE,
];
const PHPKW = "abstract and array as break callable case catch class clone const continue declare default die do echo else elseif empty enddeclare endfor endforeach endif endswitch endwhile enum exit extends final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new or print private protected public readonly require require_once return static switch throw trait try unset use var while xor yield";
const open = [/<\?(?:php\b|=)?/iy, "meta", "php"];
const M = {
  js, css,
  bc: [[/\*\//y, "com", "<"], [/[^*]+|\*/y, "com"]],
  tpl: [[/\\(?:.|$)/y, "str"], [/`/y, "str", "<"], [/\$\{/y, "meta", "js"], [/[^\\`$]+|\$/y, "str"]],
  php: [
    [/\?>/y, "meta", "<"], [/(?:\/\/|#(?!\[)).*?(?=\?>|$)/y, "com"], [/\/\*/y, "com", "bc"], [/"/y, "str", "pdq"], [/'/y, "str", "psq"],
    [/\$\w+/y, "var"], [words(PHPKW, "i"), "kw"], [words("true false null self parent", "i"), "num"], NUM, [/[A-Za-z_]\w*(?=\s*\()/y, "fn"], WORD, SPACE,
  ],
  html: [open, [/<!--/y, "com", "hc"], [/<!\w+/y, "kw", "tag"], [/<script\b/iy, "tag", "stag"], [/<style\b/iy, "tag", "ctag"], [/<\/?[\w:-]+/y, "tag", "tag"], [/&#?\w+;/y, "num"], [/[^<&]+|./y, ""]],
  hc: [[/-->/y, "com", "<"], [/[^-]+|-/y, "com"]],
  hdq: [open, [/"/y, "str", "<"], [/[^"<]+|</y, "str"]],
  hsq: [open, [/'/y, "str", "<"], [/[^'<]+|</y, "str"]],
  hjs: [[/(?=<\/script)/iy, "", "<"], open, ...js],
  hcss: [[/(?=<\/style)/iy, "", "<"], open, ...css],
  json: [[/"(?:\\.|[^"\\])*"(?=\s*:)/y, "attr"], [/"(?:\\.|[^"\\])*"?/y, "str"], [words("true false null"), "kw"], [/-?\d[\d.eE+-]*/y, "num"], [/\/\/.*/y, "com"], SPACE],
  sql: [
    [/(?:--\s|#).*/y, "com"], [/\/\*/y, "com", "bc"], [/'/y, "str", "psq"], [/"/y, "str", "pdq2"], [/`[^`]*`?/y, "var"],
    [words("add all alter and as asc auto_increment begin between by case change character charset check collate column commit constraint create cross current_timestamp database default delete desc describe distinct drop else end engine exists explain false foreign from full grant group having if ignore in index inner insert into is join key left like limit lock modify not null on or order outer primary privileges procedure references rename replace returning revoke right rollback select set show start table then to transaction trigger true truncate union unique unlock update use using values view when where with", "i"), "kw"],
    [words("bigint binary bit blob boolean char date datetime decimal double enum float int integer json longtext mediumint mediumtext numeric smallint text time timestamp tinyint unsigned varchar year", "i"), "fn"], NUM, CALL, WORD, SPACE,
  ],
  ini: [[/^\s*[;#].*/y, "com"], [/^\s*\[[^\]]*\]?/y, "kw"], [/^[^=:]+(?=\s*[=:])/y, "attr"], [/"[^"]*"?/y, "str"], [/\$\{[^}]*\}/y, "var"], [words("true false on off yes no null", "i"), "num"], NUM, [/\S/y, ""], SPACE],
  yaml: [[/(?<=^|\s)#.*/y, "com"], [/^\s*(?:- )*[^\s#:'"][^#:]*(?=:(?:\s|$))/y, "attr"], [/"(?:\\.|[^"\\])*"?/y, "str"], [/'[^']*'?/y, "str"], [/[&*!][\w-]+/y, "var"], [words("true false null yes no on off"), "num"], NUM, WORD, SPACE],
  md: [[/^\s*```.*/y, "meta", "fence"], [/^#{1,6}\s.*/y, "kw"], [/^\s*(?:[-*+]|\d+\.)\s/y, "num"], [/^>.*/y, "com"], [/`[^`]+`/y, "str"], [/\*\*[^*]+\*\*|__[^_]+__/y, "fn"], [/!?\[[^\]]*\]\([^)]*\)/y, "attr"], [/[^`*_![]+|./y, ""]],
  fence: [[/^\s*```\s*$/y, "meta", "<"], [/.+/y, "str"]],
  py: [
    [/#.*/y, "com"], [/[rbfu]{0,2}"""/iy, "str", "py3d"], [/[rbfu]{0,2}'''/iy, "str", "py3s"], [/[rbfu]{0,2}"(?:\\.|[^"\\])*"?/iy, "str"], [/[rbfu]{0,2}'(?:\\.|[^'\\])*'?/iy, "str"], [/@[\w.]+/y, "meta"],
    [words("and as assert async await break class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try while with yield"), "kw"], [words("True False None self"), "num"], NUM, CALL, WORD, SPACE,
  ],
  py3d: [[/"""/y, "str", "<"], [/[^"]+|"/y, "str"]], py3s: [[/'''/y, "str", "<"], [/[^']+|'/y, "str"]],
  sh: [[/(?<=^|\s)#.*/y, "com"], [/^\s*(?:rem|::)\b.*/iy, "com"], [/"(?:\\.|[^"\\])*"?/y, "str"], [/'[^']*'?/y, "str"], [/\$\{?[\w@#?*]+\}?|%\w+%/y, "var"], [words("if then else elif fi for in do done while case esac function return exit echo set export cd call goto"), "kw"], NUM, WORD, SPACE],
  ...string('"', "jdq"), ...string("'", "jsq"), ...string('"', "pdq", [[/\{?\$\w+(?:->\w+|\[[^\]]*\])?\}?/y, "var"], [/[${]/y, "str"]]), ...string("'", "psq"), ...string('"', "pdq2"),
};
const TAG = [open, [/"/y, "str", "hdq"], [/'/y, "str", "hsq"], [/[\w:@.\-[\]()*#]+(?=\s*=)/y, "attr"], [/[\w:@.-]+/y, "attr"], SPACE];
M.tag = [[/\/?>/y, "tag", "<"], ...TAG];
M.stag = [[/\/>/y, "tag", "<"], [/>/y, "tag", "=hjs"], ...TAG];
M.ctag = [[/>/y, "tag", "=hcss"], ...TAG];
// "js" is entered for every brace; leaving it again keeps template strings in step.
const CLOSE = [/\}/y, "", "<"];
const LINE = new Set(["jdq", "jsq"]);

const KIND = { php: "html", phtml: "html", html: "html", htm: "html", xml: "html", svg: "html", vue: "html", twig: "html", js: "js", mjs: "js", cjs: "js", ts: "js", jsx: "js", tsx: "js", css: "css", scss: "css", less: "css", json: "json", map: "json", sql: "sql", ini: "ini", env: "ini", conf: "ini", toml: "ini", properties: "ini", htaccess: "ini", yml: "yaml", yaml: "yaml", md: "md", py: "py", sh: "sh", bat: "sh", cmd: "sh", ps1: "sh" };
export const kindOf = (name) => KIND[name.toLowerCase().split(".").pop()] || "";

/** Colours of one line. Returns the pieces and the mode the next line starts in. */
export function colour(line, start) {
  const stack = start.split("/"), out = [];
  let at = 0, idle = 0;
  const put = (c, s) => { if (!s) return; const l = out.at(-1); l && l[0] === c ? (l[1] += s) : out.push([c, s]); };
  while (at < line.length || idle === 0) {
    const mode = stack.at(-1), rules = M[mode];
    let hit = null;
    if (mode === "js" && stack.length > 1) { CLOSE[0].lastIndex = at; if (CLOSE[0].test(line)) hit = [CLOSE, "}"]; }
    if (!hit && mode === "js" && stack.includes("hjs")) {
      M.hjs[0][0].lastIndex = at;
      if (M.hjs[0][0].test(line)) { stack.length = stack.indexOf("hjs"); continue; }
      open[0].lastIndex = at;
      const m = open[0].exec(line);
      if (m) hit = [open, m[0]];
    }
    if (!hit) for (const r of rules) { r[0].lastIndex = at; const m = r[0].exec(line); if (m && (m[0] || r[2])) { hit = [r, m[0]]; break; } }
    if (!hit) { if (at >= line.length) break; put("", line[at++]); idle = 0; continue; }
    const [r, text] = hit;
    put(r[1], text);
    at += text.length;
    idle = text ? 0 : idle + 1;
    if (idle > 4) break;
    const step = r[2];
    if (step === "<") { if (stack.length > 1) stack.pop(); } else if (step?.[0] === "=") stack[stack.length - 1] = step.slice(1); else if (step && stack.length < 60) stack.push(step);
    if (at >= line.length) break;
  }
  while (LINE.has(stack.at(-1)) && stack.length > 1 && !line.endsWith("\\")) stack.pop();
  return [out, stack.join("/")];
}

const REM = { js: ["//"], css: ["/*", "*/"], html: ["<!--", "-->"], php: ["//"], sql: ["--"], ini: ["#"], yaml: ["#"], py: ["#"], sh: ["#"], md: ["<!--", "-->"] };
const PAIR = { "(": ")", "[": "]", "{": "}", '"': '"', "'": "'", "`": "`" };
const VOID = /^(?:area|base|br|col|embed|hr|img|input|link|meta|source|track|wbr)$/i;

/** o: {name, text, label, onchange, onsave, onmove, language: overrides the one of the name} */
export function editor(o) {
  const kind = o.language || kindOf(o.name), rows = h("pre", { class: "ed-code", "aria-hidden": "true" }), gutter = h("div", { class: "ed-nums", "aria-hidden": "true" }), bar = h("div", { class: "ed-line", "aria-hidden": "true" });
  const area = h("textarea", { class: "ed-text", "aria-label": o.label || o.name, value: o.text, spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off" });
  // Very long files are shown without colours: every line would be an element of its own.
  const plain = o.text.length > 600_000 || o.text.split("\n").length > 12_000;
  let lines = [], ends = [], starts = null, hunt = null, waiting = false;
  const draw = () => {
    starts = null;
    if (plain) return;
    const next = area.value.split("\n");
    let a = 0, b = 0;
    while (a < lines.length && a < next.length && lines[a] === next[a]) a++;
    while (b < lines.length - a && b < next.length - a && lines[lines.length - 1 - b] === next[next.length - 1 - b]) b++;
    const gone = lines.length - b - a, fresh = next.length - b - a;
    for (let i = 0; i < gone; i++) rows.children[a].remove();
    const bits = document.createDocumentFragment();
    for (let i = 0; i < fresh; i++) bits.append(document.createElement("div"));
    rows.insertBefore(bits, rows.children[a] || null);
    ends.splice(a, gone, ...Array(fresh).fill(null));
    lines = next;
    let state = a ? ends[a - 1] : kind, el = rows.children[a];
    for (let i = a; i < next.length; i++, el = el.nextElementSibling) {
      const [parts, end] = kind ? colour(next[i], state) : [[["", next[i]]], ""];
      el.replaceChildren(...(next[i] ? parts.map(([c, s]) => (c ? h("i", { class: "c-" + c }, s) : s)) : [h("br")]));
      const same = ends[i] === end;
      ends[i] = end; state = end;
      if (same && i >= a + fresh) break;
    }
    if (gutter.childElementCount !== next.length) {
      while (gutter.childElementCount > next.length) gutter.lastChild.remove();
      for (let i = gutter.childElementCount + 1; i <= next.length; i++) gutter.append(h("div", null, String(i)));
    }
  };

  // ---- Places in the text ----
  const firsts = () => { if (!starts) { starts = [0]; for (let i = area.value.indexOf("\n"); i >= 0; i = area.value.indexOf("\n", i + 1)) starts.push(i + 1); } return starts; };
  const lineOf = (p) => { const s = firsts(); let a = 0, b = s.length - 1; while (a < b) { const m = (a + b + 1) >> 1; s[m] <= p ? (a = m) : (b = m - 1); } return a; };
  const spot = () => { const { selectionStart: s, selectionEnd: e, selectionDirection: d } = area, p = d === "backward" ? s : e, n = lineOf(p); return { line: n + 1, col: p - firsts()[n] + 1, chosen: e - s, lines: lineOf(e) - lineOf(s) + 1 }; };
  const reveal = (p) => {
    const n = lineOf(p), high = plain ? parseFloat(getComputedStyle(area).lineHeight) : rows.children[n].offsetHeight, y = plain ? n * high : rows.children[n].offsetTop, box = plain ? area : me.el;
    if (y < box.scrollTop + high || y > box.scrollTop + box.clientHeight - high * 3) box.scrollTop = Math.max(0, y - box.clientHeight / 2.5);
    if (!plain) { const r = range(p, p + 1)?.getBoundingClientRect(), b = box.getBoundingClientRect(); if (r && (r.right > b.right - 30 || r.left < b.left + gutter.offsetWidth)) box.scrollLeft += r.left - b.left - b.width / 2; }
  };
  /** The place of some characters on the screen, inside one line. */
  const range = (s, e) => {
    const n = lineOf(s), r = document.createRange(), walk = document.createTreeWalker(rows.children[n], NodeFilter.SHOW_TEXT);
    let at = firsts()[n], begun = false;
    for (let x = walk.nextNode(); x; x = walk.nextNode()) {
      if (!begun && s < at + x.length) { r.setStart(x, s - at); begun = true; }
      if (begun && e <= at + x.length) { r.setEnd(x, e - at); return r; }
      at += x.length;
    }
    return null;
  };
  const marks = { find: [], now: [], pair: [], same: [] };
  const paint = (name, list) => {
    if (!window.CSS?.highlights || plain) return;
    const all = list.slice(0, 1500).map(([s, e]) => range(s, e)).filter(Boolean);
    all.length ? CSS.highlights.set("ed-" + name, new Highlight(...all)) : CSS.highlights.delete("ed-" + name);
  };
  /** The bracket that belongs to the one beside the caret. */
  const partner = () => {
    const v = area.value, p = area.selectionStart;
    for (const i of [p - 1, p]) {
      const c = v[i], n = "([{)]}".indexOf(c);
      if (i < 0 || !c || n < 0) continue;
      const other = ")]}([{"[n], step = n < 3 ? 1 : -1;
      for (let j = i + step, deep = 1, left = 20000; j >= 0 && j < v.length && left--; j += step) { if (v[j] === c) deep++; else if (v[j] === other && !--deep) return [[i, i + 1], [j, j + 1]]; }
    }
    return [];
  };
  const moved = () => {
    waiting = false;
    if (!me.el.isConnected || document.activeElement !== area) return;
    const at = spot(), v = area.value;
    if (!plain) {
      const el = rows.children[at.line - 1];
      gutter.querySelector(".on")?.classList.remove("on");
      gutter.children[at.line - 1]?.classList.add("on");
      bar.style.transform = `translateY(${el.offsetTop}px)`; bar.style.height = el.offsetHeight + "px"; bar.hidden = at.chosen > 0;
      paint("pair", at.chosen ? [] : partner());
      const word = at.chosen > 1 && at.chosen < 80 && v.slice(area.selectionStart, area.selectionEnd);
      const same = [];
      if (word && /^[\p{L}\p{N}_$-]+$/u.test(word)) for (let i = v.indexOf(word); i >= 0 && same.length < 400; i = v.indexOf(word, i + word.length)) if (i !== area.selectionStart) same.push([i, i + word.length]);
      paint("same", same);
    }
    o.onmove?.(at);
  };
  const soon = () => { if (!waiting) { waiting = true; requestAnimationFrame(moved); } };

  // ---- Find ----
  const search = (from) => {
    if (!hunt) return;
    marks.find = [];
    if (hunt.q) {
      let re;
      try { re = new RegExp(hunt.word ? `(?<![\\p{L}\\p{N}_])(?:${hunt.regex ? hunt.q : hunt.q.replace(/[.*+?^$()|[\]\\{}]/g, "\\$&")})(?![\\p{L}\\p{N}_])` : hunt.regex ? hunt.q : hunt.q.replace(/[.*+?^$()|[\]\\{}]/g, "\\$&"), "gm" + (hunt.case ? "" : "i") + (hunt.word ? "u" : "")); } catch { hunt.say(0, 0, true); paint("find", []); paint("now", []); return; }
      hunt.re = re;
      for (const m of area.value.matchAll(re)) { if (m[0]) marks.find.push([m.index, m.index + m[0].length]); if (marks.find.length >= 20000) break; }
    }
    if (from != null) { const i = marks.find.findIndex((m) => m[0] >= from); hunt.at = i < 0 ? 0 : i; }
    hunt.at = Math.min(hunt.at, Math.max(0, marks.find.length - 1));
    const near = marks.find.slice(Math.max(0, hunt.at - 700), hunt.at + 700);
    paint("find", near.filter((m) => !area.value.slice(...m).includes("\n")));
    paint("now", marks.find[hunt.at] ? [marks.find[hunt.at]] : []);
    hunt.say(marks.find.length ? hunt.at + 1 : 0, marks.find.length);
  };
  const changed = () => { draw(); if (hunt) search(); soon(); o.onchange?.(); };
  // Goes through the browser's own editing, so Ctrl+Z keeps working.
  const type = (s) => { area.focus({ preventScroll: true }); if (!document.execCommand(s ? "insertText" : "delete", false, s)) { area.setRangeText(s, area.selectionStart, area.selectionEnd, "end"); changed(); } };
  const swap = (a, b, s) => { area.focus({ preventScroll: true }); area.setSelectionRange(a, b); type(s); };
  const unit = /^ {2,}/m.exec(o.text) && !/^\t/m.test(o.text) ? (/^ {4}/m.test(o.text) && !/^ {2}\S/m.test(o.text) ? "    " : "  ") : /^\t/m.test(o.text) ? "\t" : kind === "py" || kind === "html" && /\.php$/i.test(o.name || "") ? "    " : "  ";
  /** The whole lines that are chosen, as [from, to]. */
  const block = () => { const v = area.value, a = v.lastIndexOf("\n", area.selectionStart - 1) + 1, e = area.selectionEnd > area.selectionStart && v[area.selectionEnd - 1] === "\n" ? area.selectionEnd - 1 : area.selectionEnd, b = v.indexOf("\n", e); return [a, b < 0 ? v.length : b]; };
  const acts = {
    remark() {
      const [a, b] = block(), v = area.value, inPhp = kind === "html" && (ends[lineOf(a) - 1] || "").split("/").at(-1), mode = { php: "php", hjs: "js", js: "js", hcss: "css" }[inPhp] || kind, [x, y] = REM[mode] || ["#"], keep = [area.selectionStart, area.selectionEnd], old = v.slice(a, b);
      const esc = (s) => s.replace(/[.*+?^$()|[\]\\{}/]/g, "\\$&"), on = old.split("\n").filter((l) => l.trim()), all = on.length && on.every((l) => l.trim().startsWith(x));
      const pad = Math.min(...(on.length ? on.map((l) => /^\s*/.exec(l)[0].length) : [0]));
      const now = old.split("\n").map((l) => (!l.trim() ? l : all ? l.replace(new RegExp("^(\\s*)" + esc(x) + " ?"), "$1").replace(y ? new RegExp(" ?" + esc(y) + "\\s*$") : /$^/, "") : l.slice(0, pad) + x + " " + l.slice(pad) + (y ? " " + y : ""))).join("\n");
      if (now === old) return;
      swap(a, b, now);
      const d = now.length - old.length;
      keep[0] === keep[1] ? area.setSelectionRange(Math.max(a, keep[0] + (y ? Math.sign(d) * (x.length + 1) : d)), Math.max(a, keep[0] + (y ? Math.sign(d) * (x.length + 1) : d))) : area.setSelectionRange(a, a + now.length);
    },
    shift(up) {
      const [a, b] = block(), v = area.value, s = area.selectionStart - a, e = area.selectionEnd - a, own = v.slice(a, b);
      if (up) { if (!a) return; const p = v.lastIndexOf("\n", a - 2) + 1; swap(p, b, own + "\n" + v.slice(p, a - 1)); area.setSelectionRange(p + s, p + e); }
      else { if (b >= v.length) return; let n = v.indexOf("\n", b + 1); if (n < 0) n = v.length; const other = v.slice(b + 1, n); swap(a, n, other + "\n" + own); const q = a + other.length + 1; area.setSelectionRange(q + s, q + e); }
    },
    double(up) { const [a, b] = block(), s = area.selectionStart, e = area.selectionEnd, own = area.value.slice(a, b); swap(b, b, "\n" + own); const d = up ? 0 : own.length + 1; area.setSelectionRange(s + d, e + d); },
    cutLine() { const [a, b] = block(), v = area.value; swap(b < v.length ? a : Math.max(0, a - 1), b < v.length ? b + 1 : b, ""); },
    chooseLine() { const [a, b] = block(); area.setSelectionRange(a, Math.min(area.value.length, b + 1)); },
  };
  area.addEventListener("input", changed);
  area.addEventListener("keydown", (e) => {
    const { value: v, selectionStart: s, selectionEnd: t } = area, c = e.ctrlKey || e.metaKey;
    if (e.isComposing) return;
    const key = (f) => { e.preventDefault(); f(); soon(); };
    if (c && !e.altKey && !e.shiftKey && e.code === "KeyS") return key(() => o.onsave?.());
    if (c && !e.altKey && (e.code === "Slash" || e.key === "/")) return key(acts.remark);
    if (c && e.shiftKey && e.code === "KeyK") return key(acts.cutLine);
    if (c && !e.shiftKey && e.code === "KeyL") return key(acts.chooseLine);
    if (e.altKey && !c && (e.key === "ArrowUp" || e.key === "ArrowDown")) return key(() => (e.shiftKey ? acts.double : acts.shift)(e.key === "ArrowUp"));
    if (c || e.altKey) return;
    const head = v.lastIndexOf("\n", s - 1) + 1;
    if (e.key === "Tab") {
      e.preventDefault();
      if (s === t && !e.shiftKey) return type(unit);
      const block = v.slice(head, t), moved = e.shiftKey ? block.replace(/^(\t| {1,4})/gm, "") : block.replace(/^(?=.)/gm, unit);
      if (moved === block) return;
      area.setSelectionRange(head, t);
      type(moved);
      area.setSelectionRange(s === t ? Math.max(head, s - (block.length - moved.length)) : head, head + moved.length - (s === t ? moved.length - Math.max(0, s - head - (block.length - moved.length)) : 0));
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      const before = v.slice(head, s), pad = /^[ \t]*/.exec(before)[0], opens = /[{([]\s*$/.test(before) || (kind === "py" && /:\s*$/.test(before)) || (kind === "html" && /<[a-z][\w-]*(?:\s[^<>]*)?>$/i.test(before) && v.slice(t, t + 2) === "</");
      type("\n" + pad + (opens ? unit : ""));
      if (opens && /^\s*(?:[})\]]|<\/)/.test(v.slice(t, t + 2))) { const p = area.selectionStart; type("\n" + pad); area.setSelectionRange(p, p); }
    } else if (PAIR[e.key] && kind && kind !== "md") {
      const quote = PAIR[e.key] === e.key, next = v[t] || "";
      if (s !== t) { e.preventDefault(); const own = v.slice(s, t); type(e.key + own + PAIR[e.key]); area.setSelectionRange(s + 1, t + 1); } else if (quote && next === e.key) { e.preventDefault(); area.setSelectionRange(s + 1, s + 1); } else if (/^[\s)\]}>;,]?$/.test(next) && !(quote && /[\p{L}\p{N}_\\"'`]/u.test(v[s - 1] || ""))) { e.preventDefault(); type(e.key + PAIR[e.key]); area.setSelectionRange(s + 1, s + 1); }
    } else if (/^[)\]}]$/.test(e.key) && s === t && v[s] === e.key) { e.preventDefault(); area.setSelectionRange(s + 1, s + 1); }
    else if (e.key === "Backspace" && s === t && s && PAIR[v[s - 1]] === v[s] && v[s]) { e.preventDefault(); area.setSelectionRange(s - 1, s + 1); type(""); }
    else if (e.key === ">" && kind === "html" && s === t) {
      const m = /<([a-z][\w-]*)(?:\s[^<>]*)?$/i.exec(v.slice(head, s));
      if (m && !VOID.test(m[1]) && !/[/\-=?]$/.test(m[0])) { e.preventDefault(); type(`></${m[1]}>`); area.setSelectionRange(s + 1, s + 1); }
    } else if (e.key === "Escape" && !hunt) area.blur(); // the way out for people who use only the keyboard
  });
  for (const e of ["keyup", "pointerup", "focus", "select"]) area.addEventListener(e, soon);
  draw();
  const box = plain ? h("div", { class: "ed plain" }, area) : h("div", { class: "ed", onclick: (e) => e.target === box && area.focus() }, gutter, h("div", { class: "ed-in" }, bar, rows, area));
  bar.hidden = true;
  const me = {
    el: box, area, kind: plain ? "" : kind, unit, spot, acts, swap,
    get value() { return area.value; },
    get chosen() { return area.value.slice(area.selectionStart, area.selectionEnd); },
    focus: () => { area.focus({ preventScroll: true }); soon(); },
    goto(line, col = 1, length = 0) { const s = firsts(), p = Math.min(area.value.length, (s[Math.max(0, Math.min(s.length, line) - 1)] || 0) + col - 1); area.focus({ preventScroll: true }); area.setSelectionRange(p, p + length); reveal(p); soon(); },
    /** q: {q, case, word, regex, say(now, all, wrong)}. Without q the marks go away. */
    find(q) { hunt = q ? { at: 0, ...q } : null; if (hunt) { search(area.selectionStart); const m = marks.find[hunt.at]; if (m) reveal(m[0]); } else for (const k of ["find", "now"]) paint(k, []); },
    step(n) { if (!marks.find.length) return; hunt.at = (hunt.at + n + marks.find.length) % marks.find.length; search(); const m = marks.find[hunt.at]; area.setSelectionRange(...m); reveal(m[0]); },
    replace(s, all) {
      if (!marks.find.length) return 0;
      const put = (m) => { const old = area.value.slice(...m); if (!hunt.regex) return s; const one = new RegExp(hunt.re.source, hunt.re.flags.replace("g", "")); return old.replace(one, s); };
      if (!all) { const m = marks.find[hunt.at], back = document.activeElement; swap(...m, put(m)); search(area.selectionStart); const n = marks.find[hunt.at]; if (n) reveal(n[0]); back?.focus(); return 1; }
      let out = "", at = 0;
      for (const m of marks.find) { out += area.value.slice(at, m[0]) + put(m); at = m[1]; }
      const n = marks.find.length, back = document.activeElement;
      swap(0, area.value.length, out + area.value.slice(at));
      back?.focus();
      return n;
    },
    /** Put another text in, as one step that can be undone. */
    set(text) { swap(0, area.value.length, text); },
    /** Before another editor is shown. */
    quiet() { for (const k of Object.keys(marks)) paint(k, []); },
  };
  return me;
}
