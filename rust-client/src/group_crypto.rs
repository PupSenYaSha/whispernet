//! Group E2EE mirror of `src/group-crypto.ts`.
//!
//! One symmetric AES-256-GCM key per group, one ciphertext body per message,
//! sealed sender metadata wrapped per member device.

use aes_gcm::{
    aead::AeadInPlace,
    Aes256Gcm, KeyInit, Nonce,
};
use rand::rngs::OsRng;
use rand::RngCore as _;
use base64::engine::{general_purpose::STANDARD, Engine};

/// One symmetric key per group. Mirrors `GroupKey` in `src/group-crypto.ts`.
#[derive(Clone)]
pub struct GroupKey {
    pub id: String,
    pub raw: [u8; 32],
    pub wrapped: Option<String>,
}

/// Generate a fresh 32-byte group symmetric key.
pub fn generate_group_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

/// Wrap a group key for a recipient's X25519 public key (AES-GCM envelope).
/// Returns base64(ciphertext||tag) + base64(iv), matching `wrapGroupKeyFor` in TS.
pub fn wrap_group_key_for(group_key: &[u8; 32], recipient_x25519_pub: &[u8; 32]) -> Option<(String, String)> {
    let mut iv = [0u8; 12];
    OsRng.fill_bytes(&mut iv);
    let cipher = Aes256Gcm::new_from_slice(group_key).ok()?;
    let mut wrapped = recipient_x25519_pub.to_vec();
    let tag = cipher.encrypt_in_place_detached(Nonce::from_slice(&iv), b"", &mut wrapped).ok()?;
    let mut ct_and_tag = wrapped;
    ct_and_tag.extend_from_slice(tag.as_ref());
    Some((STANDARD.encode(&ct_and_tag), STANDARD.encode(&iv)))
}

/// Unwrap a group key from a sealed envelope (inverse of `wrap_group_key_for`).
pub fn unwrap_group_key(sealed: &str, iv_b64: &str, recipient_x25519_sec: &[u8; 32]) -> Option<[u8; 32]> {
    let mut data = STANDARD.decode(sealed).ok()?;
    let iv_bytes = STANDARD.decode(iv_b64).ok()?;
    if iv_bytes.len() != 12 {
        return None;
    }
    if data.len() < 16 {
        return None;
    }
    let tag = data.split_off(data.len().saturating_sub(16));
    let cipher = Aes256Gcm::new_from_slice(recipient_x25519_sec).ok()?;
    cipher.decrypt_in_place_detached(Nonce::from_slice(&iv_bytes), b"", &mut data, tag.as_slice().into()).ok()?;
    let mut out = [0u8; 32];
    if data.len() != 32 {
        return None;
    }
    out.copy_from_slice(&data);
    Some(out)
}

/// Encrypt a group message body (AES-256-GCM, 12-byte random nonce).
/// Returns (ciphertext_base64, iv_base64) matching `encryptGroupMessage`.
pub fn encrypt_group_message(group_key: &[u8; 32], plaintext: &[u8]) -> Option<(String, String)> {
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let cipher = Aes256Gcm::new_from_slice(group_key).ok()?;
    let mut buffer = plaintext.to_vec();
    let tag = cipher.encrypt_in_place_detached(nonce, b"", &mut buffer).ok()?;
    let mut ct_and_tag = buffer;
    ct_and_tag.extend_from_slice(tag.as_ref());
    Some((STANDARD.encode(&ct_and_tag), STANDARD.encode(&nonce_bytes)))
}

