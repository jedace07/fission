use std::borrow::Cow;
use std::fs::File;
use std::ops::Range;
use std::path::{Path, PathBuf};

use memmap2::Mmap;
use serde::Serialize;

use crate::crypto::{looks_like_zlib, zlib_decompress};
use crate::error::{FissionError, Result};
use crate::reader::ByteReader;

/// Backing storage for an opened container: zero-copy memory map or owned bytes (for tests).
#[derive(Debug)]
pub enum BackingStore {
    Mmap(Mmap),
    Owned(Vec<u8>),
}

impl BackingStore {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Mmap(m) => m.as_ref(),
            Self::Owned(v) => v.as_slice(),
        }
    }
}

/// Kind of Clickteam container opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ContainerKind {
    /// Windows PE executable with embedded overlay data.
    PeOverlay,
    /// Windows PE stub paired with a sibling `.dat` file.
    UnpackedDat,
    /// Standalone `.ccn` runtime package.
    Ccn,
}

/// Entry inside a `PackData` archive (e.g., `mmfs2.dll`, `*.mfx`, runtime DLLs).
#[derive(Debug, Clone, Serialize)]
pub struct PackedFileEntry {
    pub name: String,
    pub flags: u32,
    pub offset: usize,
    pub raw_size: usize,
    pub compressed: bool,
}

impl PackedFileEntry {
    #[must_use]
    pub const fn range(&self) -> Range<usize> {
        self.offset..self.offset + self.raw_size
    }
}

/// Header of the Clickteam CCN stream (`PAMU` = Unicode, `PAME` = ANSI).
#[derive(Debug, Clone, Serialize)]
pub struct CcnHeader {
    pub magic: String,
    pub unicode: bool,
    pub runtime_version: u16,
    pub runtime_subversion: u16,
    pub product_version: u32,
    pub product_build: u32,
    /// Byte offset inside the backing store where the CCN header begins.
    pub header_offset: usize,
    /// Byte offset inside the backing store where the first chunk begins.
    pub chunks_offset: usize,
}

/// Memory-mapped Clickteam container exposing `PackData` and the CCN chunk stream.
#[derive(Debug)]
pub struct Container {
    source_path: PathBuf,
    data_path: PathBuf,
    kind: ContainerKind,
    store: BackingStore,
    pack_data_offset: Option<usize>,
    pack_format_version: Option<u32>,
    packed_files: Vec<PackedFileEntry>,
    ccn_header: CcnHeader,
}

impl Container {
    /// Opens a Clickteam `.exe`, `.dat`, or `.ccn` file using memory-mapped I/O.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let source_path = path.as_ref().to_path_buf();
        let file = File::open(&source_path)?;
        // SAFETY: We treat the memory map as read-only for the lifetime of the Container.
        // External modification of an open executable during analysis is out of scope,
        // matching standard binary analysis tooling (e.g. ripgrep, pelite).
        let mmap = unsafe { Mmap::map(&file)? };

