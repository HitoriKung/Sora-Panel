//! Slow queries of the databases: collected from the log of the server once a minute, grouped by their
//! shape, and looked at again when somebody opens the page, to say why they are slow and which index helps.
use super::mysql;
use crate::{db::J, error::*, secret, state::S};
use mysql_async::prelude::*;
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::atomic::{AtomicBool, Ordering::SeqCst}};

/// A query that takes longer than this many seconds is written down.
fn slow() -> f64 { super::options::SLOW_MS.get() as f64 / 1000.0 }
/// Tables smaller than this are read whole faster than through an index.
const SMALL: i64 = 500;
const SAMPLE: usize = 20_000;

// ---- Collecting ----
pub fn tick(app: &S) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if !mysql::running(app) || BUSY.swap(true, SeqCst) { return }
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = collect(&app).await { tracing::debug!("slow queries: {}", e.message()) }
        BUSY.store(false, SeqCst);
    });
}
async fn collect(app: &S) -> Result<(), E> {
    let mut c = mysql::root(app).await?;
    let e = mysql::sql_err;
    c.query_drop(format!("SET GLOBAL log_output='TABLE', GLOBAL long_query_time={}, GLOBAL slow_query_log=1", slow())).await.map_err(e)?;
    let ours: HashMap<String, i64> = app.db.rows("SELECT id,name FROM databases", [])?.iter().map(|d| (d.s("name"), d.i("id"))).collect();
    // The whole log goes every minute, so a website that asks badly cannot fill the disk with it.
    let rows: Vec<(String, String, u64, u64, u64, String)> = c.query(format!("SELECT db,user_host,CAST(TIME_TO_SEC(query_time)*1000 AS UNSIGNED),rows_sent,rows_examined,LEFT(sql_text,{SAMPLE}) FROM mysql.slow_log LIMIT 5000")).await.map_err(e)?;
    if !rows.is_empty() { c.query_drop("TRUNCATE TABLE mysql.slow_log").await.map_err(e)? }
    let now = chrono::Utc::now().timestamp();
    for (db, who, ms, sent, looked, sql) in rows {
        let Some(id) = ours.get(&db) else { continue };
        if who.starts_with("root[") { continue }
        let Some(shape) = shape(&sql) else { continue };
        let _ = app.db.exec("INSERT INTO slow_queries(database_id,shape,sql,sample,n,total_ms,max_ms,looked,sent,first,at) VALUES(?1,?2,?3,?4,1,?5,?5,?6,?7,?8,?8)
            ON CONFLICT(database_id,shape) DO UPDATE SET n=n+1,total_ms=total_ms+?5,max_ms=MAX(max_ms,?5),looked=MAX(looked,?6),sent=MAX(sent,?7),sample=excluded.sample,at=?8",
            params![id, secret::sha256(&shape), shape.chars().take(4000).collect::<String>(), app.vault.seal(&sql), ms as i64, looked as i64, sent as i64, now]);
    }
    app.db.exec("DELETE FROM slow_queries WHERE at<?", [now - super::options::SLOW_DAYS.days()])?;
    app.db.exec("DELETE FROM slow_queries WHERE id IN (SELECT id FROM (SELECT id,ROW_NUMBER() OVER(PARTITION BY database_id ORDER BY total_ms DESC) AS r FROM slow_queries) WHERE r>200)", [])?;
    Ok(())
}

