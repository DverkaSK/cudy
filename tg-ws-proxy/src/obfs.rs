//! MTProto transport obfuscation ("obfuscated2").
//!
//! Every connection starts with a 64-byte header. Bytes 8..56 carry the AES-256-CTR
//! key (32) and IV (16) in clear; bytes 56..64 are encrypted and hold the protocol
//! tag (4), the DC index as little-endian i16 (2) and 2 random bytes.
//! Through an MTProto proxy the key is `sha256(key_bytes || secret)`; for a direct
//! connection to Telegram the key bytes are used as is.

use aes::Aes256;
use ctr::cipher::{KeyIvInit, StreamCipher};
use sha2::{Digest, Sha256};

pub type Cipher = ctr::Ctr128BE<Aes256>;

pub const HANDSHAKE_LEN: usize = 64;
const SKIP_LEN: usize = 8;
const KEY_LEN: usize = 32;
const IV_LEN: usize = 16;
const PROTO_TAG_POS: usize = 56;
const DC_IDX_POS: usize = 60;

pub const TAG_ABRIDGED: [u8; 4] = [0xef; 4];
pub const TAG_INTERMEDIATE: [u8; 4] = [0xee; 4];
pub const TAG_PADDED: [u8; 4] = [0xdd; 4];

const RESERVED_STARTS: [[u8; 4]; 7] = [
    *b"HEAD",
    *b"POST",
    *b"GET ",
    [0xee; 4],
    [0xdd; 4],
    [0x16, 0x03, 0x01, 0x02],
    *b"OPTI",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Abridged,
    Intermediate,
    Padded,
}

impl Proto {
    pub fn from_tag(tag: &[u8]) -> Option<Proto> {
        match tag {
            t if t == TAG_ABRIDGED => Some(Proto::Abridged),
            t if t == TAG_INTERMEDIATE => Some(Proto::Intermediate),
            t if t == TAG_PADDED => Some(Proto::Padded),
            _ => None,
        }
    }

    pub fn tag(self) -> [u8; 4] {
        match self {
            Proto::Abridged => TAG_ABRIDGED,
            Proto::Intermediate => TAG_INTERMEDIATE,
            Proto::Padded => TAG_PADDED,
        }
    }
}

pub fn random_bytes(buf: &mut [u8]) {
    getrandom::fill(buf).expect("OS random source failed");
}

pub fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    random_bytes(&mut b);
    u64::from_le_bytes(b)
}

fn derive_key(key_bytes: &[u8], secret: Option<&[u8]>) -> [u8; KEY_LEN] {
    match secret {
        Some(s) => {
            let mut h = Sha256::new();
            h.update(key_bytes);
            h.update(s);
            h.finalize().into()
        }
        None => key_bytes.try_into().expect("key is 32 bytes"),
    }
}

fn cipher(key: &[u8; KEY_LEN], iv: &[u8]) -> Cipher {
    Cipher::new(key.into(), iv.into())
}

/// The two ciphers of one side of a connection.
pub struct CipherPair {
    /// Decrypts what the peer sends.
    pub dec: Cipher,
    /// Encrypts what we send to the peer.
    pub enc: Cipher,
}

/// A client header accepted by the proxy.
pub struct ClientInit {
    pub proto: Proto,
    /// Signed DC index: negative means a media connection, >= 10000 a test DC.
    pub dc_idx: i16,
    pub ciphers: CipherPair,
}

impl ClientInit {
    pub fn dc(&self) -> u16 {
        self.dc_idx.unsigned_abs()
    }
    pub fn is_media(&self) -> bool {
        self.dc_idx < 0
    }
}

/// Parse the 64-byte header a client sent to us.
/// `secret` is the proxy secret, or `None` for a client that believes it talks to
/// Telegram directly (transparent mode).
pub fn accept_client(header: &[u8; HANDSHAKE_LEN], secret: Option<&[u8]>) -> Option<ClientInit> {
    let key_iv = &header[SKIP_LEN..SKIP_LEN + KEY_LEN + IV_LEN];
    let dec_key = derive_key(&key_iv[..KEY_LEN], secret);
    let mut dec = cipher(&dec_key, &key_iv[KEY_LEN..]);

    let mut plain = *header;
    dec.apply_keystream(&mut plain); // dec is now 64 bytes in, ready for the payload

    let proto = Proto::from_tag(&plain[PROTO_TAG_POS..PROTO_TAG_POS + 4])?;
    let dc_idx = i16::from_le_bytes([plain[DC_IDX_POS], plain[DC_IDX_POS + 1]]);

    let mut rev = [0u8; KEY_LEN + IV_LEN];
    rev.copy_from_slice(key_iv);
    rev.reverse();
    let enc_key = derive_key(&rev[..KEY_LEN], secret);
    let enc = cipher(&enc_key, &rev[KEY_LEN..]);

    Some(ClientInit { proto, dc_idx, ciphers: CipherPair { dec, enc } })
}