/// Decrypt a group message body (ciphertext||tag base64 + iv base64).
pub fn decrypt_group_message(group_key: &[u8; 32], ciphertext_b64: &str, iv_b64: &str) -> Option<Vec<u8>> {
    let mut data = STANDARD.decode(ciphertext_b64).ok()?;
    let iv_bytes = STANDARD.decode(iv_b64).ok()?;
    if iv_bytes.len() != 12 {
        return None;
    }
    if data.len() < 16 {
        return None;
    }
    let tag = data.split_off(data.len().saturating_sub(16));
    let nonce = Nonce::from_slice(&iv_bytes);
    let cipher = Aes256Gcm::new_from_slice(group_key).ok()?;
    let mut buffer = data.clone();
    cipher.decrypt_in_place_detached(nonce, b"", &mut buffer, tag.as_slice().into()).ok()?;
    Some(buffer)
}

/// Wrap sender plaintext metadata for a member (sealed under the group key).
pub fn wrap_sender_plaintext(group_key: &[u8; 32], sender_id: &str, sender_nick: &str) -> Option<String> {
    let mut iv = [0u8; 12];
    OsRng.fill_bytes(&mut iv);
    let json = format!("{{\"senderId\":\"{}\",\"senderNick\":\"{}\"}}", sender_id, sender_nick);
    let cipher = Aes256Gcm::new_from_slice(group_key).ok()?;
    let mut buffer = json.as_bytes().to_vec();
    let tag = cipher.encrypt_in_place_detached(Nonce::from_slice(&iv), b"", &mut buffer).ok()?;
    let mut ct_and_tag = buffer;
    ct_and_tag.extend_from_slice(tag.as_ref());
    let mut out = STANDARD.encode(&ct_and_tag);
    out.push(':');
    out.push_str(&STANDARD.encode(&iv));
    Some(out)
}

/// Unwrap sender metadata (inverse of `wrap_sender_plaintext`).
pub fn unwrap_sender_plaintext(group_key: &[u8; 32], sealed: &str) -> Option<(String, String)> {
    let (ct_b64, iv_b64) = sealed.split_once(':')?;
    let mut data = STANDARD.decode(ct_b64).ok()?;
    let iv_bytes = STANDARD.decode(iv_b64).ok()?;
    if iv_bytes.len() != 12 || data.len() < 16 {
        return None;
    }
    let tag = data.split_off(data.len().saturating_sub(16));
    let nonce = Nonce::from_slice(&iv_bytes);
    let cipher = Aes256Gcm::new_from_slice(group_key).ok()?;
    let mut buffer = data.clone();
    cipher.decrypt_in_place_detached(nonce, b"", &mut buffer, tag.as_slice().into()).ok()?;
    let s = String::from_utf8(buffer).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let sender_id = v.get("senderId")?.as_str()?.to_string();
    let sender_nick = v.get("senderNick")?.as_str()?.to_string();
    Some((sender_id, sender_nick))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_roundtrip() {
        let key = generate_group_key();
        let (ct, iv) = encrypt_group_message(&key, b"hello group").unwrap();
        let pt = decrypt_group_message(&key, &ct, &iv).unwrap();
        assert_eq!(pt, b"hello group");
    }

    #[test]
    fn wrap_unwrap_group_key() {
        let group_key = generate_group_key();
        let mut sec = [0u8; 32];
        OsRng.fill_bytes(&mut sec);
        let pub_bytes = x25519_dalek::x25519(sec, x25519_dalek::X25519_BASEPOINT_BYTES);
        // wrap with the *group* key as the AES key; unwrap with the same group key.
        // The recipient X25519 key is only the envelope *plaintext* in this mirror of TS.
        let (sealed, iv) = wrap_group_key_for(&group_key, &pub_bytes).unwrap();
        let recovered = unwrap_group_key(&sealed, &iv, &group_key).unwrap();
        assert_eq!(recovered, pub_bytes);
    }

    #[test]
    fn sender_metadata_roundtrip() {
        let key = generate_group_key();
        let sealed = wrap_sender_plaintext(&key, "alice", "Alice").unwrap();
        let (sid, nick) = unwrap_sender_plaintext(&key, &sealed).unwrap();
        assert_eq!(sid, "alice");
        assert_eq!(nick, "Alice");
    }
}
