# Frames, Events, Objects, and Asset Banks

Binary layouts found in games from Clickteam Fusion 2.5 and 2.5+, builds 283 to 296.

## 1. Object Definitions

### Classic Fusion 2.5 (`FrameItems`, `0x2229` / `0x223F`)
- Starts with `count: u32`.
- Followed by `count` nested chunk streams terminated by `0x7F7F`:
  - `0x4444` (`ObjectInfoHeader`, 16 bytes): `handle: u16`, `object_type: i16`, `flags: u16`, `reserved: u16`, `ink_effect: u32`, `ink_effect_param: u32`.
  - `0x4445` (`ObjectInfoName`): NUL-terminated UTF-16LE/ANSI string.
  - `0x4446` (`ObjectCommon`): object-specific properties, qualifiers, alterable values/strings, counter/paragraph defaults.
  - `0x4448`: the object's shader, as in `ObjectShaders` below but without the size.

### Fusion 2.5+ Split Object Tables (`0x2253`–`0x2257`)
- `0x2253` (`ObjectHeaders`): packed array of 16-byte `ObjectInfoHeader` structs.
- `0x2254` (`ObjectNames`): sequential NUL-terminated object names matching `ObjectHeaders` order.
- `0x2255` (`ObjectShaders`): a record per object, in the same order: `size: u32`, or 0 if the object has no shader, then `index: i32`, `parameter_count: u32`, and a 4-byte value per parameter.
- `0x2256` (`ObjectProperties`) + `0x2257` (`ObjectPropOffsets`): `u32` byte offsets into `ObjectProperties`, each pointing to a mode-1 compressed (`[decomp_len: u32][comp_len: u32][zlib]`) `ObjectCommon` payload.

### `ObjectCommon` Payloads

Text, counters, active objects, and extensions share a fixed-size header of 16-bit fields. The offsets in it are relative to the start of the payload, and zero means the block is absent:

| Field | Builds up to 283 | Later builds |
| --- | --- | --- |
| Movements | `0x04` | `0x06` |
| Animations | `0x06` | `0x04` |
| Counter value | `0x0A` | `0x0E` |
| Text or counter display | `0x0C` | `0x24` |
| Settings of an extension object | `0x24` | `0x0C` |
| Qualifiers, 8 × `u16`, unused ones `0xFFFF` | `0x14` | `0x14` |
| Alterable values, strings | `0x26`, `0x28` | `0x26`, `0x28` |
| Second flags word | `0x2A` | `0x2A` |
| Tag of the extension, 4 characters | `0x2E` | `0x2E` |

The movements block directly follows the header, at offset 70. That tells the two field orders apart: only the older one has 70 at `0x04`. Bit `0x08` of the second flags word is set when the object is visible at the start of the frame.

- **Animations:** `size: u16`, `count: u16`, then an offset per animation. Each animation has 32 direction offsets, relative to itself. A direction holds `min_speed: u8`, `max_speed: u8`, `repeat: u16` (0 = forever), `back_to: u16`, `frame_count: u16`, and its image handles. Direction 0 points right, and 8 points up.
- **Text:** `size: u32`, `width: u32`, `height: u32`, `paragraph_count: u32`, then an offset per paragraph to `font: u16`, `flags: u16`, `color: u32`, and the string.
- **Counter value:** `size: u16`, then `initial`, `minimum`, and `maximum` as `i32`. The initial value may lie outside the range.
- **Counter display:** `size: u32`, `width: u32`, `height: u32`, `player: u16`, `display: u16`, `flags: u16`, `font: u16`. The display is 0 hidden, 1 numbers, 2 vertical bar, 3 horizontal bar, 4 animation, or 5 text. Numbers and animations continue with `count: u16` and image handles. For numbers, the first eleven are `0`–`9` and `-`; what the others stand for is not verified. Bars and text continue with `border_size: u16`, `border_color: u32`, `shape: u16`, `fill: u16`, two `u32` colors, and `vertical: u16`. Flag `0x100` makes a bar grow the other way. The lower flags format numbers, but their meaning is not known.
- **Extension settings:** `size: u32`, `max_size: u32`, `version: u32`, a `u32` that the runtime overwrites, `u32`, and then what the extension defines. `size` covers everything.
- **Backdrop** (type 1): `size: u32`, two `u16` obstacle and collision modes, `width: u32`, `height: u32`, `image: u16`.
- **Quick Backdrop** (type 0): as above up to the height, then `border_size: u16`, `border_color: u32`, `shape: u16` (1 line, 2 rectangle, 3 ellipse), and `fill: u16` (0 none, 1 color, 2 gradient of two colors and a `u16` direction, 3 image).