/// Build a header as an MTProto client would, for a connection we open.
/// Returns the header to send and our ciphers for that connection.
/// `secret` is `Some` when connecting to an MTProto proxy, `None` for Telegram itself.
pub fn make_header(proto: Proto, dc_idx: i16, secret: Option<&[u8]>) -> ([u8; HANDSHAKE_LEN], CipherPair) {
    let mut rnd = [0u8; HANDSHAKE_LEN];
    loop {
        random_bytes(&mut rnd);
        if rnd[0] == 0xef {
            continue;
        }
        if RESERVED_STARTS.iter().any(|r| rnd[..4] == r[..]) {
            continue;
        }
        if rnd[4..8] == [0, 0, 0, 0] {
            continue;
        }
        break;
    }
    rnd[PROTO_TAG_POS..PROTO_TAG_POS + 4].copy_from_slice(&proto.tag());
    rnd[DC_IDX_POS..DC_IDX_POS + 2].copy_from_slice(&dc_idx.to_le_bytes());

    let key_iv = &rnd[SKIP_LEN..SKIP_LEN + KEY_LEN + IV_LEN];
    let enc_key = derive_key(&key_iv[..KEY_LEN], secret);
    let mut enc = cipher(&enc_key, &key_iv[KEY_LEN..]);

    let mut rev = [0u8; KEY_LEN + IV_LEN];
    rev.copy_from_slice(key_iv);
    rev.reverse();
    let dec_key = derive_key(&rev[..KEY_LEN], secret);
    let dec = cipher(&dec_key, &rev[KEY_LEN..]);

    let mut encrypted = rnd;
    enc.apply_keystream(&mut encrypted); // enc is now 64 bytes in
    let mut header = rnd;
    header[PROTO_TAG_POS..].copy_from_slice(&encrypted[PROTO_TAG_POS..]);

    (header, CipherPair { dec, enc })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_handshake_roundtrip() {
        let secret = [7u8; 16];
        let (header, mut client) = make_header(Proto::Padded, -2, Some(&secret));
        let mut server = accept_client(&header, Some(&secret)).expect("accepted");
        assert_eq!(server.proto, Proto::Padded);
        assert_eq!(server.dc(), 2);
        assert!(server.is_media());

        let mut up = *b"hello telegram";
        client.enc.apply_keystream(&mut up);
        server.ciphers.dec.apply_keystream(&mut up);
        assert_eq!(&up, b"hello telegram");

        let mut down = *b"hello client";
        server.ciphers.enc.apply_keystream(&mut down);
        client.dec.apply_keystream(&mut down);
        assert_eq!(&down, b"hello client");
    }

    #[test]
    fn wrong_secret_is_rejected() {
        let (header, _) = make_header(Proto::Intermediate, 4, Some(&[1u8; 16]));
        // A wrong key yields random tag bytes; a false accept is a 3-in-2^32 event.
        assert!(accept_client(&header, Some(&[2u8; 16])).is_none());
    }

    #[test]
    fn direct_mode_roundtrip() {
        let (header, mut client) = make_header(Proto::Abridged, 5, None);
        let mut server = accept_client(&header, None).expect("accepted");
        assert_eq!(server.dc(), 5);
        let mut data = [42u8; 100];
        client.enc.apply_keystream(&mut data);
        server.ciphers.dec.apply_keystream(&mut data);
        assert_eq!(data, [42u8; 100]);
    }

    #[test]
    fn header_has_no_reserved_start() {
        for _ in 0..200 {
            let (h, _) = make_header(Proto::Intermediate, 2, None);
            assert_ne!(h[0], 0xef);
            assert!(!RESERVED_STARTS.iter().any(|r| h[..4] == r[..]));
            assert_ne!(&h[4..8], &[0, 0, 0, 0]);
        }
    }
}
