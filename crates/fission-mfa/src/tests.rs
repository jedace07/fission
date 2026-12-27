// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::*;
use crate::events::{
    BlockSection, Comment, EventBlock, EventObject, EventSheet, EventTarget, Section,
};
use crate::frame::Instance;
use crate::object::{Behavior, Common, Object, ObjectBody, VariableValue};
use crate::view::ProjectView;

/// An event with one condition and one action that belong to object number 7 of the sheet.
fn event() -> Vec<u8> {
    let line = |object_type: i16, num: i16, parameters: &[u8], tail: &[u8]| {
        let size = (14 + parameters.len() + tail.len()) as i16;
        let mut out = Vec::new();
        [size, object_type, num, 7, 0].write(&mut out);
        out.extend([0, 0, u8::from(!parameters.is_empty()), 0]);
        out.extend(tail);
        out.extend(parameters);
        out
    };
    // "Is visible" carries an identifier; "Hide" does not.
    let condition = line(2, -29, &[], &[0, 0]);
    let action = line(2, 26, &[], &[]);
    let mut out = Vec::new();
    (-((14 + condition.len() + action.len()) as i16)).write(&mut out);
    out.extend([1, 1]);
    [0u16; 5].write(&mut out);
    out.extend(condition);
    out.extend(action);
    out
}

fn sample() -> Mfa {
    let object = Object {
        object_type: 2,
        handle: 3,
        name: "Hero".into(),
        transparent: 1,
        ink_effect: 0,
        ink_effect_param: 0,
        anti_aliasing: 0,
        flags: 0x20,
        icon: 0,
        options: Options::default(),
        body: ObjectBody::Active(
            Box::new(Common {
                qualifiers: [5, -1, -1, -1, -1, -1, -1, -1, -1],
                values: vec![Variable {
                    name: "Health".into(),
                    value: VariableValue::Int(100),
                }],
                ..Common::default()
            }),
            Some(Vec::new()),
        ),
    };
    let frame = Frame {
        name: "Level".into(),
        width: 640,
        height: 480,
        objects: vec![object],
        instances: vec![Instance {
            object: 3,
            parent: -1,
            ..Instance::default()
        }],
        events: EventSheet {
            version: 0x0406,
            frame_type: 0,
            sections: vec![
                Section::Events(Blob(event())),
                Section::Objects(vec![EventObject {
                    handle: 7,
                    object_type: 2,
                    name: "Hero".into(),
                    type_name: "Sprite".into(),
                    flags: 0,
                    target: EventTarget::Object {
                        object: 3,
                        instance: -1,
                    },
                }]),
            ],
        },
        ..Frame::default()
    };
    Mfa {
        header: Header {
            build: 296,
            name: "Sample".into(),
            ..Header::default()
        },
        frames: vec![FrameEntry::Frame(Box::new(frame))],
        ..Mfa::default()
    }
}

#[test]
fn reads_what_it_writes() {
    let project = sample();
    let bytes = project.to_bytes();
    let read = Mfa::parse(&bytes).unwrap();
    assert_eq!(read, project);
    assert_eq!(read.to_bytes(), bytes);
}

#[test]
fn events_name_the_objects_of_their_frame() {
    let view = ProjectView::new(&sample(), None).unwrap();
    let frame = &view.frames()[0];
    assert_eq!(frame.objects[0].qualifiers, [5]);
    let sheet = view.format_events(frame);
    assert!(sheet.contains("\"Hero\""), "{sheet}");
    assert!(!sheet.contains("Object#"), "{sheet}");
}

#[test]
fn comment_lines_show_their_text() {
    let mut event = Vec::new();
    // One condition without an object, whose parameter is a font and the number of the text.
    [-210i16, 1].write(&mut event);
    [0u16; 5].write(&mut event);
    [196i16, -1, -9, 0, 0].write(&mut event);
    event.extend([0, 0, 1, 0, 0, 0]);
    [180i16, 37].write(&mut event);
    event.extend([0; 92]);
    2u16.write(&mut event);
    event.extend([0; 82]);

    let mut project = sample();
    let FrameEntry::Frame(frame) = &mut project.frames[0] else {
        unreachable!()
    };
    frame.events.sections = vec![
        Section::Events(Blob(event)),
        Section::Comments(vec![Comment {
            id: 2,
            text: "First\r\nsecond".into(),
        }]),
    ];
    let view = ProjectView::new(&project, None).unwrap();
    let sheet = view.format_events(&view.frames()[0]);
    assert!(sheet.ends_with("// First\n// second\n"), "{sheet}");
}

#[test]
fn behaviors_name_their_owner() {
    let mut project = sample();
    let FrameEntry::Frame(frame) = &mut project.frames[0] else {
        unreachable!()
    };
    let ObjectBody::Active(common, _) = &mut frame.objects[0].body else {
        unreachable!()
    };
    let block = EventBlock {
        sections: vec![
            BlockSection::Events(Blob(event())),
            BlockSection::Objects(vec![EventObject {
                handle: 7,
                object_type: 2,
                name: "An older name".into(),
                target: EventTarget::Owner,
                ..EventObject::default()
            }]),
        ],
        ..EventBlock::default()
    };
    let mut behavior = Behavior {
        name: "Walking".into(),
        ..Behavior::default()
    };
    block.write(&mut behavior.events.0);
    common.behaviors = vec![behavior];

    let project = Mfa::parse(&project.to_bytes()).unwrap();
    let view = ProjectView::new(&project, None).unwrap();
    let sheet = view.format_events(&view.frames()[0]);
    let (_, behavior) = sheet
        .split_once("// Behavior \"Walking\" of \"Hero\"")
        .unwrap();
    assert!(behavior.contains("\"Hero\""), "{sheet}");
    assert!(!behavior.contains("older"), "{sheet}");
}