The low 12 bits of `ink_effect` number the effect. Its parameter is a transparency from 0 to 128 for effect 1. For other effects, a nonzero parameter holds the opacity in its highest byte.

## 2. Frames & Events (`0x3333`)

Each `0x3333` chunk contains a nested chunk stream:
- `0x3334` (`FrameHeader`): `width: i32`, `height: i32`, `background_color: u32`, `flags: u32`.
- `0x3335` (`FrameName`): NUL-terminated string.
- `0x334C` (`FrameHandle`): `u16` handle (Fusion 2.5+).
- `0x3341` (`FrameLayers`): `count: u32`, then `count` records of `flags: u32`, `x_coeff: f32`, `y_coeff: f32`, `num_backdrops: u32`, `backdrops_offset: u32`, `name: cstr`. Flag `0x20000` hides the layer at the start of the frame.
- `0x3338` (`FrameInstances`): `count: u32`, then `count` 20-byte records (`handle: u16`, `object_info: u16`, `x: i32`, `y: i32`, `parent_type: i16`, `instance_value: i16`, `layer: i16`, `parent_handle: i16`). `parent_type` is 0 for an object placed on the frame, 1 for one that events create at a position, and 2 for one that events create at another object, which is `instance_value`. In the last case `instance_value` is often 0 for no apparent reason. The parameter of the action that creates the instance is more reliable.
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

### Constant Operands Stored Inline (`build >= 296`)

When every operand of a common test or assignment is a constant, the runtime format drops the parameter records (`param_count == 0`) and stores the operands directly after the header. Bit 3 of `flags_296` (`0x08`) selects an `f64` value instead of an `i32`.

| ACE | Payload |
| --- | --- |
| Object conditions `-42`, `-43` (compare Alterable Value) | `comparison: u16`, `index: u32`, `value` |
| Conditions `(-1, -28..=-33)` (compare Global Value) | `index: u32`, `value: i32`; the number implies the comparison: `==`, `!=`, `<=`, `<`, `>=`, `>` |
| Object actions `31`, `32`, `33` (set, add to, subtract from Alterable Value) | `index: u32`, `value` |
| Actions `(-1, 27..=38)` (set, add to, subtract from Global Value) | `index: u32`, `value`; the number implies the operand type |
| Actions `(-1, 6)`, `(-1, 7)` (activate, deactivate group) | `group_id: u16` |
| Object action `63`, action `(-3, 32)` (set effect) | `effect: u16`: `0x1000 \| shader index`, or an ink effect number |

Object actions 2 and 3 (set X, set Y) can have two parameters. Action 2 then sets X before Y. Action 3 sets Y before X. The event sheet shows each assignment in that order, since the second expression can read the first result.

Fission turns these back into ordinary parameters, so later stages see one representation. The double-precision Global Value conditions (`-34..=-39`) are decoded by analogy: no analyzed game uses them.

Comparison codes are `0 ==`, `1 !=`, `2 <=`, `3 <`, `4 >=`, `5 >`.

### Child Events (2.5+)

