// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reading and writing the primitives that `.mfa` files are made of.

use std::fmt;

use fission_core::error::{FissionError, Result};
use fission_core::reader::ByteReader;

/// A value with one binary form: writing what was read reproduces the same bytes.
pub trait Binary: Sized {
    fn read(r: &mut ByteReader<'_>) -> Result<Self>;
    fn write(&self, out: &mut Vec<u8>);
}

/// Declares structs stored as their fields in order, so that reading and writing cannot disagree.
macro_rules! record {
    ($(
        $(#[$meta:meta])*
        pub struct $name:ident {
            $($(#[$field_meta:meta])* pub $field:ident: $ty:ty,)*
        }
    )*) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)*
        }

        impl $crate::codec::Binary for $name {
            fn read(
                r: &mut fission_core::reader::ByteReader<'_>,
            ) -> fission_core::error::Result<Self> {
                Ok(Self { $($field: $crate::codec::Binary::read(r)?,)* })
            }

            fn write(&self, out: &mut Vec<u8>) {
                $($crate::codec::Binary::write(&self.$field, out);)*
            }
        }
    )*};
}
pub(crate) use record;

pub(crate) fn invalid<T>(offset: usize, message: impl Into<String>) -> Result<T> {
    Err(FissionError::InvalidProject {
        offset,
        message: message.into(),
    })
}

pub(crate) fn expect_tag(r: &mut ByteReader<'_>, tag: [u8; 4]) -> Result<()> {
    let offset = r.position();
    let found = r.read_array::<4>()?;
    if found == tag {
        return Ok(());
    }
    invalid(
        offset,
        format!(
            "expected {:?}, found {:?}",
            tag.escape_ascii().to_string(),
            found.escape_ascii().to_string()
        ),
    )
}

/// Reads a record that has to fill `bytes` completely.
pub(crate) fn read_all<T: Binary>(bytes: &[u8]) -> Result<T> {
    let mut r = ByteReader::new(bytes);
    let value = T::read(&mut r)?;
    if r.remaining() == 0 {
        Ok(value)
    } else {
        invalid(r.position(), format!("{} bytes left over", r.remaining()))
    }
}

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl Binary for $ty {
            fn read(r: &mut ByteReader<'_>) -> Result<Self> {
                Ok(Self::from_le_bytes(r.read_array()?))
            }

            fn write(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    )*};
}
integers!(u8, i16, u16, i32, u32, f32);

impl<T: Binary + Copy + Default, const N: usize> Binary for [T; N] {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let mut items = [T::default(); N];
        for item in &mut items {
            *item = T::read(r)?;
        }
        Ok(items)
    }

    fn write(&self, out: &mut Vec<u8>) {
        for item in self {
            item.write(out);
        }
    }
}

/// A 32-bit count followed by the items.
impl<T: Binary> Binary for Vec<T> {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let count = r.read_u32()? as usize;
        // The count is untrusted, but every item takes at least a byte.
        let mut items = Self::with_capacity(count.min(r.remaining()).min(4096));
        for _ in 0..count {
            items.push(T::read(r)?);
        }
        Ok(items)
    }

    fn write(&self, out: &mut Vec<u8>) {
        (self.len() as u32).write(out);
        for item in self {
            item.write(out);
        }
    }
}

/// A byte that says whether the value follows.
impl<T: Binary> Binary for Option<T> {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let offset = r.position();
        match r.read_u8()? {
            0 => Ok(None),
            1 => T::read(r).map(Some),
            other => invalid(offset, format!("expected 0 or 1, found {other}")),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        u8::from(self.is_some()).write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }
}

/// Bytes with a 32-bit length in front, kept as they are.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Blob(pub Vec<u8>);

impl fmt::Debug for Blob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Blob({} bytes)", self.0.len())
    }
}

impl Binary for Blob {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let len = r.read_u32()? as usize;
        Ok(Self(r.read_bytes(len)?.to_vec()))
    }

    fn write(&self, out: &mut Vec<u8>) {
        (self.0.len() as u32).write(out);
        out.extend_from_slice(&self.0);
    }
}

