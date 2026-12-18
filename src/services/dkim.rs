//! DKIM: every domain gets an RSA key, its public half goes into the DNS zone, and mail that
//! leaves the server is signed with it (rsa-sha256, relaxed/relaxed, RFC 6376).
use crate::{db::J, state::S};
use anyhow::{bail, Context};
use base64::Engine;
use sha2::{Digest, Sha256};

pub const SELECTOR: &str = "sora";
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;
/// Headers that are signed when the message has them.
const SIGNED: &[&str] = &["from", "reply-to", "subject", "date", "to", "cc", "message-id", "in-reply-to", "references", "mime-version", "content-type", "content-transfer-encoding"];

/// A new 2048 bit key: PKCS#8 DER of the private key and the public key as it goes into DNS.
fn generate() -> anyhow::Result<(Vec<u8>, String)> {
    let out = std::process::Command::new("openssl").args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-outform", "DER"]).output().context("openssl is needed to make DKIM keys")?;
    if !out.status.success() || out.stdout.is_empty() { bail!("openssl could not make a key") }
    let der = out.stdout;
    let mut p = std::process::Command::new("openssl").args(["pkey", "-inform", "DER", "-pubout", "-outform", "DER"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn()?;
    std::io::Write::write_all(p.stdin.as_mut().context("no stdin")?, &der)?;
    let o = p.wait_with_output()?;
    if !o.status.success() || o.stdout.is_empty() { bail!("openssl could not read the key") }
    pair(&der)?;
    Ok((der, B64.encode(o.stdout)))
}

/// OpenSSL writes PKCS#8 or, since 3.5 for genpkey with DER, a plain PKCS#1 key.
fn pair(der: &[u8]) -> anyhow::Result<ring::signature::RsaKeyPair> {
    ring::signature::RsaKeyPair::from_pkcs8(der).or_else(|_| ring::signature::RsaKeyPair::from_der(der)).map_err(|e| anyhow::anyhow!("unusable key: {e}"))
}

/// The TXT value of the DKIM record of a domain.
pub fn record(public: &str) -> String { format!("v=DKIM1; k=rsa; p={public}") }

/// Make sure a main domain has a key and, when its zone lives here, the DKIM and DMARC records.
pub fn ensure(app: &S, domain_id: i64) -> anyhow::Result<()> {
    let have = app.db.row("SELECT public FROM dkim_keys WHERE domain_id=?", [domain_id])?;
    let public = match have {
        Some(r) => r.s("public"),
        None => {
            let (der, public) = generate()?;
            app.db.exec("INSERT OR IGNORE INTO dkim_keys(domain_id,selector,private,public) VALUES(?,?,?,?)", rusqlite::params![domain_id, SELECTOR, app.vault.seal(&B64.encode(der)), public])?;
            public
        }
    };
    let mut changed = false;
    let name = format!("{SELECTOR}._domainkey");
    if app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=? AND name=? AND type='TXT'", rusqlite::params![domain_id, name])? == 0 {
        app.db.exec("INSERT INTO dns_records(domain_id,name,type,value,prio) VALUES(?,?,'TXT',?,0)", rusqlite::params![domain_id, name, record(&public)])?;
        changed = true;
    }
    if app.db.int("SELECT COUNT(*) FROM dns_records WHERE domain_id=? AND name='_dmarc' AND type='TXT'", [domain_id])? == 0 {
        app.db.exec("INSERT INTO dns_records(domain_id,name,type,value,prio) VALUES(?,'_dmarc','TXT','v=DMARC1; p=none; adkim=r; aspf=r',0)", [domain_id])?;
        changed = true;
    }
    if changed { super::dns::bump(app) }
    Ok(())
}

/// Give every main domain its key. Runs at start and is cheap once all have one.
pub fn ensure_all(app: &S) {
    for d in app.db.rows("SELECT id,name FROM domains WHERE kind='domain' AND id NOT IN (SELECT domain_id FROM dkim_keys)", []).unwrap_or_default() {
        if let Err(e) = ensure(app, d.i("id")) { tracing::warn!("DKIM key for {}: {e:#}", d.s("name")) }
    }
}

/// Lines end in CRLF, as signatures and SMTP expect.
pub fn crlf(raw: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(raw.len() + raw.len() / 40);
    for (i, &b) in raw.iter().enumerate() {
        if b == b'\n' && (i == 0 || raw[i - 1] != b'\r') { o.push(b'\r') }
        o.push(b);
    }
    o
}

fn squeeze(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' { space = true; continue }
        if space && !o.is_empty() { o.push(' ') }
        space = false;
        o.push(c);
    }
    o
}
fn body_relaxed(body: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(body);
    let mut lines: Vec<String> = text.split("\r\n").map(|l| { let s = squeeze(l); if l.starts_with([' ', '\t']) && !s.is_empty() { format!(" {s}") } else { s } }).collect();
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) { lines.pop(); }
    if lines.is_empty() { return vec![] }
    let mut o = lines.join("\r\n").into_bytes();
    o.extend_from_slice(b"\r\n");
    o
}
fn header_relaxed(name: &str, value: &str) -> String {
    format!("{}:{}", name.trim().to_lowercase(), squeeze(&value.replace("\r\n", "")).trim())
}
/// The header fields of a message as (name, value without the colon), folded lines joined.
fn headers(head: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in head.split("\r\n") {
        if line.starts_with([' ', '\t']) {
            if let Some(l) = out.last_mut() { l.1.push_str("\r\n"); l.1.push_str(line) }
        } else if let Some((n, v)) = line.split_once(':') {
            out.push((n.to_string(), v.to_string()));
        }
    }
    out
}

