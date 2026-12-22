//! Notifications on the screen of a device, also while the panel is closed (Web Push).
//!
//! Free and without any outside account: the panel signs each message with its own key (VAPID, RFC 8292),
//! encrypts it for the browser (RFC 8291) and hands it to the push service of that browser, which
//! Google, Mozilla, Apple and Microsoft run at no cost for every website.
use crate::{db::J, state::S};
use aes_gcm::{aead::{Aead, KeyInit}, Aes128Gcm, Nonce};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use ring::{agreement, rand::{SecureRandom, SystemRandom}, signature::{self, EcdsaKeyPair, KeyPair}};
use serde_json::json;

/// Push services of the browsers. Messages go nowhere else, so an address cannot be used to reach other servers.
const SERVICES: &[&str] = &["fcm.googleapis.com", "push.services.mozilla.com", "notify.windows.com", "push.apple.com"];

pub fn allowed(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint).ok().is_some_and(|u| u.scheme() == "https" && u.port().is_none() && u.host_str().is_some_and(|h| SERVICES.iter().any(|s| h == *s || h.ends_with(&format!(".{s}")))))
}

/// The key of this panel, made the first time it is needed and kept sealed.
fn key(app: &S) -> Option<EcdsaKeyPair> {
    static MAKE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKE.lock().unwrap_or_else(|e| e.into_inner());
    let rng = SystemRandom::new();
    let mut kept = app.db.setting("push_key");
    if kept.is_empty() {
        let doc = EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &rng).ok()?;
        kept = app.vault.seal(&B64.encode(doc.as_ref()));
        app.db.set_setting("push_key", &kept).ok()?;
    }
    let der = B64.decode(app.vault.unseal(&kept)).ok()?;
    EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng).ok()
}
/// What a browser needs to sign up (applicationServerKey).
pub fn public_key(app: &S) -> String { key(app).map(|k| B64.encode(k.public_key().as_ref())).unwrap_or_default() }