// ---- Reading SQL ----
#[derive(Clone, Debug, PartialEq)]
enum T { Word(String), Quoted(String), Text(String), Num, Sym(String) }
impl T {
    fn is(&self, w: &str) -> bool { matches!(self, T::Word(x) if x.eq_ignore_ascii_case(w)) }
    fn sym(&self, s: &str) -> bool { matches!(self, T::Sym(x) if x == s) }
}
fn tokens(sql: &str) -> Vec<T> {
    let c: Vec<char> = sql.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < c.len() {
        let x = c[i];
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        if x.is_whitespace() { i += 1; continue }
        if x == '#' || (two == "--" && c.get(i + 2).is_none_or(|x| x.is_whitespace())) { while i < c.len() && c[i] != '\n' { i += 1 } continue }
        if two == "/*" { i += 2; while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) { i += 1 } i += 2; continue }
        if matches!(x, '\'' | '"' | '`') {
            let mut s = String::new();
            i += 1;
            while i < c.len() {
                if c[i] == '\\' && x != '`' { if let Some(n) = c.get(i + 1) { s.push(*n) } i += 2; continue }
                if c[i] == x { if c.get(i + 1) == Some(&x) { s.push(x); i += 2; continue } break }
                s.push(c[i]);
                i += 1;
            }
            i += 1;
            out.push(if x == '`' { T::Quoted(s) } else { T::Text(s) });
        } else if x.is_ascii_digit() || (x == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()) && !matches!(out.last(), Some(T::Word(_) | T::Quoted(_)))) {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.') { i += 1 }
            out.push(T::Num);
        } else if x.is_alphanumeric() || x == '_' || x == '$' || x == '@' {
            let from = i;
            while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '$' | '@')) { i += 1 }
            out.push(T::Word(c[from..i].iter().collect()));
        } else {
            let op = ["<=>", "<=", ">=", "<>", "!=", "||", "&&", ":="].iter().find(|o| sql_at(&c, i, o));
            let s = op.map(|o| o.to_string()).unwrap_or(x.to_string());
            i += s.chars().count();
            out.push(T::Sym(s));
        }
    }
    out
}
fn sql_at(c: &[char], i: usize, s: &str) -> bool { s.chars().enumerate().all(|(n, x)| c.get(i + n) == Some(&x)) }

/// The query without its values, so that the same question with other numbers is one line. Only what a
/// website asks is of interest: no dumps and no changes of the structure.
pub fn shape(sql: &str) -> Option<String> {
    if sql.contains("SQL_NO_CACHE */") { return None }
    let t = tokens(sql);
    let first = t.iter().find(|x| !x.sym("("))?;
    if !["select", "update", "delete", "insert", "replace", "with"].iter().any(|w| first.is(w)) { return None }
    let mut v: Vec<String> = vec![];
    for x in &t {
        let s = match x { T::Text(_) | T::Num => "?".into(), T::Word(w) | T::Quoted(w) => w.clone(), T::Sym(s) if s == ";" => continue, T::Sym(s) => s.clone() };
        // (?, ?, ?) is as good as (?), and so are many rows of values.
        if s == "?" && v.len() > 1 && v[v.len() - 1] == "," && v[v.len() - 2] == "?" { v.pop(); continue }
        v.push(s);
        let n = v.len();
        if n >= 7 && v[n - 3..] == ["(", "?", ")"] && v[n - 4] == "," && v[n - 7..n - 4] == ["(", "?", ")"] { v.truncate(n - 4) }
    }
    let mut out = String::new();
    for s in v {
        let tight = out.is_empty() || matches!(s.as_str(), "," | ")" | "." ) || out.ends_with(['(', '.']);
        if !tight { out.push(' ') }
        out += &s;
    }
    Some(out)
}

// ---- Understanding one query ----
#[derive(Default, Debug)]
struct Uses { tables: Vec<(String, String)>, same: Vec<(String, String)>, range: Vec<(String, String)>, order: Vec<(String, String)>, inside: Vec<(String, String, String)>, anywhere: Vec<(String, String)>, or: bool, limit: bool }
type Has = HashMap<String, Vec<(String, String)>>;
const WORDS: &[&str] = &["select", "from", "where", "and", "or", "not", "in", "is", "null", "like", "between", "on", "using", "join", "left", "right", "inner", "outer", "cross", "natural", "straight_join", "order", "group", "by", "having", "limit", "offset", "union", "all", "distinct", "as", "set", "update", "delete", "insert", "into", "values", "case", "when", "then", "else", "end", "asc", "desc", "exists", "regexp", "rlike", "interval", "true", "false", "with", "force", "use", "ignore", "index", "key", "binary", "for", "collate", "any", "some", "div", "mod", "xor"];
fn name(t: Option<&T>) -> Option<&str> { match t? { T::Quoted(w) => Some(w), T::Word(w) if !WORDS.contains(&w.to_lowercase().as_str()) && !w.starts_with('@') => Some(w), _ => None } }

