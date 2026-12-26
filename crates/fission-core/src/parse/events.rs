use crate::ast::{
    Action, Condition, Event, ExpressionData, ExpressionToken, FrameEvents, PackedVariableEntry,
    Parameter, ParameterValue, Placement, Qualifier, ScalarValue, is_object,
};
use crate::chunks::ParseContext;
use crate::error::Result;
use crate::reader::ByteReader;

/// Parses a `FrameEvents` (`0x333D`) payload (`ER>>`, `ERes`, `ERev`+, `ERop`, `<<ER`).
pub fn parse_frame_events(data: &[u8], ctx: &ParseContext) -> Result<FrameEvents> {
    let mut r = ByteReader::new(data);
    let mut fe = FrameEvents::default();

    while r.remaining() >= 4 {
        let tag = r.read_bytes(4)?;
        match tag {
            b"ER>>" | b"KR>>" => {
                if r.remaining() < 42 {
                    break;
                }
                fe.max_objects = r.read_u16()?;
                fe.max_object_infos = r.read_u16()?;
                fe.number_of_players = r.read_u16()?;
                // 17 per-type condition count shorts
                r.skip(17 * 2)?;
                let qualifier_count = usize::from(r.read_u16()?);
                for _ in 0..qualifier_count {
                    if r.remaining() < 4 {
                        break;
                    }
                    let object_info = r.read_u16()?;
                    let object_type = r.read_i16()?;
                    fe.qualifiers.push(Qualifier {
                        object_info,
                        object_type,
                    });
                }
            }
            b"ERes" => {
                let _total_size = r.read_u32()?;
            }
            b"ERev" => {
                let block_size = r.read_u32()? as usize;
                let block = r.read_bytes(block_size.min(r.remaining()))?;
                parse_event_block(block, ctx, &mut fe);
            }
            b"ERop" => {
                if r.remaining() >= 4 {
                    fe.option_flags = r.read_u32()?;
                }
            }
            // `<<ER` end marker or unrecognized tag
            _ => break,
        }
    }

    Ok(fe)
}

/// Appends the events stored back to back in `block`, stopping at the first one that is malformed.
pub fn parse_event_block(block: &[u8], ctx: &ParseContext, events: &mut FrameEvents) {
    let mut r = ByteReader::new(block);
    while r.remaining() >= 6 {
        let index = events.events.len();
        match parse_event(&mut r, index, block.len(), ctx, &mut events.qualifiers) {
            Ok(Some(event)) => events.events.push(event),
            Ok(None) | Err(_) => break,
        }
    }
}

fn parse_event(
    r: &mut ByteReader<'_>,
    index: usize,
    block_end: usize,
    ctx: &ParseContext,
    qualifiers: &mut Vec<Qualifier>,
) -> Result<Option<Event>> {
    let start = r.position();
    let raw_size = r.read_i16()?;
    let size = usize::from(raw_size.unsigned_abs());
    if size < 6 || start + size > block_end {
        return Ok(None);
    }
    let end = start + size;

    let cnd_count = usize::from(r.read_u8()?);
    let act_count = usize::from(r.read_u8()?);
    let flags = r.read_u16()?;

    let (restricted, restrict_cpt) = if ctx.is_build_296_plus() {
        r.skip(2)?;
        (0, 0)
    } else if ctx.product_build >= 284 {
        r.skip(2)?;
        let res = r.read_i32()?;
        let cpt = r.read_i32()?;
        (res, cpt)
    } else {
        let res = i32::from(r.read_i16()?);
        let cpt = i32::from(r.read_i16()?);
        let _ident = r.read_i16()?;
        let _undo = r.read_i16()?;
        (res, cpt)
    };

    let mut conditions = Vec::with_capacity(cnd_count);
    for _ in 0..cnd_count {
        if r.position() + 6 > end {
            break;
        }
        conditions.push(parse_condition(r, end, ctx, qualifiers)?);
    }

    let mut actions = Vec::with_capacity(act_count);
    for _ in 0..act_count {
        if r.position() + 6 > end {
            break;
        }
        actions.push(parse_action(r, end, ctx, qualifiers)?);
    }

    r.seek(end)?;
    Ok(Some(Event {
        index,
        flags,
        restricted,
        restrict_cpt,
        conditions,
        actions,
    }))
}

