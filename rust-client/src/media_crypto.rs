//! Чанковое AES-GCM шифрование/дешифрование медиафайлов до 1 ГБ.
//!
//! 1:1 совместимо с `src/media-crypto.ts` (формат v3):
//! - заголовок: `PNG_PREFIX || u32(header_len) || JSON({ v: 3, iv: base64, size, chunk })`
//! - каждый чанк: `u32(ct_len) || AES-GCM(nonce=HKDF(base, index), AAD=chunkAad(index, size))`
//! - лимит: `MAX_ATTACHMENT_BYTES = 1000 * 1024 * 1024`

use aes_gcm::{
    aead::{AeadInPlace, KeyInit},
    Aes256Gcm, Key, Nonce, Tag,
};
use base64::engine::{general_purpose::STANDARD, Engine};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};

pub const CHUNK_BYTES: usize = 4 * 1024 * 1024;
pub const GCM_TAG_BYTES: usize = 16;
pub const MAX_ATTACHMENT_BYTES: usize = 1000 * 1024 * 1024;
pub const MAX_CHUNK_CIPHERTEXT: usize = CHUNK_BYTES + GCM_TAG_BYTES;
pub const MEDIA_FORMAT_V3: u32 = 3;

/// Обёртка метаданных вложения — то, что едет внутри E2EE-конверта (DM или группового)
/// рядом с шифртекстом: url на зашифрованный блоб + file_key/base_nonce для расшифровки.
/// 1:1 с `buildMediaTag`/`parseMediaTag` из `src/media-crypto.ts` (v3: PNG-обёртка чанков + HKDF nonce).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AttachmentEnvelope {
    pub url: String,
    pub file_key_b64: String,
    pub base_nonce_b64: String,
    pub size: u64,
    pub mime: String,
    pub filename: String,
}