fn read(t: &[T], has: &Has) -> Uses {
    let mut u = Uses::default();
    let find = |n: &str| has.keys().find(|k| *k == n).or_else(|| has.keys().find(|k| k.eq_ignore_ascii_case(n))).cloned();
    // First the tables with their short names.
    let mut i = 0;
    while i < t.len() {
        let from = t[i].is("from");
        if !(from || t[i].is("join") || t[i].is("straight_join") || (t[i].is("update") && i == 0)) { i += 1; continue }
        i += 1;
        loop {
            let Some(mut n) = name(t.get(i)) else { break };
            i += 1;
            if t.get(i).is_some_and(|x| x.sym(".")) { if let Some(x) = name(t.get(i + 1)) { n = x; i += 2 } }
            let real = find(n);
            let n = n.to_string();
            if t.get(i).is_some_and(|x| x.is("as")) { i += 1 }
            let short = name(t.get(i)).map(String::from);
            if short.is_some() { i += 1 }
            if let Some(r) = real { u.tables.push((short.unwrap_or(n), r)) }
            if from && t.get(i).is_some_and(|x| x.sym(",")) { i += 1 } else { break }
        }
    }
    // A column with its table: "o.status", or "status" when only one table has it.
    let column = |i: usize, u: &Uses| -> Option<((String, String), usize)> {
        let a = name(t.get(i))?;
        if i > 0 && t[i - 1].sym(".") { return None }
        let of = |table: &str, c: &str| has.get(table)?.iter().find(|x| x.0.eq_ignore_ascii_case(c)).map(|x| (table.to_string(), x.0.clone()));
        if t.get(i + 1).is_some_and(|x| x.sym(".")) {
            let mut b = name(t.get(i + 2))?;
            let (mut a, mut n) = (a, 3);
            if t.get(i + 3).is_some_and(|x| x.sym(".")) { a = b; b = name(t.get(i + 4))?; n = 5 }
            let table = u.tables.iter().find(|x| x.0.eq_ignore_ascii_case(a))?.1.clone();
            return of(&table, b).map(|c| (c, n));
        }
        if t.get(i + 1).is_some_and(|x| x.sym("(")) { return None }
        let mut hits: Vec<_> = u.tables.iter().filter_map(|x| of(&x.1, a)).collect();
        hits.dedup();
        (hits.len() == 1).then(|| (hits.remove(0), 1))
    };
    let add = |v: &mut Vec<(String, String)>, c: (String, String)| if !v.contains(&c) { v.push(c) };
    let (mut clause, mut stack): (&str, Vec<(Option<String>, &str)>) = ("", vec![]);
    let mut i = 0;
    while i < t.len() {
        match &t[i] {
            T::Sym(s) if s == "(" => {
                let f = match i.checked_sub(1).map(|p| &t[p]) { Some(T::Word(w)) if !WORDS.contains(&w.to_lowercase().as_str()) => Some(w.to_uppercase()), _ => None };
                stack.push((f, clause));
            }
            T::Sym(s) if s == ")" => if let Some((_, c)) = stack.pop() { clause = c },
            x if x.is("where") || x.is("on") => clause = "where",
            x if x.is("having") => clause = "having",
            x if x.is("select") || x.is("set") || x.is("from") || x.is("values") => clause = "",
            x if (x.is("order") || x.is("group")) && t.get(i + 1).is_some_and(|b| b.is("by")) => { clause = "order"; i += 1 }
            x if x.is("limit") => { u.limit = true; clause = "" }
            x if x.is("or") && clause == "where" => u.or = true,
            _ => if let Some((col, n)) = column(i, &u) {
                let f = stack.last().and_then(|s| s.0.clone());
                let next = t.get(i + n);
                let before = i.checked_sub(1).map(|p| &t[p]);
                let whole = t.get(i + n).is_some_and(|x| x.sym(")") || x.sym(","));
                if clause == "order" && f.is_none() && (next.is_none() || whole || next.is_some_and(|x| x.is("asc") || x.is("desc") || x.is("limit") || x.sym(";") || x.is("order") || x.is("having"))) { add(&mut u.order, col) }
                else if clause == "where" {
                    let not = next.is_some_and(|x| x.is("not"));
                    if let Some(f) = f { if !u.inside.iter().any(|x| x.1 == col.0 && x.2 == col.1) { u.inside.push((f, col.0, col.1)) } }
                    else if not { }
                    else if next.is_some_and(|x| x.sym("=") || x.sym("<=>") || x.is("in") || (x.is("is") && !t.get(i + n + 1).is_some_and(|x| x.is("not")))) || (before.is_some_and(|x| x.sym("=")) && !next.is_some_and(|x| matches!(x, T::Sym(s) if "+-*/%".contains(s.as_str())))) { add(&mut u.same, col) }
                    else if next.is_some_and(|x| [">", "<", ">=", "<="].iter().any(|s| x.sym(s)) || x.is("between")) { add(&mut u.range, col) }
                    else if next.is_some_and(|x| x.is("like")) {
                        match t.get(i + n + 1) { Some(T::Text(s)) if s.starts_with(['%', '_']) => add(&mut u.anywhere, col), Some(T::Text(_)) => add(&mut u.range, col), _ => {} }
                    }
                }
                i += n - 1;
            }
        }
        i += 1;
    }
    u.range.retain(|c| !u.same.contains(c));
    u
}