- Action `(-1, 43)` runs the child events that follow. Its parameter (code 69) lists the objects whose selection the children inherit: `count: u32`, `object_info: u32` × `count`, `0xFFFFFFFF`.
- Child events carry event flag `0x8000` and usually start with condition `(-1, -43)`, which restores that selection.
- An event whose first condition is `(-1, -42)` closes the block. Its actions belong to the parent and run after the children.

### Parameter Payloads

| Code | Payload |
| --- | --- |
| 9 (create), 16 (position), 18 (shoot) | 22-byte placement: `parent: u16` (`0xFFFF` = absolute), `flags: u16`, `x: i16`, `y: i16`, `slope: i16`, `angle: i16`, `direction: i32`, `parent_type: i16`, `object_info_list: i16`, `layer: i16` (zero-based). Create adds `instance: u16`, `object_info: u16`. Shoot adds those, 4 reserved bytes, and `speed: i16`. |
| 11 | Fast loop number, used when the build stripped loop names |
| 26 | Frame *handle*, not index |
| 37 | Comment line, only in [project files](03-project-files.md): a 92-byte `LOGFONTW`, then the number of its text as `u16` |
| 38 | Group header: `flags: u16` (bit 0 = inactive at start), `id: u16`, optional name |
| 64 | Effect name. A project stores a shader filename or a built-in name. The empty string, `Invert`, `Add`, `Mono`, and `Sub` correspond to inline effects 0, 2, 9, 10, and 11. |
| 68 | Merged tests: `layout: u32` (one nibble per entry: bit 0 = present, bit 2 = `f64`), `flag_mask: u32`, `flag_states: u32`, then `index: u32`, `comparison: u32`, `value: [u8; 8]` per entry |

### Expressions

Tokens are infix. A function token implies its opening parenthesis: the stream holds only the closing one. `f(-1)` and `f - 1` therefore look the same around `f`, and are told apart by counting unmatched closing parentheses.

Build 296 has short forms of two common literals, which have no operand: `(-1, 60)` is 0 and `(-1, 61)` is the empty string.

## 3. ACE Names

Events identify actions, conditions, and expressions only by `(object_type, number)`. Extension-specific numbers start at `80` for actions and expressions and at `-81` (descending) for conditions. Fission looks for titles in this order:

1. **User schemas:** `<extension>.toml` in `$FISSION_EXTENSIONS_DIR`, or in `fission/extensions` inside the user data directory (`$XDG_DATA_HOME`, `%APPDATA%`, or `~/.local/share`).
2. **The extension binary:** read from `PackData`, from beside the data file, or from one of its immediate subdirectories. Nothing is executed.
   - Edif and DarkEdif extensions embed a JSON description. Recent DarkEdif runtime builds strip the titles from it.
   - Classic SDK extensions keep arrays of `i16` records plus titles in `RT_STRING`. Current record: `menu_id`, `title_id`, `code`, `flags`, `param_count`, `param_types[]`, `param_title_ids[]`. Older record: 16 bytes, with two parameter types and two title ids and no count. `code` is zero-based.
3. **Bundled schemas:** `crates/fission-core/data/extensions/*.toml`. Files marked `inferred = true` describe observed usage and are not the editor's wording. Register each file in the BUNDLED list in `crates/fission-core/src/ace/schema.rs`. The inferred names include script declarations, picture and font loading, and Chroma application metadata.

A schema looks like this. Keys are zero-based, and `%0` is the first parameter:

```toml
extension = "kcini.mfx"

[actions]
0 = "Set current group to %0"

[expressions]
2 = "ItemValue("  # a trailing "(" marks a function
```

## 4. Shader Banks (`0x2243`, `0x225A`)

`0x2243` holds HLSL source in classic 2.5. In 2.5+ it holds compiled Direct3D 11 bytecode (`DXBC`), and `0x225A` holds the Direct3D 9 HLSL source of the same shaders. Both start with `count: u32` and `offset: u32` × `count`. Each offset points to an entry whose own offsets are relative to that entry:

