// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use thiserror::Error;

pub type Result<T> = std::result::Result<T, FissionError>;

#[derive(Debug, Error)]
pub enum FissionError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error(
        "unexpected end of data at offset {offset:#x} (needed {needed} bytes, remaining {remaining})"
    )]
    UnexpectedEof {
        offset: usize,
        needed: usize,
        remaining: usize,
    },

    #[error("invalid or unsupported container format: {0}")]
    InvalidContainer(String),

    #[error("invalid PE executable: {0}")]
    InvalidPe(String),

    #[error("invalid PackData section: {0}")]
    InvalidPackData(String),

    #[error("invalid CCN header: {0}")]
    InvalidCcnHeader(String),

    #[error("invalid project file at offset {offset:#x}: {message}")]
    InvalidProject { offset: usize, message: String },

    #[error("chunk {id:#06x} error: {message}")]
    ChunkError { id: u16, message: String },

    #[error("decompression failed: {0}")]
    Decompression(String),

    #[error("decryption failed: {0}")]
    Decryption(String),

    #[error("not supported: {0}")]
    Unsupported(String),

    #[error("not found: {0}")]
    NotFound(String),
}
