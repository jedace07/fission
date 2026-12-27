# Project Files (`.mfa`)

The layout of the files that the Fusion 2.5 editor saves. They were checked against 209 openly licensed projects with 591 frames, from builds 281 to 296. `fission-mfa` reads all of them and writes each one back byte for byte.

The desktop and MCP readers keep the original frame indices when they skip unreadable frames. Object handles are local to each frame. A project frame stores its events in a separate sheet, with its own comments and references to objects outside the frame.

## 1. Conventions

Integers are little-endian. These types come up everywhere:

| Type | Encoding |
| --- | --- |
| `text` | `len: u32`. With the top bit set, `len & 0x7FFFFFFF` UTF-16LE units follow, otherwise that many bytes. No terminator. |
| `blob` | `len: u32`, then `len` bytes |
| `list<T>` | `count: u32`, then the items |
| `optional<T>` | `present: u8` (0 or 1), then the value if present |
| `options` | `id: u8`, then `blob`, repeated until `id` is 0 |

Tags are four characters stored in reverse, so `ATNF` stands for "FNTA".

## 2. File

| Part | Content |
| --- | --- |
| `MFU2` | `format_version: u32` (6 or 7), `product_version: u32`, `build: u32`, `language: u32`, `name`, `description`, `path: text`, `thumbnail: blob` |
| `ATNF` | `list<font>`: `handle`, `checksum`, `references`, `0`, each `u32`, then a 92-byte `LOGFONTW` |
| `APMS` | `list<sound>` |
| `ASUM` | `list<sound>` for music. Empty in every sample. |
| `AGMI` | Icons that the editor shows |
| `AGMI` | Images |
| Settings | See section 3 |
| Frame offsets | `list<u32>`, then the offset of the end of the last frame |
| Frames | Back to back, see section 4 |
| `options` | Up to the end of the file |

