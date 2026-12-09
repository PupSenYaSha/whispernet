//! End-to-end encryption primitives for the WhisperNet Rust client.
//!
//! This module mirrors `src/crypto.ts` from the TypeScript reference client as
//! closely as the pinned crate versions allow:
//!
//! * `IdentityKeys`  - long-lived X25519 identity key + Ed25519 signing key
//!   (the account-level key a safety number is computed from).
//! * `PreKeyBundle`  - a signed pre-key the server can hand to a stranger so
//!   they can open a session without the account being online.
//! * `x3dh_*`        - the X3DH handshake turning two bundles into a root
//!   secret that seeds the Double Ratchet.
//! * `DoubleRatchet` - forward-secrecy message ratchet (DH ratchet + chain
//!   keys + per-message AES-GCM keys).
//! * `aes_gcm_*`     - the AES-256-GCM envelope from `encryptMessage` /
//!   `decryptMessage`, including the recipient-bound AAD.
//!
//! Base64 helpers use `base64::engine::general_purpose::STANDARD`, the engine
//! the rest of this crate already keys on.

use aes_gcm::{
    aead::AeadInPlace,
    Aes256Gcm, Key, KeyInit, Nonce, Tag,
};
use base64::engine::{general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey as X25519PublicKey, X25519_BASEPOINT_BYTES, x25519};
use zeroize::Zeroize;

/// The number of leading zero SHA-256 bits a Proof-of-Work must satisfy.
pub const POW_BITS_DEFAULT: u32 = 8;

// ---------------------------------------------------------------------------
// Group E2EE (mirror src/App.tsx group key + encryptGroupMessage)
// ---------------------------------------------------------------------------

/// Generate a fresh 32-byte group symmetric key (AES-256-GCM).
pub fn generate_group_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

/// Encrypt plaintext for a group: AES-256-GCM with 12-byte random nonce.
/// Returns (ciphertext_base64, iv_base64) matching the TS `encryptGroupMessage` envelope.
pub fn encrypt_group_message(key: &[u8; 32], plaintext: &[u8]) -> Option<(String, String)> {
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let mut buffer = plaintext.to_vec();
    let tag = cipher.encrypt_in_place_detached(nonce, b"", &mut buffer).ok()?;
    let mut ct_and_tag = buffer;
    ct_and_tag.extend_from_slice(tag.as_ref());
    Some((STANDARD.encode(&ct_and_tag), STANDARD.encode(&nonce_bytes)))
}

/// Decrypt a group message: expects ciphertext||tag base64 + iv base64.
/// Returns plaintext bytes on success.
pub fn decrypt_group_message(key: &[u8; 32], ciphertext_b64: &str, iv_b64: &str) -> Option<Vec<u8>> {
    let mut data = STANDARD.decode(ciphertext_b64).ok()?;
    let iv_bytes = STANDARD.decode(iv_b64).ok()?;
    if iv_bytes.len() != 12 {
        return None;
    }
    let nonce = Nonce::from_slice(&iv_bytes);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let tag = data.split_off(data.len().saturating_sub(16));
    let mut buffer = data.clone();
    let tag_arr: [u8; 16] = match tag.try_into() {
        Ok(t) => t,
        Err(_) => return None,
    };
    cipher.decrypt_in_place_detached(nonce, b"", &mut buffer, (&tag_arr).into()).ok()?;
    Some(buffer)
}

/// Encode bytes to standard base64 (no padding is added/removed by the engine).
pub fn b64_encode(data: &[u8]) -> String {
    STANDARD.encode(data)
}

/// Decode standard base64 into bytes.
pub fn b64_decode(data: &str) -> Result<Vec<u8>, base64::DecodeError> {
    STANDARD.decode(data)
}

// ---------------------------------------------------------------------------
// Identity keys
// ---------------------------------------------------------------------------

/// The account identity key pair.
///
/// Holds an X25519 key used for the X3DH handshake and an Ed25519 key used to
/// sign the published signed pre-key, exactly like the TypeScript client's
/// account-level key (`accountIdentityKeyBase64` / `getMyIdentityKeyBase64`).
#[derive(Clone)]
pub struct IdentityKeys {
    /// X25519 public half, exposed for publishing (`x25519_public_bytes`).
    pub x25519_public_bytes: [u8; 32],
    x25519_secret_bytes: [u8; 32],
    signing_key: SigningKey,
}

