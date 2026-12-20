//! Passkeys (WebAuthn): reading what a browser sends when a key is made, and checking its signature
//! at every sign-in. The private half never leaves the device of the person.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use ring::signature;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::{Mutex, OnceLock}};

/// How long somebody may take to answer the question of their device.
const LIFE: i64 = 300;

fn now() -> i64 { chrono::Utc::now().timestamp() }
pub fn decode(s: &str) -> Option<Vec<u8>> { B64.decode(s.trim_end_matches('=')).ok() }
pub fn encode(b: &[u8]) -> String { B64.encode(b) }

// ---- Challenges ----
// They carry their own time and stamp, so a flood of questions takes no memory. Only answered ones are kept.
fn stamp(purpose: &str, raw: &[u8]) -> Hmac<Sha256> {
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();
    let key = KEY.get_or_init(|| { let mut k = [0; 32]; rand::rng().fill_bytes(&mut k); k });
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac");
    m.update(purpose.as_bytes());
    m.update(b"|");
    m.update(raw);
    m
}
pub fn challenge(purpose: &str) -> String {
    let mut raw = [0u8; 24];
    raw[..8].copy_from_slice(&now().to_be_bytes());
    rand::rng().fill_bytes(&mut raw[8..]);
    let mut all = raw.to_vec();
    all.extend(stamp(purpose, &raw).finalize().into_bytes());
    encode(&all)
}
fn ours(challenge: &str, purpose: &str) -> bool {
    let Some(b) = decode(challenge).filter(|b| b.len() == 56) else { return false };
    let at = i64::from_be_bytes(b[..8].try_into().unwrap());
    (0..=LIFE).contains(&(now() - at)) && stamp(purpose, &b[..24]).verify_slice(&b[24..]).is_ok()
}
/// Each challenge opens the door once.
fn spend(challenge: &str) -> bool {
    static USED: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);
    let mut m = USED.lock().unwrap();
    let m = m.get_or_insert_default();
    m.retain(|_, t| now() - *t <= LIFE);
    m.insert(challenge.into(), now()).is_none()
}

// ---- CBOR, as much of it as authenticators use ----
#[derive(Debug, PartialEq)]
enum C { Int(i64), Bytes(Vec<u8>), Text(String), Map(Vec<(C, C)>), Other }
struct Reader<'a> { b: &'a [u8], at: usize }
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let r = self.b.get(self.at..end)?;
        self.at = end;
        Some(r)
    }
    fn item(&mut self, depth: u8) -> Option<C> {
        if depth > 8 { return None }
        let h = self.take(1)?[0];
        let n = match h & 31 {
            x @ 0..=23 => x as u64,
            24 => self.take(1)?[0] as u64,
            25 => u16::from_be_bytes(self.take(2)?.try_into().ok()?) as u64,
            26 => u32::from_be_bytes(self.take(4)?.try_into().ok()?) as u64,
            27 => u64::from_be_bytes(self.take(8)?.try_into().ok()?),
            _ => return None,
        };
        Some(match h >> 5 {
            0 => C::Int(i64::try_from(n).ok()?),
            1 => C::Int(-1 - i64::try_from(n).ok()?),
            2 => C::Bytes(self.take(usize::try_from(n).ok()?)?.to_vec()),
            3 => C::Text(String::from_utf8(self.take(usize::try_from(n).ok()?)?.to_vec()).ok()?),
            4 => { for _ in 0..n { self.item(depth + 1)?; } C::Other }
            5 => {
                let mut m = vec![];
                for _ in 0..n { m.push((self.item(depth + 1)?, self.item(depth + 1)?)); }
                C::Map(m)
            }
            6 => self.item(depth + 1)?,
            _ => C::Other,
        })
    }
}
fn field<'a>(m: &'a C, k: &C) -> Option<&'a C> { match m { C::Map(v) => v.iter().find(|(x, _)| x == k).map(|(_, v)| v), _ => None } }
fn int(m: &C, k: i64) -> Option<i64> { match field(m, &C::Int(k))? { C::Int(n) => Some(*n), _ => None } }
fn bytes(m: &C, k: i64) -> Option<&Vec<u8>> { match field(m, &C::Int(k))? { C::Bytes(b) => Some(b), _ => None } }

