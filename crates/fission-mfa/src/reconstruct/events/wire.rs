// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Wire-level reader and writer for compiled/project event blocks.

use fission_core::ast::{ScalarValue, has_instance_handle};
use fission_core::chunks::ParseContext;
use fission_core::error::Result;
use fission_core::reader::ByteReader;

use crate::codec::Binary;

#[derive(Debug, Default)]
pub(super) struct RawEvent {
    pub(super) flags: u16,
    pub(super) conditions: Vec<Ace>,
    pub(super) actions: Vec<Ace>,
}

/// An action or condition.
#[derive(Debug, Clone, Default)]
pub(super) struct Ace {
    pub(super) object_type: i16,
    pub(super) num: i16,
    pub(super) object: u16,
    /// Set on conditions that are evaluated even when nothing triggers the event.
    pub(super) always: bool,
    pub(super) negated: bool,
    pub(super) parameters: Vec<Parameter>,
    /// Operands that recent compilers store without parameter headers.
    pub(super) inline: Vec<u8>,
    /// Whether the number among those operands is a floating-point one.
    pub(super) inline_double: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Parameter {
    pub(super) code: i16,
    pub(super) data: Vec<u8>,
}

impl Ace {
    pub(super) const fn id(&self) -> (i16, i16) {
        (self.object_type, self.num)
    }

    /// Reads the index of a variable and a number from the inline operands.
    pub(super) fn inline_operands(&self, offset: usize) -> Option<(u32, ScalarValue)> {
        let mut r = ByteReader::new(self.inline.get(offset..)?);
        let index = r.read_u32().ok()?;
        let value = if self.inline_double {
            ScalarValue::Double(r.read_f64().ok()?)
        } else {
            ScalarValue::Int(r.read_i32().ok()?)
        };
        Some((index, value))
    }

    /// Another test or change of the same object.
    pub(super) fn sibling(&self, num: i16, parameters: Vec<Parameter>) -> Self {
        Self {
            object_type: self.object_type,
            num,
            object: self.object,
            always: true,
            parameters,
            ..Self::default()
        }
    }
}

/// The limit of objects in a frame, and the stored blocks of events.
pub(super) fn event_blocks(payload: &[u8]) -> Result<(u16, Vec<&[u8]>)> {
    /// Used by frames that have no events.
    const DEFAULT_MAX_OBJECTS: u16 = 1000;
    let mut r = ByteReader::new(payload);
    if !(payload.starts_with(b"ER>>") || payload.starts_with(b"KR>>")) {
        return Ok((DEFAULT_MAX_OBJECTS, Vec::new()));
    }
    r.skip(4)?;
    let max_objects = r.read_u16()?;
    r.skip(38)?;
    let qualifiers = usize::from(r.read_u16()?);
    r.skip(qualifiers * 4)?;
    let mut blocks = Vec::new();
    while r.remaining() >= 8 {
        match &r.read_array::<4>()? {
            b"ERev" => {
                let size = r.read_u32()? as usize;
                blocks.push(r.read_bytes(size)?);
            }
            b"ERes" | b"ERop" => r.skip(4)?,
            _ => break,
        }
    }
    Ok((max_objects, blocks))
}

/// Reads the size that starts events, actions, conditions, and parameters, and returns the rest.
fn read_sized<'a>(r: &mut ByteReader<'a>) -> Result<ByteReader<'a>> {
    let size = usize::from(r.read_i16()?.unsigned_abs());
    Ok(ByteReader::new(r.read_bytes(size.saturating_sub(2))?))
}

pub(super) fn read_event(r: &mut ByteReader<'_>, ctx: &ParseContext) -> Result<RawEvent> {
    let mut r = read_sized(r)?;
    let conditions = r.read_u8()?;
    let actions = r.read_u8()?;
    let flags = r.read_u16()?;
    // Line heights and nesting depths, which are computed instead.
    r.skip(match ctx.product_build {
        296.. => 2,
        284..296 => 10,
        _ => 8,
    })?;
    Ok(RawEvent {
        flags,
        conditions: (0..conditions)
            .map(|_| read_ace(&mut r, ctx, true))
            .collect::<Result<_>>()?,
        actions: (0..actions)
            .map(|_| read_ace(&mut r, ctx, false))
            .collect::<Result<_>>()?,
    })
}

