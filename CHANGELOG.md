# Changelog

All notable changes to Fission are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-26

Initial public release of Fission: desktop app (`fission-gui`), command-line tool (`fission`), and MCP server (`fission-mcp`) for inspecting and decompiling Clickteam Fusion 2.5 / 2.5+ games and `.mfa` projects.

### Added
- **Container & chunk engine (`fission-core`):** memory-mapped `.exe`, `.dat`, and `.ccn` loading; `PackData` extraction; automatic chunk decryption key derivation and verification; parallel frame/event parsing; lazy `ImageBank`, `SoundBank`, `FontBank`, and `ShaderBank` decoding.
- **Event decompiler & ACE database:** nested group/child event sheets, readable expression formatting, cross-reference index (`XrefIndex`), and ACE name extraction from built-in tables, EDIF JSON, classic SDK PE resources, and bundled/user TOML schemas.
- **`.mfa` reader, writer & experimental reconstructor (`fission-mfa`):** lossless `.mfa` round-trip reading/writing, frame/global/behavior sheet viewing, and experimental compiled-game-to-`.mfa` reconstruction with atomic, input-protected writes.
- **Desktop inspector (`fission-gui`):** `eframe`/`egui` desktop app with frame canvas and layer controls, dedicated Animations browser with 32-direction sprite preview, single and bulk asset export (static PNGs, animated GIFs, hotspot-aligned PNG sprite sheets, frame sequences, sounds, and shaders), waveform audio player with seeking, virtualized syntax-highlighted event sheets (for both compiled games and `.mfa` projects), cross-reference search, and light/dark/system (including KDE `kdeglobals`) themes.
- **CLI (`fission`) & MCP server (`fission-mcp`):** scriptable text/JSON CLI with `.mfa` auto-detection and a 21-tool stdio MCP server with typed schemas and non-blocking I/O.
- **Licensing & CI:** dual-licensed `MIT OR Apache-2.0`, REUSE 3.3 compliant across all files, with Linux and Windows CI and release packaging workflows.
