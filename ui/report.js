// The monthly report, as it is sent by email, with the whole month to look at.
import { state, h, t, icon, get, post, size, count, act, btn, page, go, head, barChart, wlist, letter, widget } from "./core.js";

const locale = () => (Look.get().lang === "th" ? "th-TH" : "en-GB");
const monthName = (m) => new Date(m + "-01T00:00Z").toLocaleDateString(locale(), { month: "long", year: "numeric", timeZone: "UTC" });
/** Compared with the month before, when there was enough to compare with. */
function against(now, was) {
  if (was < 20) return null;
  const p = Math.round(((now - was) * 100) / was);
  return t(p === 0 ? "As in the month before" : p > 0 ? `${p}% more than the month before` : `${-p}% less than the month before`);
}
const tile = (label, value, sub) => h("div", { class: "rtile" }, h("span", null, t(label)), h("b", { class: "num" }, value), h("small", null, sub || " "));
page("report", async (month) => {
  const m = await get("/reports"), now = new Date().toISOString().slice(0, 7);
  if (!m.months.includes(month)) month = m.months.find((x) => x !== now) || m.months[0];
  const r = await get(`/reports/${month}`), people = r.total.visitors > 0, a = r.attacks, b = r.backups;
  const all = new Map(r.days.map((d) => [d.day, d])), last = r.part ? new Date().getUTCDate() : new Date(Date.UTC(...month.split("-").map(Number), 0)).getUTCDate();
  const list = Array.from({ length: last }, (_, i) => { const day = `${month}-${String(i + 1).padStart(2, "0")}`; return all.get(day) || { day, hits: 0, bytes: 0, visitors: 0 }; });
  const grown = r.disk.first == null ? 0 : r.disk.used - r.disk.first;
  const look = [a.files > 0 && ["#/security/files", "Dangerous files were found", count(a.files)], !b.kept && ["#/backups", "There is no backup yet", null], b.failed > 0 && ["#/backups", "Backups that failed", count(b.failed)], ...r.unsafe.map((n) => ["#/sites", `${n} has no HTTPS yet`, null])].filter(Boolean);
  return [h("div", { class: "head" }, h("div", null, h("h1", null, t("Monthly report")), h("p", null, t(r.part ? "This month until now." : "All websites of your account in one month."))),
    h("div", { class: "row" }, h("select", { "aria-label": t("Month"), onchange: (e) => go(`report/${e.target.value}`) }, m.months.map((x) => h("option", { value: x, selected: x === month }, monthName(x)))),
      !state.me.acting_for && state.me.mail && btn("Send it to me", () => act(() => post(`/reports/${month}/send`), "The report is on its way to your email address"), { icon: "send" }))),
    h("div", { class: "rtiles" },
      tile(people ? "Visitors" : "Requests", count(people ? r.total.visitors : r.total.hits), (people ? against(r.total.visitors, r.before.visitors) : against(r.total.hits, r.before.hits)) || t(`${size(r.total.bytes)} transferred`)),
      tile("Space used", size(r.disk.used), Math.abs(grown) > 1048576 ? t(grown > 0 ? `${size(grown)} more this month` : `${size(-grown)} less this month`) : r.disk.limit > 0 ? t(`of ${size(r.disk.limit)}`) : null),
      tile("Attacks stopped", count(a.n), a.n ? t(a.from === 1 ? "From 1 address" : `From ${count(a.from)} addresses`) : t("A quiet month")),
      tile("Backups kept", count(b.kept), b.last ? t(`Newest ${b.last.slice(0, 10)}`) : t("None yet"))),
    h("div", { class: "bento" },
      widget("w8", people ? "Visitors per day" : "Requests per day", "pulse", 255, barChart(list, people ? "Visitors" : "Requests", { key: people ? "visitors" : "hits", height: 220 })),
      widget("w4", "Most visited", "globe", 190, wlist(r.sites.filter((s) => s.hits).slice(0, 6).map((s) => [null, letter(s.name), s.name, t(`${count(s.hits)} requests`), people ? h("b", { class: "num" }, count(s.visitors)) : h("span", { class: "muted num" }, size(s.bytes))]), "No visitors this month")),
      widget("w6", "What was tried", "shield", 345, a.kinds.length ? h("ul", { class: "bars" }, a.kinds.map((k) => h("li", null, h("div", null, h("span", null, t(k.what)), h("b", { class: "num" }, count(k.n))), h("i", { style: `width:${(k.n * 100) / a.kinds[0].n}%` })))) : h("div", { class: "empty calm" }, h("span", { class: "flag good" }, icon("check")), h("b", null, t("Nobody attacked your websites")))),
      widget("w6", "Worth a look", "spark", 40, look.length ? wlist(look.map(([href, l, n]) => [href, h("span", { class: "flag warn" }, icon("warn")), t(l), null, n ? h("b", { class: "num" }, n) : icon("right")]), "") : h("div", { class: "empty calm" }, h("span", { class: "flag good" }, icon("check")), h("b", null, t("Everything looks fine"))))),
    m.on && !state.me.acting_for && h("p", { class: "muted small" }, state.me.user.reports ? t("This report also arrives by email in the first days of each month.") : t("You do not get this report by email."), " ", h("a", { href: "#/profile" }, t("Change")))];
});