- **Sound:** `handle`, `checksum`, `references`, `size`, `flags`, `0`, `name_units`, each `u32`. The name and the original audio file follow. `size` covers both.
- **Image bank:** `graphic_mode: u32`, `palette_version: u16`, `color_count: u16`, `u32` colors, then `list<image>`.
- **Image:** `handle`, `checksum`, `references`, `data_size`, each `u32`. Then `width: u16`, `height: u16`, `graphic_mode: u8`, `flags: u8`, `0: u16`, hotspot and action point as `i16` pairs, `transparent_color: u32`, and the data. Pixels have the [same layout](02-events-and-assets.md#5-asset-banks-0x6666-0x6668) as in games. The flags give the compression:
  - `0x08`: `size: u32`, then a zlib stream.
  - `0x02` (16-bit) and `0x04` (24-bit): runs. A count up to 128 repeats the next pixel, a higher one is followed by `count - 128` different pixels, and 0 ends the data.

## 3. Settings

In order:

1. `name`, `author`, `description`, `copyright`, `company`, `version`: `text`
2. `width`, `height`, `border_color`, `display_flags`, `graphic_flags`: `u32`
3. `help_file`, unknown: `text`
4. `initial_score`, `initial_lives`: `i32`
5. `frame_rate`, `build_type`: `u32`
6. `build_file` and three unknown ones: `text`
7. `installer`: `blob`
8. `binary_files`: `list<text>`
9. `players`: `list<{ control_type: u32, keys: list<u32> }>`
10. `menu`: `blob`, `window_menu: u32`, `menu_images: list<[u32; 2]>`
11. `global_values`, `global_strings`: `list<variable>`
12. `global_events`: `blob`, see section 6
13. `graphic_mode: u32`, `application_icons: list<u32>`
14. `qualifiers`: `list<{ name: text, number: u32 }>`, the ones with a name of their own
15. `extensions`: `list<{ handle: u32, file: text, name: text, magic: u32, sub_type: text, 1: u32 }>`. Objects of an extension have type `32 + handle`.

A `variable` is `name: text`, `type: u32`, and an `i32` (type 0) or `text` (type 2). Type 1 should be a floating-point number, but no sample has one.

## 4. Frames

In order:

1. `handle: u32`, `name: text`, `width: i32`, `height: i32`, `background_color`, `flags`, `max_objects`: `u32`
2. `password`, `demo`: `text`
3. `view_position: [i32; 2]`, `palette: list<u32>`, `stamp_handle: u32`, `active_layer: u32`
4. `layers`: `list<{ name: text, flags: u32, x_coefficient: f32, y_coefficient: f32 }>`
5. `fade_in`, `fade_out`: `optional<transition>`
6. `objects`: `list<object>`. Each frame has its own copy of the objects it uses.
7. `folders`: a list of `0x70000004, name: text, list<u32>` for a folder of object handles, or `0x70000005, handle: u32` for an object outside of one
8. `instances`: `list<{ x, y, layer, handle, flags, parent_type, object, parent }>`, all 32-bit
9. The event sheet, see section 5
10. `options`

The thumbnail in the file header is a 64 by 48 bitmap: a `BITMAPINFOHEADER` with 16 bits per pixel, three color masks, and the pixels. `stamp_handle` is the icon that shows the frame in the storyboard.

Of an instance, `parent_type` has the [same values](02-events-and-assets.md#2-frames--events-0x3333) as in games. `flags` has `0x08` for instances that events create, and `parent` is -1 without a parent object.

These options are understood:

| Owner | Id | Content |
| --- | --- | --- |
| Application | `0x30` | Third field of the game's `ExtendedHeader`. The compiler sets `0x0280` in it. |
| Frame | `0x21` | Virtual size: `left`, `top`, `right`, `bottom` as `i32` |
| Frame | `0x25` | Effect of each layer |
| Frame | `0x27` | Movement timer: `u32` |
| Frame | `0x28` | Effect of the frame |
| Object | `0x2D` | Blend color and coefficient: `u32`, then the shader |
| Object | `0x39` | Initial flags: `list<variable>`, one for every flag up to the last named or set one |

An effect is `ink_effect: u32`, `blend: u32`, and a shader. A shader is a list with at most one item: `name: text`, then `list<{ name: text, type: u32, value: [u8; 4] }>`.

A `transition` is `module: text`, `name: text`, two four-character ids, `duration_ms`, `flags`, `color`: `u32`, and `parameters: blob`.

### Objects

Every object starts with `type`, `handle`: `u32`, `name: text`, `transparent`, `ink_effect`, `ink_effect_param`, `anti_aliasing`, `flags`, `1`, `icon`: `u32`, and `options`. Except for backdrops, a common part follows:

1. `flags`, `new_flags`, `background_color`: `u32`
2. `qualifiers: [i16; 9]`, ending at the first -1
3. Alterable Values and Alterable Strings: `list<variable>`
4. `movements`: `list<{ name: text, extension: text, id: u32, data: blob }>`
5. `behaviors`: `list<{ name: text, events: blob }>`, see section 6
6. `fade_in`, `fade_out`: `optional<transition>`

The rest depends on the type. All fields are 32-bit unless noted:

| Type | Content |
| --- | --- |
| 0 Quick Backdrop | `obstacle`, `collision`, `width`, `height`, `shape`, `border_size`, `border_color`, `fill`, `color1`, `color2`, `flags`, `image` |
| 1 Backdrop | `obstacle`, `collision`, `image` |
| 2 Active | `optional<list<animation>>` |
| 3 String | `width`, `height`, `font`, `color`, `flags`, `0`, `list<{ text, 0 }>` |
| 5 Score, 6 Lives | `player`, `images: list`, two zeros, `font`, `width`, `height` |
| 7 Counter | `initial`, `minimum`, `maximum`, `display`, `fill`, `color1`, `color2`, `vertical_gradient`, `bar_direction`, `width`, `height`, `images: list`, `font` |
| 9 Sub-Application | `file: text`, `width`, `height`, `flags`, `frame`, -1 |
| 32 and up | `optional<list<animation>>`, -1, `name: text`, `file: text`, `magic`, `sub_type: text`, `data: blob` |

An `animation` is `name: text` and a list of directions: `index`, `min_speed`, `max_speed`, `repeat`, `back_to`, and `frames: list<u32>`.

Types 4 (Question) and 8 (Formatted Text) do not occur in the samples. `fission-mfa` keeps a frame that contains one as raw bytes.

## 5. Event Sheets of Frames

`version: u16` (`0x0406`), `frame_type: u16`, then tagged sections up to `!DNE`:

| Tag | Content |
| --- | --- |
| `Evts` | `blob` of events |
| `Rems` | `list<{ number: u32, text }>`, the comment lines |
| `EvOb` | `list<event_object>` |
| `EvEd` | Columns of the event editor: `first: u16`, `count: u16`, `count` object types (`i16`), `count` handles (`u16`), `count` flags (`u16`), `folder_count: u16`, and folder names (`text`) |
| `EvTs`, `EvLs`, `E2Ts`, `EvCs` | Editor state of 22, 18, 12, and 20 bytes |

The events are encoded like those of [games before build 284](02-events-and-assets.md#build-specific-event--conditionaction-framing), whatever the project's own build. Unlike games, they include:

- comment lines, as condition `(-1, -9)`
- action `(-1, 42)`, which prints its text to the debugger. The name is inferred: projects use it 442 times to print values, and it appears in none of 39 games.

Conditions, actions, and expressions refer to objects by numbers that only have a meaning inside the sheet. An `event_object` explains one: `number: u32`, `kind: u16`, `type: u16`, `name: text`, `type_name: text`, `flags: u16`, and depending on the kind:

| Kind | Target |
| --- | --- |
| 1 | An object of the frame: `handle: u32`, `instance: i32` |
| 2 | An object that the frame does not have, known only by name and type: `OIC2` and an icon (`blob`), or `OIC0` without one |
| 3 | A qualifier: `number: u16` |

## 6. Global Events and Behaviors

Both are blobs with their own container: `KLBE`, `DAEH`, `version: u16`, `frame_type: u16`, `flags: u32`, then sections up to `!DNE`. An empty blob means there are none.

| Tag | Content |
| --- | --- |
| `STVE` | `blob` of events, encoded as in frames |
| `SMER` | Comment lines, as `Rems` |
| `SJBO` | Objects, as `EvOb` |
| `SPRG` | `list<{ index: u32, number: u16, name: [u16; 80] }>`, the groups. The name ends at the first zero, and what follows is left over from memory. |
| `TYAL` | `blob` of editor state |

Objects are of kind 2 or 3 here. In a behavior, `OIC0` marks the object that has the behavior: all 531 behaviors have exactly one, always of the owner's type.

## 7. Compared With the Compiled Game

Ten projects come with their games, some of them built from a different version. No game among them is from build 296. Apart from later edits, they differ in this:

| Project | Game |
| --- | --- |
| Comments, folders, actions that print to the debugger | Removed |
| Names of Alterable Values, Strings, and Flags | Removed |
| Names of groups | Often only the first letter |
| Names of fast loops | Replaced by numbers in some games |
| Global events and behaviors | Merged into the events of the frames |
| Company, version, description | Not in the game's data |
| Objects are copied into every frame | One list for all frames |
| Numbers of objects are local to an event sheet | Handles, and qualifiers with the top bit set |
| Child events are marked by flag `0x8000` and end with `(-1, -42)` | Also have action `(-1, 43)` and condition `(-1, -43)` |
| Every parameter has its full size | Unused bytes at the end are cut off |

The second half of an event's header is `line_height: i16` (32 for groups), `depth: i16`, `index + 1`, and `index`. The depth counts the groups and blocks of child events around the event.

Projects refer to extensions but don't contain them, so `fission mfa events` takes a folder of `.mfx` files for their names.

## 8. Reconstructing a Project

The desktop overview offers **Save as project** (Ctrl+Shift+S). Both interfaces refuse to replace the source game or its separate data file. They write to a temporary file before replacing the destination. Without `--force`, the command line also refuses to replace files that appear during the build.

`fission mfa build` turns a game into a project. It expands [compact events](02-events-and-assets.md#constant-operands-stored-inline-build--296) into the actions and conditions of the editor. Missing data gets a default or stays empty. The command lists the gaps.

When a build strips a [shader filename](02-events-and-assets.md#4-shader-banks-0x2243-0x225a), events, objects, layers and frames use the same inferred or generated name. The project keeps the parameter values. The editor still needs the matching effect files and their definitions. `fission dump --shaders` saves available source under the replacement names. If only bytecode survives, there is no source file to export.

### Checks

- Ten rebuilt projects were compared with the originals field by field. What differs is what the table above lists, edits between the versions, and settings that only matter to the editor.
- The normalized event text matched for 44 input files from 39 games. Both sides used the same extension definitions. The comparison accounts for stripped group and loop names and merged tests.

### Known gaps

- Rebuilt projects have been validated structurally against matched author `.mfa` files, but live end-to-end opening/re-saving inside Clickteam Fusion 2.5 has not yet been tested.
- Option `0x38` of the application holds a value that starts with `ACHK` and depends on the serial number of the editor. Rebuilt projects don't have it.
- Some display and graphic flags, and all flags of frames, have default values.
- Counters with number formatting lose it, and sub-applications lose the name of their file.
- "Pick one at random" conditions can be merged with tests of the same object. Which of them came first is unknown, so the tests are put first.
- Object types 4 and 8 are left out. ANSI games are not supported.