impl IdentityKeys {
    /// Generate a fresh identity key pair from the OS RNG.
    pub fn generate() -> Self {
        let mut rng = OsRng;
        let mut x25519_secret_bytes = [0u8; 32];
        rng.fill_bytes(&mut x25519_secret_bytes);
        let x25519_public_bytes = x25519(x25519_secret_bytes, X25519_BASEPOINT_BYTES);
        let mut signing_secret = [0u8; 32];
        rng.fill_bytes(&mut signing_secret);
        let signing_key = SigningKey::from_bytes(&signing_secret);
        Self { x25519_public_bytes, x25519_secret_bytes, signing_key }
    }

    /// Recreate from raw secret bytes (e.g. loaded from a key backup).
    pub fn from_bytes(x25519_secret_bytes: [u8; 32], signing_key: SigningKey) -> Self {
        let x25519_public_bytes = x25519(x25519_secret_bytes, X25519_BASEPOINT_BYTES);
        Self { x25519_public_bytes, x25519_secret_bytes, signing_key }
    }

    /// The Ed25519 public key that verifies our signed pre-keys.
    pub fn verifying_key(&self) -> VerifyingKey {
        self.signing_key.verifying_key()
    }

    /// The identity public key as standard base64 (what the server stores and
    /// what a safety number is derived from).
    pub fn identity_public_base64(&self) -> String {
        b64_encode(&self.x25519_public_bytes)
    }

    /// Raw Ed25519 public key bytes (for the server-side bundle record).
    pub fn verifying_key_bytes(&self) -> [u8; 32] {
        self.verifying_key().to_bytes()
    }

    /// Sign `message` and return the raw 64-byte Ed25519 signature.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        let signature: Signature = self.signing_key.sign(message);
        signature.to_bytes()
    }

    /// Verify a raw 64-byte signature made with this identity's signing key.
    pub fn verify(&self, message: &[u8], signature_bytes: &[u8; 64]) -> bool {
        let Ok(signature) = Signature::try_from(signature_bytes.as_slice()) else {
            return false;
        };
        self.signing_key.verify(message, &signature).is_ok()
    }

    /// X25519 Diffie-Hellman against a peer public key (bare RFC7748 form).
    pub fn diffie_hellman(&self, their_public: &[u8; 32]) -> [u8; 32] {
        x25519(self.x25519_secret_bytes, *their_public)
    }

    pub fn x25519_secret_bytes(&self) -> [u8; 32] {
        self.x25519_secret_bytes
    }
    pub fn signing_secret_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }
}

impl Drop for IdentityKeys {
    fn drop(&mut self) {
        self.x25519_secret_bytes.zeroize();
    }
}

// ---------------------------------------------------------------------------
// Signed pre-keys and the published pre-key bundle
// ---------------------------------------------------------------------------

/// A signed pre-key: the one-shot X25519 key a stranger uses to start a
/// ratchet session, plus the Ed25519 signature that proves it came from the
/// account identity (`PreKeyBundle` in the TypeScript client).
#[derive(Clone)]
pub struct SignedPreKey {
    pub public: X25519PublicKey,
    pub signature: [u8; 64],
    pub secret: [u8; 32],
}

impl Default for SignedPreKey {
    fn default() -> Self {
        Self {
            public: X25519PublicKey::from([0u8; 32]),
            signature: [0u8; 64],
            secret: [0u8; 32],
        }
    }
}

impl SignedPreKey {
    /// Generate a fresh signed pre-key and sign its public bytes with the
    /// account identity.
    pub fn generate(identity_keys: &IdentityKeys, rng: &mut impl RngCore) -> Self {
        let mut secret = [0u8; 32];
        rng.fill_bytes(&mut secret);
        let public_bytes = x25519(secret, X25519_BASEPOINT_BYTES);
        let public = X25519PublicKey::from(public_bytes);
        let signature = identity_keys.sign(&public_bytes);
        Self { public, signature, secret }
    }