/// Would this index do the work of the wanted one? The first columns may stand in any order, as long as they
/// are all compared with "equals".
fn fits(have: &[String], want: &[String], same: usize) -> bool {
    if have.len() < want.len() { return false }
    let (mut a, mut b): (Vec<_>, Vec<_>) = (have[..same].to_vec(), want[..same].to_vec());
    a.iter_mut().chain(b.iter_mut()).for_each(|x| *x = x.to_lowercase());
    a.sort();
    b.sort();
    a == b && have[same..want.len()].iter().zip(&want[same..]).all(|(a, b)| a.eq_ignore_ascii_case(b))
}
/// The columns an index for this table should have, and how many of them are compared with "equals".
fn wanted(u: &Uses, table: &str) -> Vec<(Vec<String>, usize)> {
    let of = |v: &[(String, String)]| v.iter().filter(|c| c.0 == table).map(|c| c.1.clone()).collect::<Vec<_>>();
    let (mut same, range, order) = (of(&u.same), of(&u.range), of(&u.order));
    same.truncate(3);
    // With OR every side needs an index of its own.
    if u.or { return same.iter().map(|c| (vec![c.clone()], 1)).chain(range.iter().map(|c| (vec![c.clone()], 0))).take(2).collect() }
    let n = same.len();
    let all_order = !u.order.is_empty() && order.len() == u.order.len();
    let mut v = same;
    if let Some(r) = range.iter().find(|c| !v.contains(c)) { v.push(r.clone()) }
    else if all_order && (n > 0 || u.limit) { for c in order { if !v.contains(&c) && v.len() < 4 { v.push(c) } } }
    if v.is_empty() { vec![] } else { vec![(v, n)] }
}

fn heavy(kind: &str) -> bool { let k = kind.to_lowercase(); k.contains("text") || k.contains("blob") || k.starts_with("json") }
/// How much of a column goes into the index. Long texts go in by their beginning.
fn part(kind: &str, many: usize) -> i64 {
    if heavy(kind) { return 100 }
    let n: i64 = kind.to_lowercase().strip_prefix("varchar(").and_then(|r| r.split(')').next()?.parse().ok()).unwrap_or(0);
    if n > 700 || (n > 191 && many > 3) { 191 } else { 0 }
}
fn quoted(n: &str) -> String { format!("`{}`", n.replace('`', "``")) }
/// The statement that adds an index.
pub fn add_index(table: &str, cols: &[(String, i64)], taken: &[String]) -> String {
    let base: String = format!("idx_{}", cols.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join("_")).chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).take(56).collect();
    let name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}_{n}"))).find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n))).unwrap();
    format!("ALTER TABLE {} ADD INDEX {} ({})", quoted(table), quoted(&name), cols.iter().map(|(c, n)| if *n > 0 { format!("{}({n})", quoted(c)) } else { quoted(c) }).collect::<Vec<_>>().join(", "))
}
/// The names of the indexes of one table in `mysql::schema`.
pub fn index_names(table: &Value) -> Vec<String> { table["indexes"].as_array().into_iter().flatten().map(|i| i.s("name")).collect() }