impl AttachmentEnvelope {
    /// Сериализовать в JSON-строку для вложения в зашифрованное тело сообщения.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Разобрать из JSON-строки внутри расшифрованного тела.
    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

pub const PNG_PREFIX: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn chunk_aad(index: u32, size: u64) -> [u8; 12] {
    let mut aad = [0u8; 12];
    aad[0..4].copy_from_slice(&MEDIA_FORMAT_V3.to_be_bytes());
    aad[4..8].copy_from_slice(&index.to_be_bytes());
    aad[8..12].copy_from_slice(&(size as u32).to_be_bytes());
    aad
}

fn chunk_nonce(base_iv: &[u8; 12], index: u32) -> [u8; 12] {
    let mut okm = [0u8; 12];
    let prk = Sha256::digest(base_iv);
    let mut info = [0u8; 4];
    info.copy_from_slice(&index.to_be_bytes());
    let mut hmac = Sha256::new();
    hmac.update(&prk);
    hmac.update(&info);
    hmac.update(&[0x01u8]);
    let t = hmac.finalize();
    okm.copy_from_slice(&t[..12]);
    okm
}

/// Зашифровать медиафайл в v3-формат (PNG-обёртка + чанки AES-256-GCM, nonce=HKDF(base, index)).
/// Возвращает (поток_для_upload, file_key, base_nonce) — ключ и nonce обязаельно отправить
/// получателю внутри E2EE-конверта (DM `encrypted` / групповое тело), НЕ в открытом виде.
pub fn encrypt_file_stream(plaintext: &[u8]) -> Result<(Vec<u8>, [u8; 32], [u8; 12]), MediaCryptoError> {
    if plaintext.len() > MAX_ATTACHMENT_BYTES {
        return Err(MediaCryptoError::TooLarge);
    }
    let mut rng = OsRng;
    let mut base_iv = [0u8; 12];
    rng.fill_bytes(&mut base_iv);
    let mut key_bytes = [0u8; 32];
    rng.fill_bytes(&mut key_bytes);
    let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
    let cipher = Aes256Gcm::new(key);

    let mut out = Vec::with_capacity(plaintext.len() + 1024);
    out.extend_from_slice(PNG_PREFIX);

    let header_json = serde_json::json!({
        "v": MEDIA_FORMAT_V3,
        "iv": STANDARD.encode(&base_iv),
        "size": plaintext.len() as u64,
        "chunk": CHUNK_BYTES,
    });
    let header_bytes = header_json.to_string().into_bytes();
    out.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(&header_bytes);

    let mut offset = 0usize;
    let mut index: u32 = 0;
    let total_size = plaintext.len() as u64;

    while offset < plaintext.len() {
        let end = std::cmp::min(offset + CHUNK_BYTES, plaintext.len());
        let chunk_plain = &plaintext[offset..end];
        offset = end;

        let nonce_bytes = chunk_nonce(&base_iv, index);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = chunk_aad(index, total_size);

        let mut buffer = chunk_plain.to_vec();
        let tag = cipher.encrypt_in_place_detached(nonce, &aad, &mut buffer)?;
        let mut ct = buffer;
        ct.extend_from_slice(tag.as_ref());

        out.extend_from_slice(&(ct.len() as u32).to_be_bytes());
        out.extend_from_slice(&ct);
        index += 1;
    }
    Ok((out, key_bytes, base_iv))
}

pub fn decrypt_file_stream(stream: &[u8], raw_key: &[u8; 32]) -> Result<Vec<u8>, MediaCryptoError> {
    let start = find_png_end(stream).unwrap_or(0);
    let body = &stream[start..];
    let mut pos = 0usize;

    let read_u32 = |body: &[u8], pos: &mut usize| -> Result<u32, MediaCryptoError> {
        if *pos + 4 > body.len() {
            return Err(MediaCryptoError::Truncated);
        }
        let val = u32::from_be_bytes([body[*pos], body[*pos+1], body[*pos+2], body[*pos+3]]);
        *pos += 4;
        Ok(val)
    };

    let header_len = read_u32(body, &mut pos)?;
    if header_len == 0 || header_len > 4096 {
        return Err(MediaCryptoError::BadHeader);
    }
    if pos + header_len as usize > body.len() {
        return Err(MediaCryptoError::Truncated);
    }
    let header_bytes = &body[pos..pos + header_len as usize];
    pos += header_len as usize;

    let header: MediaHeader = serde_json::from_slice(header_bytes).map_err(|_| MediaCryptoError::BadHeader)?;
    if header.v != MEDIA_FORMAT_V3 {
        return Err(MediaCryptoError::UnsupportedVersion);
    }
    if header.size > MAX_ATTACHMENT_BYTES as u64 {
        return Err(MediaCryptoError::TooLarge);
    }

    let base_iv = STANDARD.decode(&header.iv).map_err(|_| MediaCryptoError::BadHeader)?;
    if base_iv.len() != 12 {
        return Err(MediaCryptoError::BadHeader);
    }
    let mut base_iv_arr = [0u8; 12];
    base_iv_arr.copy_from_slice(&base_iv);

    let key = Key::<Aes256Gcm>::from_slice(raw_key);
    let cipher = Aes256Gcm::new(key);

    let mut parts: Vec<Vec<u8>> = Vec::new();
    let mut produced: usize = 0;
    let mut index: u32 = 0;

    loop {
        if pos + 4 > body.len() {
            break;
        }
        let len = read_u32(body, &mut pos)?;
        if len == 0 {
            break;
        }
        if len as usize > MAX_CHUNK_CIPHERTEXT {
            return Err(MediaCryptoError::ChunkImplausible);
        }
        if produced + (len as usize).saturating_sub(GCM_TAG_BYTES) > header.size as usize {
            return Err(MediaCryptoError::Truncated);
        }
        if pos + len as usize > body.len() {
            return Err(MediaCryptoError::Truncated);
        }
        let ct = &body[pos..pos + len as usize];
        pos += len as usize;

        let nonce_bytes = chunk_nonce(&base_iv_arr, index);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let aad = chunk_aad(index, header.size);

        if ct.len() < GCM_TAG_BYTES {
            return Err(MediaCryptoError::Truncated);
        }
        let (ciphertext, tag_bytes) = ct.split_at(ct.len() - GCM_TAG_BYTES);
        let mut buffer = ciphertext.to_vec();
        let tag = Tag::from_slice(tag_bytes);
        cipher.decrypt_in_place_detached(nonce, &aad, &mut buffer, &tag)?;

        parts.push(buffer.clone());
        produced += buffer.len();
        index += 1;
    }

    if produced != header.size as usize {
        return Err(MediaCryptoError::Truncated);
    }

    let mut out = Vec::with_capacity(produced);
    for p in parts {
        out.extend_from_slice(&p);
    }
    Ok(out)
}

fn find_png_end(stream: &[u8]) -> Option<usize> {
    let needle = b"IEND";
    for i in 0..stream.len().saturating_sub(4) {
        if stream[i..i+4] == needle[..] {
            return Some(i + 4 + 4);
        }
    }
    None
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct MediaHeader {
    v: u32,
    size: u64,
    iv: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MediaCryptoError {
    #[error("attachment too large")]
    TooLarge,
    #[error("bad header")]
    BadHeader,
    #[error("unsupported version")]
    UnsupportedVersion,
    #[error("chunk implausible")]
    ChunkImplausible,
    #[error("truncated")]
    Truncated,
    #[error("aes-gcm error")]
    AesGcm(aes_gcm::Error),
}

impl From<aes_gcm::Error> for MediaCryptoError {
    fn from(e: aes_gcm::Error) -> Self {
        MediaCryptoError::AesGcm(e)
    }
}

pub fn hkdf_nonce(base_iv: &[u8; 12], index: u32) -> [u8; 12] {
    chunk_nonce(base_iv, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_small() {
        let plain = b"hello media crypto roundtrip";
        let (ct, key, _base_nonce) = encrypt_file_stream(plain).unwrap();
        let pt = decrypt_file_stream(&ct, &key).unwrap();
        assert_eq!(pt, plain);
        assert!(ct.len() > PNG_PREFIX.len());
    }

    #[test]
    fn roundtrip_with_attachment_envelope() {
        let plain = b"attachment bytes for e2e v3 roundtrip";
        let (ct, key, base_nonce) = encrypt_file_stream(plain).unwrap();
        let url = "https://cdn.example/e2e.bin".to_string();
        let env = AttachmentEnvelope {
            url: url.clone(),
            file_key_b64: STANDARD.encode(&key),
            base_nonce_b64: STANDARD.encode(&base_nonce),
            size: plain.len() as u64,
            mime: "image/png".to_string(),
            filename: "e2e.png".to_string(),
        };
        let json = env.to_json();
        let parsed = AttachmentEnvelope::from_json(&json).unwrap();
        assert_eq!(parsed.url, url);
        assert_eq!(parsed.filename, "e2e.png");
        assert_eq!(parsed.size, plain.len() as u64);
        let key_back = STANDARD.decode(&parsed.file_key_b64).unwrap();
        let pt = decrypt_file_stream(&ct, &key_back.try_into().unwrap()).unwrap();
        assert_eq!(pt, plain);
    }

    #[test]
    fn chunk_aad_stable() {
        let a = chunk_aad(0, 12345);
        let b = chunk_aad(0, 12345);
        assert_eq!(a, b);
        let c = chunk_aad(1, 12345);
        assert_ne!(a, c);
    }

    #[test]
    fn hkdf_nonce_deterministic() {
        let base = [1u8; 12];
        assert_eq!(hkdf_nonce(&base, 0), hkdf_nonce(&base, 0));
        assert_ne!(hkdf_nonce(&base, 0), hkdf_nonce(&base, 1));
    }
}