    /// The raw public bytes, for publishing.
    pub fn public_bytes(&self) -> [u8; 32] {
        self.public.to_bytes()
    }

    /// A dummy secret for deserialised bundles (the real secret never touches disk).
    pub fn dummy_secret() -> [u8; 32] {
        [0u8; 32]
    }

    /// Recompute the DH shared secret against a peer public key.
    pub fn diffie_hellman(&self, their_public: &[u8; 32]) -> [u8; 32] {
        x25519(self.secret, *their_public)
    }

    /// Verify that `signature` is a valid identity signature over this pre-key.
    pub fn verify_signature(&self, identity_keys: &IdentityKeys) -> bool {
        identity_keys.verify(&self.public.to_bytes(), &self.signature)
    }
}

impl Drop for SignedPreKey {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

/// The published bundle a stranger fetches to open a session with an account.
#[derive(Clone)]
pub struct PreKeyBundle {
    pub signed_prekey: SignedPreKey,
    /// The responder's identity public key, so the initiator can domain-separate
    /// the X3DH KDF the same way the responder does.
    pub identity_public: [u8; 32],
}

impl PreKeyBundle {
    /// Build and sign a fresh pre-key bundle for publishing.
    pub fn generate(identity_keys: &IdentityKeys, rng: &mut impl RngCore) -> Self {
        Self { signed_prekey: SignedPreKey::generate(identity_keys, rng), identity_public: identity_keys.x25519_public_bytes }
    }
}

// ---------------------------------------------------------------------------
// X3DH handshake
// ---------------------------------------------------------------------------

/// The material an initiator sends along with its first message so the
/// responder can finish the handshake on its side.
#[derive(Clone)]
pub struct X3dhInitiation {
    pub ephemeral_public: [u8; 32],
    pub signed_prekey_signature: [u8; 64],
}

/// Derive the X3DH shared secret as the initiator.
///
/// `their_bundle` is the responder's published pre-key bundle (their signed
/// pre-key public + the signature the responder's identity produced). The
/// returned `shared_secret` seeds the Double Ratchet; `ephemeral_public` is
/// carried in the first message for the responder to finish the handshake.
pub fn x3dh_initiate(
    _identity_keys: &IdentityKeys,
    their_bundle: &PreKeyBundle,
    rng: &mut impl RngCore,
) -> (X3dhInitiation, [u8; 32]) {
    let mut ephemeral_secret = [0u8; 32];
    rng.fill_bytes(&mut ephemeral_secret);
    let ephemeral_public = x25519(ephemeral_secret, X25519_BASEPOINT_BYTES);

    let their_prekey_public = their_bundle.signed_prekey.public_bytes();

    // DH with the responder's signed pre-key (the one-shot material here).
    let dh = x25519(ephemeral_secret, their_prekey_public);

    // KDF: single SHA-256 extract over the DH output, domain-separated by the
    // responder's identity public key (mirrors the TS KDF on the DH outputs).
    let root = Sha256::new()
        .chain_update(b"whispernet-x3dh-v1")
        .chain_update(their_bundle.identity_public)
        .chain_update(their_prekey_public)
        .chain_update(dh)
        .finalize();
    let mut shared_secret = [0u8; 32];
    shared_secret.copy_from_slice(&root[..32]);

    let initiation = X3dhInitiation {
        ephemeral_public,
        signed_prekey_signature: their_bundle.signed_prekey.signature,
    };
    (initiation, shared_secret)
}

/// Derive the X3DH shared secret as the responder, given the initiator's
/// ephemeral public key carried in their first message.
pub fn x3dh_respond(
    _identity_keys: &IdentityKeys,
    prekey_bundle: &PreKeyBundle,
    initiation: &X3dhInitiation,
) -> [u8; 32] {
    let dh = prekey_bundle
        .signed_prekey
        .diffie_hellman(&initiation.ephemeral_public);
    let root = Sha256::new()
        .chain_update(b"whispernet-x3dh-v1")
        .chain_update(prekey_bundle.identity_public)
        .chain_update(prekey_bundle.signed_prekey.public_bytes())
        .chain_update(dh)
        .finalize();
    let mut shared_secret = [0u8; 32];
    shared_secret.copy_from_slice(&root[..32]);
    shared_secret
}

// ---------------------------------------------------------------------------
// Double Ratchet
// ---------------------------------------------------------------------------

/// The header that travels with every ratchet message: the sender's current
/// DH-ratchet public key and the counters the receiver needs to derive the
/// same message key.
#[derive(Clone)]
pub struct RatchetHeader {
    pub ratchet_public: [u8; 32],
    pub message_number: u64,
    pub prev_chain_count: u64,
}

impl RatchetHeader {
    fn as_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        out.extend_from_slice(&self.ratchet_public);
        out.extend_from_slice(&self.message_number.to_le_bytes());
        out.extend_from_slice(&self.prev_chain_count.to_le_bytes());
        out
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 48 {
            return None;
        }
        let mut ratchet_public = [0u8; 32];
        ratchet_public.copy_from_slice(&bytes[..32]);
        let mut mn = [0u8; 8];
        mn.copy_from_slice(&bytes[32..40]);
        let mut pcc = [0u8; 8];
        pcc.copy_from_slice(&bytes[40..48]);
        Some(Self {
            ratchet_public,
            message_number: u64::from_le_bytes(mn),
            prev_chain_count: u64::from_le_bytes(pcc),
        })
    }
}