/// What was slow in one database, why, and what would help.
pub async fn look(app: &S, d: &Value) -> Result<Value, E> {
    let (db, user, pass) = (d.s("name"), d.s("console_user"), app.vault.unseal(&d.s("console_pass")));
    let mut list = app.db.rows("SELECT id,sql,sample,n,total_ms,max_ms,looked,sent,first,at FROM slow_queries WHERE database_id=? ORDER BY total_ms DESC LIMIT 40", [d.i("id")])?;
    let tables = if list.is_empty() { json!([]) } else { mysql::schema(app, &db, &user, &pass).await? };
    let tables = tables.as_array().cloned().unwrap_or_default();
    let has: Has = tables.iter().map(|t| (t.s("name"), t["columns"].as_array().into_iter().flatten().map(|c| (c.s("name"), c.s("type"))).collect())).collect();
    let mut c = if list.is_empty() { None } else { Some(mysql::connect(app, &user, &pass, Some(&db)).await?) };
    if let Some(c) = &mut c { let _ = c.query_drop("SET SESSION max_statement_time=5").await; }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    for q in &mut list {
        let sample = app.vault.unseal(&q.s("sample"));
        q.as_object_mut().map(|o| o.remove("sample"));
        q["avg_ms"] = json!(q.i("total_ms") / q.i("n").max(1));
        let whole = sample.len() < SAMPLE && !sample.is_empty() && std::time::Instant::now() < end;
        let plan = match &mut c { Some(c) if whole => mysql::ask(c, &format!("EXPLAIN {}", sample.trim_end_matches([';', ' ', '\n'])), Some(vec![]), 500).await.ok(), _ => None };
        let (tips, index) = advise(&tokens(&sample), &has, &tables, plan.as_ref(), q);
        q["tips"] = json!(tips);
        q["index"] = json!(index);
    }
    Ok(json!({"queries": list, "slow": slow(), "days": super::options::SLOW_DAYS.get()}))
}
fn advise(t: &[T], has: &Has, tables: &[Value], plan: Option<&Value>, q: &Value) -> (Vec<String>, Vec<Value>) {
    let u = read(t, has);
    let (mut tips, mut index) = (vec![], vec![]);
    let col = |p: &Value, n: &str| -> String { p["columns"].as_array().and_then(|a| a.iter().position(|c| c.as_str().is_some_and(|c| c.eq_ignore_ascii_case(n)))).map(|i| i.to_string()).unwrap_or_default() };
    let mut read_whole: Vec<(String, i64, bool)> = vec![];
    if let Some(p) = plan {
        let at = |n: &str| col(p, n).parse::<usize>().ok();
        for r in p["rows"].as_array().into_iter().flatten() {
            let get = |n: &str| at(n).and_then(|i| r[i].as_str()).unwrap_or("").to_string();
            let short = get("table");
            let Some(real) = u.tables.iter().find(|x| x.0.eq_ignore_ascii_case(&short)).map(|x| x.1.clone()) else { continue };
            let (kind, rows, extra) = (get("type"), get("rows").parse::<i64>().unwrap_or(0), get("Extra"));
            let whole = matches!(kind.as_str(), "ALL" | "index");
            let sorts = extra.contains("Using filesort") || extra.contains("Using temporary");
            if whole && rows >= SMALL { tips.push(format!("Reads the whole table {real}, about {rows} rows")) }
            if sorts && rows >= SMALL { tips.push(format!("Sorts about {rows} rows of {real} for every request")) }
            if (whole || sorts) && rows >= SMALL { read_whole.push((real, rows, whole)) }
        }
    }
    for (table, _, whole) in &read_whole {
        let Some(info) = tables.iter().find(|x| x.s("name") == *table) else { continue };
        let have: Vec<Vec<String>> = info["indexes"].as_array().into_iter().flatten().map(|i| i.s("columns").split(", ").map(String::from).collect()).collect();
        for (want, same) in wanted(&u, table) {
            if have.iter().any(|h| fits(h, &want, same)) { if *whole && tips.len() < 6 { tips.push(format!("{table} already has an index for this. Most of its rows probably match, so ask for fewer of them.")) } continue }
            let kinds = &has[table];
            let cols: Vec<(String, i64)> = want.iter().map(|c| (c.clone(), kinds.iter().find(|k| k.0 == *c).map(|k| part(&k.1, want.len())).unwrap_or(0))).collect();
            let sql = add_index(table, &cols, &index_names(info));
            if !index.iter().any(|x: &Value| x["sql"] == sql) { index.push(json!({"table": table, "columns": cols.iter().map(|c| json!([c.0, c.1])).collect::<Vec<_>>(), "sql": sql})) }
        }
    }
    for (f, _, c) in &u.inside { tips.push(format!("{f}() around {c} keeps an index from being used. Compare the column itself, for example with a range.")) }
    for (_, c) in &u.anywhere { tips.push(format!("The search in {c} starts with %, so every row has to be read. Search from the beginning of the word, or use a full text index.")) }
    if tips.is_empty() && index.is_empty() && q.i("looked") > 1000 && q.i("looked") > q.i("sent").max(1) * 100 { tips.push(format!("Looks at {} rows to find {}", q.i("looked"), q.i("sent"))) }
    if q.i("sent") > 5000 { tips.push(format!("Fetches {} rows at once. Ask for one page of them with LIMIT.", q.i("sent"))) }
    if tips.is_empty() && index.is_empty() { tips.push("The way it is asked looks fine. The server may have been busy, or the query waited for another one.".into()) }
    let mut seen = std::collections::HashSet::new();
    tips.retain(|x| seen.insert(x.clone()));
    tips.truncate(5);
    (tips, index)
}