/// The public key in our own short form: "es:", "ed:" or "rs:" and hex.
fn public(k: &C) -> Option<String> {
    Some(match (int(k, 1)?, int(k, 3)?) {
        (2, -7) if int(k, -1)? == 1 => {
            let (x, y) = (bytes(k, -2)?, bytes(k, -3)?);
            (x.len() == 32 && y.len() == 32).then(|| format!("es:04{}{}", hex::encode(x), hex::encode(y)))?
        }
        (1, -8) if int(k, -1)? == 6 => { let x = bytes(k, -2)?; (x.len() == 32).then(|| format!("ed:{}", hex::encode(x)))? }
        (3, -257) => { let (n, e) = (bytes(k, -1)?, bytes(k, -2)?); ((256..=1024).contains(&n.len()) && e.len() <= 8).then(|| format!("rs:{}:{}", hex::encode(n), hex::encode(e)))? }
        _ => return None,
    })
}
fn signed(key: &str, msg: &[u8], sig: &[u8]) -> bool {
    let un = |s: &str| hex::decode(s).unwrap_or_default();
    match key.split_once(':') {
        Some(("es", k)) => signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, un(k)).verify(msg, sig).is_ok(),
        Some(("ed", k)) => signature::UnparsedPublicKey::new(&signature::ED25519, un(k)).verify(msg, sig).is_ok(),
        Some(("rs", k)) => k.split_once(':').is_some_and(|(n, e)| signature::RsaPublicKeyComponents { n: un(n), e: un(e) }.verify(&signature::RSA_PKCS1_2048_8192_SHA256, msg, sig).is_ok()),
        _ => false,
    }
}

/// The browser says what it was asked, and by which page. Both have to be ours.
fn asked(client: &[u8], kind: &str, purpose: &str, origin: &str) -> Option<String> {
    let c: Value = serde_json::from_slice(client).ok()?;
    let ch = c["challenge"].as_str()?.trim_end_matches('=').to_string();
    (c["type"] == kind && c["origin"] == origin && c["crossOrigin"] != true && ours(&ch, purpose)).then_some(ch)
}
/// The first part of what a device signs: for which name, and that the person was there (1) and
/// proved who they are with a finger, a face or a code (4).
fn present(auth: &[u8], rp: &str) -> bool { auth.len() >= 37 && auth[..32] == Sha256::digest(rp)[..] && auth[32] & 5 == 5 }

