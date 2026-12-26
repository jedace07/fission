use encoding_rs::WINDOWS_1252;

use crate::error::{FissionError, Result};

/// Zero-copy little-endian binary reader over an in-memory byte slice.
#[derive(Debug, Clone)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    #[must_use]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    #[must_use]
    pub const fn as_slice(&self) -> &'a [u8] {
        self.data
    }

    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.data.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    #[must_use]
    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn seek(&mut self, offset: usize) -> Result<()> {
        if offset > self.data.len() {
            return Err(FissionError::UnexpectedEof {
                offset,
                needed: 0,
                remaining: 0,
            });
        }
        self.pos = offset;
        Ok(())
    }

    pub fn skip(&mut self, count: usize) -> Result<()> {
        let next = self
            .pos
            .checked_add(count)
            .ok_or(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: count,
                remaining: self.remaining(),
            })?;
        if next > self.data.len() {
            return Err(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: count,
                remaining: self.remaining(),
            });
        }
        self.pos = next;
        Ok(())
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: len,
                remaining: self.remaining(),
            })?;
        if end > self.data.len() {
            return Err(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: len,
                remaining: self.remaining(),
            });
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let slice = self.read_bytes(N)?;
        let mut arr = [0u8; N];
        arr.copy_from_slice(slice);
        Ok(arr)
    }

    pub fn peek_bytes(&self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: len,
                remaining: self.remaining(),
            })?;
        if end > self.data.len() {
            return Err(FissionError::UnexpectedEof {
                offset: self.pos,
                needed: len,
                remaining: self.remaining(),
            });
        }
        Ok(&self.data[self.pos..end])
    }

    pub fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_array::<1>()?[0])
    }

    pub fn read_i8(&mut self) -> Result<i8> {
        Ok(i8::from_le_bytes(self.read_array::<1>()?))
    }

    pub fn read_u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.read_array::<2>()?))
    }

    pub fn read_i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.read_array::<2>()?))
    }

    pub fn read_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read_array::<4>()?))
    }

    pub fn read_i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.read_array::<4>()?))
    }

    pub fn read_u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.read_array::<8>()?))
    }

    pub fn read_i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.read_array::<8>()?))
    }

    pub fn read_f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.read_array::<4>()?))
    }

    pub fn read_f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.read_array::<8>()?))
    }

    pub fn peek_u16(&self) -> Result<u16> {
        let b = self.peek_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn peek_i16(&self) -> Result<i16> {
        let b = self.peek_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    pub fn peek_u32(&self) -> Result<u32> {
        let b = self.peek_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads an exact count of UTF-16LE code units and decodes into a `String`.
    pub fn read_utf16le_units(&mut self, units: usize) -> Result<String> {
        let byte_len = units.checked_mul(2).ok_or(FissionError::UnexpectedEof {
            offset: self.pos,
            needed: usize::MAX,
            remaining: self.remaining(),
        })?;
        let raw = self.read_bytes(byte_len)?;
        let code_units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        Ok(String::from_utf16_lossy(&code_units))
    }

    /// Reads a NUL-terminated UTF-16LE string (consuming the terminating `0x0000` if present).
    pub fn read_utf16le_nul(&mut self) -> Result<String> {
        let mut units = Vec::new();
        while self.remaining() >= 2 {
            let unit = self.read_u16()?;
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// Reads a NUL-terminated Windows-1252 / ANSI string (consuming the terminating `0x00` if present).
    pub fn read_ansi_nul(&mut self) -> Result<String> {
        let start = self.pos;
        let rem = &self.data[start..];
        let end_rel = rem.iter().position(|&b| b == 0);
        let bytes = if let Some(rel) = end_rel {
            self.pos = start + rel + 1;
            &rem[..rel]
        } else {
            self.pos = self.data.len();
            rem
        };
        let (cow, _, _) = WINDOWS_1252.decode(bytes);
        Ok(cow.into_owned())
    }

    /// Reads a fixed-length ANSI string, stopping at the first NUL byte while advancing `len` bytes.
    pub fn read_ansi_fixed(&mut self, len: usize) -> Result<String> {
        let raw = self.read_bytes(len)?;
        let trimmed = raw
            .iter()
            .position(|&b| b == 0)
            .map_or(raw, |idx| &raw[..idx]);
        let (cow, _, _) = WINDOWS_1252.decode(trimmed);
        Ok(cow.into_owned())
    }

    /// Reads a NUL-terminated string using either UTF-16LE (`unicode = true`) or ANSI (`unicode = false`).
    pub fn read_cstr(&mut self, unicode: bool) -> Result<String> {
        if unicode {
            self.read_utf16le_nul()
        } else {
            self.read_ansi_nul()
        }
    }

    /// Reads a fixed-length string (in characters: `len * 2` bytes for UTF-16LE, `len` bytes for ANSI),
    /// trimming at the first NUL terminator.
    pub fn read_fixed_str(&mut self, chars: usize, unicode: bool) -> Result<String> {
        if unicode {
            let s = self.read_utf16le_units(chars)?;
            Ok(s.split('\0').next().unwrap_or_default().to_string())
        } else {
            self.read_ansi_fixed(chars)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ByteReader;

    #[test]
    fn reads_primitives_and_strings() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x1234_u16.to_le_bytes());
        buf.extend_from_slice(&(-42_i32).to_le_bytes());
        // UTF-16LE "Hi\0"
        buf.extend_from_slice(&[b'H', 0, b'i', 0, 0, 0]);
        // ANSI "Ok\0"
        buf.extend_from_slice(b"Ok\0");

        let mut r = ByteReader::new(&buf);
        assert_eq!(r.read_u16().unwrap(), 0x1234);
        assert_eq!(r.read_i32().unwrap(), -42);
        assert_eq!(r.read_cstr(true).unwrap(), "Hi");
        assert_eq!(r.read_cstr(false).unwrap(), "Ok");
        assert_eq!(r.remaining(), 0);
    }
}