/// Events may use objects that only exist in other frames, known by name and type alone.
#[test]
fn events_name_objects_from_elsewhere() {
    let elsewhere = vec![EventObject {
        handle: 7,
        object_type: 2,
        name: "Villain".into(),
        type_name: "Sprite".into(),
        flags: 0,
        target: EventTarget::Icon(Blob::default()),
    }];

    let mut project = sample();
    let sheet = EventBlock {
        sections: vec![
            BlockSection::Events(Blob(event())),
            BlockSection::Objects(elsewhere.clone()),
        ],
        ..EventBlock::default()
    };
    sheet.write(&mut project.settings.global_events.0);
    let FrameEntry::Frame(frame) = &mut project.frames[0] else {
        unreachable!()
    };
    // The number that the sheet uses is also the handle of an unrelated object.
    frame.objects[0].handle = 7;
    frame.events.sections[1] = Section::Objects(elsewhere);

    let project = Mfa::parse(&project.to_bytes()).unwrap();
    assert_eq!(project.global_events().unwrap(), Some(sheet));
    let view = ProjectView::new(&project, None).unwrap();
    let global = view.format_global_events().unwrap();
    assert!(global.contains("\"Villain\""), "{global}");
    let sheet = view.format_events(&view.frames()[0]);
    assert!(sheet.contains("\"Villain\""), "{sheet}");
    assert!(!sheet.contains("\"Hero\""), "{sheet}");
}

#[test]
fn keeps_frames_it_cannot_read() {
    let mut project = sample();
    let Some(FrameEntry::Frame(frame)) = project.frames.first_mut() else {
        unreachable!()
    };
    // Question objects have never been seen in a project.
    frame.objects[0].object_type = 4;
    let bytes = project.to_bytes();
    let read = Mfa::parse(&bytes).unwrap();
    let FrameEntry::Unread { reason, .. } = &read.frames[0] else {
        panic!("the frame should not be readable");
    };
    assert!(reason.contains("object type 4"), "{reason}");
    assert_eq!(read.to_bytes(), bytes);
}

#[test]
fn damaged_files_fail_cleanly() {
    let bytes = sample().to_bytes();
    for len in 0..bytes.len() {
        assert!(Mfa::parse(&bytes[..len]).is_err(), "cut at {len}");
    }
    for position in 0..bytes.len() {
        let mut damaged = bytes.clone();
        damaged[position] ^= 0xFF;
        let Ok(project) = Mfa::parse(&damaged) else {
            continue;
        };
        // Whatever still parses has to survive as it is.
        assert_eq!(project.to_bytes(), damaged, "flipped {position}");
        let view = ProjectView::new(&project, None).unwrap();
        for frame in view.frames() {
            let _ = view.format_events(frame);
        }
    }
}

/// Checks every project in the folder that `FISSION_MFA_DIR` names.
#[test]
#[ignore = "needs a folder of projects in FISSION_MFA_DIR"]
fn preserves_real_projects() {
    let folder = std::env::var("FISSION_MFA_DIR").expect("FISSION_MFA_DIR");
    let (mut projects, mut frames, mut behaviors, mut images, mut events) = (0, 0, 0, 0, 0);
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "mfa") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let project = Mfa::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(project.to_bytes() == bytes, "{} changed", path.display());
        if let Some(sheet) = project.global_events().unwrap() {
            let mut out = Vec::new();
            sheet.write(&mut out);
            assert!(
                out == project.settings.global_events.0,
                "{}",
                path.display()
            );
        }
        for frame in &project.frames {
            if let FrameEntry::Unread { reason, .. } = frame {
                panic!("{}: {reason}", path.display());
            }
        }
        for image in project.icons.images.iter().chain(&project.images.images) {
            image
                .decode()
                .unwrap_or_else(|e| panic!("{}: image {}: {e}", path.display(), image.handle));
            images += 1;
        }
        let view = ProjectView::new(&project, None).unwrap();
        let _ = view.format_global_events();
        for frame in view.frames() {
            let _ = view.format_events(frame);
            events += frame.frame.events.events.len();
            for behavior in &frame.behaviors {
                let sheet = behavior.sheet.as_ref();
                let sheet = sheet.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                events += sheet.events.events.len();
                behaviors += 1;
            }
        }
        projects += 1;
        frames += project.frames.len();
    }
    println!(
        "{projects} projects, {frames} frames, {behaviors} behaviors, {images} images, {events} events"
    );
}

#[test]
fn rejects_extension_handles_that_overflow_the_object_type() {
    let mut project = sample();
    project.settings.extensions.push(Extension {
        handle: 32767,
        ..Extension::default()
    });
    assert!(ProjectView::new(&project, None).is_err());
}