        let bytes = mmap.as_ref();
        if bytes.len() >= 2 && &bytes[0..2] == b"MZ" {
            let pe_end = pe_overlay_offset(bytes)?;
            if pe_end < bytes.len() {
                Self::from_store(
                    source_path.clone(),
                    source_path,
                    ContainerKind::PeOverlay,
                    BackingStore::Mmap(mmap),
                    pe_end,
                )
            } else {
                // Unpacked stub EXE -> look for sibling .dat file
                let dat_path = source_path.with_extension("dat");
                if !dat_path.exists() {
                    return Err(FissionError::InvalidContainer(format!(
                        "PE executable has no overlay and sibling '{}' does not exist",
                        dat_path.display()
                    )));
                }
                let dat_file = File::open(&dat_path)?;
                // SAFETY: Same read-only mmap contract as above.
                let dat_mmap = unsafe { Mmap::map(&dat_file)? };
                Self::from_store(
                    source_path,
                    dat_path,
                    ContainerKind::UnpackedDat,
                    BackingStore::Mmap(dat_mmap),
                    0,
                )
            }
        } else if bytes.len() >= 4 && (&bytes[0..4] == b"PAMU" || &bytes[0..4] == b"PAME") {
            Self::from_store(
                source_path.clone(),
                source_path,
                ContainerKind::Ccn,
                BackingStore::Mmap(mmap),
                0,
            )
        } else if looks_like_packdata_header(bytes) {
            Self::from_store(
                source_path.clone(),
                source_path,
                ContainerKind::UnpackedDat,
                BackingStore::Mmap(mmap),
                0,
            )
        } else if bytes.starts_with(b"MFU2") {
            Err(FissionError::InvalidContainer(format!(
                "'{}' is an editor project (.mfa), not a compiled game; `fission mfa` reads those",
                source_path.display()
            )))
        } else {
            Err(FissionError::InvalidContainer(format!(
                "unrecognized file signature in '{}'",
                source_path.display()
            )))
        }
    }

    /// Constructs a container from an in-memory buffer (useful for unit tests).
    pub fn from_bytes(bytes: Vec<u8>, kind: ContainerKind, start_offset: usize) -> Result<Self> {
        Self::from_store(
            PathBuf::from("<memory>"),
            PathBuf::from("<memory>"),
            kind,
            BackingStore::Owned(bytes),
            start_offset,
        )
    }

    fn from_store(
        source_path: PathBuf,
        data_path: PathBuf,
        kind: ContainerKind,
        store: BackingStore,
        start_offset: usize,
    ) -> Result<Self> {
        let bytes = store.as_bytes();
        let mut reader = ByteReader::new(bytes);
        reader.seek(start_offset)?;

        let mut pack_data_offset = None;
        let mut pack_format_version = None;
        let mut packed_files = Vec::new();

        // Check whether PackData precedes the CCN header.
        let starts_with_ccn = reader
            .peek_bytes(4)
            .is_ok_and(|m| m == b"PAMU" || m == b"PAME");

        if !starts_with_ccn {
            pack_data_offset = Some(reader.position());
            let (fmt_ver, entries) = parse_pack_data(&mut reader)?;
            pack_format_version = Some(fmt_ver);
            packed_files = entries;
        }

        let header_offset = reader.position();
        let ccn_header = parse_ccn_header(&mut reader, header_offset)?;

        Ok(Self {
            source_path,
            data_path,
            kind,
            store,
            pack_data_offset,
            pack_format_version,
            packed_files,
            ccn_header,
        })
    }

    #[must_use]
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    #[must_use]
    pub fn data_path(&self) -> &Path {
        &self.data_path
    }

    #[must_use]
    pub const fn kind(&self) -> ContainerKind {
        self.kind
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.store.as_bytes()
    }

    #[must_use]
    pub const fn pack_data_offset(&self) -> Option<usize> {
        self.pack_data_offset
    }

    #[must_use]
    pub const fn pack_format_version(&self) -> Option<u32> {
        self.pack_format_version
    }

    #[must_use]
    pub fn packed_files(&self) -> &[PackedFileEntry] {
        &self.packed_files
    }

    #[must_use]
    pub const fn ccn_header(&self) -> &CcnHeader {
        &self.ccn_header
    }

    /// Returns the raw (possibly compressed) bytes of a packed file entry.
    pub fn raw_packed_file(&self, entry: &PackedFileEntry) -> Result<&[u8]> {
        self.bytes().get(entry.range()).ok_or_else(|| {
            FissionError::InvalidPackData(format!("entry '{}' out of bounds", entry.name))
        })
    }

    /// Extracts a packed file entry, automatically inflating zlib-compressed payloads.
    pub fn extract_packed_file(&self, entry: &PackedFileEntry) -> Result<Cow<'_, [u8]>> {
        let raw = self.raw_packed_file(entry)?;
        if entry.compressed {
            Ok(Cow::Owned(zlib_decompress(raw, None)?))
        } else {
            Ok(Cow::Borrowed(raw))
        }
    }

    /// Looks up a packed file by case-insensitive filename.
    #[must_use]
    pub fn find_packed_file(&self, name: &str) -> Option<&PackedFileEntry> {
        self.packed_files
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// Reads a runtime module such as `kcini.mfx`.
    ///
    /// Single-file builds pack their modules. Builds with external modules keep them next to the
    /// data file or in one of its subdirectories, whose name the developer chooses.
    #[must_use]
    pub fn find_module(&self, name: &str) -> Option<Cow<'_, [u8]>> {
        if let Some(entry) = self.find_packed_file(name) {
            return self.extract_packed_file(entry).ok();
        }
        // The name comes from the opened file, so never let it address another directory.
        if name.contains(['/', '\\', ':']) {
            return None;
        }
        let root = self.data_path.parent()?;
        let path = find_file_ignoring_case(root, name).or_else(|| {
            std::fs::read_dir(root)
                .ok()?
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .find_map(|e| find_file_ignoring_case(&e.path(), name))
        })?;
        std::fs::read(path).ok().map(Cow::Owned)
    }
}

fn find_file_ignoring_case(directory: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .find(|e| {
            e.file_name().eq_ignore_ascii_case(name) && e.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|e| e.path())
}

/// Computes the end of the last PE section on disk (the start of any PE overlay).
fn pe_overlay_offset(bytes: &[u8]) -> Result<usize> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return Err(FissionError::InvalidPe("missing MZ signature".into()));
    }
    let pe_off = u32::from_le_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]) as usize;
    if pe_off + 24 > bytes.len() || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return Err(FissionError::InvalidPe("missing PE\\0\\0 signature".into()));
    }

    let num_sections = u16::from_le_bytes([bytes[pe_off + 6], bytes[pe_off + 7]]) as usize;
    let opt_hdr_size = u16::from_le_bytes([bytes[pe_off + 20], bytes[pe_off + 21]]) as usize;
    let sections_start = pe_off + 24 + opt_hdr_size;
    let sections_end = sections_start + num_sections * 40;

    if sections_end > bytes.len() {
        return Err(FissionError::InvalidPe("section table truncated".into()));
    }

    let mut max_end = 0usize;
    for i in 0..num_sections {
        let off = sections_start + i * 40;
        let raw_size = u32::from_le_bytes([
            bytes[off + 16],
            bytes[off + 17],
            bytes[off + 18],
            bytes[off + 19],
        ]) as usize;
        let raw_ptr = u32::from_le_bytes([
            bytes[off + 20],
            bytes[off + 21],
            bytes[off + 22],
            bytes[off + 23],
        ]) as usize;
        if let Some(end) = raw_ptr.checked_add(raw_size)
            && end > max_end
        {
            max_end = end;
        }
    }

    Ok(max_end)
}