fn hmac(k: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Hmac<sha2::Sha256> as Mac>::new_from_slice(k).expect("any key length");
    for p in parts { m.update(p) }
    m.finalize().into_bytes().into()
}
/// The message, readable only by the browser that signed up (aes128gcm, one record).
fn seal(browser: &[u8], secret: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    let rng = SystemRandom::new();
    let mine = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).ok()?;
    let ours = mine.compute_public_key().ok()?.as_ref().to_vec();
    let shared = agreement::agree_ephemeral(mine, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, browser), |s| s.to_vec()).ok()?;
    let ikm = hmac(&hmac(secret, &[&shared]), &[b"WebPush: info\0", browser, &ours, &[1]]);
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).ok()?;
    let prk = hmac(&salt, &[&ikm]);
    let cek = hmac(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = hmac(&prk, &[b"Content-Encoding: nonce\0", &[1]]);
    let mut plain = text.to_vec();
    plain.push(2);
    let body = Aes128Gcm::new_from_slice(&cek[..16]).ok()?.encrypt(Nonce::from_slice(&nonce[..12]), plain.as_ref()).ok()?;
    let mut out = salt.to_vec();
    out.extend(4096u32.to_be_bytes());
    out.push(ours.len() as u8);
    out.extend(ours);
    out.extend(body);
    Some(out)
}
/// Proof for the push service that the message comes from this panel.
fn vapid(app: &S, k: &EcdsaKeyPair, endpoint: &str) -> Option<String> {
    let aud = reqwest::Url::parse(endpoint).ok()?.origin().ascii_serialization();
    let from = app.db.setting("mail_from");
    let host = app.db.setting("hostname");
    let sub = if super::mail::valid_address(&from) { format!("mailto:{from}") } else if !host.is_empty() { format!("https://{host}") } else { "mailto:admin@localhost".into() };
    let claims = json!({"aud": aud, "exp": chrono::Utc::now().timestamp() + 12 * 3600, "sub": sub});
    let msg = format!("{}.{}", B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#), B64.encode(claims.to_string()));
    let sig = k.sign(&SystemRandom::new(), msg.as_bytes()).ok()?;
    Some(format!("vapid t={msg}.{}, k={}", B64.encode(sig.as_ref()), B64.encode(k.public_key().as_ref())))
}

/// Send to every browser of an account. Browsers that left are forgotten.
pub fn send(app: &S, uid: i64, title: &str, body: &str, link: &str) {
    let subs = app.db.rows("SELECT id,endpoint,p256dh,auth,base FROM push_subs WHERE user_id=?", [uid]).unwrap_or_default();
    if subs.is_empty() { return }
    let lang = app.db.row("SELECT prefs FROM users WHERE id=?", [uid]).ok().flatten()
        .and_then(|u| serde_json::from_str::<serde_json::Value>(&u.s("prefs")).ok()).map(|p| p.s("lang")).unwrap_or_default();
    // A record holds 4096 bytes; the text is cut well below that.
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    // A brand without a logo shows none, rather than that of the panel.
    let brand = super::brand::of_user(app, uid);
    let icon = if !brand.s("logo").is_empty() { brand.s("logo") } else if brand.s("name").is_empty() { "/logo.svg".into() } else { String::new() };
    let (app, title, body, link) = (app.clone(), cut(title, 200), cut(body, 600), link.to_string());
    tokio::spawn(async move {
        let Some(k) = key(&app) else { return };
        let Ok(web) = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build() else { return };
        for s in subs {
            let end = s.s("endpoint");
            if !allowed(&end) { continue }
            let data = json!({"title": title, "body": body, "url": format!("{}/#/{link}", s.s("base")), "lang": lang, "icon": icon}).to_string();
            let (Ok(p), Ok(a)) = (B64.decode(s.s("p256dh").trim_end_matches('=')), B64.decode(s.s("auth").trim_end_matches('='))) else { continue };
            let (Some(sealed), Some(auth)) = (seal(&p, &a, data.as_bytes()), vapid(&app, &k, &end)) else { continue };
            let sent = web.post(&end).header("TTL", "86400").header("Urgency", "normal").header("Content-Encoding", "aes128gcm")
                .header("Content-Type", "application/octet-stream").header("Authorization", auth).body(sealed).send().await;
            match sent {
                Ok(r) if r.status() == 404 || r.status() == 410 => { let _ = app.db.exec("DELETE FROM push_subs WHERE id=?", [s.i("id")]); }
                Ok(r) if !r.status().is_success() => tracing::warn!("push to {}: {}", reqwest::Url::parse(&end).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default(), r.status()),
                Err(e) => tracing::warn!("push: {e}"),
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_push_services() {
        assert!(allowed("https://fcm.googleapis.com/fcm/send/abc"));
        assert!(allowed("https://updates.push.services.mozilla.com/wpush/v2/x"));
        assert!(allowed("https://web.push.apple.com/QK"));
        assert!(allowed("https://wns2-db5p.notify.windows.com/w/?token=1"));
        assert!(!allowed("http://fcm.googleapis.com/x"));
        assert!(!allowed("https://fcm.googleapis.com:8443/x"));
        assert!(!allowed("https://evil.com/fcm.googleapis.com"));
        assert!(!allowed("https://fcm.googleapis.com.evil.com/x"));
        assert!(!allowed("https://127.0.0.1/x"));
    }
    /// The browser side of RFC 8291, to prove that what is sealed can be opened.
    #[test]
    fn sealed_messages_open() {
        let rng = SystemRandom::new();
        let browser = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let bpub = browser.compute_public_key().unwrap().as_ref().to_vec();
        let secret = [7u8; 16];
        let out = seal(&bpub, &secret, b"hello").unwrap();
        let (salt, idlen) = (&out[..16], out[20] as usize);
        let server = &out[21..21 + idlen];
        let shared = agreement::agree_ephemeral(browser, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, server), |s| s.to_vec()).unwrap();
        let ikm = hmac(&hmac(&secret, &[&shared]), &[b"WebPush: info\0", &bpub, server, &[1]]);
        let prk = hmac(salt, &[&ikm]);
        let cek = hmac(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = hmac(&prk, &[b"Content-Encoding: nonce\0", &[1]]);
        let plain = Aes128Gcm::new_from_slice(&cek[..16]).unwrap().decrypt(Nonce::from_slice(&nonce[..12]), &out[21 + idlen..]).unwrap();
        assert_eq!(plain, b"hello\x02");
    }
}