/// Add an index after checking every name against the database. Large tables take a while: then it goes on by itself.
pub async fn index(app: &S, d: &Value, table: &str, cols: &[(String, i64)]) -> Result<(String, bool), E> {
    let (db, user, pass) = (d.s("name"), d.s("console_user"), app.vault.unseal(&d.s("console_pass")));
    let all = mysql::schema(app, &db, &user, &pass).await?;
    let info = all.as_array().into_iter().flatten().find(|t| t.s("name") == table && t.s("view") != "1").ok_or_else(|| bad("This table is not there any more"))?;
    if cols.is_empty() || cols.len() > 5 || cols.iter().any(|(c, n)| !(0..=255).contains(n) || !info["columns"].as_array().into_iter().flatten().any(|x| x.s("name") == *c)) { return Err(bad("This column is not there any more")) }
    let want: Vec<String> = cols.iter().map(|c| c.0.clone()).collect();
    if info["indexes"].as_array().into_iter().flatten().any(|i| fits(&i.s("columns").split(", ").map(String::from).collect::<Vec<_>>(), &want, 0)) { return Err(bad("The table already has this index")) }
    let job = format!("index-{}", d.i("id"));
    if app.job_running(&job) { return Err(bad("An index is being added to this database right now")) }
    let sql = add_index(table, cols, &index_names(info));
    app.job(&job, "running", 0, &sql);
    let (a, j, s, id, t) = (app.clone(), job.clone(), sql.clone(), d.i("id"), table.to_lowercase());
    let mut work = tokio::spawn(async move {
        let r = async { mysql::connect(&a, &user, &pass, Some(&db)).await?.query_drop(&s).await.map_err(mysql::sql_err) }.await;
        match &r {
            Ok(_) => {
                // Times from before say nothing any more about queries on this table.
                for q in a.db.rows("SELECT id,sql FROM slow_queries WHERE database_id=?", [id]).unwrap_or_default() {
                    if tokens(&q.s("sql")).iter().any(|x| matches!(x, T::Word(w) | T::Quoted(w) if w.to_lowercase() == t)) { let _ = a.db.exec("DELETE FROM slow_queries WHERE id=?", [q.i("id")]); }
                }
                a.job(&j, "done", 100, "Index added")
            }
            Err(e) => a.job(&j, "failed", 0, e.message()),
        }
        r
    });
    match tokio::time::timeout(std::time::Duration::from_secs(20), &mut work).await {
        Ok(r) => r?.map(|_| (sql, false)),
        Err(_) => Ok((sql, true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn has() -> Has {
        let t = |c: &[(&str, &str)]| c.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        HashMap::from([
            ("orders".into(), t(&[("id", "int"), ("user_id", "int"), ("status", "varchar(20)"), ("created_at", "datetime"), ("note", "text")])),
            ("users".into(), t(&[("id", "int"), ("email", "varchar(255)"), ("name", "varchar(800)")])),
        ])
    }
    fn best(sql: &str, table: &str) -> Vec<(Vec<String>, usize)> { wanted(&read(&tokens(sql), &has()), table) }
    fn one(sql: &str, table: &str, want: &[&str], same: usize) { assert_eq!(best(sql, table), vec![(want.iter().map(|s| s.to_string()).collect(), same)], "{sql}") }
    #[test]
    fn shapes() {
        assert_eq!(shape("SELECT * FROM a WHERE x IN (1, 2,3) AND n='it''s' -- hi\n LIMIT 10").unwrap(), "SELECT * FROM a WHERE x IN (?) AND n = ? LIMIT ?");
        assert_eq!(shape("select `a`.`b` from t where c = \"x\\\"y\";"), shape("select a.b from t /* 1 */ where c=5"));
        assert_eq!(shape("INSERT INTO t VALUES (1,'a'),(2,'b'),(3,'c')").unwrap(), "INSERT INTO t VALUES (?)");
        for x in ["SELECT /*!40001 SQL_NO_CACHE */ * FROM t", "ALTER TABLE t ADD x INT", "SET PASSWORD = 'secret'", "", "("] { assert!(shape(x).is_none(), "{x}") }
    }
    #[test]
    fn finds_the_columns() {
        one("SELECT * FROM orders WHERE user_id=5", "orders", &["user_id"], 1);
        one("SELECT * FROM orders o WHERE o.created_at > '2026-01-01' AND o.status = 'new'", "orders", &["status", "created_at"], 1);
        one("SELECT * FROM `orders` WHERE `user_id` = 3 ORDER BY created_at DESC LIMIT 20", "orders", &["user_id", "created_at"], 1);
        one("SELECT * FROM orders ORDER BY created_at DESC LIMIT 20", "orders", &["created_at"], 0);
        one("SELECT u.email FROM users AS u JOIN orders o ON o.user_id = u.id WHERE u.email LIKE 'a%'", "orders", &["user_id"], 1);
        one("UPDATE orders SET status='x' WHERE note='y'", "orders", &["note"], 1);
        one("SELECT * FROM users WHERE id IN (SELECT user_id FROM orders WHERE status='new')", "orders", &["status"], 1);
        assert_eq!(best("SELECT * FROM orders WHERE user_id=1 OR status='x'", "orders").len(), 2, "both sides of OR");
        assert!(best("SELECT * FROM orders", "orders").is_empty());
        assert!(best("SELECT * FROM orders WHERE status <> 'x' AND user_id NOT IN (1)", "orders").is_empty());
    }
    #[test]
    fn sees_what_no_index_helps() {
        let u = read(&tokens("SELECT * FROM orders WHERE DATE(created_at)='2026-01-01' AND note LIKE '%x%'"), &has());
        assert_eq!((u.inside.len(), u.anywhere.len(), u.same.len(), u.range.len()), (1, 1, 0, 0));
    }
    #[test]
    fn knows_indexes_that_are_there() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(fits(&v("a b"), &v("a"), 1) && fits(&v("b a c"), &v("a b c"), 2) && !fits(&v("a"), &v("a b"), 1) && !fits(&v("c a"), &v("a c"), 1));
        assert_eq!(add_index("a`b", &[("x".into(), 0), ("y".into(), 100)], &["idx_x_y".into()]), "ALTER TABLE `a``b` ADD INDEX `idx_x_y_2` (`x`, `y`(100))");
    }
    #[test]
    fn survives_anything() { for s in ["SELECT 'a", "SELECT `", "/*", "\\", "SELECT * FROM", "SELECT a.b.c.d FROM a.b.", "))))((((", "select . from , , where ="] { let t = tokens(s); read(&t, &has()); shape(s); } }
}