fn looks_like_packdata_header(bytes: &[u8]) -> bool {
    if bytes.len() < 32 {
        return false;
    }
    // Standard Fusion 2.x PackData signature: 77 77 77 77 49 87 47 12
    // Modified/anti-decompile variants still keep `87 47 12` at bytes 5..8 and header_size == 0x20 at 8..12.
    let hdr_size = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    (&bytes[0..8] == b"\x77\x77\x77\x77\x49\x87\x47\x12")
        || (&bytes[5..8] == b"\x87\x47\x12" && hdr_size == 0x20)
}

fn parse_pack_data(reader: &mut ByteReader<'_>) -> Result<(u32, Vec<PackedFileEntry>)> {
    let start = reader.position();
    let header = reader.read_bytes(32)?;

    let header_size = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let format_version = u32::from_le_bytes([header[16], header[17], header[18], header[19]]);
    let count = u32::from_le_bytes([header[28], header[29], header[30], header[31]]) as usize;

    // Validate header sanity: either standard signature, modified signature with 0x20 header size,
    // or Clickteam PackData where header_size == 0x20 and count is reasonable.
    if header_size != 0x20 && &header[0..4] != b"\x77\x77\x77\x77" {
        return Err(FissionError::InvalidPackData(format!(
            "unexpected PackData header at {start:#x}: magic={:02x?}, header_size={header_size:#x}",
            &header[0..8]
        )));
    }

    if count > 4096 {
        return Err(FissionError::InvalidPackData(format!(
            "unreasonable PackData entry count {count} at {start:#x}"
        )));
    }

    let mut entries = Vec::with_capacity(count);
    for idx in 0..count {
        let name_len = usize::from(reader.read_u16()?);
        // Detect UTF-16LE vs ANSI filenames: Fusion 2.5 (Unicode) stores UTF-16LE code units
        // where every ASCII character has a high 0x00 byte.
        let is_utf16 = reader
            .peek_bytes(2)
            .is_ok_and(|b| name_len > 0 && b[0] != 0 && b[1] == 0);
        let name = if is_utf16 {
            reader.read_utf16le_units(name_len)?
        } else {
            reader.read_ansi_fixed(name_len)?
        };
        let flags = reader.read_u32()?;
        let data_len = reader.read_u32()? as usize;
        let data_offset = reader.position();
        let data_slice = reader.read_bytes(data_len).map_err(|e| {
            FissionError::InvalidPackData(format!("entry #{idx} ('{name}') payload truncated: {e}"))
        })?;
        let compressed = looks_like_zlib(data_slice);
        entries.push(PackedFileEntry {
            name,
            flags,
            offset: data_offset,
            raw_size: data_len,
            compressed,
        });
    }

    Ok((format_version, entries))
}

fn parse_ccn_header(reader: &mut ByteReader<'_>, header_offset: usize) -> Result<CcnHeader> {
    let magic_bytes = reader.read_bytes(4)?;
    let unicode = match magic_bytes {
        b"PAMU" => true,
        b"PAME" => false,
        other => {
            return Err(FissionError::InvalidCcnHeader(format!(
                "expected 'PAMU' or 'PAME' at {header_offset:#x}, found {other:02x?}"
            )));
        }
    };

    let runtime_version = reader.read_u16()?;
    let runtime_subversion = reader.read_u16()?;
    let product_version = reader.read_u32()?;
    let product_build = reader.read_u32()?;
    let chunks_offset = reader.position();

    Ok(CcnHeader {
        magic: String::from_utf8_lossy(magic_bytes).into_owned(),
        unicode,
        runtime_version,
        runtime_subversion,
        product_version,
        product_build,
        header_offset,
        chunks_offset,
    })
}

#[cfg(test)]
mod tests {
    use super::{Container, ContainerKind};

    #[test]
    fn opens_minimal_in_memory_ccn() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"PAMU");
        buf.extend_from_slice(&770_u16.to_le_bytes());
        buf.extend_from_slice(&0_u16.to_le_bytes());
        buf.extend_from_slice(&3_u32.to_le_bytes());
        buf.extend_from_slice(&296_u32.to_le_bytes());

        let c = Container::from_bytes(buf, ContainerKind::Ccn, 0).unwrap();
        assert!(c.ccn_header().unicode);
        assert_eq!(c.ccn_header().product_build, 296);
        assert_eq!(c.ccn_header().chunks_offset, 16);
        assert!(c.packed_files().is_empty());
    }
}
