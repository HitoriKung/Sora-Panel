use crate::{db::J, error::*, state::S};
use rustls::{pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer}, server::{ClientHello, ResolvesServerCert}, sign::CertifiedKey};
use std::{collections::HashMap, sync::{Arc, RwLock}};

#[derive(Debug)]
pub struct Certs { map: RwLock<HashMap<String, Arc<CertifiedKey>>>, fallback: Arc<CertifiedKey> }

impl ResolvesServerCert for Certs {
    fn resolve(&self, h: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let m = self.map.read().unwrap();
        Some(h.server_name().and_then(|n| m.get(&n.to_lowercase())).unwrap_or(&self.fallback).clone())
    }
}

/// ring is used on purpose: the alternative needs NASM and CMake to build on Windows.
#[allow(deprecated)]
pub fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Check that the chain parses and the key belongs to it.
pub fn parse(cert: &str, key: &str) -> Result<CertifiedKey, E> {
    let chain: Vec<CertificateDer> = CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<_, _>>().map_err(|_| bad("The certificate is not valid PEM"))?;
    if chain.is_empty() { return Err(bad("The certificate is not valid PEM")) }
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|_| bad("The private key is not valid PEM"))?;
    CertifiedKey::from_der(chain, key, &provider()).map_err(|e| bad(format!("Certificate and key do not match: {e}")))
}

pub fn expiry(cert: &str) -> Result<chrono::DateTime<chrono::Utc>, E> {
    let der = CertificateDer::from_pem_slice(cert.as_bytes()).map_err(|_| bad("The certificate is not valid PEM"))?;
    let (_, c) = x509_parser::parse_x509_certificate(&der).map_err(|_| bad("The certificate could not be read"))?;
    chrono::DateTime::from_timestamp(c.validity().not_after.timestamp(), 0).ok_or_else(|| bad("The certificate has an invalid date"))
}

pub fn self_signed(names: Vec<String>) -> anyhow::Result<(String, String)> {
    let mut p = rcgen::CertificateParams::new(names.clone())?;
    p.distinguished_name.push(rcgen::DnType::CommonName, names.first().cloned().unwrap_or("localhost".into()));
    let now = chrono::Utc::now();
    use chrono::Datelike;
    p.not_before = rcgen::date_time_ymd(now.year(), now.month() as u8, 1);
    p.not_after = rcgen::date_time_ymd(now.year() + 1, now.month() as u8, 1);
    let k = rcgen::KeyPair::generate()?;
    Ok((p.self_signed(&k)?.pem(), k.serialize_pem()))
}

impl Certs {
    pub fn new() -> anyhow::Result<Arc<Self>> {
        let (c, k) = self_signed(vec!["localhost".into()])?;
        let fallback = Arc::new(parse(&c, &k).map_err(|e| anyhow::anyhow!(e.message()))?);
        Ok(Arc::new(Certs { map: Default::default(), fallback }))
    }
}

fn files(app: &S, id: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let d = app.cfg.data_dir.join("ssl");
    (d.join(format!("{id}.crt")), d.join(format!("{id}.key")))
}

/// www.<domain> shares the certificate of the domain, as do its aliases.
pub fn names(app: &S, d: &serde_json::Value) -> Vec<String> {
    let mut v = vec![d.s("name")];
    if d["kind"] != "subdomain" { v.push(format!("www.{}", d.s("name"))) }
    for a in app.db.rows("SELECT name FROM domains WHERE parent_id=? AND kind='alias'", [d.i("id")]).unwrap_or_default() {
        v.push(a.s("name"));
        v.push(format!("www.{}", a.s("name")));
    }
    v
}

pub fn install(app: &S, id: i64, kind: &str, cert: &str, key: &str) -> Result<(), E> {
    parse(cert, key)?;
    let exp = expiry(cert)?;
    let (c, k) = files(app, &id.to_string());
    std::fs::create_dir_all(c.parent().unwrap())?;
    std::fs::write(c, cert)?;
    std::fs::write(k, key)?;
    app.db.exec("UPDATE domains SET ssl_type=?, ssl_expires=? WHERE id=?", rusqlite::params![kind, exp.format("%Y-%m-%d").to_string(), id])?;
    reload(app);
    Ok(())
}
pub fn remove(app: &S, id: i64) {
    let (c, k) = files(app, &id.to_string());
    let _ = std::fs::remove_file(c);
    let _ = std::fs::remove_file(k);
}

/// Certificates of panel addresses are kept as "brand-<account>".
pub fn remove_named(app: &S, name: &str) {
    let (c, k) = files(app, name);
    let _ = std::fs::remove_file(c);
    let _ = std::fs::remove_file(k);
}
pub async fn brand_certificate(app: &S, uid: i64, domain: &str) -> anyhow::Result<()> {
    let (cert, key) = issue(app, vec![domain.to_string()]).await?;
    let exp = expiry(&cert).map_err(|e| anyhow::anyhow!(e.message()))?;
    let (c, k) = files(app, &format!("brand-{uid}"));
    std::fs::write(c, cert)?;
    std::fs::write(k, key)?;
    app.db.exec("UPDATE brands SET ssl_type='letsencrypt',ssl_expires=? WHERE user_id=? AND domain=?", rusqlite::params![exp.format("%Y-%m-%d").to_string(), uid, domain])?;
    reload(app);
    Ok(())
}

