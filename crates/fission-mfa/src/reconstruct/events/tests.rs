// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use fission_core::ast::{
    END_CHILD_EVENTS, Event, FrameEvents, INHERIT_SELECTION, ParameterValue, QUALIFIER_BIT,
    ScalarValue,
};
use fission_core::format::{EventRowKind, event_rows};
use fission_core::parse::events::parse_event_block;

use super::lower::literal;
use super::wire::read_ace;
use super::*;

const TIMER: (i16, i16) = (-4, -4);
const START_LOOP: (i16, i16) = (-1, 14);

struct TestLookup;

impl Lookup for TestLookup {
    fn object(&self, handle: u16) -> Option<(String, i16)> {
        (handle < 10).then(|| (format!("Object {handle}"), 2))
    }

    fn type_name(&self, _object_type: i16) -> Text {
        "Sprite".into()
    }

    fn sound_name(&self, handle: u16) -> Option<&str> {
        (handle == 3).then_some("Jump (2)")
    }

    fn effect_name(&self, effect: u16) -> Option<String> {
        fission_core::format::project_ink_effect(effect).map(str::to_owned)
    }
}

fn context(product_build: u32) -> ParseContext {
    ParseContext {
        product_build,
        ..ParseContext::for_project_files()
    }
}

fn sized(body: &[u8]) -> Vec<u8> {
    [&(body.len() as i16 + 2).to_le_bytes(), body].concat()
}

