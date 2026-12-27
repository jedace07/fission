# Roadmap

What is left to do, in order. Decompiling works. All 39 games in the local test set open, and their event sheets decompile. Rebuilding `.mfa` projects works in the desktop app and command line. It is experimental. Both protect the game and its data file.

## 3. Publish builds

There are no downloads, and CI only runs on Linux. Most Fusion users are on Windows, where nothing has been tested.

- Add Windows to the CI matrix and fix what fails.
- Build `fission`, `fission-gui`, and `fission-mcp` for Linux and Windows when a version tag is pushed, and attach them to a GitHub release.

## 4. Name more extension actions

Some lines still read `Action(37, 158)`, because the extension file has no names or the game does not include it. Add a file to `crates/fission-core/data/extensions/`. The [format notes](format/02-events-and-assets.md#3-ace-names) describe it. Set `inferred = true` when the names come from observed use. `cargo run -p fission-core --example ace_survey -- --unresolved game.exe` looks for actions without names.

## 5. Open `.mfa` files in more places

Only the command line reads them. The desktop app and the MCP server take a `fission_core::Project`. `fission_mfa::view::ProjectView` presents a project with the types that the event formatter uses, so it is the place to start.

## 6. Finish rebuilding projects

These need someone with the Fusion editor, which the maintainer doesn't have.

- Open a rebuilt project in the editor, look at its frames and events, run it, and save it. Start with a small game. If the editor rejects the file, look at the missing application option `0x38` first. It starts with `ACHK` and depends on the editor's serial number.
- Find out how projects store the number formatting of counters, the remaining window flags, and the frame flags. Save projects that differ in one setting, build them, and compare both files.
- Find where a sub-application keeps the name of its file. No game in the test set has a sub-application.
- Compare a build 296 game with its project. The ten known pairs are older.

ANSI games are another gap. Rebuilding refuses them, and decompiling them is untested because the test set has none.

[Section 8 of the project file notes](format/03-project-files.md#8-reconstructing-a-project) lists the known gaps and how rebuilding was checked.

## Before committing

CI runs these:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Update the format notes when you learn something about a format.
