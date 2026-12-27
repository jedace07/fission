// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

/// Stream cipher state for Clickteam Fusion encrypted chunks (chunk flags 2 and 3).
///
/// The cipher is a 256-byte permutation PRGA (RC4-family) seeded from a 256-byte
/// key derived from application metadata strings (`AppName`, `Copyright`, `EditorFilename`).
#[derive(Debug, Clone)]
pub struct ChunkCipher {
    sbox: [u8; 256],
}

impl ChunkCipher {
    /// Builds a `ChunkCipher` from ordered key strings (e.g., `[AppName, Copyright, EditorFilename]`
    /// or `[EditorFilename, AppName, Copyright]`).
    #[must_use]
    pub fn from_metadata_strings(parts: &[&str]) -> Self {
        let mut key_bytes = Vec::with_capacity(128);
        for part in parts {
            for unit in part.encode_utf16() {
                let lo = (unit & 0xFF) as u8;
                let hi = (unit >> 8) as u8;
                if lo != 0 {
                    key_bytes.push(lo);
                }
                if hi != 0 {
                    key_bytes.push(hi);
                }
            }
        }
        let key = finalize_key(&key_bytes);
        Self::from_raw_key(&key)
    }

    /// Initializes the 256-byte S-box from a finalized 256-byte key buffer.
    #[must_use]
    pub fn from_raw_key(key: &[u8; 256]) -> Self {
        let mut sbox = [0u8; 256];
        for (i, slot) in sbox.iter_mut().enumerate() {
            *slot = i as u8;
        }

        let mut j: u8 = 0;
        let mut key_pos: usize = 0;
        for i in 0..256 {
            if key[key_pos] == 0 {
                key_pos = 0;
            }
            j = j.wrapping_add(key[key_pos]).wrapping_add(sbox[i]);
            key_pos = (key_pos + 1) & 0xFF;
            sbox.swap(i, usize::from(j));
        }

        Self { sbox }
    }

    /// Applies the symmetric XOR keystream transform in place.
    pub fn transform_in_place(&self, buf: &mut [u8]) {
        let mut s = self.sbox;
        let mut i: u8 = 0;
        let mut j: u8 = 0;
        for byte in buf.iter_mut() {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[usize::from(i)]);
            s.swap(usize::from(i), usize::from(j));
            let k = s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))];
            *byte ^= k;
        }
    }

    /// Decrypts and decompresses a flag-3 chunk payload (`[decompressed_size: u32][encrypted(compressed_size: u32, zlib_stream)]`).
    pub fn decode_mode3(&self, raw: &[u8], chunk_id: u16, build: u32) -> Result<Vec<u8>> {
        if raw.len() < 8 {
            return Err(FissionError::Decryption(format!(
                "mode-3 chunk {chunk_id:#06x} too short ({} bytes)",
                raw.len()
            )));
        }

        let mut r = ByteReader::new(raw);
        let decompressed_size = r.read_u32()? as usize;
        let mut body = r.remaining_slice().to_vec();

        if (chunk_id & 1) == 1 && build > 285 && !body.is_empty() {
            let mask = ((chunk_id & 0xFF) ^ (chunk_id >> 8)) as u8;
            body[0] ^= mask;
        }

        self.transform_in_place(&mut body);

        if body.len() < 4 {
            return Err(FissionError::Decryption(format!(
                "decrypted mode-3 chunk {chunk_id:#06x} missing compressed length"
            )));
        }
        let compressed_size = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
        let stream = body
            .get(4..4 + compressed_size)
            .or_else(|| body.get(4..))
            .ok_or_else(|| {
                FissionError::Decryption(format!(
                    "mode-3 chunk {chunk_id:#06x} invalid compressed size {compressed_size}"
                ))
            })?;

        zlib_decompress(stream, Some(decompressed_size))
    }
}

/// Builds the 256-byte key buffer: truncates to 128 bytes, zero-pads to 256,
/// and stores `checksum.wrapping_mul(2)` at `min(data.len(), 128) + 1` (when `< 255`).
fn finalize_key(input: &[u8]) -> [u8; 256] {
    let mut key = [0u8; 256];
    let len = input.len();
    let copy_len = len.min(128);
    key[..copy_len].copy_from_slice(&input[..copy_len]);

    let checksum: u8 = input.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    if len < 255 {
        key[len + 1] = checksum.wrapping_mul(2);
    }
    key
}

/// Decompresses a flag-1 chunk payload (`[decompressed_size: u32][compressed_size: u32][zlib_stream]`).
pub fn decompress_mode1(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.len() < 8 {
        return Err(FissionError::Decompression(format!(
            "mode-1 chunk too short ({} bytes)",
            raw.len()
        )));
    }
    let mut r = ByteReader::new(raw);
    let decompressed_size = r.read_u32()? as usize;
    let compressed_size = r.read_u32()? as usize;
    let stream = if compressed_size <= r.remaining() {
        r.read_bytes(compressed_size)?
    } else {
        r.remaining_slice()
    };
    zlib_decompress(stream, Some(decompressed_size))
}

/// Decompresses a raw zlib stream.
pub fn zlib_decompress(stream: &[u8], expected_size: Option<usize>) -> Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(stream);
    let mut out = Vec::with_capacity(expected_size.unwrap_or(0).min(64 * 1024 * 1024));
    decoder
        .read_to_end(&mut out)
        .map_err(|e| FissionError::Decompression(e.to_string()))?;
    Ok(out)
}

/// Returns true if `bytes` starts with a standard zlib header (`0x78 0x01/0x5E/0x9C/0xDA`).
#[must_use]
pub fn looks_like_zlib(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes[0] != 0x78 {
        return false;
    }
    let hdr = u16::from_be_bytes([bytes[0], bytes[1]]);
    hdr % 31 == 0
}

#[cfg(test)]
mod tests {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    use super::{ChunkCipher, decompress_mode1, looks_like_zlib};

    #[test]
    fn cipher_is_symmetric() {
        let cipher = ChunkCipher::from_metadata_strings(&["TestGame", "Copyright", "test.mfa"]);
        let original = b"Clickteam Fusion chunk payload test!";
        let mut buf = original.to_vec();
        cipher.transform_in_place(&mut buf);
        assert_ne!(&buf, original);
        cipher.transform_in_place(&mut buf);
        assert_eq!(&buf, original);
    }

    #[test]
    fn mode1_roundtrip() {
        let payload = b"hello world from fission test payload";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(payload).unwrap();
        let compressed = enc.finish().unwrap();
        assert!(looks_like_zlib(&compressed));

        let mut chunk = Vec::new();
        chunk.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        chunk.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        chunk.extend_from_slice(&compressed);

        let decoded = decompress_mode1(&chunk).unwrap();
        assert_eq!(decoded, payload);
    }
}
