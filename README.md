# Fission

A clean-room, cross-platform Clickteam Fusion 2.5 / 2.5+ inspector, event sheet decompiler, asset extractor, MCP server, and native desktop GUI written in Rust.

## Highlights

- **Memory-mapped & lazy (`memmap2`):** Opens multi-gigabyte Clickteam executables (e.g., 2.3 GB Fangames) in milliseconds without decoding image or audio banks upfront.
- **Zero-global pure Rust core (`fission-core`):** Explicit `ParseContext`, faithful immutable AST, cross-reference index (`XrefIndex`), pure-Rust `.mfx` PE resource ACE extractor (`pelite`), and on-demand RGBA8/PNG + WAV/OGG/MP3 decoders.
- **Readable event sheets:** Nested groups and child events, natural notation (`"Door".AltVal[2] += 5`), and operands restored for build 296+ sheets that store them inline. Names cover the built-in objects, titles recovered from `.mfx` files, and [TOML schemas](docs/format/02-events-and-assets.md#3-ace-names) you can add yourself.
- **Scriptable CLI (`fission`):** Non-interactive inspection, chunk listing/dumping, `PackData` unpacking, event sheet decompilation (text/JSON), cross-reference queries, and asset extraction.
- **Project files (`fission-mfa`):** Reads the editor's `.mfa` files, including global events, behaviors, comments, and value names, and writes them back byte for byte. Experimental: rebuilds an `.mfa` from a compiled game and lists what was lost.
- **MCP Server (`fission-mcp`):** 20 progressive-disclosure reverse-engineering tools over stdio (`rmcp`), including `extract_packed_binary` to hand off `mmfs2.dll` and `.mfx` DLLs directly to Ghidra MCP.
- **Native Desktop Inspector (`fission-gui`):** An `eframe`/`egui` app built around the same core:
  - An interactive layout of every frame, with layers, hidden objects, and click-to-inspect.
  - A sprite viewer that plays animations in all 32 directions.
  - Sound playback with a waveform and seeking, including ADPCM.
  - Searchable event sheets and references that link to each other, with back and forward history.
  - Keyboard shortcuts for everything (press F1), plus dark, light, and KDE system themes.

## Workspace Crates

| Crate | Binary / Library | Purpose |
| --- | --- | --- |
| `crates/fission-core` | library | PE overlay / `.dat` / `PackData` / CCN container, RC4-family crypto, zlib/LZ4, AST, event formatter, `.mfx` ACE extractor, `XrefIndex`, lazy asset decoders |
| `crates/fission-mfa` | library | Reader and lossless writer for `.mfa` project files, and reconstructor of projects from games |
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

# Extract assets (PNG images, WAV/OGG/MP3 sounds, HLSL and compiled DXBC shaders)
./target/release/fission dump /path/to/game.exe -o ./dumped

# Inspect the .mfa project files that the editor saves
./target/release/fission mfa info /path/to/project.mfa
./target/release/fission mfa events /path/to/project.mfa --frame 0
./target/release/fission mfa dump /path/to/project.mfa -o ./dumped

# Reconstruct a project from a compiled game (experimental)
./target/release/fission mfa build /path/to/game.exe -o ./game.mfa

# Projects don't contain their extensions, so name their actions from .mfx files
./target/release/fission mfa events /path/to/project.mfa --extensions ./unpacked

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
- [`03-project-files.md`](docs/format/03-project-files.md)

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The GUI's icons are from [Lucide](https://lucide.dev), under the [ISC license](crates/fission-gui/assets/icons/lucide/LICENSE).
