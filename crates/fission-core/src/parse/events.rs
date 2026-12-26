use crate::ast::{
    Action, Condition, Event, ExpressionData, ExpressionToken, FrameEvents, PackedVariableEntry,
    Parameter, ParameterValue, Qualifier, ScalarValue,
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
                let block_end = (r.position() + block_size).min(r.len());
                while r.position() + 6 <= block_end {
                    let ev_index = fe.events.len();
                    match parse_event(&mut r, ev_index, block_end, ctx, &mut fe.qualifiers) {
                        Ok(Some(ev)) => fe.events.push(ev),
                        Ok(None) | Err(_) => break,
                    }
                }
                let _ = r.seek(block_end);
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
        // Zone (x1, y1, x2, y2)
        4 => {
            if let (Ok(x1), Ok(y1), Ok(x2), Ok(y2)) =
                (r.read_i16(), r.read_i16(), r.read_i16(), r.read_i16())
            {
                return ParameterValue::Zone { x1, y1, x2, y2 };
            }
        }
        // Create object (object + position)
        9 => {
            if payload.len() >= 18 {
                let _pos_parent = r.read_u16().unwrap_or(0);
                let _pos_flags = r.read_u16().unwrap_or(0);
                let x = r.read_i16().unwrap_or(0);
                let y = r.read_i16().unwrap_or(0);
                let _ = r.skip(8);
                let layer = r.read_i16().unwrap_or(0);
                let object_info = r.read_u16().unwrap_or(0);
                let object_info_list = r.read_i16().unwrap_or(0);
                return ParameterValue::Create {
                    object_info,
                    object_info_list,
                    x,
                    y,
                    layer,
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
            if payload.len() >= 18 {
                let object_info_parent = r.read_u16().unwrap_or(0);
                let flags = r.read_u16().unwrap_or(0);
                let x = r.read_i16().unwrap_or(0);
                let y = r.read_i16().unwrap_or(0);
                let slope = r.read_i16().unwrap_or(0);
                let angle = r.read_i16().unwrap_or(0);
                let direction = r.read_i32().unwrap_or(0);
                let type_parent = r.read_i16().unwrap_or(0);
                let object_info_list = r.read_i16().unwrap_or(0);
                let layer = r.read_i16().unwrap_or(0);
                return ParameterValue::Position {
                    object_info_parent,
                    flags,
                    x,
                    y,
                    slope,
                    angle,
                    direction,
                    type_parent,
                    object_info_list,
                    layer,
                };
            }
        }
        // Shoot
        18 => {
            if payload.len() >= 24 {
                let _ = r.skip(18);
                let object_info = r.read_u16().unwrap_or(0);
                let object_info_list = r.read_i16().unwrap_or(0);
                let _ = r.skip(4);
                let speed = r.read_i16().unwrap_or(0);
                return ParameterValue::Shoot {
                    object_info,
                    object_info_list,
                    speed,
                };
            }
        }
        // Create (alternate layout)
        21 => {
            if let (Ok(oi), Ok(oi_list)) = (r.read_u16(), r.read_i16()) {
                return ParameterValue::Create {
                    object_info: oi,
                    object_info_list: oi_list,
                    x: 0,
                    y: 0,
                    layer: 0,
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
        // Event Group header
        38 => {
            if let (Ok(id), Ok(flags)) = (r.read_u16(), r.read_u16()) {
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
        40 | 41 | 42 | 63 | 64 => {
            if let Ok(s) = r.read_cstr(ctx.unicode) {
                return ParameterValue::String(s);
            }
        }
        // Mouse click
        44 => {
            if let (Ok(button), Ok(dbl)) = (r.read_i8(), r.read_u8()) {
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
        // Packed variable comparisons (Fusion 2.5+)
        68 => {
            if let Ok(entries) = parse_packed_variables(payload) {
                return ParameterValue::Variables { entries };
            }
        }
        // Child event object scope list
        70 => {
            if let Ok(count) = r.read_u32() {
                let mut ois = Vec::with_capacity((count as usize).min(1024));
                for _ in 0..count {
                    if let Ok(oi) = r.read_u16() {
                        ois.push(oi);
                    }
                }
                return ParameterValue::ChildEvent { object_infos: ois };
            }
        }
        // Common 32-bit int parameters (global/alterable value index, flags, border, etc.)
        5 | 25 | 29 | 34 | 48 | 49 | 56 | 67 => {
            if let Ok(v) = r.read_i32() {
                return ParameterValue::Int(v);
            }
        }
        // Common 16-bit short parameters (direction, key, layer, animation, frame, alterable idx)
        3 | 10 | 11 | 12 | 14 | 17 | 19 | 20 | 26 | 31 | 32 | 33 | 37 | 43 | 47 | 50 | 51 | 57
        | 58 | 60 | 61 => {
            if payload.len() == 4
                && let (Ok(a), Ok(b)) = (r.read_i16(), r.read_i16())
            {
                return ParameterValue::DoubleShort(a, b);
            }
            if let Ok(v) = r.read_i16() {
                return ParameterValue::Short(v);
            }
        }
        _ => {}
    }

    ParameterValue::Raw {
        len: payload.len(),
        hex_preview: hex_preview(payload, 24),
    }
}

fn parse_packed_variables(payload: &[u8]) -> Result<Vec<PackedVariableEntry>> {
    let mut r = ByteReader::new(payload);
    let _flags = r.read_u32()?;
    let mut entries = Vec::new();
    while r.remaining() >= 8 {
        let index = r.read_i32()?;
        let op = r.read_u8()?;
        let is_global = (op & 0x80) != 0;
        let is_double = (op & 0x40) != 0;
        let comparison = op & 0x3F;
        let value = if is_double && r.remaining() >= 8 {
            ScalarValue::Double(r.read_f64()?)
        } else if r.remaining() >= 4 {
            ScalarValue::Int(r.read_i32()?)
        } else {
            break;
        };
        entries.push(PackedVariableEntry {
            index,
            comparison,
            is_global,
            value,
        });
    }
    Ok(entries)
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
                    if object_type >= 32 {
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
