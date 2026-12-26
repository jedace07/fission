# Frames, Events, Objects, and Asset Banks

Clean-room binary layout notes verified across Clickteam Fusion 2.5 and 2.5+ builds (`b283`–`b296`).

## 1. Object Definitions

### Classic Fusion 2.5 (`FrameItems`, `0x2229` / `0x223F`)
- Starts with `count: u32`.
- Followed by `count` nested chunk streams terminated by `0x7F7F`:
  - `0x4444` (`ObjectInfoHeader`, 16 bytes): `handle: u16`, `object_type: i16`, `flags: u16`, `reserved: u16`, `ink_effect: u32`, `ink_effect_param: u32`.
  - `0x4445` (`ObjectInfoName`): NUL-terminated UTF-16LE/ANSI string.
  - `0x4446` (`ObjectCommon`): object-specific properties, qualifiers, alterable values/strings, counter/paragraph defaults.

### Fusion 2.5+ Split Object Tables (`0x2253`–`0x2257`)
- `0x2253` (`ObjectHeaders`): packed array of 16-byte `ObjectInfoHeader` structs.
- `0x2254` (`ObjectNames`): sequential NUL-terminated object names matching `ObjectHeaders` order.
- `0x2255` (`ObjectShaders`): sequential shader index + parameter records.
- `0x2256` (`ObjectProperties`) + `0x2257` (`ObjectPropOffsets`): `u32` byte offsets into `ObjectProperties`, each pointing to a mode-1 compressed (`[decomp_len: u32][comp_len: u32][zlib]`) `ObjectCommon` payload.

## 2. Frames & Events (`0x3333`)

Each `0x3333` chunk contains a nested chunk stream:
- `0x3334` (`FrameHeader`): `width: i32`, `height: i32`, `background_color: u32`, `flags: u32`.
- `0x3335` (`FrameName`): NUL-terminated string.
- `0x334C` (`FrameHandle`): `u16` handle (Fusion 2.5+).
- `0x3341` (`FrameLayers`): `count: u32`, then `count` records of `flags: u32`, `x_coeff: f32`, `y_coeff: f32`, `num_backdrops: u32`, `backdrops_offset: u32`, `name: cstr`.
- `0x3338` (`FrameInstances`): `count: u32`, then `count` 20-byte records (`handle: u16`, `object_info: u16`, `x: i32`, `y: i32`, `parent_type: i16`, `instance_value: i16`, `layer: i16`, `parent_handle: i16`).
- `0x333D` (`FrameEvents`): tagged stream:
  - `ER>>` / `KR>>`: `max_objects: u16`, `max_object_infos: u16`, `players: u16`, `condition_counts: [u16; 17]`, `qualifier_count: u16`, `qualifiers: [(object_info: u16, object_type: i16); qualifier_count]`.
  - `ERes`: `total_event_bytes: u32`.
  - `ERev` (may repeat multiple times): `block_bytes: u32`, followed by sequential `Event` records (`size = abs(i16)`).
  - `ERop`: `option_flags: u32`.
  - `<<ER`: end of stream.

### Build-Specific Event & Condition/Action Framing
- **Event header tail:**
  - `build < 284`: `restricted: i16`, `restrict_cpt: i16`, `identifier: i16`, `undo: i16` (8 bytes).
  - `284 <= build < 296`: `reserved: u16`, `restricted: i32`, `restrict_cpt: i32` (10 bytes).
  - `build >= 296`: `reserved: u16` (2 bytes).
- **Condition / Action header (`build >= 296`):**
  - `object_info: u16` is only present when `object_type == -7 || object_type >= 0`.
  - Followed by `flags_296: u8` (bit 7 = negated) and `param_count: u8`.

## 3. Asset Banks (`0x6666`, `0x6668`)

Both `ImageBank` (`0x6666`) and `SoundBank` (`0x6668`) are stored with chunk flag `0` (raw) and start with `count: u32`, allowing zero-copy offset indexing directly inside a memory-mapped file.

- **ImageBank (Classic 2.5):** Each entry is `[handle: u32][decomp_size: u32][comp_size: u32][zlib(32-byte image header + pixel buffer)]`.
- **ImageBank (Fusion 2.5+):** Each entry is a 40-byte inline header (`handle`, `unk`, `checksum`, `refs`, `data_size`, `width`, `height`, `graphic_mode`, `flags`, `pad`, `hotspot_x/y`, `action_x/y`, `transparent_color`) followed by `data_size` bytes (`[decomp_size: u32][lz4_block]` when LZ4 flag bits are set, yielding BGRA8 for `graphic_mode == 8`).
- **SoundBank:** Each entry is a 32-byte header (`handle`, `checksum`, `refs`, `decomp_size`, `flags`, `reserved`, `name_len`, `comp_size`) followed by `comp_size` bytes (zlib or raw) decoding to `[name (name_len chars)][WAV/OGG/MP3/FLAC/MIDI payload]`.