fn parse_condition(
    r: &mut ByteReader<'_>,
    limit: usize,
    ctx: &ParseContext,
    qualifiers: &mut Vec<Qualifier>,
) -> Result<Condition> {
    let start = r.position();
    let size = usize::from(r.read_i16()?.unsigned_abs());
    let end = (start + size).min(limit);

    let object_type = r.read_i16()?;
    let num = r.read_i16()?;

    let (object_info, object_info_list, event_flags, other_flags, param_count, def_type, negated) =
        if ctx.is_build_296_plus() {
            let oi = if object_type == -7 || object_type >= 0 {
                r.read_u16()?
            } else {
                0
            };
            let flags296 = r.read_u8()?;
            let pcount = usize::from(r.read_u8()?);
            let negated = (flags296 & 0x80) != 0;
            if (oi & 0x8000) != 0 {
                record_qualifier(qualifiers, oi, object_type);
            }
            (oi, 0, flags296, 0, pcount, 0, negated)
        } else {
            let oi = r.read_u16()?;
            let oi_list = r.read_i16()?;
            let ev_flags = r.read_u8()?;
            let oth_flags = r.read_u8()?;
            let pcount = usize::from(r.read_u8()?);
            let def_t = r.read_u8()?;
            let _identifier = r.read_i16()?;
            let negated = (oth_flags & 0x01) != 0;
            (oi, oi_list, ev_flags, oth_flags, pcount, def_t, negated)
        };

    let mut parameters = Vec::with_capacity(param_count);
    for _ in 0..param_count {
        if r.position() + 4 > end {
            break;
        }
        parameters.push(parse_parameter(r, end, ctx)?);
    }
    if parameters.is_empty() && r.position() < end {
        let inlined = &r.as_slice()[r.position()..end];
        parameters = inlined_condition_operands(object_type, num, event_flags, inlined);
    }

    r.seek(end)?;
    Ok(Condition {
        object_type,
        num,
        object_info,
        object_info_list,
        event_flags,
        other_flags,
        def_type,
        negated,
        parameters,
    })
}

fn parse_action(
    r: &mut ByteReader<'_>,
    limit: usize,
    ctx: &ParseContext,
    qualifiers: &mut Vec<Qualifier>,
) -> Result<Action> {
    let start = r.position();
    let size = usize::from(r.read_i16()?.unsigned_abs());
    let end = (start + size).min(limit);

    let object_type = r.read_i16()?;
    let num = r.read_i16()?;

    let (object_info, object_info_list, event_flags, other_flags, param_count, def_type) =
        if ctx.is_build_296_plus() {
            let oi = if object_type == -7 || object_type >= 0 {
                r.read_u16()?
            } else {
                0
            };
            let flags296 = r.read_u8()?;
            let pcount = usize::from(r.read_u8()?);
            if (oi & 0x8000) != 0 {
                record_qualifier(qualifiers, oi, object_type);
            }
            (oi, 0, flags296, 0, pcount, 0)
        } else {
            let oi = r.read_u16()?;
            let oi_list = r.read_i16()?;
            let ev_flags = r.read_u8()?;
            let oth_flags = r.read_u8()?;
            let pcount = usize::from(r.read_u8()?);
            let def_t = r.read_u8()?;
            (oi, oi_list, ev_flags, oth_flags, pcount, def_t)
        };

    let mut parameters = Vec::with_capacity(param_count);
    for _ in 0..param_count {
        if r.position() + 4 > end {
            break;
        }
        parameters.push(parse_parameter(r, end, ctx)?);
    }
    if parameters.is_empty() && r.position() < end {
        let inlined = &r.as_slice()[r.position()..end];
        parameters = inlined_action_operands(object_type, num, event_flags, inlined);
    }

    r.seek(end)?;
    Ok(Action {
        object_type,
        num,
        object_info,
        object_info_list,
        event_flags,
        other_flags,
        def_type,
        parameters,
    })
}

/// Bit of the build 296+ flags byte that marks an inlined operand as `f64` instead of `i32`.
const INLINED_DOUBLE: u8 = 0x08;

