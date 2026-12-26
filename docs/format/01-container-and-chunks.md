# Container, PackData, and CCN Chunk Format

This document captures the empirical binary layout of Windows Clickteam Fusion 2.5 / 2.5+ executables, unpacked `.dat` files, and standalone `.ccn` packages verified against compiled test binaries.

## 1. Container Layout

### 1.1 Packed PE Executable
- Standard Windows PE32/PE32+ executable (`MZ` / `PE\0\0`).
- Let `overlay_offset = max(section.PointerToRawData + section.SizeOfRawData)` across all PE sections.
- If `file_size > overlay_offset`, the Clickteam payload begins at `overlay_offset`.

### 1.2 Unpacked Executable + `.dat`
- If `file_size == overlay_offset` (no PE overlay), the runtime loads a sibling `<basename>.dat` file starting at offset `0`.

### 1.3 Standalone `.ccn`
- Begins directly at offset `0` with the 4-byte magic `PAMU` (Unicode) or `PAME` (ANSI), with no preceding `PackData` section.

## 2. PackData Header & File Table

When present (immediately before `PAMU`/`PAME`), `PackData` begins with a 32-byte header:

| Offset | Size | Type | Description |
| --- | --- | --- | --- |
| `0x00` | 8 | `[u8; 8]` | Magic signature (`77 77 77 77 49 87 47 12` standard; some obfuscated builds alter leading bytes while retaining `87 47 12` at `0x05..0x08` and `header_size == 0x20`) |
| `0x08` | 4 | `u32` | `header_size` (`0x20`) |
| `0x0C` | 4 | `u32` | `data_size` |
| `0x10` | 4 | `u32` | `format_version` (observed `2` for Standard, `3` for Developer) |
| `0x14` | 8 | `[u8; 8]` | Flags / reserved |
| `0x1C` | 4 | `u32` | `entry_count` |

Followed by `entry_count` entries:

| Field | Type | Description |
| --- | --- | --- |
| `name_len` | `u16` | Character count (UTF-16LE code units in Unicode builds, bytes in ANSI builds) |
| `name` | `[u16; name_len]` or `[u8; name_len]` | Packed filename (e.g., `mmfs2.dll`, `*.mfx`) |
| `flags` | `u32` | Entry flags / checksum |
| `data_len` | `u32` | Payload byte length |
| `data` | `[u8; data_len]` | Payload bytes (commonly zlib-compressed when starting with a valid `0x78` zlib header) |

## 3. CCN Header

Immediately following `PackData` (or at offset `0` for `.ccn`):

| Offset | Size | Type | Description |
| --- | --- | --- | --- |
| `0x00` | 4 | `[u8; 4]` | `PAMU` (UTF-16LE strings) or `PAME` (Windows-1252 ANSI strings) |
| `0x04` | 2 | `u16` | `runtime_version` (e.g. `770` / `0x0302`) |
| `0x06` | 2 | `u16` | `runtime_subversion` |
| `0x08` | 4 | `u32` | `product_version` (`2` = Standard, `3` = Developer) |
| `0x0C` | 4 | `u32` | `product_build` (e.g. `284`, `292`, `294`, `295`, `296`) |

## 4. Sequential Chunk Stream

Starting at `ccn_offset + 16`, chunks repeat until `0x7F7F` (`Last`):

| Offset | Size | Type | Description |
| --- | --- | --- | --- |
| `0x00` | 2 | `u16` | `chunk_id` |
| `0x02` | 2 | `u16` | `chunk_flag` (encoding mode) |
| `0x04` | 4 | `u32` | `raw_size` |
| `0x08` | `raw_size` | `[u8]` | Encoded payload |

### Encoding Modes (`chunk_flag`)
- **`0` (Raw):** Payload bytes as-is.
- **`1` (Compressed):** `[decompressed_size: u32][compressed_size: u32][zlib_stream]`.
- **`2` (Encrypted):** Raw payload XORed with the 256-byte RC4-family keystream.
- **`3` (Encrypted + Compressed):** `[decompressed_size: u32][encrypted_body]`.
  - If `(chunk_id & 1) == 1 && product_build > 285`, XOR `encrypted_body[0]` with `((chunk_id & 0xFF) ^ (chunk_id >> 8)) as u8` prior to stream decryption.
  - Decrypting `encrypted_body` yields `[compressed_size: u32][zlib_stream]`.

### Decryption Key Derivation
- Concatenate non-zero bytes of the UTF-16LE code units of `(AppName, Copyright, EditorFilename)` (for build `>= 285`) or `(EditorFilename, AppName, Copyright)` (older builds).
- Place up to the first 128 bytes into a 256-byte zero-initialized buffer; if `len < 255`, write `(sum_of_bytes * 2) as u8` at index `len + 1`.
- Use the 256-byte buffer to run standard RC4 KSA (resetting `key_pos = 0` whenever `key[key_pos] == 0`).
