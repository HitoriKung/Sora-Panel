//! Small authoritative DNS server (UDP and TCP) for the zones in the panel. It never recurses.
use crate::{db::J, state::S};
use serde_json::Value;
use std::{net::{Ipv4Addr, Ipv6Addr}, sync::Arc, time::Duration};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, UdpSocket}, task::JoinHandle};

pub const TYPES: &[(&str, u16)] = &[("A", 1), ("NS", 2), ("CNAME", 5), ("MX", 15), ("TXT", 16), ("AAAA", 28), ("SRV", 33), ("CAA", 257)];
const SOA: u16 = 6;
const ANY: u16 = 255;

pub async fn start(app: &S) -> anyhow::Result<Vec<JoinHandle<()>>> {
    let at = (app.cfg.bind.as_str(), app.cfg.dns_port);
    let udp = Arc::new(UdpSocket::bind(at).await.map_err(|e| anyhow::anyhow!("port {}: {e}", at.1))?);
    let tcp = TcpListener::bind(at).await.map_err(|e| anyhow::anyhow!("port {}: {e}", at.1))?;
    let (a, b) = (app.clone(), app.clone());
    Ok(vec![
        tokio::spawn(async move {
            let (mut buf, mut slip) = ([0u8; 1500], false);
            loop {
                // Windows reports an unreachable earlier client here; that is not fatal
                let Ok((n, peer)) = udp.recv_from(&mut buf).await else { continue };
                // Too many questions from one network: the sender is probably forged. Every other one gets a
                // short "ask over TCP", which a real resolver does and a victim never sees grow.
                if a.is_denied(peer.ip()) { continue }
                if !super::guard::dns(&a, peer.ip()) {
                    slip = !slip;
                    if slip { if let Some(r) = short(&buf[..n]) { let _ = udp.send_to(&r, peer).await; } }
                    continue;
                }
                if matches!(parse(&buf[..n]), Some((_, ANY, _))) { if let Some(r) = short(&buf[..n]) { let _ = udp.send_to(&r, peer).await; } continue }
                if let Some(r) = answer(&a, &buf[..n], 512) {
                    let _ = udp.send_to(&r, peer).await;
                }
            }
        }),
        tokio::spawn(async move {
            let limit = Arc::new(tokio::sync::Semaphore::new(100));
            loop {
                let Ok((mut s, peer)) = tcp.accept().await else { tokio::time::sleep(Duration::from_millis(20)).await; continue };
                if b.is_denied(peer.ip()) || !super::guard::knock(&b, peer.ip()) { continue }
                let (app, Ok(p)) = (b.clone(), limit.clone().try_acquire_owned()) else { continue };
                tokio::spawn(async move {
                    let _p = p;
                    let _ = tokio::time::timeout(Duration::from_secs(10), async {
                        loop {
                            let n = s.read_u16().await? as usize;
                            let mut q = vec![0u8; n];
                            s.read_exact(&mut q).await?;
                            let Some(r) = answer(&app, &q, 65535) else { break };
                            s.write_u16(r.len() as u16).await?;
                            s.write_all(&r).await?;
                        }
                        Ok::<_, std::io::Error>(())
                    })
                    .await;
                });
            }
        }),
    ])
}

/// The question sent back with the mark "truncated", never longer than what was asked.
fn short(q: &[u8]) -> Option<Vec<u8>> {
    let (_, _, end) = parse(q)?;
    let mut r = q[..end].to_vec();
    r[2] = 0x86 | (q[2] & 1);
    r[3] = 0;
    r[6..12].fill(0);
    Some(r)
}

/// Question name and type; None when the packet is not a plain query.
fn parse(q: &[u8]) -> Option<(String, u16, usize)> {
    if q.len() < 12 || q[2] & 0xF8 != 0 || u16::from_be_bytes([q[4], q[5]]) != 1 {
        return None;
    }
    let (mut i, mut labels) = (12, vec![]);
    loop {
        let l = *q.get(i)? as usize;
        i += 1;
        if l == 0 {
            break;
        }
        if l > 63 {
            return None;
        }
        labels.push(String::from_utf8_lossy(q.get(i..i + l)?).to_lowercase());
        i += l;
    }
    let t = u16::from_be_bytes([*q.get(i)?, *q.get(i + 1)?]);
    q.get(i + 3)?;
    Some((labels.join("."), t, i + 4))
}

fn name(n: &str, out: &mut Vec<u8>) {
    for l in n.trim_end_matches('.').split('.').filter(|l| !l.is_empty()) {
        let b = &l.as_bytes()[..l.len().min(63)];
        out.push(b.len() as u8);
        out.extend_from_slice(b);
    }
    out.push(0);
}

/// Full host name of a record: "@" is the zone, a trailing dot means absolute.
pub fn fqdn(n: &str, zone: &str) -> String {
    let n = n.to_lowercase();
    if n == "@" || n.is_empty() {
        zone.into()
    } else if let Some(a) = n.strip_suffix('.') {
        a.into()
    } else if n == zone || n.ends_with(&format!(".{zone}")) {
        n
    } else {
        format!("{n}.{zone}")
    }
}
/// Host name on the right side of CNAME, MX, NS and SRV. Names with a dot are absolute.
fn target(v: &str, zone: &str) -> String {
    if v.contains('.') {
        v.trim_end_matches('.').to_lowercase()
    } else {
        fqdn(v, zone)
    }
}