/// Rebuilds the parameters of a build 296+ condition whose constant operands were stored inline.
///
/// - Alterable Value tests (`-42` integer, `-43` double): `comparison: u16`, `index: u32`, value.
/// - Global Value tests (`-28..=-33`): `index: u32`, `value: i32`; the comparison is implied by the
///   condition number.
fn inlined_condition_operands(
    object_type: i16,
    num: i16,
    flags: u8,
    payload: &[u8],
) -> Vec<Parameter> {
    let mut r = ByteReader::new(payload);
    let operands = match (object_type, num) {
        (t, -43 | -42) if is_object(t) => r.read_i16().and_then(|comparison| {
            let index = r.read_u32()?;
            let value = read_inlined_value(&mut r, flags)?;
            Ok((AT_ALTERABLE_VALUE, index, comparison, value))
        }),
        (-1, -39..=-28) => r.read_u32().and_then(|index| {
            let value = read_inlined_value(&mut r, flags)?;
            Ok((AT_GLOBAL_VALUE, index, global_comparison(num), value))
        }),
        _ => return raw_operands(payload),
    };
    match operands {
        Ok((kind, index, comparison, value)) => {
            vec![kind(index as u16), literal_parameter(23, comparison, value)]
        }
        Err(_) => raw_operands(payload),
    }
}

/// Rebuilds the parameters of a build 296+ action whose constant operands were stored inline.
///
/// - Alterable Value (`31..=33`) and Global Value (`27..=38`) assignments: `index: u32`, value.
/// - Group activation (`6`, `7`): `group id: u16`.
/// - Effect selection (object `63`, frame `32`): `effect: u16`.
fn inlined_action_operands(
    object_type: i16,
    num: i16,
    flags: u8,
    payload: &[u8],
) -> Vec<Parameter> {
    let mut r = ByteReader::new(payload);
    let assignment = match (object_type, num) {
        (t, 31..=33) if is_object(t) => Some((AT_ALTERABLE_VALUE, flags)),
        // The global value variants encode the operand type in the action number instead.
        (-1, 29 | 30 | 33 | 34 | 37 | 38) => Some((AT_GLOBAL_VALUE, INLINED_DOUBLE)),
        (-1, 27..=36) => Some((AT_GLOBAL_VALUE, 0)),
        _ => None,
    };
    if let Some((kind, flags)) = assignment {
        return match r
            .read_u32()
            .and_then(|index| Ok((index, read_inlined_value(&mut r, flags)?)))
        {
            Ok((index, value)) => vec![kind(index as u16), literal_parameter(22, 0, value)],
            Err(_) => raw_operands(payload),
        };
    }
    match (object_type, num, r.read_u16()) {
        (-1, 6 | 7, Ok(id)) => vec![Parameter {
            code: 39,
            value: ParameterValue::GroupPointer { pointer: 0, id },
        }],
        (-3, 32, Ok(effect)) => vec![effect_parameter(effect)],
        (t, 63, Ok(effect)) if is_object(t) => vec![effect_parameter(effect)],
        _ => raw_operands(payload),
    }
}

const AT_ALTERABLE_VALUE: fn(u16) -> Parameter = |index| Parameter {
    code: 50,
    value: ParameterValue::AlterableValue(index),
};

const AT_GLOBAL_VALUE: fn(u16) -> Parameter = |index| Parameter {
    code: 49,
    value: ParameterValue::GlobalValue(index),
};

const fn effect_parameter(effect: u16) -> Parameter {
    Parameter {
        code: 64,
        value: ParameterValue::Effect(effect),
    }
}

fn read_inlined_value(r: &mut ByteReader<'_>, flags: u8) -> Result<ScalarValue> {
    if (flags & INLINED_DOUBLE) != 0 {
        r.read_f64().map(ScalarValue::Double)
    } else {
        r.read_i32().map(ScalarValue::Int)
    }
}

/// Comparison implied by the numbered Global Value conditions: `-28..=-33` test integers and
/// `-34..=-39` test doubles, each in the order equal, different, `<=`, `<`, `>=`, `>`.
#[must_use]
pub const fn global_comparison(num: i16) -> i16 {
    (-28 - num) % 6
}

fn literal_parameter(code: i16, comparison: i16, value: ScalarValue) -> Parameter {
    let (num, data) = match value {
        ScalarValue::Int(v) => (0, ExpressionData::Int(v)),
        ScalarValue::Double(v) => (23, ExpressionData::Double(v)),
    };
    Parameter {
        code,
        value: ParameterValue::Expressions {
            comparison,
            tokens: vec![ExpressionToken {
                object_type: -1,
                num,
                object_info: 0,
                object_info_list: 0,
                data,
            }],
        },
    }
}