/// One sending or receiving chain: a chain key plus how far it has been walked.
#[derive(Clone)]
struct Chain {
    chain_key: [u8; 32],
    count: u64,
}

impl Chain {
    fn new(chain_key: [u8; 32]) -> Self {
        Self { chain_key, count: 0 }
    }

    /// Walk the chain one step and return the next message key.
    fn advance(&mut self) -> [u8; 32] {
        let msg_key = kdf_message_key(&self.chain_key, self.count);
        self.chain_key = kdf_chain_key(&self.chain_key);
        self.count = self.count.saturating_add(1);
        msg_key
    }
}

fn kdf_chain_key(chain_key: &[u8; 32]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let hash = Sha256::new().chain_update(chain_key).chain_update(b"\x01").finalize();
    out.copy_from_slice(&hash[..32]);
    out
}

fn kdf_message_key(chain_key: &[u8; 32], message_number: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    let hash = Sha256::new()
        .chain_update(chain_key)
        .chain_update(b"\x02")
        .chain_update(message_number.to_le_bytes())
        .finalize();
    out.copy_from_slice(&hash[..32]);
    out
}

/// Root-ratchet step: combine the current root key with a DH output to get the
/// next root key and one fresh chain key.
fn ratchet_root(root_key: &[u8; 32], dh_output: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let hash = Sha256::new().chain_update(root_key).chain_update(dh_output).finalize();
    // The two 16-byte halves are re-expanded to 32 bytes so chain/root keys
    // stay full-length (mirrors the TS `expandKey` on each half).
    let chain_hash = Sha256::new().chain_update(b"chain").chain_update(&hash[..16]).finalize();
    let root_hash = Sha256::new().chain_update(b"root").chain_update(&hash[16..32]).finalize();
    let mut chain_key = [0u8; 32];
    let mut root_key = [0u8; 32];
    chain_key.copy_from_slice(&chain_hash[..32]);
    root_key.copy_from_slice(&root_hash[..32]);
    (root_key, chain_key)
}

/// The Double Ratchet state for one peer device.
pub struct DoubleRatchet {
    root_key: [u8; 32],
    sending_chain: Option<Chain>,
    receiving_chain: Option<Chain>,
    my_ratchet: Option<([u8; 32], [u8; 32])>,
    their_ratchet_public: Option<[u8; 32]>,
    sending_message_number: u64,
    receiving_message_number: u64,
    prev_chain_count: u64,
}

