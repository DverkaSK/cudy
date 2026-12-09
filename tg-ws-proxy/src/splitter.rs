//! Cuts the client byte stream into whole MTProto transport packets, so each one
//! can go to Telegram as its own WebSocket message (as Telegram Web does).
//!
//! It reads packet lengths from the decrypted bytes and cuts the re-encrypted
//! bytes at the same offsets (both streams have identical lengths).

use crate::obfs::Proto;

pub struct Splitter {
    proto: Proto,
    cipher: Vec<u8>,
    plain: Vec<u8>,
    disabled: bool,
}

enum Next {
    /// Not enough bytes yet.
    Wait,
    /// A complete packet of this length.
    Packet(usize),
    /// Unparseable: stop splitting and pass bytes through as they come.
    Give,
}

impl Splitter {
    pub fn new(proto: Proto) -> Self {
        Splitter { proto, cipher: Vec::new(), plain: Vec::new(), disabled: false }
    }

    /// Send data as it comes, one WebSocket message per read.
    pub fn disable(&mut self) {
        self.disabled = true;
    }

    /// Feed re-encrypted bytes and their plaintext; returns complete packets.
    pub fn split(&mut self, cipher: &[u8], plain: &[u8]) -> Vec<Vec<u8>> {
        debug_assert_eq!(cipher.len(), plain.len());
        if cipher.is_empty() {
            return Vec::new();
        }
        if self.disabled {
            return vec![cipher.to_vec()];
        }
        self.cipher.extend_from_slice(cipher);
        self.plain.extend_from_slice(plain);

        let mut parts = Vec::new();
        let mut offset = 0;
        let total = self.cipher.len();
        while offset < total {
            match self.next_len(offset, total - offset) {
                Next::Wait => break,
                Next::Give => {
                    parts.push(self.cipher[offset..].to_vec());
                    offset = total;
                    self.disabled = true;
                    break;
                }
                Next::Packet(n) => {
                    parts.push(self.cipher[offset..offset + n].to_vec());
                    offset += n;
                }
            }
        }
        self.cipher.drain(..offset);
        self.plain.drain(..offset);
        parts
    }

    /// Whatever is buffered when the client closes.
    pub fn flush(&mut self) -> Option<Vec<u8>> {
        self.plain.clear();
        if self.cipher.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.cipher))
        }
    }

    fn next_len(&self, offset: usize, avail: usize) -> Next {
        let p = &self.plain[offset..];
        match self.proto {
            Proto::Abridged => {
                let first = p[0];
                let (payload, header) = if first == 0x7f || first == 0xff {
                    if avail < 4 {
                        return Next::Wait;
                    }
                    (u32::from_le_bytes([p[1], p[2], p[3], 0]) as usize * 4, 4)
                } else {
                    ((first & 0x7f) as usize * 4, 1)
                };
                if payload == 0 {
                    return Next::Give;
                }
                if avail < header + payload {
                    Next::Wait
                } else {
                    Next::Packet(header + payload)
                }
            }
            Proto::Intermediate | Proto::Padded => {
                if avail < 4 {
                    return Next::Wait;
                }
                let payload = (u32::from_le_bytes([p[0], p[1], p[2], p[3]]) & 0x7fff_ffff) as usize;
                if payload == 0 {
                    return Next::Give;
                }
                if avail < 4 + payload {
                    Next::Wait
                } else {
                    Next::Packet(4 + payload)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(b: &[u8]) -> Vec<Vec<u8>> {
        b.chunks(1).map(|c| c.to_vec()).collect()
    }

    #[test]
    fn intermediate_split_across_chunks() {
        let mut s = Splitter::new(Proto::Intermediate);
        let mut stream = Vec::new();
        stream.extend_from_slice(&8u32.to_le_bytes());
        stream.extend_from_slice(&[1; 8]);
        stream.extend_from_slice(&4u32.to_le_bytes());
        stream.extend_from_slice(&[2; 4]);
        // feed byte by byte
        let mut out = Vec::new();
        for b in same(&stream) {
            out.extend(s.split(&b, &b));
        }
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].len(), 12);
        assert_eq!(out[1].len(), 8);
        assert!(s.flush().is_none());
    }

    #[test]
    fn abridged_short_and_long() {
        let mut s = Splitter::new(Proto::Abridged);
        let mut stream = vec![2u8];
        stream.extend_from_slice(&[9; 8]);
        stream.extend_from_slice(&[0x7f, 3, 0, 0]);
        stream.extend_from_slice(&[8; 12]);
        let out = s.split(&stream, &stream);
        assert_eq!(out.iter().map(|p| p.len()).collect::<Vec<_>>(), vec![9, 16]);
    }

    #[test]
    fn zero_length_disables_splitting() {
        let mut s = Splitter::new(Proto::Padded);
        let out = s.split(&[0, 0, 0, 0, 5, 5], &[0, 0, 0, 0, 5, 5]);
        assert_eq!(out, vec![vec![0, 0, 0, 0, 5, 5]]);
        assert_eq!(s.split(&[1, 2], &[1, 2]), vec![vec![1, 2]]);
    }
}
