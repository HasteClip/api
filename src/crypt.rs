//! Cloud clips are encrypted by the app before they're uploaded, each with a
//! key of its own; this server keeps that key wrapped by its master key, so
//! the bucket (or a copy of the database without the master key) holds
//! nothing anyone can read.
//!
//! The format (the app's `crypt.rs` is the same, and both test the same
//! bytes):
//!
//! ```text
//! "HCE1"            4 bytes   what this is
//! chunk size        4 bytes   big-endian, of the plain text: 65 536
//! nonce prefix      8 bytes   random, one per file
//! chunk 0, 1, …               each the chunk's plain text encrypted with
//!                             AES-256-GCM, then its 16-byte tag
//! ```
//!
//! Every chunk but the last is a full chunk; an empty file is one empty
//! chunk. Chunk `i`'s nonce is the prefix then `i` (4 bytes, big-endian),
//! and its associated data is one byte, 1 for the last chunk and 0 for the
//! others, so chunks can't be reordered, dropped, or the file cut short
//! without it showing. Because each chunk stands alone, any range of the
//! plain text can be read by reading only the chunks it's in: seeking in a
//! video works.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rand::RngExt;

pub const MAGIC: &[u8; 4] = b"HCE1";
pub const CHUNK: u64 = 64 * 1024;
pub const HEADER: u64 = 16;
pub const TAG: u64 = 16;

/// The encrypted size of `plain` bytes.
pub fn encrypted_len(plain: u64) -> u64 {
    HEADER + chunks(plain) * TAG + plain
}

/// How many chunks `plain` bytes are in.
pub fn chunks(plain: u64) -> u64 {
    plain.div_ceil(CHUNK).max(1)
}

/// Where chunks `first..=last` are in the encrypted file: `(from, to)`,
/// inclusive.
pub fn cipher_span(first: u64, last: u64) -> (u64, u64) {
    (HEADER + first * (CHUNK + TAG), HEADER + (last + 1) * (CHUNK + TAG) - 1)
}

/// The chunks plain bytes `from..=to` are in.
pub fn chunk_span(from: u64, to: u64) -> (u64, u64) {
    (from / CHUNK, to / CHUNK)
}

/// A file's header: its nonce prefix, if it's one of ours.
pub fn read_header(bytes: &[u8]) -> Option<[u8; 8]> {
    if bytes.len() < HEADER as usize || &bytes[..4] != MAGIC || bytes[4..8] != (CHUNK as u32).to_be_bytes() {
        return None;
    }
    bytes[8..16].try_into().ok()
}

/// Decrypt chunks that follow one another, the first being chunk `first` of a
/// file of `plain` bytes. `None` if anything was changed (or the key is
/// wrong).
pub fn decrypt_chunks(key: &[u8; 32], prefix: &[u8; 8], first: u64, plain: u64, data: &[u8]) -> Option<Vec<u8>> {
    let cipher = Aes256Gcm::new(key.into());
    let last = chunks(plain) - 1;
    let mut out = Vec::with_capacity(data.len());
    for (n, chunk) in data.chunks((CHUNK + TAG) as usize).enumerate() {
        let i = first + n as u64;
        if i > last {
            return None;
        }
        let nonce = nonce(prefix, i);
        let aad = [u8::from(i == last)];
        out.extend(cipher.decrypt(&Nonce::from(nonce), Payload { msg: chunk, aad: &aad }).ok()?);
    }
    Some(out)
}

/// Encrypt a whole file (the app encrypts as it uploads; this is the same,
/// for the tests).
#[cfg(test)]
pub fn encrypt(key: &[u8; 32], prefix: &[u8; 8], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new(key.into());
    let mut out = Vec::with_capacity(encrypted_len(plain.len() as u64) as usize);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(CHUNK as u32).to_be_bytes());
    out.extend_from_slice(prefix);
    let n = chunks(plain.len() as u64);
    for i in 0..n {
        let from = (i * CHUNK) as usize;
        let to = (from + CHUNK as usize).min(plain.len());
        let nonce = nonce(prefix, i);
        let aad = [u8::from(i == n - 1)];
        let sealed = cipher
            .encrypt(&Nonce::from(nonce), Payload { msg: &plain[from..to], aad: &aad })
            .expect("AES-GCM encrypts any chunk this size");
        out.extend(sealed);
    }
    out
}

fn nonce(prefix: &[u8; 8], i: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(prefix);
    n[8..].copy_from_slice(&(i as u32).to_be_bytes());
    n
}

/// The master key, from `MASTER_KEY` (32 bytes, base64).
pub fn master_key(b64: &str) -> Result<[u8; 32], String> {
    let bytes = STANDARD.decode(b64.trim()).map_err(|e| format!("MASTER_KEY isn't base64: {e}"))?;
    bytes.try_into().map_err(|_| "MASTER_KEY must be 32 bytes (44 characters of base64)".into())
}

