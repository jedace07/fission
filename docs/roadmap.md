# Roadmap

What is left to do, in order. Decompiling works. All 39 games in the local test set open, and their event sheets decompile. Rebuilding `.mfa` projects works from the command line and is experimental.

## 1. Protect the game's data file in `mfa build`

`fission mfa build game.exe -o game.dat --force` can overwrite the game's own data. `build` in `crates/fission-cli/src/mfa.rs` only compares the output with the path that was passed in. A game can keep its data in a `.dat` file next to the `.exe`, and that file is memory-mapped while the project is written.

- Move the check, the 4 GiB limit, and the write into one function in `crates/fission-mfa/src/reconstruct/mod.rs`, for example `reconstruct_to_file(project, output) -> Result<Vec<String>>`. It returns the notes.
- Refuse the output if its canonical path equals that of `project.package().container().source_path()` or `data_path()`.
- Keep the `--force` check in the command line. The save dialog of the desktop app asks about replacing files itself.
- Test it with an `.exe` that has a separate `.dat`.

## 2. Add "Save as project" to the desktop app

The app can't rebuild projects yet. `fission_mfa::reconstruct::reconstruct` does the work and returns the project with notes about what was lost.

- Add `fission-mfa` to `crates/fission-gui/Cargo.toml`.
- Add a command to `command.rs`. Ctrl+Shift+S is free. Put a labeled button on the overview, because that is the first page of an open game.
- Label it experimental, in the button's section and in the dialog with the results. Say that nobody has opened a rebuilt project in the Fusion editor yet.
- Run it through `Jobs` in `jobs.rs`. Ask for the path before building, because large games take about 20 seconds and 6 GB of memory. Existing exports encode first and ask second.
- Show progress in the status bar, as `opening` does, and allow one build at a time. `Outcome::Failed` clears `opening`, so give builds an outcome of their own that carries a `Result`.
- Show the notes in a dialog when the build is done, with a button that copies them. A notice disappears too soon to read them. The keyboard shortcuts window in `app.rs` is an example of a dialog.
- Use the function from task 1 to write the file.
- Add a test to `crates/fission-gui/src/tests.rs`, which runs the window without a display.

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