impl DoubleRatchet {
    /// Initialise the initiator (Alice). Her initial *sending* chain is seeded
    /// from DH(initiator_ratchet, responder_signed_prekey) under the shared
    /// root, so the responder can derive the identical chain on first receive.
    pub fn init_alice(shared_secret: [u8; 32], their_prekey_public: [u8; 32]) -> Self {
        let mut my_ratchet_secret = [0u8; 32];
        OsRng.fill_bytes(&mut my_ratchet_secret);
        let my_ratchet_public = x25519(my_ratchet_secret, X25519_BASEPOINT_BYTES);
        let dh = x25519(my_ratchet_secret, their_prekey_public);
        let (root_key, chain_key) = ratchet_root(&shared_secret, &dh);
        Self {
            root_key,
            sending_chain: Some(Chain::new(chain_key)),
            receiving_chain: None,
            my_ratchet: Some((my_ratchet_public, my_ratchet_secret)),
            their_ratchet_public: Some(their_prekey_public),
            sending_message_number: 0,
            receiving_message_number: 0,
            prev_chain_count: 0,
        }
    }

    /// Initialise the responder (Bob). `init_ratchet`, when supplied, is the
    /// signed pre-key pair used to derive the first receiving chain so it
    /// matches the initiator's initial sending chain.
    pub fn init_bob(shared_secret: [u8; 32], init_ratchet: Option<([u8; 32], [u8; 32])>) -> Self {
        Self {
            root_key: shared_secret,
            sending_chain: None,
            receiving_chain: None,
            my_ratchet: init_ratchet,
            their_ratchet_public: None,
            sending_message_number: 0,
            receiving_message_number: 0,
            prev_chain_count: 0,
        }
    }

    fn ensure_my_ratchet(&mut self) -> ([u8; 32], [u8; 32]) {
        if let Some(pair) = self.my_ratchet {
            pair
        } else {
            let mut secret = [0u8; 32];
            OsRng.fill_bytes(&mut secret);
            let public = x25519(secret, X25519_BASEPOINT_BYTES);
            self.my_ratchet = Some((public, secret));
            (public, secret)
        }
    }

    /// One DH-ratchet step: mix `their_public` into the root, emit a fresh
    /// chain key, and store it as the sending or receiving chain.
    fn ratchet_step(&mut self, their_public: [u8; 32]) -> ([u8; 32], [u8; 32]) {
        let (my_public, my_secret) = self.ensure_my_ratchet();
        let dh = x25519(my_secret, their_public);
        let (root_key, chain_key) = ratchet_root(&self.root_key, &dh);
        self.root_key = root_key;
        self.their_ratchet_public = Some(their_public);
        (my_public, chain_key)
    }

    /// Seal `plaintext` for the current peer. Returns the header and the
    /// transport payload (12-byte nonce || ciphertext || 16-byte tag).
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<(RatchetHeader, Vec<u8>), aes_gcm::Error> {
        if self.sending_chain.is_none() {
            let their = self.their_ratchet_public.ok_or(aes_gcm::Error)?;
            let (_, chain_key) = self.ratchet_step(their);
            self.sending_chain = Some(Chain::new(chain_key));
        }
        let chain = self.sending_chain.as_mut().expect("sending chain seeded");
        let message_key = chain.advance();
        let message_number = self.sending_message_number;
        self.sending_message_number = self.sending_message_number.saturating_add(1);

        let (my_public, _) = self.ensure_my_ratchet();
        let header = RatchetHeader {
            ratchet_public: my_public,
            message_number,
            prev_chain_count: self.prev_chain_count,
        };
        let aad = header.as_bytes();
        let (nonce, ciphertext_and_tag) = aes_gcm_encrypt(&message_key, plaintext, &aad)?;
        let mut payload = nonce;
        payload.extend_from_slice(&ciphertext_and_tag);
        Ok((header, payload))
    }