/// Binary form of a record value, or None if the value is malformed.
pub fn rdata(t: &str, v: &str, prio: i64, zone: &str) -> Option<Vec<u8>> {
    let mut o = vec![];
    match t {
        "A" => o.extend(v.parse::<Ipv4Addr>().ok()?.octets()),
        "AAAA" => o.extend(v.parse::<Ipv6Addr>().ok()?.octets()),
        "CNAME" | "NS" => name(&host(v, zone)?, &mut o),
        "MX" => {
            o.extend(u16::try_from(prio).ok()?.to_be_bytes());
            name(&host(v, zone)?, &mut o)
        }
        "SRV" => {
            let p: Vec<&str> = v.split_whitespace().collect();
            let [w, port, h] = p[..] else { return None };
            o.extend(u16::try_from(prio).ok()?.to_be_bytes());
            o.extend(w.parse::<u16>().ok()?.to_be_bytes());
            o.extend(port.parse::<u16>().ok()?.to_be_bytes());
            name(&host(h, zone)?, &mut o)
        }
        "TXT" => {
            let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v);
            if v.is_empty() || v.len() > 4000 {
                return None;
            }
            for c in v.as_bytes().chunks(255) {
                o.push(c.len() as u8);
                o.extend_from_slice(c);
            }
        }
        "CAA" => {
            let p: Vec<&str> = v.splitn(3, ' ').collect();
            let [flag, tag, val] = p[..] else { return None };
            if !["issue", "issuewild", "iodef"].contains(&tag) {
                return None;
            }
            o.push(flag.parse().ok()?);
            o.push(tag.len() as u8);
            o.extend(tag.bytes());
            o.extend(val.trim_matches('"').bytes());
        }
        _ => return None,
    }
    Some(o)
}
fn host(v: &str, zone: &str) -> Option<String> {
    let h = target(v, zone);
    valid_name(&h).then_some(h)
}
pub fn valid_name(h: &str) -> bool {
    !h.is_empty() && h.len() < 254 && h.split('.').all(|l| !l.is_empty() && l.len() < 64 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

fn record(n: &str, t: u16, ttl: i64, data: &[u8], out: &mut Vec<u8>) {
    name(n, out);
    out.extend(t.to_be_bytes());
    out.extend([0, 1]);
    out.extend((ttl.clamp(0, 604800) as u32).to_be_bytes());
    out.extend((data.len() as u16).to_be_bytes());
    out.extend(data);
}

fn answer(app: &S, q: &[u8], max: usize) -> Option<Vec<u8>> {
    let (qname, qtype, qend) = parse(q)?;
    // The closest zone wins: shop.example.com before example.com.
    let mut zone = None;
    let mut rest = qname.as_str();
    loop {
        if let Ok(Some(d)) = app.db.row("SELECT d.id,d.name FROM domains d WHERE d.name=? AND d.kind<>'subdomain'", [rest]) {
            zone = Some(d);
            break;
        }
        match rest.split_once('.') {
            Some((_, r)) => rest = r,
            None => break,
        }
    }
    let mut reply = q[..qend].to_vec();
    reply[2] = 0x80 | (q[2] & 1);
    reply[3] = 0;
    reply[6..12].fill(0);
    let Some(z) = zone.filter(|_| q[qend - 2..qend] == [0, 1]) else {
        reply[3] = 5; // refused: not our zone
        return Some(reply);
    };
    reply[2] |= 4; // authoritative
    let zn = z.s("name").to_lowercase();
    let recs = app.db.rows("SELECT * FROM dns_records WHERE domain_id=?", [z.i("id")]).unwrap_or_default();
    let head = reply.clone();
    let (ans, exists) = resolve(&recs, &zn, &qname, qtype);
    let mut count = [0u16; 2];
    for a in &ans {
        reply.extend(a);
        count[0] += 1;
    }
    let soa = soa(app, &zn);
    if qname == zn && (qtype == SOA || qtype == ANY) {
        record(&zn, SOA, 3600, &soa, &mut reply);
        count[0] += 1;
    }
    if count[0] == 0 {
        record(&zn, SOA, 300, &soa, &mut reply);
        count[1] = 1;
        if !exists && qname != zn {
            reply[3] = 3; // no such name
        }
    }
    reply[6..8].copy_from_slice(&count[0].to_be_bytes());
    reply[8..10].copy_from_slice(&count[1].to_be_bytes());
    if reply.len() > max {
        reply = head;
        reply[2] |= 2; // truncated: ask again over TCP
    }
    Some(reply)
}

/// Matching records (following CNAMEs inside the zone) and whether the name exists at all.
fn resolve(recs: &[Value], zone: &str, qname: &str, qtype: u16) -> (Vec<Vec<u8>>, bool) {
    let (mut out, mut cur, mut exists) = (vec![], qname.to_string(), false);
    for _ in 0..8 {
        let mut hit: Vec<&Value> = recs.iter().filter(|r| fqdn(&r.s("name"), zone) == cur).collect();
        if hit.is_empty() && !recs.iter().any(|r| fqdn(&r.s("name"), zone).ends_with(&format!(".{cur}"))) {
            let mut p = cur.as_str();
            while let Some((_, r)) = p.split_once('.') {
                hit = recs.iter().filter(|x| fqdn(&x.s("name"), zone) == format!("*.{r}")).collect();
                if !hit.is_empty() || r == zone {
                    break;
                }
                p = r;
            }
        } else {
            exists = true;
        }
        exists |= !hit.is_empty();
        let mut next = None;
        for r in hit {
            let t = r.s("type");
            let Some((_, code)) = TYPES.iter().find(|(n, _)| *n == t) else { continue };
            if *code == qtype || qtype == ANY || *code == 5 {
                let Some(d) = rdata(&t, &r.s("value"), r.i("prio"), zone) else { continue };
                let mut b = vec![];
                record(&cur, *code, r.i("ttl"), &d, &mut b);
                out.push(b);
                if *code == 5 && qtype != 5 && qtype != ANY {
                    next = Some(target(&r.s("value"), zone));
                }
            }
        }
        match next {
            Some(n) if n == zone || n.ends_with(&format!(".{zone}")) => cur = n,
            _ => break,
        }
    }
    (out, exists)
}

fn soa(app: &S, zone: &str) -> Vec<u8> {
    let ns = app.db.setting("ns1");
    let mut o = vec![];
    name(if ns.is_empty() { zone } else { &ns }, &mut o);
    name(&format!("hostmaster.{zone}"), &mut o);
    let serial = app.db.int("SELECT CAST(value AS INTEGER) FROM settings WHERE key='dns_serial'", []).unwrap_or(1) as u32;
    for n in [serial, 7200, 1800, 1209600, 300] {
        o.extend(n.to_be_bytes());
    }
    o
}
pub fn bump(app: &S) {
    let _ = app.db.set_setting("dns_serial", &chrono::Utc::now().timestamp().to_string());
}

/// Records a new domain starts with.
pub fn defaults(app: &S, id: i64) {
    let ip = app.db.setting("server_ip");
    let ip = if ip.is_empty() { "127.0.0.1".into() } else { ip };
    let kind = if ip.contains(':') { "AAAA" } else { "A" };
    let mut v = vec![("@", kind, ip.clone(), 0), ("www", "CNAME", "@".into(), 0), ("ftp", "CNAME", "@".into(), 0), ("mail", kind, ip.clone(), 0), ("@", "MX", "mail".into(), 10)];
    v.push(("@", "TXT", format!("v=spf1 mx {}:{ip} ~all", if kind == "A" { "ip4" } else { "ip6" }), 0));
    for k in ["ns1", "ns2"] {
        let n = app.db.setting(k);
        if !n.is_empty() {
            v.push(("@", "NS", n, 0));
        }
    }
    for (n, t, val, p) in v {
        let _ = app.db.exec("INSERT INTO dns_records(domain_id,name,type,value,prio) VALUES(?,?,?,?,?)", rusqlite::params![id, n, t, val, p]);
    }
    if let Err(e) = super::dkim::ensure(app, id) { tracing::warn!("DKIM: {e:#}") }
    bump(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn values() {
        assert_eq!(rdata("A", "1.2.3.4", 0, "x.com").unwrap(), [1, 2, 3, 4]);
        assert!(rdata("A", "nope", 0, "x.com").is_none());
        assert_eq!(rdata("MX", "mail", 10, "x.com").unwrap()[..7], [0, 10, 4, b'm', b'a', b'i', b'l']);
        assert!(rdata("SRV", "5 5060 sip.x.com", 1, "x.com").is_some() && rdata("SRV", "5060", 1, "x.com").is_none());
        assert_eq!(rdata("TXT", &"a".repeat(300), 0, "x.com").unwrap().len(), 302);
        assert!(rdata("CAA", "0 issue \"letsencrypt.org\"", 0, "x.com").is_some());
    }
    #[test]
    fn lookups() {
        let r = |n: &str, t: &str, v: &str| json!({"name": n, "type": t, "value": v, "ttl": 60, "prio": 0});
        let z = [r("@", "A", "1.1.1.1"), r("www", "CNAME", "@"), r("*.dev", "A", "2.2.2.2")];
        assert_eq!(resolve(&z, "x.com", "x.com", 1).0.len(), 1);
        assert_eq!(resolve(&z, "x.com", "www.x.com", 1).0.len(), 2, "cname and its address");
        assert_eq!(resolve(&z, "x.com", "a.dev.x.com", 1).0.len(), 1, "wildcard");
        let (a, exists) = resolve(&z, "x.com", "nope.x.com", 1);
        assert!(a.is_empty() && !exists);
        assert!(resolve(&z, "x.com", "x.com", 28).1);
    }
    #[test]
    fn junk_packets() {
        for p in [&[][..], &[0; 12], &[0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 63, 1], &[255; 40]] {
            assert!(parse(p).is_none());
        }
    }
}