/// A string with its length in front. The top bit of the length marks UTF-16.
///
/// Code units are kept as stored because editors accept unpaired surrogates.
#[derive(Clone, PartialEq, Eq)]
pub enum Text {
    Wide(Vec<u16>),
    Narrow(Vec<u8>),
}

const WIDE: u32 = 0x8000_0000;

impl Default for Text {
    fn default() -> Self {
        Self::Wide(Vec::new())
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::Wide(text.encode_utf16().collect())
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wide(units) => f.write_str(&String::from_utf16_lossy(units)),
            Self::Narrow(bytes) => f.write_str(&String::from_utf8_lossy(bytes)),
        }
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string(), f)
    }
}

impl Text {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        match self {
            Self::Wide(units) => units.is_empty(),
            Self::Narrow(bytes) => bytes.is_empty(),
        }
    }

    /// The text, or `None` when there is none.
    #[must_use]
    pub fn to_option(&self) -> Option<String> {
        (!self.is_empty()).then(|| self.to_string())
    }
}

impl Binary for Text {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let len = r.read_u32()?;
        let units = (len & !WIDE) as usize;
        if len & WIDE == 0 {
            return Ok(Self::Narrow(r.read_bytes(units)?.to_vec()));
        }
        let (pairs, _) = r.read_bytes(units * 2)?.as_chunks::<2>();
        Ok(Self::Wide(
            pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect(),
        ))
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Wide(units) => {
                (units.len() as u32 | WIDE).write(out);
                for unit in units {
                    unit.write(out);
                }
            }
            Self::Narrow(bytes) => {
                (bytes.len() as u32).write(out);
                out.extend_from_slice(bytes);
            }
        }
    }
}

/// Settings stored as `id, length, data`, ending with id 0.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options(pub Vec<OptionEntry>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionEntry {
    pub id: u8,
    pub data: Blob,
}

impl Options {
    #[must_use]
    pub fn get(&self, id: u8) -> Option<&[u8]> {
        let entry = self.0.iter().find(|e| e.id == id)?;
        Some(&entry.data.0)
    }
}

impl Binary for Options {
    fn read(r: &mut ByteReader<'_>) -> Result<Self> {
        let mut entries = Vec::new();
        loop {
            match r.read_u8()? {
                0 => return Ok(Self(entries)),
                id => entries.push(OptionEntry {
                    id,
                    data: Blob::read(r)?,
                }),
            }
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        for entry in &self.0 {
            entry.id.write(out);
            entry.data.write(out);
        }
        0u8.write(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Binary>(bytes: &[u8]) -> T {
        let value: T = read_all(bytes).unwrap();
        let mut out = Vec::new();
        value.write(&mut out);
        assert_eq!(out, bytes);
        value
    }

    #[test]
    fn keeps_both_string_encodings() {
        let wide: Text = round_trip(b"\x02\0\0\x80H\0i\0");
        assert_eq!(wide.to_string(), "Hi");
        let narrow: Text = round_trip(b"\x02\0\0\0Hi");
        assert_eq!(narrow.to_string(), "Hi");
        assert_ne!(wide, narrow);
        // An unpaired surrogate has no equivalent in a Rust string.
        round_trip::<Text>(b"\x01\0\0\x80\0\xD8");
    }

    #[test]
    fn options_end_with_a_zero_id() {
        let options: Options = round_trip(b"\x2D\x02\0\0\0ab\x30\0\0\0\0\0");
        assert_eq!(options.get(0x2D), Some(&b"ab"[..]));
        assert_eq!(options.get(0x30), Some(&b""[..]));
        assert_eq!(options.get(0x31), None);
    }

    #[test]
    fn huge_counts_fail_without_allocating() {
        assert!(read_all::<Vec<u32>>(b"\xFF\xFF\xFF\xFF\0\0").is_err());
        assert!(read_all::<Text>(b"\xFF\xFF\xFF\xFF\0\0").is_err());
        assert!(read_all::<Blob>(b"\xFF\xFF\xFF\xFF\0\0").is_err());
    }

    #[test]
    fn presence_bytes_are_checked() {
        assert_eq!(round_trip::<Option<u8>>(b"\x01\x07"), Some(7));
        assert!(read_all::<Option<u8>>(b"\x02\x07").is_err());
    }
}