fn raw_operands(payload: &[u8]) -> Vec<Parameter> {
    vec![Parameter {
        code: 0,
        value: raw_value(payload),
    }]
}

fn raw_value(payload: &[u8]) -> ParameterValue {
    ParameterValue::Raw {
        len: payload.len(),
        hex_preview: hex_preview(payload, 24),
    }
}

/// Reads the 22-byte placement record that starts position, create, and shoot parameters.
fn read_placement(r: &mut ByteReader<'_>) -> Result<Placement> {
    let parent = r.read_u16()?;
    let flags = r.read_u16()?;
    let x = r.read_i16()?;
    let y = r.read_i16()?;
    let slope = r.read_i16()?;
    let angle = r.read_i16()?;
    let direction = r.read_i32()?;
    let _parent_type = r.read_i16()?;
    let _object_info_list = r.read_i16()?;
    let layer = r.read_i16()?;
    Ok(Placement {
        relative_to: (parent != 0xFFFF).then_some(parent),
        flags,
        x,
        y,
        slope,
        angle,
        direction,
        layer,
    })
}

fn record_qualifier(qualifiers: &mut Vec<Qualifier>, object_info: u16, object_type: i16) {
    let q = Qualifier {
        object_info,
        object_type,
    };
    if !qualifiers.contains(&q) {
        qualifiers.push(q);
    }
}

fn parse_parameter(r: &mut ByteReader<'_>, limit: usize, ctx: &ParseContext) -> Result<Parameter> {
    let start = r.position();
    let size = usize::from(r.read_i16()?.unsigned_abs());
    let end = (start + size).min(limit);
    let code = r.read_i16()?;

    let payload_slice = &r.as_slice()[r.position()..end];
    let value = decode_parameter_value(code, payload_slice, ctx);

    r.seek(end)?;
    Ok(Parameter { code, value })
}

