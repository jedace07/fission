# Roadmap

What is left to do, in order. Decompiling works. All 39 games in the local test set open, and their event sheets decompile. Rebuilding `.mfa` projects works in the desktop app and command line. It is experimental. Both protect the game and its data file.

The desktop app and MCP server now read project sheets. CI checks Linux and Windows. The Downloads workflow packages both platforms and publishes on version tags. Use the manual run to check the archives without publishing a release.

The extension survey found 15 more action names from their arguments. Other actions still have no name. Run `cargo run -p fission-core --example ace_survey -- --unresolved game.exe` to find them.

## 6. Finish rebuilding projects

These need someone with the Fusion editor, which the maintainer doesn't have.

- Open a rebuilt project in the editor, look at its frames and events, run it, and save it. Start with a small game. If the editor rejects the file, look at the missing application option `0x38` first. It starts with `ACHK` and depends on the editor's serial number.
- Check that effects with inferred or replacement filenames load with their saved parameter values. The build notes list the files to supply.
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