/// The domain of the From header, or of the envelope sender.
pub fn author_domain(raw: &[u8], envelope: &str) -> String {
    let from = mail_parser::MessageParser::default().parse_headers(raw).and_then(|p| p.from().and_then(|f| f.first()).and_then(|a| a.address().map(|s| s.to_string())));
    from.unwrap_or_else(|| envelope.to_string()).rsplit_once('@').map(|(_, d)| d.to_lowercase()).unwrap_or_default()
}

/// A DKIM-Signature header for the message with the key of `domain`.
pub fn signature(der: &[u8], domain: &str, raw: &[u8], now: i64) -> anyhow::Result<String> {
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n").context("the message has no body")?;
    let (head, body) = (String::from_utf8_lossy(&raw[..at]).to_string(), &raw[at + 4..]);
    let bh = B64.encode(Sha256::digest(body_relaxed(body)));
    let all = headers(&head);
    let mut names = vec![];
    let mut data = String::new();
    for want in SIGNED {
        if let Some((n, v)) = all.iter().rev().find(|(n, _)| n.trim().eq_ignore_ascii_case(want)) {
            data.push_str(&header_relaxed(n, v));
            data.push_str("\r\n");
            names.push(*want);
        }
    }
    if !names.contains(&"from") { bail!("the message has no From header") }
    let value = format!(" v=1; a=rsa-sha256; c=relaxed/relaxed; d={domain}; s={SELECTOR}; t={now}; h={}; bh={bh}; b=", names.join(":"));
    data.push_str(&header_relaxed("DKIM-Signature", &value));
    let key = pair(der)?;
    let mut sig = vec![0; key.public().modulus_len()];
    key.sign(&ring::signature::RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), data.as_bytes(), &mut sig).map_err(|_| anyhow::anyhow!("signing failed"))?;
    Ok(format!("DKIM-Signature:{value}{}\r\n", B64.encode(sig)))
}

/// Sign with the key of the author's domain when this server has one. Never fails the message.
pub fn sign(app: &S, envelope: &str, raw: &[u8]) -> Vec<u8> {
    let raw = crlf(raw);
    let domain = author_domain(&raw, envelope);
    let key = app.db.row("SELECT k.private FROM dkim_keys k JOIN domains d ON d.id=k.domain_id WHERE d.name=?", [&domain]).ok().flatten();
    let Some(key) = key else { return raw };
    let Ok(der) = B64.decode(app.vault.unseal(&key.s("private"))) else { return raw };
    match signature(&der, &domain, &raw, chrono::Utc::now().timestamp()) {
        Ok(h) => [h.into_bytes(), raw].concat(),
        Err(e) => {
            tracing::warn!("DKIM for {domain}: {e:#}");
            raw
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical() {
        assert_eq!(body_relaxed(b"Hi  there \t\r\n\r\n\r\n"), b"Hi there\r\n");
        assert_eq!(body_relaxed(b"\r\n\r\n"), b"");
        assert_eq!(body_relaxed(b"a\r\n b"), b"a\r\n b\r\n");
        assert_eq!(header_relaxed("Subject ", " Hello\r\n   world  "), "subject:Hello world");
        assert_eq!(crlf(b"a\nb\r\nc"), b"a\r\nb\r\nc");
        assert_eq!(author_domain(b"From: A <a@Example.COM>\r\n\r\nx", "b@other.net"), "example.com");
        let h = headers("From: a@b.c\r\nSubject: x\r\n y\r\nTo: z@b.c");
        assert_eq!(h.len(), 3);
        assert_eq!(h[1].1, " x\r\n y");
    }
    #[test]
    fn signs_with_a_new_key() {
        if std::process::Command::new("openssl").arg("version").output().is_err() { return }
        let (der, public) = generate().unwrap();
        assert!(public.len() > 300);
        let s = signature(&der, "example.com", b"From: a@example.com\r\nSubject: Hi\r\n\r\nHello\r\n", 1_800_000_000).unwrap();
        assert!(s.starts_with("DKIM-Signature: v=1; a=rsa-sha256;") && s.contains("d=example.com") && s.contains("s=sora"), "{s}");
    }
}