    /// Open a sealed ratchet message. Returns the plaintext, or an error when
    /// no message key in the current window can authenticate it.
    pub fn decrypt(&mut self, header: &RatchetHeader, payload: &[u8]) -> Result<Vec<u8>, aes_gcm::Error> {
        if payload.len() < 12 {
            return Err(aes_gcm::Error);
        }
        let (nonce, ciphertext_and_tag) = payload.split_at(12);
        if self.their_ratchet_public != Some(header.ratchet_public) {
            let (_, chain_key) = self.ratchet_step(header.ratchet_public);
            self.receiving_chain = Some(Chain::new(chain_key));
            self.prev_chain_count = self.receiving_message_number;
            self.receiving_message_number = 0;
            self.my_ratchet = None;
        }
        let chain = self.receiving_chain.as_mut().ok_or(aes_gcm::Error)?;
        if header.message_number < chain.count {
            return Err(aes_gcm::Error);
        }
        while chain.count < header.message_number {
            let _skipped = chain.advance();
        }
        let message_key = chain.advance();
        aes_gcm_decrypt(&message_key, nonce, ciphertext_and_tag, &header.as_bytes())
    }
}

// ---------------------------------------------------------------------------
// AES-256-GCM envelope (mirrors crypto.ts encryptMessage / decryptMessage)
// ---------------------------------------------------------------------------

/// The AES-GCM envelope body: the 96-bit nonce and the ciphertext with the
/// 128-bit authentication tag appended (the same layout WebCrypto returns).
pub struct AesGcmEnvelope {
    pub nonce: Vec<u8>,
    pub ciphertext_and_tag: Vec<u8>,
}

/// Encrypt `plaintext` under `key` with the recipient set bound into the AAD
/// (see `envelopeAad` in crypto.ts).
pub fn aes_gcm_encrypt(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), aes_gcm::Error> {
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let key = Key::<Aes256Gcm>::from_slice(key);
    let cipher = Aes256Gcm::new(key);
    let mut buffer = plaintext.to_vec();
    let tag = cipher.encrypt_in_place_detached(nonce, aad, &mut buffer)?;
    let mut ciphertext_and_tag = buffer;
    ciphertext_and_tag.extend_from_slice(tag.as_ref());
    Ok((nonce_bytes.to_vec(), ciphertext_and_tag))
}

/// Encrypt `plaintext` under `key` without any associated data (the legacy,
/// unbound envelope shape crypto.ts falls back to).
pub fn aes_gcm_encrypt_unbound(key: &[u8; 32], plaintext: &[u8]) -> Result<(Vec<u8>, Vec<u8>), aes_gcm::Error> {
    aes_gcm_encrypt(key, plaintext, b"")
}

