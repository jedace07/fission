// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::ast::{Frame, FrameEvents, FrameInstance, FrameLayer};
use crate::chunks::{ParseContext, chunk_id, decode_chunk_payload, scan_chunks};
use crate::error::Result;
use crate::parse::events::parse_frame_events;
use crate::reader::ByteReader;

/// Parses a single `Frame` (`0x3333`) payload into a structured `Frame` AST.
pub fn parse_frame(index: usize, frame_data: &[u8], ctx: &ParseContext) -> Result<Frame> {
    let sub_chunks = scan_chunks(frame_data, 0)?;

    let mut handle = index as u16;
    let mut name = format!("Frame {}", index + 1);
    let mut width = 0i32;
    let mut height = 0i32;
    let mut background_color = 0u32;
    let mut flags = 0u32;
    let mut layers = Vec::new();
    let mut instances = Vec::new();
    let mut events = FrameEvents::default();

    for sc in &sub_chunks {
        match sc.id {
            chunk_id::FRAME_HEADER => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx)
                    && payload.len() >= 16
                {
                    let mut r = ByteReader::new(&payload);
                    width = r.read_i32()?;
                    height = r.read_i32()?;
                    background_color = r.read_u32()?;
                    flags = r.read_u32()?;
                }
            }
            chunk_id::FRAME_HANDLE => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx)
                    && payload.len() >= 2
                {
                    handle = ByteReader::new(&payload).read_u16()?;
                }
            }
            chunk_id::FRAME_NAME => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx) {
                    let parsed = ByteReader::new(&payload).read_cstr(ctx.unicode)?;
                    if !parsed.is_empty() {
                        name = parsed;
                    }
                }
            }
            chunk_id::FRAME_LAYERS => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx) {
                    layers = parse_frame_layers(&payload, ctx)?;
                }
            }
            chunk_id::FRAME_INSTANCES => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx) {
                    instances = parse_frame_instances(&payload)?;
                }
            }
            chunk_id::FRAME_EVENTS => {
                if let Ok(payload) = decode_chunk_payload(frame_data, sc, ctx) {
                    events = parse_frame_events(&payload, ctx)?;
                }
            }
            _ => {}
        }
    }

    Ok(Frame {
        index,
        handle,
        name,
        width,
        height,
        background_color,
        flags,
        layers,
        instances,
        events,
    })
}

fn parse_frame_layers(data: &[u8], ctx: &ParseContext) -> Result<Vec<FrameLayer>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = (r.read_u32()? as usize).min(256);
    let mut layers = Vec::with_capacity(count);
    for idx in 0..count {
        if r.remaining() < 20 {
            break;
        }
        let flags = r.read_u32()?;
        let x_coeff = r.read_f32()?;
        let y_coeff = r.read_f32()?;
        let _num_backdrops = r.read_u32()?;
        let _backdrops_offset = r.read_u32()?;
        let name = r.read_cstr(ctx.unicode)?;
        layers.push(FrameLayer {
            index: idx,
            name,
            flags,
            x_coeff,
            y_coeff,
        });
    }
    Ok(layers)
}

fn parse_frame_instances(data: &[u8]) -> Result<Vec<FrameInstance>> {
    if data.len() < 4 {
        return Ok(Vec::new());
    }
    let mut r = ByteReader::new(data);
    let count = r.read_u32()? as usize;
    let mut instances = Vec::with_capacity(count.min(32768));
    for _ in 0..count {
        if r.remaining() < 20 {
            break;
        }
        let handle = r.read_u16()?;
        let object_info = r.read_u16()?;
        let x = r.read_i32()?;
        let y = r.read_i32()?;
        let parent_type = r.read_i16()?;
        let instance_value = r.read_i16()?;
        let layer = r.read_i16()?;
        let parent_handle = r.read_i16()?;
        instances.push(FrameInstance {
            handle,
            object_info,
            x,
            y,
            parent_type,
            instance_value,
            layer,
            parent_handle,
        });
    }
    Ok(instances)
}