fn decode_parameter_value(code: i16, payload: &[u8], ctx: &ParseContext) -> ParameterValue {
    let mut r = ByteReader::new(payload);
    match code {
        // Object reference
        1 => {
            if let (Ok(oi_list), Ok(oi), Ok(otype)) = (r.read_i16(), r.read_u16(), r.read_i16()) {
                return ParameterValue::Object {
                    object_info_list: oi_list,
                    object_info: oi,
                    object_type: otype,
                };
            }
        }
        // Time
        2 => {
            if let (Ok(timer), Ok(loops)) = (r.read_i32(), r.read_i32()) {
                let comparison = r.read_i16().unwrap_or(0);
                return ParameterValue::Time {
                    timer,
                    loops,
                    comparison,
                };
            }
        }
        // Zone (x1, y1, x2, y2); 72 is the same rectangle followed by expression parameters.
        19 | 72 => {
            if let (Ok(x1), Ok(y1), Ok(x2), Ok(y2)) =
                (r.read_i16(), r.read_i16(), r.read_i16(), r.read_i16())
            {
                return ParameterValue::Zone { x1, y1, x2, y2 };
            }
        }
        // Create object: placement, instance number, object
        9 => {
            if let (Ok(placement), Ok(_instance), Ok(object_info)) =
                (read_placement(&mut r), r.read_u16(), r.read_u16())
            {
                return ParameterValue::Create {
                    object_info,
                    placement,
                };
            }
        }
        // Every
        13 => {
            if let (Ok(delay), Ok(compteur)) = (r.read_i32(), r.read_i32()) {
                return ParameterValue::Every { delay, compteur };
            }
        }
        // Position
        16 => {
            if let Ok(placement) = read_placement(&mut r) {
                return ParameterValue::Position(placement);
            }
        }
        // Shoot: placement, instance number, object, 4 reserved bytes, speed
        18 => {
            if let (Ok(placement), Ok(_instance), Ok(object_info), Ok(_reserved), Ok(speed)) = (
                read_placement(&mut r),
                r.read_u16(),
                r.read_u16(),
                r.read_u32(),
                r.read_i16(),
            ) {
                return ParameterValue::Shoot {
                    object_info,
                    speed,
                    placement,
                };
            }
        }
        // Color
        24 => {
            if let Ok(c) = r.read_u32() {
                return ParameterValue::Color(c);
            }
        }
        // Sound / Music sample reference
        6 | 7 | 35 | 36 => {
            if let (Ok(handle), Ok(flags)) = (r.read_u16(), r.read_u16()) {
                let name = if ctx.is_build_296_plus() && r.remaining() == 0 {
                    String::new()
                } else {
                    r.read_cstr(ctx.unicode).unwrap_or_default()
                };
                return ParameterValue::Sample {
                    handle,
                    flags,
                    name,
                };
            }
        }
        // Comment line: a 92-byte `LOGFONTW`, then the number of the text
        37 => {
            if let (Ok(()), Ok(id)) = (r.skip(92), r.read_u16()) {
                return ParameterValue::Comment { id };
            }
        }
        // Event Group header
        38 => {
            if let (Ok(flags), Ok(id)) = (r.read_u16(), r.read_u16()) {
                let name = if r.remaining() >= 4 {
                    r.read_cstr(ctx.unicode).unwrap_or_default()
                } else {
                    String::new()
                };
                return ParameterValue::Group { id, flags, name };
            }
        }
        // Event Group pointer
        39 => {
            if let (Ok(pointer), Ok(id)) = (r.read_i32(), r.read_u16()) {
                return ParameterValue::GroupPointer { pointer, id };
            }
        }
        // Strings (filenames, comments, etc.)
        40 | 41 | 63 | 64 => {
            if let Ok(s) = r.read_cstr(ctx.unicode) {
                return ParameterValue::String(s);
            }
        }
        // Mouse click
        32 => {
            if let (Ok(button), Ok(dbl)) = (r.read_u8(), r.read_u8()) {
                return ParameterValue::Click {
                    button,
                    double_click: dbl != 0,
                };
            }
        }
        // Expression lists (arithmetic/string/comparison expressions)
        15 | 22 | 23 | 27 | 28 | 45 | 46 | 52 | 53 | 54 | 59 | 62 => {
            if let Ok((comparison, tokens)) = parse_expression_list(payload, ctx) {
                return ParameterValue::Expressions { comparison, tokens };
            }
        }
        // Extension custom binary parameter
        55 => {
            if let (Ok(size), Ok(ext_type), Ok(ext_code)) =
                (r.read_u16(), r.read_u16(), r.read_u16())
            {
                return ParameterValue::Extension {
                    size,
                    ext_type,
                    ext_code,
                    raw_len: r.remaining(),
                };
            }
        }
        // Merged flag and Alterable Value tests (Fusion 2.5+)
        68 => {
            if let Ok(value) = parse_packed_tests(payload) {
                return value;
            }
        }
        // Object selection handed to child events: count, handles, 0xFFFFFFFF
        69 => {
            if let Ok(count) = r.read_u32() {
                let object_infos = (0..count.min(0xFFFF))
                    .map_while(|_| r.read_u32().ok())
                    .map(|oi| oi as u16)
                    .collect();
                return ParameterValue::ObjectScope { object_infos };
            }
        }
        29 => {
            if let Ok(mask) = r.read_u32() {
                return ParameterValue::Directions(mask);
            }
        }
        10 | 11 | 14 | 17 | 26 | 44 | 49 | 50 | 58 | 61 => {
            if let Ok(v) = r.read_u16() {
                return match code {
                    10 => ParameterValue::Animation(v),
                    11 => ParameterValue::Loop(v),
                    14 | 44 => ParameterValue::Key(v),
                    17 => ParameterValue::Joystick(v),
                    26 => ParameterValue::Frame(v),
                    49 => ParameterValue::GlobalValue(v),
                    50 => ParameterValue::AlterableValue(v),
                    58 => ParameterValue::GlobalString(v),
                    _ => ParameterValue::AlterableString(v),
                };
            }
        }
        // 32-bit integers (effect mask, menu item, runtime, indexed-assignment kind, ...)
        5 | 25 | 34 | 48 | 56 | 67 | 70 => {
            if let Ok(v) = r.read_i32() {
                return ParameterValue::Int(v);
            }
        }
        // 16-bit integers (play-area side, movement, paragraph, paste mode, ink effect, ...)
        3 | 4 | 12 | 20 | 31 | 43 | 47 | 51 | 57 | 60 => {
            if let Ok(v) = r.read_i16() {
                return ParameterValue::Short(v);
            }
        }
        _ => {}
    }

    raw_value(payload)
}

