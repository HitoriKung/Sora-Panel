//! Passwords, random tokens, TOTP and encryption of secrets kept in the database.
use aes_gcm::{aead::{Aead, KeyInit}, Aes256Gcm, Nonce};
use argon2::{password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use hmac::{Hmac, Mac};
use rand::{distr::Alphanumeric, Rng, RngCore};
use sha2::{Digest, Sha256};

pub fn random(n: usize) -> String {
    rand::rng().sample_iter(Alphanumeric).take(n).map(char::from).collect()
}
pub fn sha256(s: impl AsRef<[u8]>) -> String { hex::encode(Sha256::digest(s)) }

pub fn hash_password(p: &str) -> String {
    let mut raw = [0u8; 16];
    rand::rng().fill_bytes(&mut raw);
    let salt = SaltString::encode_b64(&raw).expect("salt");
    Argon2::default().hash_password(p.as_bytes(), &salt).expect("argon2").to_string()
}
pub fn verify_password(p: &str, hash: &str) -> bool {
    if foreign(hash) { return pwhash::unix::verify(p, hash) }
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok()).unwrap_or(false)
}
/// A password scrambled by another system (crypt with SHA-512, SHA-256, bcrypt or MD5) that may be used
/// here. One that asks for endless work is refused, it would keep the server busy at every sign-in.
pub fn foreign(hash: &str) -> bool {
    if hash.len() > 200 || !hash.is_ascii() { return false }
    let p: Vec<&str> = hash.split('$').collect();
    match p.as_slice() {
        ["", "1", _, h] => h.len() == 22,
        ["", "5" | "6", _, h] => h.len() > 40,
        ["", "5" | "6", r, _, h] => h.len() > 40 && r.strip_prefix("rounds=").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n <= 200_000),
        ["", "2a" | "2b" | "2y", c, h] => h.len() == 53 && c.parse::<u32>().is_ok_and(|c| (4..=12).contains(&c)),
        _ => false,
    }
}
pub async fn verify_async(p: String, hash: String) -> bool {
    // Each check takes 19 MB and real work on purpose. A few at a time, or guessing would be a flood too.
    static TURN: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let turn = TURN.get_or_init(|| tokio::sync::Semaphore::new(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(2, 8) / 2 + 1));
    if p.len() > 1000 { return false }
    let Ok(_turn) = turn.acquire().await else { return false };
    tokio::task::spawn_blocking(move || verify_password(&p, &hash)).await.unwrap_or(false)
}
/// A real hash to compare with when the account does not exist, so both answers take as long.
pub fn dummy_hash() -> String {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| hash_password("not a real password")).clone()
}

pub struct Vault(Aes256Gcm);
impl Vault {
    pub fn open(path: &std::path::Path) -> anyhow::Result<Self> {
        let key = if path.exists() { std::fs::read(path)? } else {
            let mut k = vec![0u8; 32];
            rand::rng().fill_bytes(&mut k);
            std::fs::write(path, &k)?;
            k
        };
        Ok(Vault(Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("secret.key is damaged"))?))
    }
    pub fn seal(&self, s: &str) -> String {
        if s.is_empty() { return String::new() }
        let mut n = [0u8; 12];
        rand::rng().fill_bytes(&mut n);
        let mut out = n.to_vec();
        out.extend(self.0.encrypt(Nonce::from_slice(&n), s.as_bytes()).expect("encrypt"));
        B64.encode(out)
    }
    pub fn unseal(&self, s: &str) -> String {
        let Ok(raw) = B64.decode(s) else { return String::new() };
        if raw.len() < 13 { return String::new() }
        self.0.decrypt(Nonce::from_slice(&raw[..12]), &raw[12..]).ok().and_then(|v| String::from_utf8(v).ok()).unwrap_or_default()
    }
}

const B32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
pub fn totp_secret() -> String { (0..32).map(|_| B32[rand::rng().random_range(0..32)] as char).collect() }
fn b32_decode(s: &str) -> Vec<u8> {
    let (mut buf, mut bits, mut out) = (0u32, 0, vec![]);
    for c in s.bytes() {
        let Some(v) = B32.iter().position(|b| *b == c.to_ascii_uppercase()) else { continue };
        buf = buf << 5 | v as u32;
        bits += 5;
        if bits >= 8 { bits -= 8; out.push((buf >> bits) as u8); buf &= (1 << bits) - 1; }
    }
    out
}
fn totp_at(secret: &str, step: u64) -> String {
    let mut m = <Hmac<sha1::Sha1> as Mac>::new_from_slice(&b32_decode(secret)).expect("hmac");
    m.update(&step.to_be_bytes());
    let h = m.finalize().into_bytes();
    let o = (h[19] & 15) as usize;
    let n = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]);
    format!("{:06}", n % 1_000_000)
}
/// Returns the matched time step, so the caller can refuse the same code twice.
pub fn totp_check(secret: &str, code: &str, last: i64) -> Option<i64> {
    let now = chrono::Utc::now().timestamp() / 30;
    (now - 1..=now + 1).find(|s| *s > last && totp_at(secret, *s as u64) == code.replace(' ', ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn totp_rfc6238() {
        // RFC 6238 SHA-1 vectors, last six digits
        let s = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(totp_at(s, 59 / 30), "287082");
        assert_eq!(totp_at(s, 1111111109 / 30), "081804");
    }
    #[test]
    fn vault_roundtrip() {
        let p = std::env::temp_dir().join(format!("sora-k-{}", random(8)));
        let v = Vault::open(&p).unwrap();
        assert_eq!(v.unseal(&v.seal("s3cret")), "s3cret");
        assert_eq!(v.unseal("garbage"), "");
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn password_roundtrip() {
        let h = hash_password("abc");
        assert!(verify_password("abc", &h) && !verify_password("abd", &h));
    }
}
