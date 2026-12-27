# Changelog

All notable changes to Fission are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.1] - 2026-12-27

### Fixed
- **Animation playback & framing (`fission-gui`):** Prefetch up to 64 frames of the active animation sequence and estimate unloaded frames' hotspot ratio from the first loaded frame, fixing the initial zoom-out and end-of-sequence resize snap.
- **Animations browser (`fission-gui`):** Default `SpriteViewer` to the first multi-frame sequence (skipping 1-frame `Stopped` placeholders), filter the Animations list and counts to multi-frame animated objects by default (with an **Include 1-frame objects** toggle), and add **Export all…** directly in **Animations** and **Shaders**.
- **Bulk asset export (`fission-gui`):** **Overview → Export all assets…** now exports `images/`, `animations/` (hotspot-aligned multi-frame GIFs with handle disambiguation on duplicate object names), and `sounds/`, instead of lumping shaders into asset export.
- **`.mfa` reconstruction parity (`fission-core`, `fission-mfa`):** Verified against a matched author-saved Fusion 2.5+ `.mfa` + compiled `.exe` pair; fixed 24-bit color-key preservation in `StoredImage::into_24_bit` (eliminating unnecessary alpha planes on Fusion 2.5+ color-keyed images), restored `Object.anti_aliasing` from `ink_effect`, resolved real extension display names from ACE schemas, normalized unpacked `.dat` `build_file` paths to `.exe`, and promoted **Save as .mfa** out of experimental copy across the GUI and docs.

## [0.1.0] - 2026-12-26

Initial public release of Fission: desktop app (`fission-gui`), command-line tool (`fission`), and MCP server (`fission-mcp`) for inspecting and decompiling Clickteam Fusion 2.5 / 2.5+ games and `.mfa` projects.

### Added
- **Container & chunk engine (`fission-core`):** memory-mapped `.exe`, `.dat`, and `.ccn` loading; `PackData` extraction; automatic chunk decryption key derivation and verification; parallel frame/event parsing; lazy `ImageBank`, `SoundBank`, `FontBank`, and `ShaderBank` decoding.
- **Event decompiler & ACE database:** nested group/child event sheets, readable expression formatting, cross-reference index (`XrefIndex`), and ACE name extraction from built-in tables, EDIF JSON, classic SDK PE resources, and bundled/user TOML schemas.
- **`.mfa` reader, writer & reconstructor (`fission-mfa`):** lossless `.mfa` round-trip reading/writing, frame/global/behavior sheet viewing, and compiled-game-to-`.mfa` reconstruction with atomic, input-protected writes.
- **Desktop inspector (`fission-gui`):** `eframe`/`egui` desktop app with frame canvas and layer controls, dedicated Animations browser with 32-direction sprite preview, single and bulk asset export (static PNGs, animated GIFs, hotspot-aligned PNG sprite sheets, frame sequences, sounds, and shaders), waveform audio player with seeking, virtualized syntax-highlighted event sheets (for both compiled games and `.mfa` projects), cross-reference search, and light/dark/system (including KDE `kdeglobals`) themes.
- **CLI (`fission`) & MCP server (`fission-mcp`):** scriptable text/JSON CLI with `.mfa` auto-detection and a 21-tool stdio MCP server with typed schemas and non-blocking I/O.
- **Licensing & CI:** dual-licensed `MIT OR Apache-2.0`, REUSE 3.3 compliant across all files, with Linux and Windows CI and release packaging workflows.