/// Parses a merged test: one nibble per entry (bit 0 = present, bit 2 = `f64`), the tested-flag
/// mask, the required flag states, then up to four 16-byte `index, comparison, value` entries.
fn parse_packed_tests(payload: &[u8]) -> Result<ParameterValue> {
    let mut r = ByteReader::new(payload);
    let layout = r.read_u32()?;
    let flag_mask = r.read_u32()?;
    let flag_states = r.read_u32()?;
    let mut entries = Vec::new();
    for kind in (0..8).map(|slot| (layout >> (slot * 4)) & 0xF) {
        if (kind & 1) == 0 {
            break;
        }
        let index = r.read_u32()?;
        let comparison = r.read_u32()? as i16;
        let raw = r.read_array::<8>()?;
        let value = if (kind & 4) == 0 {
            ScalarValue::Int(i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
        } else {
            ScalarValue::Double(f64::from_le_bytes(raw))
        };
        entries.push(PackedVariableEntry {
            index,
            comparison,
            value,
        });
    }
    Ok(ParameterValue::PackedTests {
        flag_mask,
        flag_states,
        entries,
    })
}

fn parse_expression_list(
    payload: &[u8],
    ctx: &ParseContext,
) -> Result<(i16, Vec<ExpressionToken>)> {
    let mut r = ByteReader::new(payload);
    let comparison = r.read_i16()?;
    let mut tokens = Vec::new();

    while r.remaining() >= 6 {
        let start = r.position();
        let object_type = r.read_i16()?;
        let num = r.read_i16()?;

        // End of expression marker: object_type == 0 && num == 0
        if object_type == 0 && num == 0 {
            break;
        }

        let size = usize::from(r.read_u16()?);
        if size < 6 || start + size > r.len() {
            break;
        }
        let next = start + size;

        let mut object_info = 0u16;
        let mut object_info_list = 0i16;

        let data = match (object_type, num) {
            // Integer literal
            (-1, 0) => ExpressionData::Int(r.read_i32().unwrap_or(0)),
            // String literal
            (-1, 3) => ExpressionData::String(r.read_cstr(ctx.unicode).unwrap_or_default()),
            // Double literal (8-byte f64 + 4-byte f32 in Windows Fusion)
            (-1, 23) => ExpressionData::Double(r.read_f64().unwrap_or(0.0)),
            // Global value / string by index (inlined)
            (-1, 24 | 50) => {
                // Skip 4 bytes (global value / string ptr or flags) + u16 index depending on size
                if size >= 12 {
                    let _ = r.skip(4);
                    ExpressionData::VariableIndex(r.read_u16().unwrap_or(0))
                } else {
                    ExpressionData::Short(r.read_i16().unwrap_or(0))
                }
            }
            // Operators (0: +, -, *, /, mod, pow, &, |, ^, (, ), comma, etc.)
            (0, _) => ExpressionData::None,
            // System objects (-7..-1)
            (t, _) if t < 0 => {
                if size == 8 {
                    ExpressionData::Short(r.read_i16().unwrap_or(0))
                } else if size == 10 {
                    ExpressionData::Int(r.read_i32().unwrap_or(0))
                } else {
                    ExpressionData::None
                }
            }
            // Frame objects & extensions (>= 2)
            _ => {
                if r.remaining() >= 4 && r.position() + 4 <= next {
                    object_info = r.read_u16().unwrap_or(0);
                    object_info_list = r.read_i16().unwrap_or(0);
                }
                if r.position() + 2 <= next {
                    if object_type >= 32 && num >= 80 {
                        ExpressionData::ExtensionShort(r.read_i16().unwrap_or(0))
                    } else {
                        ExpressionData::VariableIndex(r.read_u16().unwrap_or(0))
                    }
                } else {
                    ExpressionData::None
                }
            }
        };

        tokens.push(ExpressionToken {
            object_type,
            num,
            object_info,
            object_info_list,
            data,
        });

        r.seek(next)?;
    }

    Ok((comparison, tokens))
}

fn hex_preview(bytes: &[u8], max_bytes: usize) -> String {
    let take = bytes.len().min(max_bytes);
    let mut s = String::with_capacity(take * 2 + 3);
    for &b in &bytes[..take] {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        s.push_str("...");
    }
    s
}