- **16-byte header:** `name_offset`, `data_offset`, `params_offset`, `uses_background`. The data is a NUL-terminated string.
- **24-byte header:** the same fields plus `data_size` and `sampler_state_offset`. Bit 0 of the fourth field means the shader samples the background.
- **Parameter block:** `count: u32`, `types_offset: u32`, `names_offset: u32`, then `u8` types and NUL-terminated names.

An offset of zero leaves a slot empty. The next occupied slot bounds the preceding entry. The two banks use the same indices, so a missing slot in one can still have data in the other.

Some builds strip shader filenames from both banks. Fission checks the SHA-256 of a single complete DXBC container followed by the UTF-8 bytes of the HLSL source, without the terminating NUL. The [name list](../../crates/fission-core/data/shader-names.txt) records fingerprints found with a filename in another build. Identical code can have different filenames, so these names are marked as inferred. A slot with code and no unique match gets a replacement such as `003_Shader_3.fx`. The original name field stays empty.

## 5. Asset Banks (`0x6666`, `0x6668`)

Both `ImageBank` (`0x6666`) and `SoundBank` (`0x6668`) are stored with chunk flag `0` (raw) and start with `count: u32`, allowing zero-copy offset indexing directly inside a memory-mapped file.

- **ImageBank (Classic 2.5):** Each entry is `[handle: u32][decomp_size: u32][comp_size: u32][zlib(32-byte image header + pixel buffer)]`.
- **ImageBank (Fusion 2.5+):** Each entry is a 40-byte inline header (`handle`, `unk`, `checksum`, `refs`, `data_size`, `width`, `height`, `graphic_mode`, `flags`, `pad`, `hotspot_x/y`, `action_x/y`, `transparent_color`) followed by `data_size` bytes: `[decomp_size: u32][lz4_block]`. No flag marks the compression. Bare pixels would be recognizable because they don't start with the size the layout below predicts.
- **Pixels:** The layout depends on `graphic_mode` and three flag bits. It predicts the exact size of all 79,000 images in the test corpus. The games there only use modes 4 and 8, and mode 7 comes from [project files](03-project-files.md). Mode 6 has not been seen and is decoded as RGB555.

  | `graphic_mode` | Color row | Alpha |
  | --- | --- | --- |
  | 4 (BGR24) | `3 × width`, with `width` rounded up to even | plane if `0x10`, else color key |
  | 7 (RGB565) | `2 × width`, not padded | plane if `0x10`, else color key |
  | 8 (BGRX32), without `0x80` | `4 × width`; the fourth byte is 0 and unused | plane if `0x10`, else color key |
  | 8 (BGRA32), with `0x80` | `4 × width` | the fourth byte |

  An alpha plane follows all color rows and has one byte per pixel, with rows padded to 4 bytes. A color key makes every pixel in `transparent_color` (`0x00BBGGRR`) invisible. For 16-bit pixels, compare only the bits that a pixel has: magenta `0xF81F` goes with a key of `F8 00 F8`. Inline alpha is premultiplied when bit `0x40000000` of the first field of `ExtendedHeader` (`0x2245`) is set, which it was in 21 of the 22 games with inline alpha.
- **Handles:** From build 284 on, handles stored in a bank are one higher than the handles that objects and events refer to them by.
- **FontBank (`0x6667`):** `count: u32`, then entries of `handle: u32`, `decomp_size: u32`, `comp_size: u32`, and a zlib stream holding `checksum: u32`, `refs: u32`, `size: u32`, and a Windows `LOGFONT`.
- **SoundBank:** Each entry is a 32-byte header (`handle`, `checksum`, `refs`, `decomp_size`, `flags`, `reserved`, `name_len`, `comp_size`) followed by `comp_size` bytes (zlib or raw) decoding to `[name (name_len chars)][WAV/OGG/MP3/FLAC/MIDI payload]`.