/// Decrypt a bound envelope.
pub fn aes_gcm_decrypt(
    key: &[u8; 32],
    nonce: &[u8],
    ciphertext_and_tag: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, aes_gcm::Error> {
    if ciphertext_and_tag.len() < 16 {
        return Err(aes_gcm::Error);
    }
    let (ciphertext, tag_bytes) = ciphertext_and_tag.split_at(ciphertext_and_tag.len() - 16);
    let nonce = Nonce::from_slice(nonce);
    let key = Key::<Aes256Gcm>::from_slice(key);
    let cipher = Aes256Gcm::new(key);
    let tag = Tag::from_slice(tag_bytes);
    let mut buffer = ciphertext.to_vec();
    cipher.decrypt_in_place_detached(nonce, aad, &mut buffer, &tag)?;
    Ok(buffer)
}

/// Decrypt an unbound (legacy) envelope.
pub fn aes_gcm_decrypt_unbound(key: &[u8; 32], nonce: &[u8], ciphertext_and_tag: &[u8]) -> Result<Vec<u8>, aes_gcm::Error> {
    aes_gcm_decrypt(key, nonce, ciphertext_and_tag, b"")
}

/// Generate a fresh 256-bit AES-GCM content key (the `crypto.subtle.generateKey`
/// equivalent in crypto.ts).
pub fn aes_gcm_generate_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

// ---------------------------------------------------------------------------
// Safety number (mirrors crypto.ts generateSafetyNumber)
// ---------------------------------------------------------------------------

/// The number two peers read aloud to confirm they are talking to each other.
///
/// Derived from the sorted pair of identity public keys, so a server that
/// quietly handed either side a different key yields a different number on
/// each side. Returns `None` while either side has not published a key yet.
pub fn safety_number(self_identity_b64: &str, peer_identity_b64: Option<&str>) -> Option<String> {
    let peer = peer_identity_b64?;
    let self_bytes = b64_decode(self_identity_b64).ok()?;
    let peer_bytes = b64_decode(peer).ok()?;
    if self_bytes.is_empty() || peer_bytes.is_empty() {
        return None;
    }
    let (first, second) = if self_bytes <= peer_bytes { (self_bytes, peer_bytes) } else { (peer_bytes, self_bytes) };
    let mut data = Vec::with_capacity(first.len() + second.len());
    data.extend_from_slice(&first);
    data.extend_from_slice(&second);
    let hash = Sha256::digest(data);
    let mut groups = Vec::with_capacity(6);
    for i in (0..24).step_by(4) {
        let hex: String = hash[i..i + 4].iter().map(|b| format!("{:02x}", b)).collect();
        groups.push(hex);
    }
    Some(groups.join(" ").to_uppercase())
}

/// Hash `input` with SHA-256 (also used by the PoW screen).
pub fn sha256(input: &[u8]) -> Vec<u8> {
    Sha256::digest(input).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_aes_gcm_bound() {
        let key = aes_gcm_generate_key();
        let aad = b"wn-envelope-v1\talice\tbob";
        let (nonce, ct) = aes_gcm_encrypt(&key, b"hello ratchet", aad).unwrap();
        let plain = aes_gcm_decrypt(&key, &nonce, &ct, aad).unwrap();
        assert_eq!(plain, b"hello ratchet");
    }

    #[test]
    fn roundtrip_aes_gcm_unbound() {
        let key = aes_gcm_generate_key();
        let (nonce, ct) = aes_gcm_encrypt_unbound(&key, b"legacy body").unwrap();
        let plain = aes_gcm_decrypt_unbound(&key, &nonce, &ct).unwrap();
        assert_eq!(plain, b"legacy body");
    }

    #[test]
    fn signed_prekey_verifies() {
        let identity = IdentityKeys::generate();
        let bundle = PreKeyBundle::generate(&identity, &mut OsRng);
        assert!(identity.verify(&bundle.signed_prekey.public_bytes(), &bundle.signed_prekey.signature));
    }

    #[test]
    fn x3dh_roundtrip() {
        let alice = IdentityKeys::generate();
        let bob = IdentityKeys::generate();
        let bob_bundle = PreKeyBundle::generate(&bob, &mut OsRng);
        let (init, alice_secret) = x3dh_initiate(&alice, &bob_bundle, &mut OsRng);
        let bob_secret = x3dh_respond(&bob, &bob_bundle, &init);
        assert_eq!(alice_secret, bob_secret);
        assert!(init.ephemeral_public.iter().any(|b| *b != 0));
    }

    #[test]
    fn ratchet_roundtrip() {
        let alice = IdentityKeys::generate();
        let bob = IdentityKeys::generate();
        let bob_bundle = PreKeyBundle::generate(&bob, &mut OsRng);
        let (init, shared) = x3dh_initiate(&alice, &bob_bundle, &mut OsRng);
        let mut alice_ratchet = DoubleRatchet::init_alice(shared, bob_bundle.signed_prekey.public_bytes());
        let (header, ct) = alice_ratchet.encrypt(b"first message").unwrap();
        let mut bob_ratchet = DoubleRatchet::init_bob(shared, Some((bob_bundle.signed_prekey.public_bytes(), bob_bundle.signed_prekey.secret)));
        let opened = bob_ratchet.decrypt(&header, &ct).unwrap();
        assert_eq!(opened, b"first message");
        let (reply_header, reply_ct) = bob_ratchet.encrypt(b"hi back").unwrap();
        let reply = alice_ratchet.decrypt(&reply_header, &reply_ct).unwrap();
        assert_eq!(reply, b"hi back");
        assert!(init.ephemeral_public.iter().any(|b| *b != 0));
    }

    #[test]
    fn safety_number_deterministic_and_order_independent() {
        let a = b64_encode(&[1, 2, 3]);
        let b = b64_encode(&[4, 5, 6]);
        assert_eq!(safety_number(&a, Some(&b)), safety_number(&b, Some(&a)));
        assert!(safety_number(&a, None).is_none());
    }
}
