# Fission

A clean-room, cross-platform Clickteam Fusion 2.5 / 2.5+ inspector, event sheet decompiler, asset extractor, MCP server, and native desktop GUI written in Rust.

## Highlights

- **Memory-mapped & lazy (`memmap2`):** Opens multi-gigabyte Clickteam executables (e.g., 2.3 GB Fangames) in milliseconds without decoding image or audio banks upfront.
- **Zero-global pure Rust core (`fission-core`):** Explicit `ParseContext`, faithful immutable AST, cross-reference index (`XrefIndex`), pure-Rust `.mfx` PE resource ACE extractor (`pelite`), and on-demand RGBA8/PNG + WAV/OGG/MP3 decoders.
- **Scriptable CLI (`fission`):** Non-interactive inspection, chunk listing/dumping, `PackData` unpacking, event sheet decompilation (text/JSON), cross-reference queries, and asset extraction.
- **MCP Server (`fission-mcp`):** 19 progressive-disclosure reverse-engineering tools over stdio (`rmcp`), including `extract_packed_binary` to hand off `mmfs2.dll` and `.mfx` DLLs directly to Ghidra MCP.
- **Native Desktop Inspector (`fission-gui`):** `eframe`/`egui` GUI with refined dark/light/KDE system palettes, drag-and-drop loading, searchable event sheet viewer, lazy sprite previewer with transparency checkerboard, sound/shader/chunk inspectors, and clickable cross-references.

## Workspace Crates

| Crate | Binary / Library | Purpose |
| --- | --- | --- |
| `crates/fission-core` | library | PE overlay / `.dat` / `PackData` / CCN container, RC4-family crypto, zlib/LZ4, AST, event formatter, `.mfx` ACE extractor, `XrefIndex`, lazy asset decoders |
| `crates/fission-cli` | `fission` | Command-line inspector, decompiler, xref tool, and asset dumper |
| `crates/fission-mcp` | `fission-mcp` | Model Context Protocol server over stdio |
| `crates/fission-gui` | `fission-gui` | Native `eframe`/`egui` desktop inspector |

## Quick Start

```bash
# Build all binaries
cargo build --release --workspace

# Inspect package metadata (build, 2.5+, frames, packed binaries)
./target/release/fission info /path/to/game.exe

# List frames, objects, globals, or extensions
./target/release/fission frames /path/to/game.exe
./target/release/fission objects /path/to/game.exe --filter counter
./target/release/fission globals /path/to/game.exe
./target/release/fission extensions /path/to/game.exe

# Decompile a frame's Event Sheet to readable pseudocode or JSON
./target/release/fission events /path/to/game.exe --frame 0
./target/release/fission events /path/to/game.exe --frame 0 --json

# Query cross-references across all frames
./target/release/fission xrefs /path/to/game.exe --global-value 0 --show-events
./target/release/fission xrefs /path/to/game.exe --fastloop "ai" --show-events

# Unpack PackData native binaries (mmfs2.dll, *.mfx) for Ghidra
./target/release/fission unpack /path/to/game.exe -o ./unpacked

# Extract assets (PNG images, WAV/OGG/MP3 sounds, HLSL shaders)
./target/release/fission dump /path/to/game.exe -o ./dumped

# Launch the native desktop GUI
./target/release/fission-gui /path/to/game.exe
```

## MCP Server Configuration

Run `fission-mcp` over stdio in any MCP-compatible client:

```json
{
  "mcpServers": {
    "fission": {
      "command": "/path/to/fission/target/release/fission-mcp"
    }
  }
}
```

## Documentation

Clean-room binary format notes live in [`docs/format/`](docs/format/):
- [`01-container-and-chunks.md`](docs/format/01-container-and-chunks.md)
- [`02-events-and-assets.md`](docs/format/02-events-and-assets.md)

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