pub(super) fn read_ace(r: &mut ByteReader<'_>, ctx: &ParseContext, condition: bool) -> Result<Ace> {
    let mut r = read_sized(r)?;
    let mut ace = Ace {
        object_type: r.read_i16()?,
        num: r.read_i16()?,
        ..Ace::default()
    };
    let parameters;
    if ctx.is_build_296_plus() {
        if has_instance_handle(ace.object_type) {
            ace.object = r.read_u16()?;
        }
        let flags = r.read_u8()?;
        parameters = r.read_u8()?;
        ace.always = flags & 0x01 != 0;
        ace.negated = flags & 0x80 != 0;
        ace.inline_double = flags & 0x08 != 0;
    } else {
        ace.object = r.read_u16()?;
        r.skip(2)?;
        ace.always = r.read_u8()? & 0x20 != 0;
        ace.negated = r.read_u8()? & 0x01 != 0;
        parameters = r.read_u8()?;
        r.skip(if condition { 3 } else { 1 })?;
    }
    for _ in 0..parameters {
        let mut parameter = read_sized(&mut r)?;
        ace.parameters.push(Parameter {
            code: parameter.read_i16()?,
            data: parameter.remaining_slice().to_vec(),
        });
    }
    if parameters == 0 {
        ace.inline = r.remaining_slice().to_vec();
    }
    Ok(ace)
}

/// Bytes of parameters whose stored size does not depend on their content. Compilers cut off what
/// is unused, but projects contain the whole record.
const fn full_size(code: i16) -> usize {
    match code {
        1 | 39 => 8,
        2 | 13 | 19 | 24 | 48 | 72 => 10,
        3 | 12 | 14 | 17 | 26 | 44 | 60 | 67 | 70 => 4,
        6 | 7 | 35 | 36 => 134,
        9 => 32,
        10 | 18 => 34,
        16 => 24,
        25 | 29 | 31 | 32 | 43 | 49 | 50 | 58 | 61 => 6,
        38 => 202,
        57 => 68,
        _ => 0,
    }
}

/// Sizes are signed 16-bit numbers, negative for events.
const MAX_SIZE: usize = 0x7FFF;

/// Appends an event, or returns false if it is too big for the format.
pub(super) fn write_event(
    event: &RawEvent,
    is_group: bool,
    depth: i16,
    index: u16,
    out: &mut Vec<u8>,
) -> bool {
    /// Line height of a group in the event editor.
    const GROUP_HEIGHT: i16 = 32;
    let (Ok(conditions), Ok(actions)) = (
        u8::try_from(event.conditions.len()),
        u8::try_from(event.actions.len()),
    ) else {
        return false;
    };
    // Only events that would be too big keep the compiler's shorter records.
    for pad in [true, false] {
        let mut body = vec![conditions, actions];
        event.flags.write(&mut body);
        [if is_group { GROUP_HEIGHT } else { 0 }, depth].write(&mut body);
        [index.wrapping_add(1), index].write(&mut body);
        let mut fits = true;
        for condition in &event.conditions {
            if !write_ace(condition, true, pad, &mut body) {
                fits = false;
                break;
            }
        }
        if fits {
            for action in &event.actions {
                if !write_ace(action, false, pad, &mut body) {
                    fits = false;
                    break;
                }
            }
        }
        let size = body.len() + 2;
        if fits && size <= MAX_SIZE {
            (-(size as i16)).write(out);
            out.extend_from_slice(&body);
            return true;
        }
    }
    false
}

fn write_ace(ace: &Ace, condition: bool, pad: bool, out: &mut Vec<u8>) -> bool {
    let Ok(param_count) = u8::try_from(ace.parameters.len()) else {
        return false;
    };
    let mut body = Vec::new();
    [ace.object_type, ace.num].write(&mut body);
    ace.object.write(&mut body);
    0i16.write(&mut body);
    let (always, negated) = if condition {
        (ace.always, ace.negated)
    } else {
        (false, false)
    };
    let flags = [u8::from(always) * 0x20, u8::from(negated)];
    body.extend_from_slice(&flags);
    body.extend_from_slice(&[param_count, 0]);
    if condition {
        0i16.write(&mut body);
    }
    for parameter in &ace.parameters {
        let size = parameter
            .data
            .len()
            .max(if pad { full_size(parameter.code) } else { 0 });
        let Some(record_size) = size.checked_add(4).and_then(|n| i16::try_from(n).ok()) else {
            return false;
        };
        record_size.write(&mut body);
        parameter.code.write(&mut body);
        let start = body.len();
        body.extend_from_slice(&parameter.data);
        body.resize(start + size, 0);
    }
    let Some(ace_size) = body
        .len()
        .checked_add(2)
        .and_then(|n| i16::try_from(n).ok())
    else {
        return false;
    };
    ace_size.write(out);
    out.extend_from_slice(&body);
    true
}

pub(super) fn wide_at(data: &[u8], offset: usize) -> String {
    let (units, _) = data.get(offset..).unwrap_or_default().as_chunks::<2>();
    let units: Vec<u16> = units
        .iter()
        .map(|&u| u16::from_le_bytes(u))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

pub(super) fn le16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

pub(super) fn le32(data: &[u8], offset: usize) -> u32 {
    u32::from(le16(data, offset)) | u32::from(le16(data, offset + 2)) << 16
}

pub(super) fn put16(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}