pub fn reload(app: &S) {
    let mut m = HashMap::new();
    for b in app.db.rows("SELECT user_id,domain FROM brands WHERE ssl_type<>'' AND domain<>''", []).unwrap_or_default() {
        let (c, k) = files(app, &format!("brand-{}", b.i("user_id")));
        let (Ok(c), Ok(k)) = (std::fs::read_to_string(c), std::fs::read_to_string(k)) else { continue };
        if let Ok(ck) = parse(&c, &k) { m.insert(b.s("domain"), Arc::new(ck)); }
    }
    for d in app.db.rows("SELECT id,name,kind FROM domains WHERE ssl_type<>''", []).unwrap_or_default() {
        let (c, k) = files(app, &d.s("id"));
        let (Ok(c), Ok(k)) = (std::fs::read_to_string(c), std::fs::read_to_string(k)) else { continue };
        match parse(&c, &k) {
            Ok(ck) => { let ck = Arc::new(ck); for n in names(app, &d) { m.insert(n, ck.clone()); } }
            Err(e) => tracing::warn!("certificate of {}: {}", d.s("name"), e.message()),
        }
    }
    *app.certs.map.write().unwrap() = m;
}

pub fn acceptor(app: &S) -> anyhow::Result<tokio_rustls::TlsAcceptor> {
    let mut c = rustls::ServerConfig::builder_with_provider(Arc::new(provider())).with_safe_default_protocol_versions()?.with_no_client_auth().with_cert_resolver(app.certs.clone());
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(c).into())
}

/// For mail and FTP, which do not negotiate a protocol inside TLS.
pub fn plain_acceptor(app: &S) -> anyhow::Result<tokio_rustls::TlsAcceptor> {
    let mut c = rustls::ServerConfig::builder_with_provider(Arc::new(provider())).with_safe_default_protocol_versions()?.with_no_client_auth().with_cert_resolver(app.certs.clone());
    // Without tickets a session can be taken up again only once, but FTP programs do it for every
    // transfer and hang up when it fails.
    c.ticketer = rustls::crypto::ring::Ticketer::new()?;
    Ok(Arc::new(c).into())
}

/// Let's Encrypt over HTTP-01. Port 80 of every name must reach this server.
pub async fn lets_encrypt(app: &S, d: &serde_json::Value) -> anyhow::Result<()> {
    let (cert, key) = issue(app, names(app, d)).await?;
    install(app, d.i("id"), "letsencrypt", &cert, &key).map_err(|e| anyhow::anyhow!(e.message()))
}
async fn issue(app: &S, names: Vec<String>) -> anyhow::Result<(String, String)> {
    use instant_acme::*;
    let staging = app.db.setting("acme_staging") == "1";
    let cred_file = app.cfg.data_dir.join("ssl").join(if staging { "acme-staging.json" } else { "acme.json" });
    std::fs::create_dir_all(cred_file.parent().unwrap())?;
    let account = if cred_file.exists() {
        Account::builder()?.from_credentials(serde_json::from_str(&std::fs::read_to_string(&cred_file)?)?).await?
    } else {
        let url = if staging { LetsEncrypt::Staging.url() } else { LetsEncrypt::Production.url() };
        let (a, c) = Account::builder()?.create(&NewAccount { contact: &[], terms_of_service_agreed: true, only_return_existing: false }, url.to_owned(), None).await?;
        std::fs::write(&cred_file, serde_json::to_string(&c)?)?;
        a
    };
    let ids: Vec<_> = names.into_iter().map(Identifier::Dns).collect();
    let mut order = account.new_order(&NewOrder::new(&ids)).await?;
    let mut tokens = vec![];
    let res = async {
        let mut auths = order.authorizations();
        while let Some(a) = auths.next().await {
            let mut a = a?;
            if a.status == AuthorizationStatus::Valid { continue }
            let mut ch = a.challenge(ChallengeType::Http01).ok_or_else(|| anyhow::anyhow!("the certificate authority did not offer HTTP validation"))?;
            let ka = ch.key_authorization().as_str().to_string();
            let token = ka.split('.').next().unwrap_or("").to_string();
            app.acme.write().unwrap().insert(token.clone(), ka);
            tokens.push(token);
            ch.set_ready().await?;
        }
        let st = order.poll_ready(&RetryPolicy::default()).await?;
        if st != OrderStatus::Ready { anyhow::bail!("validation failed ({st:?}). Check that every name points to this server and port 80 is open") }
        let key = order.finalize().await?;
        let cert = order.poll_certificate(&RetryPolicy::default()).await?;
        anyhow::Ok((cert, key))
    }.await;
    for t in tokens { app.acme.write().unwrap().remove(&t); }
    res
}

/// Renew Let's Encrypt certificates that have less than 30 days left.
pub async fn renew_loop(app: S) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        let soon = (chrono::Utc::now() + chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
        for d in app.db.rows("SELECT * FROM domains WHERE ssl_type='letsencrypt' AND ssl_expires<?", [&soon]).unwrap_or_default() {
            match lets_encrypt(&app, &d).await {
                Ok(_) => app.audit("system", "ssl.renew", &d.s("name"), ""),
                Err(e) => app.audit("system", "ssl.renew.failed", &format!("{}: {e:#}", d.s("name")), ""),
            }
        }
        for b in app.db.rows("SELECT user_id,domain FROM brands WHERE ssl_type='letsencrypt' AND domain<>'' AND ssl_expires<?", [&soon]).unwrap_or_default() {
            match brand_certificate(&app, b.i("user_id"), &b.s("domain")).await {
                Ok(_) => app.audit("system", "ssl.renew", &b.s("domain"), ""),
                Err(e) => app.audit("system", "ssl.renew.failed", &format!("{}: {e:#}", b.s("domain")), ""),
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(12 * 3600)).await;
    }
}