fn words(words: &[i16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A parameter with its size and code.
fn parameter(code: i16, data: &[u8]) -> Vec<u8> {
    sized(&[&code.to_le_bytes(), data].concat())
}

/// An action or condition of build 296, with parameters or inline operands.
fn ace((object_type, num): (i16, i16), object: i16, flags: u8, operands: &Operands<'_>) -> Vec<u8> {
    let mut body = words(&[object_type, num]);
    if object_type == -7 || object_type >= 0 {
        body.extend(object.to_le_bytes());
    }
    match operands {
        Operands::Parameters(parameters) => {
            body.extend([flags, parameters.len() as u8]);
            body.extend(parameters.concat());
        }
        Operands::Inline(data) => {
            body.extend([flags, 0]);
            body.extend_from_slice(data);
        }
    }
    sized(&body)
}

enum Operands<'a> {
    Parameters(&'a [Vec<u8>]),
    Inline(&'a [u8]),
}

const NOTHING: &Operands<'static> = &Operands::Inline(&[]);

fn event(flags: u16, conditions: &[Vec<u8>], actions: &[Vec<u8>]) -> Vec<u8> {
    let mut body = vec![conditions.len() as u8, actions.len() as u8];
    body.extend(flags.to_le_bytes());
    body.extend([0; 2]);
    body.extend(conditions.concat());
    body.extend(actions.concat());
    let size = -(body.len() as i16 + 2);
    [&size.to_le_bytes(), body.as_slice()].concat()
}

fn sheet(events: &[Vec<u8>]) -> Vec<u8> {
    let events = events.concat();
    let mut out = b"ER>>".to_vec();
    out.extend(500u16.to_le_bytes());
    out.extend([0; 40]);
    out.extend(b"ERev");
    out.extend((events.len() as u32).to_le_bytes());
    out.extend(events);
    out.extend(b"<<ER");
    out
}

fn convert_sheet(events: &[Vec<u8>]) -> (Converted, Vec<String>) {
    let mut notes = Notes::default();
    let converted = convert(&sheet(events), &context(296), &TestLookup, 10, &mut notes).unwrap();
    (converted, notes.into_vec())
}

/// Reads converted events the way project files are read.
fn read_back(converted: &Converted) -> Vec<Event> {
    let mut events = FrameEvents::default();
    parse_event_block(
        converted.sheet.events(),
        &ParseContext::for_project_files(),
        &mut events,
    );
    events.events
}

fn ids(event: &Event) -> (Vec<i16>, Vec<i16>) {
    (
        event.conditions.iter().map(|c| c.num).collect(),
        event.actions.iter().map(|a| a.num).collect(),
    )
}

#[test]
fn faster_tests_and_assignments_become_ordinary_ones() {
    let mut value = 7u32.to_le_bytes().to_vec();
    value.extend(2.5f64.to_le_bytes());
    let operands = [&3u32.to_le_bytes()[..], &(-20i32).to_le_bytes()].concat();
    let compared = [&4i16.to_le_bytes()[..], &operands].concat();
    let (converted, notes) = convert_sheet(&[event(
        0,
        &[
            ace((-1, -28), 0, 0x01, &Operands::Inline(&operands)),
            ace((2, -42), 1, 0x01, &Operands::Inline(&compared)),
        ],
        &[
            ace((-1, 29), 0, 0, &Operands::Inline(&value)),
            ace((2, 32), 1, 0, &Operands::Inline(&operands)),
        ],
    )]);
    let events = read_back(&converted);

    assert_eq!(notes, [""; 0]);
    assert_eq!(ids(&events[0]), (vec![-8, -27], vec![3, 32]));
    let global = &events[0].actions[0].parameters;
    assert!(matches!(global[0].value, ParameterValue::GlobalValue(7)));
    let compared = &events[0].conditions[1].parameters;
    assert!(matches!(
        compared[0].value,
        ParameterValue::AlterableValue(3)
    ));
    assert!(matches!(
        compared[1].value,
        ParameterValue::Expressions { comparison: 4, .. }
    ));
    assert_eq!(converted.max_objects, 500);
    assert_eq!(converted.objects, BTreeSet::from([1]));
}

#[test]
fn merged_tests_are_split_and_follow_their_condition() {
    let mut packed = Vec::new();
    // One value to compare. Flag 0 has to be on and flag 2 off.
    for word in [1u32, 0b101, 0b001, 6, 5, 40, 0] {
        packed.extend(word.to_le_bytes());
    }
    let tests = &Operands::Parameters(&[parameter(68, &packed)]);
    let animation = [parameter(10, &[0; 2]), parameter(68, &packed)];
    let (converted, _) = convert_sheet(&[
        event(0, &[ace((2, -25), 1, 0x01, tests)], &[]),
        event(
            0,
            &[ace((2, -3), 1, 0x81, &Operands::Parameters(&animation))],
            &[],
        ),
    ]);
    let events = read_back(&converted);

    assert_eq!(ids(&events[0]).0, [-25, -24, -27]);
    assert_eq!(ids(&events[1]).0, [-3, -25, -24, -27]);
    let negated = events[1].conditions.iter().map(|c| c.negated);
    assert_eq!(negated.collect::<Vec<_>>(), [true, false, false, false]);
}

#[test]
fn setting_both_coordinates_becomes_two_actions() {
    let x = literal(22, 0, ScalarValue::Int(8));
    let both = [parameter(22, &x.data), parameter(22, &x.data)];
    let (converted, _) = convert_sheet(&[event(
        0,
        &[ace(TIMER, 0, 0, NOTHING)],
        &[ace((2, 3), 1, 0, &Operands::Parameters(&both))],
    )]);
    let events = read_back(&converted);

    assert_eq!(ids(&events[0]).1, [3, 2]);
    assert!(events[0].actions.iter().all(|a| a.parameters.len() == 1));
}

#[test]
fn rebuilt_event_preserves_filters_coordinate_order_and_effects() {
    use fission_core::format::event_lines;

    let packed: Vec<_> = [1u32, 1, 0, 6, 5, 40, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let pick = ace(
        (2, -34),
        1,
        1,
        &Operands::Parameters(&[parameter(68, &packed)]),
    );
    let coord = |n| parameter(22, &literal(22, 0, ScalarValue::Int(n)).data);
    let raw = event(
        0,
        &[pick],
        &[
            ace((2, 2), 1, 0, &Operands::Parameters(&[coord(1), coord(2)])),
            ace((2, 3), 1, 0, &Operands::Parameters(&[coord(3), coord(4)])),
            ace((2, 63), 1, 0, &Operands::Inline(&[9, 0])),
            ace((-3, 32), 0, 0, &Operands::Inline(&[0, 0])),
        ],
    );
    let mut original = FrameEvents::default();
    parse_event_block(&raw, &context(296), &mut original);
    let (converted, notes) = convert_sheet(&[raw]);
    assert!(matches!(notes.as_slice(), [note] if note.contains("original order is unknown")));
    let rebuilt = read_back(&converted);
    let mut mfa = crate::Mfa::default();
    mfa.frames.push(crate::FrameEntry::Frame(Box::default()));
    let view = crate::view::ProjectView::new(&mfa, None).unwrap();
    let names = view.names(&view.frames()[0]);
    let lines = event_lines(&names, &original.events[0]);
    assert_eq!(lines, event_lines(&names, &rebuilt[0]));
    assert_eq!(lines.conditions.len(), 3);
    assert!(lines.conditions[0].text.ends_with("Flag[0] is off"));
    assert!(lines.conditions[1].text.ends_with("AltVal[6] > 40"));
    assert!(lines.conditions[2].text.ends_with("Pick one at random"));
    for (line, suffix) in lines
        .actions
        .iter()
        .zip([".X = 1", ".Y = 2", ".Y = 3", ".X = 4", "add", "none"])
    {
        assert!(line.ends_with(suffix), "{line}");
    }
    assert_eq!(lines.actions.len(), 6);
}

#[test]
fn numbered_loops_get_names() {
    let (converted, notes) = convert_sheet(&[event(
        0,
        &[ace(TIMER, 0, 0, NOTHING)],
        &[ace(
            START_LOOP,
            0,
            0,
            &Operands::Parameters(&[parameter(11, &words(&[5]))]),
        )],
    )]);
    let events = read_back(&converted);

    let name = &events[0].actions[0].parameters[0].value;
    assert!(format!("{name:?}").contains("Loop 5"), "{name:?}");
    assert_eq!(notes, [LOOPS_ARE_NUMBERED]);
}

#[test]
fn qualifiers_are_numbered_after_the_objects() {
    let qualifier = QUALIFIER_BIT as i16 | 0x0E;
    let test = || ace((2, -3), qualifier, 0, NOTHING);
    let (converted, _) = convert_sheet(&[
        event(0, &[test()], &[]),
        event(0, &[ace((2, -3), 4, 0, NOTHING), test()], &[]),
    ]);

    let objects: Vec<_> = converted
        .sheet
        .objects()
        .iter()
        .map(|o| (o.handle, o.name.to_string(), o.target.clone()))
        .collect();
    let object = EventTarget::Object {
        object: 4,
        instance: -1,
    };
    assert_eq!(
        objects,
        [
            (4, "Object 4".to_owned(), object),
            (10, "Group.0".to_owned(), EventTarget::Qualifier(14)),
        ]
    );
    let events = read_back(&converted);
    assert_eq!(events[1].conditions[1].object_info, 10);
}

#[test]
fn groups_and_child_events_keep_their_nesting() {
    const CHILD: u16 = 0x8000;
    let mut group = words(&[0, 6]);
    group.extend(words(&[i16::from(b'E'), 0]));
    let marker = |id| ace(id, 0, 0, NOTHING);
    let (converted, notes) = convert_sheet(&[
        event(
            0,
            &[ace(
                GROUP_START,
                0,
                0,
                &Operands::Parameters(&[parameter(38, &group)]),
            )],
            &[],
        ),
        event(0, &[marker(TIMER)], &[marker(RUN_CHILD_EVENTS)]),
        event(CHILD, &[marker(INHERIT_SELECTION), marker(TIMER)], &[]),
        event(CHILD, &[marker(END_CHILD_EVENTS)], &[]),
        event(0, &[marker(GROUP_END)], &[]),
        event(0, &[marker(TIMER)], &[]),
    ]);
    let events = read_back(&converted);

    let depths: Vec<_> = events.iter().map(|e| e.restrict_cpt).collect();
    assert_eq!(depths, [0, 1, 2, 2, 1, 0]);
    assert_eq!(events[1].actions.len(), 0);
    assert_eq!(ids(&events[2]).0, [TIMER.1]);
    assert_eq!(notes.len(), 1, "{notes:?}");

    let rows = event_rows(&FrameEvents {
        events,
        ..FrameEvents::default()
    });
    let depths: Vec<_> = rows.iter().map(|r| r.depth).collect();
    assert_eq!(depths, [0, 1, 2, 0, 0]);
    let EventRowKind::GroupStart(title) = &rows[0].kind else {
        panic!("expected a group");
    };
    assert!(title.contains("Group 6 E"), "{title}");
}

#[test]
fn parameters_have_the_sizes_and_numbers_of_projects() {
    let sound = [words(&[3, 1]), words(&[i16::from(b'J'), 0])].concat();
    // Created at object 2, as instance 40 of object 5
    let mut create = words(&[2, 8, 0, 0, 0, 0, 0, 0, 2, 7, 1, 40, 5]);
    create.resize(28, 0);
    let (converted, _) = convert_sheet(&[event(
        0,
        &[ace(TIMER, 0, 0, NOTHING)],
        &[
            ace(
                (-2, 0),
                0,
                0,
                &Operands::Parameters(&[parameter(6, &sound)]),
            ),
            ace(
                (-5, 0),
                0,
                0,
                &Operands::Parameters(&[parameter(9, &create)]),
            ),
        ],
    )]);
    let mut blocks = ByteReader::new(converted.sheet.events());
    let event = read_event(&mut blocks, &ParseContext::for_project_files()).unwrap();

    let sound = &event.actions[0].parameters[0].data;
    assert_eq!((sound.len(), le16(sound, 0)), (134, 0));
    assert_eq!(wide_at(sound, 4), "Jump (2)");
    let create = &event.actions[1].parameters[0].data;
    assert_eq!(create.len(), 32);
    assert_eq!((le16(create, 0), le16(create, 24)), (2, 5));
    assert_eq!((le16(create, 16), le16(create, 18)), (0, 0));
    assert_eq!(converted.created_at, BTreeMap::from([(40, 2)]));
}

#[test]
fn compile_only_literals_are_written_out() {
    let short_forms = words(&[0, -1, 60, 6, -1, 61, 6, 0, 0]);
    let mut notes = Notes::default();
    let mut converter = Converter {
        lookup: &TestLookup,
        notes: &mut notes,
        first_free: 10,
        qualifiers: BTreeMap::new(),
        objects: BTreeSet::new(),
        created_at: BTreeMap::new(),
    };
    let expected = words(&[0, -1, 0, 10, 0, 0, -1, 3, 8, 0, 0, 0]);
    assert_eq!(converter.convert_expression(&short_forms), expected);
}

#[test]
fn oversized_events_are_reported() {
    let long = parameter(64, &vec![0; 20_000]);
    let actions = vec![ace((2, 63), 1, 0, &Operands::Parameters(&[long])); 2];
    let mut notes = Notes::default();
    let mut raw = RawEvent::default();
    for action in &actions {
        let ace = read_ace(&mut ByteReader::new(action), &context(296), false);
        raw.actions.push(ace.unwrap());
    }
    let mut out = Vec::new();
    assert!(!write_event(&raw, false, 0, 0, &mut out));
    assert_eq!(out, [0; 0]);

    // A single parameter exceeding i16::MAX must also bail cleanly without overflowing.
    let huge = RawEvent {
        actions: vec![Ace {
            object_type: 2,
            num: 63,
            parameters: vec![Parameter {
                code: 64,
                data: vec![0; 33_000],
            }],
            ..Ace::default()
        }],
        ..RawEvent::default()
    };
    assert!(!write_event(&huge, false, 0, 0, &mut out));
    assert_eq!(out, [0; 0]);

    notes.add("once");
    notes.add("once");
    assert_eq!(notes.into_vec(), ["once"]);
}

#[test]
fn empty_sheets_have_the_default_limit() {
    let mut notes = Notes::default();
    let converted = convert(&[], &context(296), &TestLookup, 0, &mut notes).unwrap();
    assert_eq!(converted.max_objects, 1000);
    assert_eq!(converted.sheet.events(), [0u8; 0]);
}
