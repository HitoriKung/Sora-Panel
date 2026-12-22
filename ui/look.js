// Language, theme, layout and colour. Runs before the first paint, so the page never flashes in another look.
window.Look = (() => {
  const KEY = "sora-look", root = document.documentElement, night = matchMedia("(prefers-color-scheme: dark)");
  const first = { lang: "en", theme: "light", layout: "sidebar", accent: "", density: "comfortable" };
  const accents = { violet: "#6a3bd1", ocean: "#1b63c4", emerald: "#0b7552", rose: "#bd2a5c", amber: "#915500", graphite: "#4a5163" };
  const own = { business: "#1e4fa8", dev: "#1a7f4b", explorer: "#005fb8" };
  let prefs = { ...first }, brand = "", known = false;
  try { const kept = JSON.parse(localStorage.getItem(KEY)); known = !!kept; prefs = { ...first, ...kept }; brand = localStorage.getItem(KEY + "-brand") || ""; title(JSON.parse(localStorage.getItem(KEY + "-name") || "null")); } catch { /* storage is turned off */ }

  /** Name and icon in the tab, also while the page is still loading. */
  function title(n) { if (n?.name) document.title = n.name; const l = document.querySelector("link[rel=icon]"); if (l && n?.icon) { l.removeAttribute("type"); l.href = n.icon; } }
  /** Darken a colour until white text on it is easy to read (4.5 to 1). */
  function readable(hex) {
    if (!/^#[0-9a-f]{6}$/i.test(hex || "")) return "";
    let c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
    const light = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
    while (1.05 / (light(c) + 0.05) < 4.5) c = c.map((v) => Math.floor(v * 0.95));
    return "#" + c.map((v) => v.toString(16).padStart(2, "0")).join("");
  }
  const dark = () => prefs.theme === "dark" || (prefs.theme === "auto" && night.matches);
  function paint() {
    root.lang = prefs.lang;
    root.dataset.theme = dark() ? "dark" : "light";
    root.dataset.layout = prefs.layout;
    root.dataset.density = prefs.density;
    // Some layouts have a colour of their own, used until somebody picks one.
    root.style.setProperty("--acc", accents[prefs.accent] || readable(brand) || own[prefs.layout] || accents.violet);
  }
  night.addEventListener("change", paint);
  paint();
  return {
    accents, dark, readable, first,
    /** Has somebody chosen a look on this device before? */
    known: () => known,
    get: () => ({ ...prefs }),
    /** keep=false shows a look without remembering it on this device. */
    set(p, keep = true) { prefs = { ...prefs, ...p }; if (keep) known = true; if (keep) try { localStorage.setItem(KEY, JSON.stringify(prefs)); } catch { /* storage is turned off */ } paint(); },
    /** A sign for a panel with a name but no logo: its first letter in the colour of the brand. */
    mark(name, color) {
      // Thai vowels that stand before their consonant say nothing alone.
      const c = [...(name || "").toUpperCase()].find((x) => /[\p{L}\p{N}]/u.test(x) && !/[เแโใไ]/.test(x)) || "";
      const path = c ? `<text x="16" y="22.4" text-anchor="middle" font-family="'LINE Seed Sans TH','Segoe UI',system-ui,sans-serif" font-size="18" font-weight="800" fill="#fff">${c}</text>` : `<circle cx="16" cy="16" r="6" fill="#fff"/>`;
      return "data:image/svg+xml," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 32 32"><rect width="32" height="32" rx="8" fill="${readable(color) || accents.violet}"/>${path}</svg>`);
    },
    brand(color, name, icon) { brand = color || ""; title({ icon }); try { localStorage.setItem(KEY + "-brand", brand); localStorage.setItem(KEY + "-name", JSON.stringify({ name, icon })); } catch { /* storage is turned off */ } paint(); },
  };
})();
