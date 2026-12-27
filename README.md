# Fission

Fission inspects and decompiles games made with Clickteam Fusion 2.5 and 2.5+. It has a desktop app, a command line, and an MCP server, all written in Rust.

## What it does

- **Opens large games quickly.** Files are memory-mapped, and images and sounds are decoded only when you ask for them. A 2.3 GB game opens in milliseconds.
- **Decompiles event sheets.** Groups and child events are nested, and values read like `"Door".AltVal[2] += 5`. Action names come from the built-in objects, from the game's `.mfx` extension files, and from [TOML files](docs/format/02-events-and-assets.md#3-ace-names) you can add yourself.
- **Extracts assets.** Static images export as PNG, sprite animations as animated GIF, hotspot-aligned PNG sprite sheets, or PNG frame sequences, sounds as WAV, OGG, or MP3, and shaders as HLSL or compiled DXBC — individually or in bulk.
- **Finds references.** You can list every event that uses an object, a global value, or a fast loop.
- **Reads `.mfa` project files.** Open a project in the desktop app to browse, filter, and copy global events, frame sheets, and object behaviors. Top-level CLI commands (`info`, `frames`, `objects`, `events`, `dump`) auto-detect `.mfa` files, and the MCP server supports `list_frames`, `get_frame`, `get_events`, `search_events`, and `get_project_sheet` for projects. An unmodified project is written back byte for byte.
- **Rebuilds projects from games (experimental).** Use **Save as .mfa (experimental)** (Ctrl+Shift+S) on the desktop overview or run `fission mfa build`. Each writes an `.mfa` from a compiled game and lists what was lost. Nobody has opened a rebuilt project in the Fusion editor yet.

The desktop app shows:

- the layout of every frame, with its layers and hidden objects
- sprite animations in all 32 directions
- sounds with a waveform and seeking
- event sheets and references that link to each other

It has dark and light themes and can follow the KDE color scheme. Press F1 for the keyboard shortcuts.

The MCP server has 21 tools for the same data. One of them extracts `mmfs2.dll` and `.mfx` files, so you can open them in Ghidra.

## Workspace crates

| Crate | Binary or library | Purpose |
| --- | --- | --- |
| `crates/fission-core` | library | Reads the container, chunks, objects, events, and assets, and formats events as text |
| `crates/fission-mfa` | library | Reads and writes `.mfa` project files, and rebuilds projects from games |
| `crates/fission-cli` | `fission` | Command line |
| `crates/fission-mcp` | `fission-mcp` | MCP server over stdio |
| `crates/fission-gui` | `fission-gui` | Desktop app, made with `egui` |

## Downloads & requirements

Prebuilt binaries are published on [GitHub Releases](https://github.com/jedace07/fission/releases) as standalone portable GUI binaries (`fission-gui-windows-x64.exe`, `fission-gui-linux-x64`) and full archives (`fission-windows-x64.zip`, `fission-linux-x64.tar.gz`) containing `fission`, `fission-gui`, and `fission-mcp`:

- **Windows (x64):** Portable `.exe` — requires the [Microsoft Visual C++ Redistributable (x64)](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist).
- **Linux (x64):** Single portable ELF binary built on **Ubuntu 24.04** (`glibc 2.39+`) with no extra GTK, OpenSSL, or ALSA shared library dependencies. Uses your system OpenGL/Vulkan driver, `xdg-desktop-portal` for file dialogs, and PulseAudio/PipeWire for audio.
- **Building from source:** Requires **Rust 1.96+** (installed via [`rustup`](https://rustup.rs); distro-packaged `rustc` on Ubuntu 24.04 is older than Rust 2024 edition).

## Quick start

```bash
# Build all binaries
cargo build --release --workspace

# Show the build, edition, frames, and packed files
./target/release/fission info /path/to/game.exe

# List frames, objects, globals, or extensions
./target/release/fission frames /path/to/game.exe
./target/release/fission objects /path/to/game.exe --filter counter
./target/release/fission globals /path/to/game.exe
./target/release/fission extensions /path/to/game.exe

# Decompile a frame's event sheet to text or JSON
./target/release/fission events /path/to/game.exe --frame 0
./target/release/fission events /path/to/game.exe --frame 0 --json

# Find references in all frames
./target/release/fission xrefs /path/to/game.exe --global-value 0 --show-events
./target/release/fission xrefs /path/to/game.exe --fastloop "ai" --show-events

# Unpack the bundled mmfs2.dll and .mfx files
./target/release/fission unpack /path/to/game.exe -o ./unpacked

# Extract images, sounds, and shaders
./target/release/fission dump /path/to/game.exe -o ./dumped

# Inspect the .mfa project files that the editor saves
./target/release/fission mfa info /path/to/project.mfa
./target/release/fission mfa events /path/to/project.mfa --frame 0
./target/release/fission mfa dump /path/to/project.mfa -o ./dumped

# Rebuild a project from a compiled game (experimental)
./target/release/fission mfa build /path/to/game.exe -o ./game.mfa

# Projects don't contain their extensions, so name their actions from .mfx files
./target/release/fission mfa events /path/to/project.mfa --extensions ./unpacked

# Start the desktop app
./target/release/fission-gui /path/to/game.exe
```

## MCP server configuration

Add `fission-mcp` to your MCP client:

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

The file formats are described in [`docs/format/`](docs/format/):
- [`01-container-and-chunks.md`](docs/format/01-container-and-chunks.md)
- [`02-events-and-assets.md`](docs/format/02-events-and-assets.md)
- [`03-project-files.md`](docs/format/03-project-files.md)

[`docs/roadmap.md`](docs/roadmap.md) lists what is left to do.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option, and compliant with [REUSE 3.3](REUSE.toml). The GUI's icons are from [Lucide](https://lucide.dev), under the [ISC / MIT licenses](crates/fission-gui/assets/icons/lucide/LICENSE).
