# Fission

A clean-room, cross-platform Clickteam Fusion 2.5 / 2.5+ inspector, event sheet decompiler, asset extractor, MCP server, and native desktop GUI written in Rust.

## Features

- **Memory-mapped & lazy:** Opens multi-gigabyte Clickteam executables in milliseconds without decoding asset banks upfront.
- **Zero-global pure Rust core (`fission-core`):** Explicit `ParseContext`, immutable AST, separate normalization/de-optimization pass, cross-reference index, and pure-Rust PE resource extraction for `.mfx` extensions.
- **Scriptable CLI (`fission-cli`):** Inspect metadata, list/dump chunks, unpack `PackData` (`mmfs2.dll` / `.mfx`), decompile event sheets (text/JSON), query xrefs, and extract assets.
- **MCP Server (`fission-mcp`):** Progressive-disclosure reverse-engineering tools and Ghidra handoff for AI-assisted analysis.
- **Native GUI (`fission-gui`):** `eframe`/`egui` desktop inspector for browsing frames, events, cross-references, assets, and raw chunks without needing Clickteam Fusion installed.

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| `crates/fission-core` | Container readers, crypto/decompression, chunk parser, AST, normalizer, xref engine, asset decoders, `.mfx` ACE resolver |
| `crates/fission-cli` | Command-line interface (`fission`) |
| `crates/fission-mcp` | Model Context Protocol server (`fission-mcp`) |
| `crates/fission-gui` | Native `eframe`/`egui` inspector (`fission-gui`) |

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
