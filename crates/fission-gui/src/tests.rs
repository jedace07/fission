// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Drives the whole window without a display.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, HarnessBuilder};
use fission_core::ast::ObjectVisual;

use crate::app::App;
use crate::command::Command;
use crate::place::{FrameTab, Place, QueryKind, Section};

fn builder() -> HarnessBuilder<App> {
    Harness::builder().with_size(vec2(1360.0, 860.0))
}

#[test]
fn welcomes_and_lists_shortcuts() {
    let mut window = builder().build_eframe(|cc| App::new(cc, None));
    window.run_steps(4);
    window.get_by_label("Open file");
    assert!(window.query_by_label("Fit to window").is_none());

    window.key_press(Key::F1);
    window.run_steps(4);
    window.get_by_label("Fit to window");
    window.key_press(Key::Escape);
    window.run_steps(4);
    assert!(window.query_by_label("Fit to window").is_none());
}

#[test]
fn reports_files_it_cannot_open() {
    let missing = PathBuf::from("/nonexistent/game.exe");
    let mut window = builder().build_eframe(move |cc| App::new(cc, Some(missing)));
    settle(&mut window);
    assert!(!window.state().has_document());
    window.get_by_label_contains("Couldn't open game.exe");
}

/// Steps until background work is done.
fn settle(window: &mut Harness<'_, App>) {
    for _ in 0..2000 {
        window.run_steps(2);
        if window.state().is_settled() {
            window.run_steps(6);
            if window.state().is_settled() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("background work never finished");
}

/// Renders every section of a real game to `$FISSION_SHOTS`, to review the interface by eye:
///
/// `FISSION_GAME=game.exe FISSION_SHOTS=shots cargo test -p fission-gui --release -- --ignored`
#[test]
#[ignore = "needs a game and a graphics driver"]
fn renders_every_section() {
    let game = PathBuf::from(std::env::var_os("FISSION_GAME").expect("FISSION_GAME"));
    let shots = PathBuf::from(std::env::var_os("FISSION_SHOTS").expect("FISSION_SHOTS"));
    std::fs::create_dir_all(&shots).unwrap();
    let mut window = builder().wgpu().build_eframe(|cc| App::new(cc, None));
    shoot(&mut window, &shots, "welcome");
    let ctx = window.ctx.clone();
    window.state_mut().send(&ctx, Command::Open(game));
    settle(&mut window);

    let project = window.state().project().expect("a readable game").clone();
    let largest = |key: fn(&fission_core::ast::Frame) -> usize| {
        project
            .frames()
            .iter()
            .max_by_key(|f| key(f))
            .unwrap()
            .index
    };
    let animated = project
        .objects()
        .iter()
        .filter_map(|o| match &o.visual {
            Some(ObjectVisual::Active { animations }) => Some((
                o.handle,
                animations.first()?.directions.first()?.frames.len(),
            )),
            _ => None,
        })
        .max_by_key(|(_, frames)| *frames)
        .map(|(handle, _)| handle);
    let text = project
        .objects()
        .iter()
        .find(|o| matches!(o.visual, Some(ObjectVisual::Text { .. })))
        .map(|o| o.handle);
    let busiest = largest(|f| f.instances.len());
    let scripted = largest(|f| f.events.events.len());
    let base = Place::default();
    let places = [
        ("overview", base.clone()),
        (
            "layout",
            Place {
                section: Section::Frames,
                frame: busiest,
                ..base.clone()
            },
        ),
        ("instance", base.with_instance(busiest, 0)),
        (
            "events",
            Place {
                section: Section::Frames,
                tab: FrameTab::Events,
                frame: scripted,
                ..base.clone()
            },
        ),
        ("event", base.with_event(scripted, 100)),
        (
            "sprite",
            Place {
                object: animated,
                section: Section::Objects,
                ..base.clone()
            },
        ),
        (
            "text",
            Place {
                object: text,
                section: Section::Objects,
                ..base.clone()
            },
        ),
        (
            "globals",
            Place {
                section: Section::Globals,
                ..base.clone()
            },
        ),
        (
            "extensions",
            Place {
                section: Section::Extensions,
                ..base.clone()
            },
        ),
        ("image", base.with_image(40)),
        (
            "animations",
            Place {
                section: Section::Animations,
                animation_object: animated,
                ..base.clone()
            },
        ),
        (
            "sounds",
            Place {
                section: Section::Sounds,
                sound: Some(2),
                ..base.clone()
            },
        ),
        (
            "shaders",
            Place {
                section: Section::Shaders,
                shader: Some(0),
                ..base.clone()
            },
        ),
        (
            "references",
            base.with_query(QueryKind::Object, animated.unwrap_or(0).to_string()),
        ),
        ("loops", base.with_query(QueryKind::Loop, "")),
        (
            "chunks",
            Place {
                section: Section::Chunks,
                chunk: Some(0),
                ..base
            },
        ),
    ];
    for (name, place) in places {
        window.state_mut().send(&ctx, Command::Go(place));
        shoot(&mut window, &shots, name);
    }
    window.key_press(Key::F1);
    shoot(&mut window, &shots, "shortcuts");
    window.key_press(Key::Escape);
    window.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    window.run_steps(4);
    assert_eq!(window.state_mut().place().section, Section::References);
}

fn shoot(window: &mut Harness<'_, App>, folder: &Path, name: &str) {
    settle(window);
    let image = window.render().expect("a graphics driver");
    image.save(folder.join(format!("{name}.png"))).unwrap();
}

/// `FISSION_GAME=game.exe cargo test -p fission-gui --release sound_server -- --ignored`
#[test]
#[ignore = "needs a game and a sound server"]
fn plays_through_the_sound_server() {
    let game = PathBuf::from(std::env::var_os("FISSION_GAME").expect("FISSION_GAME"));
    let shots = std::env::var_os("FISSION_SHOTS").map(PathBuf::from);
    let mut builder = builder();
    if shots.is_some() {
        builder = builder.wgpu();
    }
    let mut window = builder.build_eframe(|cc| App::new(cc, Some(game)));
    settle(&mut window);
    let ctx = window.ctx.clone();
    window.state_mut().use_light_theme(&ctx);
    window.state_mut().player().set_volume(0.0);
    window
        .state_mut()
        .send(&ctx, Command::Section(Section::Sounds));

    // Stops by itself at the end of the shortest sound that is long enough to seek in.
    let project = window.state().project().unwrap().clone();
    let shortest = project
        .sound_entries()
        .iter()
        .filter(|s| s.raw_size > 40_000)
        .min_by_key(|s| s.raw_size)
        .unwrap();
    window
        .state_mut()
        .send(&ctx, Command::PlaySound(shortest.index));
    settle(&mut window);
    let length = window.state_mut().player().clip().unwrap().duration();
    std::thread::sleep(Duration::from_millis(250));
    window.run_steps(1);
    let started = window.state_mut().player().elapsed();
    assert!(!started.is_zero(), "nothing was played");
    if let Some(shots) = shots {
        shoot(&mut window, &shots, "player");
    }

    window.state_mut().player().seek(0.9);
    std::thread::sleep(length.mul_f32(0.1) + Duration::from_millis(900));
    window.run_steps(2);
    assert!(!window.state_mut().player().is_playing(), "it never ended");
    assert_eq!(window.state_mut().player().elapsed(), length);
    eprintln!(
        "{} lasts {length:?} and had reached {started:?}",
        shortest.name
    );
}

/// `FISSION_GAME=game.exe cargo test -p fission-gui --release every_asset -- --ignored --nocapture`
#[test]
#[ignore = "needs a game"]
fn decodes_every_asset() {
    let game = PathBuf::from(std::env::var_os("FISSION_GAME").expect("FISSION_GAME"));
    let project = fission_core::Project::open(game).expect("a readable game");
    let mut failures = Vec::new();
    for entry in project.image_entries() {
        if let Err(error) = project.decode_image_by_index(entry.index) {
            failures.push(format!("image {}: {error}", entry.handle));
        }
    }
    for entry in project.sound_entries() {
        if let Err(error) = crate::audio::check(&project, entry.index) {
            failures.push(format!("sound {}: {error}", entry.name));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn opens_project_sheets() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("example.MFA");
    let mut project = fission_mfa::Mfa::default();
    project.header.name = "Sample project".into();
    let frame = fission_mfa::frame::Frame {
        name: "Opening".into(),
        ..Default::default()
    };
    project
        .frames
        .push(fission_mfa::FrameEntry::Frame(Box::new(frame)));
    std::fs::write(&path, project.to_bytes()).unwrap();
    let mut window = builder().build_eframe(move |cc| App::new(cc, Some(path)));
    settle(&mut window);
    window.get_by_label("Sample project");
    window.get_by_label("Opening");
    window.get_by_label("Global events").click();
    window.run_steps(4);
    window.get_by_label("No global events");
    assert!(
        window
            .query_by_label("Save as .mfa (experimental)")
            .is_none()
    );
}

#[test]
fn overview_offers_project_saving_and_protects_both_inputs() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("game.exe");
    let dat = exe.with_extension("dat");
    // A stub with one section ending at EOF, and a Unicode CCN header.
    let mut stub = [0u8; 128];
    stub[..2].copy_from_slice(b"MZ");
    stub[60] = 64;
    stub[64..66].copy_from_slice(b"PE");
    stub[70] = 1;
    stub[104] = 128;
    let data = b"PAMU\x02\x03\0\0\x03\0\0\0\x28\x01\0\0";
    std::fs::write(&exe, stub).unwrap();
    std::fs::write(&dat, data).unwrap();
    let mut window = builder().build_eframe(|cc| App::new(cc, Some(exe.clone())));
    settle(&mut window);
    // Cancel from the button, then try a protected path with the shortcut.
    window.state_mut().set_project_picker(|_| None);
    window.get_by_label("Save as .mfa (experimental)").click();
    settle(&mut window);
    assert!(window.query_by_label("Copy notes").is_none());
    window
        .state_mut()
        .set_project_picker(|path| Some(path.with_extension("dat")));
    window.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    settle(&mut window);
    window.get_by_label("Save as project (experimental)");
    window.get_by_label_contains("can't replace");
    window.get_by_label("Copy notes");
    window.get_by_label("Close").click();
    window.run_steps(4);
    assert!(window.query_by_label("Copy notes").is_none());
    // Pressing F1 while the build report is open switches modals instead of stacking them.
    window.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    settle(&mut window);
    window.get_by_label("Copy notes");
    window.key_press(Key::F1);
    window.run_steps(4);
    window.get_by_label("Fit to window");
    assert!(window.query_by_label("Copy notes").is_none());
    window.key_press(Key::Escape);
    window.run_steps(4);
    assert!(window.query_by_label("Fit to window").is_none());
    // Closing the file returns to the welcome screen.
    window.key_press_modifiers(Modifiers::COMMAND, Key::W);
    window.run_steps(4);
    assert!(!window.state().has_document());
    window.get_by_label("Open file");
    let ctx = window.ctx.clone();
    window.state_mut().send(&ctx, Command::Open(exe.clone()));
    settle(&mut window);
    let project = window.state().project().unwrap();
    for path in [&exe, &dat] {
        let error = fission_mfa::reconstruct::reconstruct_to_file(project, path).unwrap_err();
        assert!(error.to_string().contains("can't replace"));
    }
    assert_eq!(std::fs::read(exe).unwrap(), stub);
    assert_eq!(std::fs::read(dat).unwrap(), data);
}

/// Runs the actual save job **without** prompting or writing beside the game.
#[test]
#[ignore = "needs a game in FISSION_GAME"]
fn saves_and_reopens_project() {
    let game = PathBuf::from(std::env::var_os("FISSION_GAME").expect("FISSION_GAME"));
    let output = tempfile::tempdir().unwrap();
    let mut window = builder().build_eframe(move |cc| App::new(cc, Some(game)));
    settle(&mut window);
    let file = output.path().join("rebuilt.mfa");
    window
        .state_mut()
        .set_project_picker(move |_| Some(file.clone()));
    window.get_by_label("Save as .mfa (experimental)").click();
    settle(&mut window);
    window.get_by_label_contains("Saved ");
    window.get_by_label("Copy notes");
    window.get_by_label("Close").click();
    window.run_steps(4);
    let ctx = window.ctx.clone();
    window
        .state_mut()
        .send(&ctx, Command::Open(output.path().join("rebuilt.mfa")));
    settle(&mut window);
    window.get_by_label("Copy sheet");
}
