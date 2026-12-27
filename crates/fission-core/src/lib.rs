// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

pub mod ace;
pub mod assets;
pub mod ast;
pub mod chunks;
pub mod container;
pub mod crypto;
pub mod error;
pub mod export;
pub mod format;
pub mod parse;
pub mod project;
pub mod reader;
pub mod xref;

pub use project::Project;

use std::borrow::Cow;
use std::path::Path;

use serde::Serialize;

use crate::chunks::{
    ChunkEncoding, ChunkEntry, ParseContext, chunk_id, decode_chunk_payload, derive_cipher,
    scan_chunks,
};
use crate::container::{CcnHeader, Container, ContainerKind, PackedFileEntry};
use crate::error::Result;
use crate::reader::ByteReader;

/// High-level metadata summary extracted cheaply (without decoding asset banks).
#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub source_path: String,
    pub data_path: String,
    pub container_kind: ContainerKind,
    pub ccn_header: CcnHeader,
    pub plus: bool,
    pub app_name: Option<String>,
    pub author: Option<String>,
    pub copyright: Option<String>,
    pub editor_filename: Option<String>,
    pub target_filename: Option<String>,
    pub packed_file_count: usize,
    pub top_level_chunk_count: usize,
    pub frame_count: usize,
    pub encrypted_chunk_count: usize,
    pub cipher_verified: bool,
}

/// An opened, memory-mapped Clickteam Fusion package with indexed chunks and derived cipher.
#[derive(Debug)]
pub struct Package {
    container: Container,
    chunks: Vec<ChunkEntry>,
    ctx: ParseContext,
    cipher_verified: bool,
    app_name: Option<String>,
    author: Option<String>,
    copyright: Option<String>,
    editor_filename: Option<String>,
    target_filename: Option<String>,
}

impl Package {
    /// Opens a Clickteam `.exe`, `.dat`, or `.ccn`, scans its top-level chunks lazily,
    /// and derives + verifies the decryption key.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let container = Container::open(path)?;
        let chunks = scan_chunks(container.bytes(), container.ccn_header().chunks_offset)?;
        let mut ctx = ParseContext::from_container(&container, &chunks);

        let derived = derive_cipher(container.bytes(), &chunks, &ctx)?;
        ctx.cipher = derived.cipher;
        let cipher_verified = derived.verified;
        let app_name = derived.app_name;
        let copyright = derived.copyright;
        let editor_filename = derived.editor_filename;

        let read_opt_str = |id: u16| -> Option<String> {
            let entry = chunks.iter().find(|c| c.id == id)?;
            let payload = decode_chunk_payload(container.bytes(), entry, &ctx).ok()?;
            ByteReader::new(&payload).read_cstr(ctx.unicode).ok()
        };

        let author = read_opt_str(chunk_id::AUTHOR);
        let target_filename = read_opt_str(chunk_id::TARGET_FILENAME);

        Ok(Self {
            container,
            chunks,
            ctx,
            cipher_verified,
            app_name,
            author,
            copyright,
            editor_filename,
            target_filename,
        })
    }

    #[must_use]
    pub const fn container(&self) -> &Container {
        &self.container
    }

    #[must_use]
    pub fn chunks(&self) -> &[ChunkEntry] {
        &self.chunks
    }

    #[must_use]
    pub const fn context(&self) -> &ParseContext {
        &self.ctx
    }

    #[must_use]
    pub fn packed_files(&self) -> &[PackedFileEntry] {
        self.container.packed_files()
    }

    /// Decodes a top-level chunk's payload on demand.
    pub fn read_chunk(&self, entry: &ChunkEntry) -> Result<Cow<'_, [u8]>> {
        decode_chunk_payload(self.container.bytes(), entry, &self.ctx)
    }

    /// Finds the first top-level chunk with the given ID and decodes it.
    pub fn read_chunk_by_id(&self, id: u16) -> Result<Option<Cow<'_, [u8]>>> {
        let Some(entry) = self.chunks.iter().find(|c| c.id == id) else {
            return Ok(None);
        };
        Ok(Some(self.read_chunk(entry)?))
    }

    /// Returns a compact overview of the opened package.
    #[must_use]
    pub fn summary(&self) -> ProjectSummary {
        let frame_count = self
            .chunks
            .iter()
            .filter(|c| c.id == chunk_id::FRAME)
            .count();
        let encrypted_chunk_count = self
            .chunks
            .iter()
            .filter(|c| {
                matches!(
                    c.encoding,
                    ChunkEncoding::Encrypted | ChunkEncoding::EncryptedCompressed
                )
            })
            .count();
        ProjectSummary {
            source_path: self.container.source_path().display().to_string(),
            data_path: self.container.data_path().display().to_string(),
            container_kind: self.container.kind(),
            ccn_header: self.container.ccn_header().clone(),
            plus: self.ctx.plus,
            app_name: self.app_name.clone(),
            author: self.author.clone(),
            copyright: self.copyright.clone(),
            editor_filename: self.editor_filename.clone(),
            target_filename: self.target_filename.clone(),
            packed_file_count: self.container.packed_files().len(),
            top_level_chunk_count: self.chunks.len(),
            frame_count,
            encrypted_chunk_count,
            cipher_verified: self.cipher_verified,
        }
    }
}