/// A clip's key as kept in the database: wrapped by the master key (a random
/// nonce, then the sealed key).
pub fn wrap(master: &[u8; 32], key: &[u8; 32]) -> Vec<u8> {
    let nonce: [u8; 12] = rand::rng().random();
    let sealed = Aes256Gcm::new(master.into()).encrypt(&Nonce::from(nonce), key.as_slice()).expect("seals");
    [nonce.as_slice(), &sealed].concat()
}

pub fn unwrap(master: &[u8; 32], wrapped: &[u8]) -> Option<[u8; 32]> {
    if wrapped.len() < 12 {
        return None;
    }
    let (nonce, sealed) = wrapped.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    let key = Aes256Gcm::new(master.into()).decrypt(&Nonce::from(nonce), sealed).ok()?;
    key.try_into().ok()
}

/// Seal small data (a clip's details) with its key, for the database.
pub fn seal(key: &[u8; 32], data: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = rand::rng().random();
    let sealed = Aes256Gcm::new(key.into()).encrypt(&Nonce::from(nonce), data).expect("seals");
    [nonce.as_slice(), &sealed].concat()
}

pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 12 {
        return None;
    }
    let (nonce, data) = sealed.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    Aes256Gcm::new(key.into()).decrypt(&Nonce::from(nonce), data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];
    const PREFIX: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

    #[test]
    fn sizes_add_up() {
        assert_eq!(encrypted_len(0), HEADER + TAG);
        assert_eq!(encrypted_len(1), HEADER + TAG + 1);
        assert_eq!(encrypted_len(CHUNK), HEADER + TAG + CHUNK);
        assert_eq!(encrypted_len(CHUNK + 1), HEADER + 2 * TAG + CHUNK + 1);
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 17] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            assert_eq!(encrypt(&KEY, &PREFIX, &plain).len() as u64, encrypted_len(len), "{len}");
        }
    }

    #[test]
    fn any_range_decrypts_alone() {
        let plain: Vec<u8> = (0..(3 * CHUNK + 17)).map(|i| (i * 31 % 251) as u8).collect();
        let file = encrypt(&KEY, &PREFIX, &plain);
        let prefix = read_header(&file).unwrap();
        let len = plain.len() as u64;
        for (from, to) in [(0, 0), (5, 70_000), (CHUNK, 2 * CHUNK - 1), (2 * CHUNK + 5, len - 1), (0, len - 1)] {
            let (first, last) = chunk_span(from, to);
            let (a, b) = cipher_span(first, last);
            let data = &file[a as usize..=(b as usize).min(file.len() - 1)];
            let got = decrypt_chunks(&KEY, &prefix, first, len, data).unwrap();
            let skip = (from - first * CHUNK) as usize;
            assert_eq!(&got[skip..skip + (to - from + 1) as usize], &plain[from as usize..=to as usize], "{from}-{to}");
        }
    }

    #[test]
    fn tampering_shows() {
        let plain = vec![9u8; (2 * CHUNK) as usize];
        let file = encrypt(&KEY, &PREFIX, &plain);
        let len = plain.len() as u64;
        let body = &file[HEADER as usize..];
        assert!(decrypt_chunks(&KEY, &PREFIX, 0, len, body).is_some());
        // A changed byte, the wrong key, a dropped last chunk, swapped chunks.
        let mut changed = body.to_vec();
        changed[100] ^= 1;
        assert!(decrypt_chunks(&KEY, &PREFIX, 0, len, &changed).is_none());
        assert!(decrypt_chunks(&[8; 32], &PREFIX, 0, len, body).is_none());
        let first = &body[..(CHUNK + TAG) as usize];
        // Cut short to its first chunk: that chunk wasn't sealed as the last.
        assert!(decrypt_chunks(&KEY, &PREFIX, 0, CHUNK, first).is_none(), "cut short");
        let second = &body[(CHUNK + TAG) as usize..];
        assert!(decrypt_chunks(&KEY, &PREFIX, 0, len, second).is_none(), "the second chunk isn't the first");
    }

    /// The same bytes the app's test makes: if either side changes the
    /// format, both tests fail.
    #[test]
    fn matches_the_app() {
        let file = encrypt(&KEY, &PREFIX, b"HasteClip");
        let hex: String = file.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, KNOWN);
    }

    const KNOWN: &str = include_str!("crypt_known.txt");

    #[test]
    fn keys_wrap_and_details_seal() {
        let master = [3u8; 32];
        let wrapped = wrap(&master, &KEY);
        assert_eq!(unwrap(&master, &wrapped), Some(KEY));
        assert_eq!(unwrap(&[4; 32], &wrapped), None);
        let sealed = seal(&KEY, b"{\"title\":\"Ace\"}");
        assert_eq!(open(&KEY, &sealed).as_deref(), Some(&b"{\"title\":\"Ace\"}"[..]));
        assert!(master_key("short").is_err());
        assert!(master_key(&STANDARD.encode([0u8; 32])).is_ok());
    }
}