/// A new key: its id and its public half.
pub fn made(client: &[u8], attestation: &[u8], purpose: &str, origin: &str, rp: &str) -> Option<(String, String, u32)> {
    let ch = asked(client, "webauthn.create", purpose, origin)?;
    let top = Reader { b: attestation, at: 0 }.item(0)?;
    let C::Bytes(auth) = field(&top, &C::Text("authData".into()))? else { return None };
    // 64: the key follows. 16 bytes name the model of the device, which nobody needs to know here.
    if !present(auth, rp) || auth[32] & 64 == 0 { return None }
    let len = u16::from_be_bytes(auth.get(53..55)?.try_into().ok()?) as usize;
    let id = auth.get(55..55 + len).filter(|i| !i.is_empty() && i.len() <= 1023)?;
    let key = public(&Reader { b: &auth[55 + len..], at: 0 }.item(0)?)?;
    spend(&ch).then(|| (encode(id), key, u32::from_be_bytes(auth[33..37].try_into().unwrap())))
}
/// Is this the signature of the key? Gives back its counter.
pub fn proven(key: &str, client: &[u8], auth: &[u8], sig: &[u8], purpose: &str, origin: &str, rp: &str) -> Option<u32> {
    let ch = asked(client, "webauthn.get", purpose, origin)?;
    if !present(auth, rp) { return None }
    let mut msg = auth.to_vec();
    msg.extend(Sha256::digest(client));
    (signed(key, &msg, sig) && spend(&ch)).then(|| u32::from_be_bytes(auth[33..37].try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{rand::SystemRandom, signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING}};
    use serde_json::json;
    const RP: &str = "panel.example.com";
    const ORIGIN: &str = "https://panel.example.com";
    fn device() -> EcdsaKeyPair {
        let p = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new()).unwrap();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, p.as_ref(), &SystemRandom::new()).unwrap()
    }
    fn client(kind: &str, ch: &str, origin: &str) -> Vec<u8> { json!({"type": kind, "challenge": ch, "origin": origin, "crossOrigin": false}).to_string().into_bytes() }
    fn auth(rp: &str, flags: u8, n: u32) -> Vec<u8> { let mut a = Sha256::digest(rp).to_vec(); a.push(flags); a.extend(n.to_be_bytes()); a }
    fn attest(k: &EcdsaKeyPair, rp: &str, flags: u8) -> Vec<u8> {
        let p = k.public_key().as_ref();
        let mut a = auth(rp, flags, 0);
        a.extend([0; 16]);
        a.extend([0, 4, 1, 2, 3, 4]);
        a.extend([0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32]);
        a.extend(&p[1..33]);
        a.extend([0x22, 0x58, 32]);
        a.extend(&p[33..65]);
        let mut o = vec![0xa3, 0x63];
        o.extend(b"fmt"); o.push(0x64); o.extend(b"none"); o.push(0x67); o.extend(b"attStmt"); o.push(0xa0); o.push(0x68); o.extend(b"authData"); o.extend([0x58, a.len() as u8]); o.extend(a);
        o
    }
    fn answer(k: &EcdsaKeyPair, c: &[u8], a: &[u8]) -> Vec<u8> { let mut m = a.to_vec(); m.extend(Sha256::digest(c)); k.sign(&SystemRandom::new(), &m).unwrap().as_ref().to_vec() }

    #[test]
    fn makes_and_uses_a_key() {
        let k = device();
        let c = client("webauthn.create", &challenge("add:1"), ORIGIN);
        let (id, key, _) = made(&c, &attest(&k, RP, 0x45), "add:1", ORIGIN, RP).expect("a new key");
        assert_eq!(id, encode(&[1, 2, 3, 4]));
        assert!(made(&c, &attest(&k, RP, 0x45), "add:1", ORIGIN, RP).is_none(), "the same challenge twice");
        let (c, a) = (client("webauthn.get", &challenge("in"), ORIGIN), auth(RP, 5, 7));
        let s = answer(&k, &c, &a);
        assert!(proven(&key, &c, &a, &answer(&device(), &c, &a), "in", ORIGIN, RP).is_none(), "the key of somebody else");
        assert_eq!(proven(&key, &c, &a, &s, "in", ORIGIN, RP), Some(7));
        assert!(proven(&key, &c, &a, &s, "in", ORIGIN, RP).is_none(), "played again");
    }
    #[test]
    fn refuses_tricks() {
        let k = device();
        let key = made(&client("webauthn.create", &challenge("x"), ORIGIN), &attest(&k, RP, 0x45), "x", ORIGIN, RP).unwrap().1;
        let go = |c: Vec<u8>, a: Vec<u8>| proven(&key, &c, &a, &answer(&k, &c, &a), "in", ORIGIN, RP);
        let g = "webauthn.get";
        assert!(go(client(g, &challenge("in"), "https://evil.example"), auth(RP, 5, 1)).is_none(), "another page");
        assert!(go(client(g, &challenge("in"), ORIGIN), auth("evil.example", 5, 1)).is_none(), "another name");
        assert!(go(client(g, &challenge("in"), ORIGIN), auth(RP, 1, 1)).is_none(), "nobody proved who they are");
        assert!(go(client(g, &challenge("x"), ORIGIN), auth(RP, 5, 1)).is_none(), "a challenge for something else");
        assert!(go(client(g, &encode(&[0; 56]), ORIGIN), auth(RP, 5, 1)).is_none(), "a made-up challenge");
        assert!(go(client("webauthn.create", &challenge("in"), ORIGIN), auth(RP, 5, 1)).is_none(), "the wrong kind");
        assert!(go(client(g, &challenge("in"), ORIGIN), auth(RP, 5, 1)).is_some());
        for junk in [&[][..], &[0xff], &[0x5b, 255, 255, 255, 255, 255, 255, 255, 255], &[0xbb, 255, 255, 255, 255, 255, 255, 255, 255], &[0x81; 40]] {
            assert!(made(&client("webauthn.create", &challenge("x"), ORIGIN), junk, "x", ORIGIN, RP).is_none());
        }
    }
}
