use serde::Serialize;

/// Parsed application-level header (`0x2223`).
#[derive(Debug, Clone, Serialize)]
pub struct AppHeader {
    pub flags: u16,
    pub new_flags: u16,
    pub graphic_mode: u16,
    pub other_flags: u16,
    pub window_width: u16,
    pub window_height: u16,
    pub initial_score: i32,
    pub initial_lives: i32,
    pub border_color: u32,
    pub frame_count: i32,
    pub frame_rate: i32,
    pub d3d_version: u8,
}

/// A single initial Global Value entry (`0x2232`).
#[derive(Debug, Clone, Serialize)]
pub struct GlobalValue {
    pub index: usize,
    pub name: Option<String>,
    pub value: ScalarValue,
}

/// A single initial Global String entry (`0x2233`).
#[derive(Debug, Clone, Serialize)]
pub struct GlobalString {
    pub index: usize,
    pub name: Option<String>,
    pub value: String,
}

/// Numeric scalar value (integer or double-precision float).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value")]
pub enum ScalarValue {
    Int(i32),
    Double(f64),
}

/// An extension referenced by the application (`0x2234`).
#[derive(Debug, Clone, Serialize)]
pub struct ExtensionInfo {
    pub handle: i16,
    /// Clickteam `ObjectType` ID assigned to this extension (`32 + handle`).
    pub object_type: i16,
    pub magic_number: i32,
    pub version_ls: u32,
    pub version_ms: u32,
    pub name: String,
    pub sub_type: String,
}

/// Object definition (Active, Backdrop, Counter, String, Extension, etc.).
#[derive(Debug, Clone, Serialize)]
pub struct ObjectInfo {
    pub handle: u16,
    pub object_type: i16,
    pub type_name: String,
    pub name: String,
    pub flags: u16,
    pub ink_effect: u32,
    pub ink_effect_param: u32,
    pub qualifiers: Vec<u16>,
    pub alterable_values: Vec<AlterableValue>,
    pub alterable_strings: Vec<AlterableString>,
    pub initial_flags: u32,
    pub initial_paragraphs: Vec<String>,
    pub counter_initial: Option<i32>,
    pub shader_index: Option<i32>,
    pub common_size: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlterableValue {
    pub index: usize,
    pub name: Option<String>,
    pub initial: ScalarValue,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlterableString {
    pub index: usize,
    pub name: Option<String>,
    pub initial: String,
}

/// An embedded binary file (`0x2238`).
#[derive(Debug, Clone, Serialize)]
pub struct BinaryFileEntry {
    pub name: String,
    pub data_size: usize,
}

/// A compiled shader in `ShaderBank` (`0x2243` / `0x225A`).
#[derive(Debug, Clone, Serialize)]
pub struct ShaderEntry {
    pub index: usize,
    pub name: String,
    pub code: String,
    pub parameters: Vec<ShaderParam>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShaderParam {
    pub name: String,
    pub param_type: u8,
}

/// Parsed Frame (`0x3333`) with layers, instances, qualifiers, and events.
#[derive(Debug, Clone, Serialize)]
pub struct Frame {
    pub index: usize,
    pub handle: u16,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub background_color: u32,
    pub flags: u32,
    pub layers: Vec<FrameLayer>,
    pub instances: Vec<FrameInstance>,
    pub events: FrameEvents,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameLayer {
    pub index: usize,
    pub name: String,
    pub flags: u32,
    pub x_coeff: f32,
    pub y_coeff: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameInstance {
    pub handle: u16,
    pub object_info: u16,
    pub x: i32,
    pub y: i32,
    pub parent_type: i16,
    pub instance_value: i16,
    pub layer: i16,
    pub parent_handle: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Qualifier {
    pub object_info: u16,
    pub object_type: i16,
}

/// Parsed `FrameEvents` (`0x333D`) block.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FrameEvents {
    pub max_objects: u16,
    pub max_object_infos: u16,
    pub number_of_players: u16,
    pub option_flags: u32,
    pub qualifiers: Vec<Qualifier>,
    pub events: Vec<Event>,
}

/// A single event line (`Conditions -> Actions`) in a frame's Event Sheet.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub index: usize,
    pub flags: u16,
    pub restricted: i32,
    pub restrict_cpt: i32,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
}

impl Event {
    #[must_use]
    pub const fn is_child(&self) -> bool {
        (self.flags & 0x8000) != 0
    }

    #[must_use]
    pub const fn has_children(&self) -> bool {
        (self.flags & 0x0040) != 0
    }

    #[must_use]
    pub const fn is_inactive(&self) -> bool {
        (self.flags & 0x4000) != 0
    }

    #[must_use]
    pub const fn is_once(&self) -> bool {
        (self.flags & 0x0001) != 0
    }
}

/// A condition inside an `Event`.
#[derive(Debug, Clone, Serialize)]
pub struct Condition {
    pub object_type: i16,
    pub num: i16,
    pub object_info: u16,
    pub object_info_list: i16,
    pub event_flags: u8,
    pub other_flags: u8,
    pub def_type: u8,
    pub negated: bool,
    pub parameters: Vec<Parameter>,
}

/// An action inside an `Event`.
#[derive(Debug, Clone, Serialize)]
pub struct Action {
    pub object_type: i16,
    pub num: i16,
    pub object_info: u16,
    pub object_info_list: i16,
    pub event_flags: u8,
    pub other_flags: u8,
    pub def_type: u8,
    pub parameters: Vec<Parameter>,
}

/// A typed parameter attached to a `Condition` or `Action`.
#[derive(Debug, Clone, Serialize)]
pub struct Parameter {
    pub code: i16,
    pub value: ParameterValue,
}

/// Decoded parameter payload.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "value")]
pub enum ParameterValue {
    Object {
        object_info_list: i16,
        object_info: u16,
        object_type: i16,
    },
    Time {
        timer: i32,
        loops: i32,
        comparison: i16,
    },
    Short(i16),
    Int(i32),
    DoubleShort(i16, i16),
    String(String),
    Color(u32),
    Sample {
        handle: u16,
        flags: u16,
        name: String,
    },
    Position {
        object_info_parent: u16,
        flags: u16,
        x: i16,
        y: i16,
        slope: i16,
        angle: i16,
        direction: i32,
        type_parent: i16,
        object_info_list: i16,
        layer: i16,
    },
    Create {
        object_info: u16,
        object_info_list: i16,
        x: i16,
        y: i16,
        layer: i16,
    },
    Shoot {
        object_info: u16,
        object_info_list: i16,
        speed: i16,
    },
    Zone {
        x1: i16,
        y1: i16,
        x2: i16,
        y2: i16,
    },
    Every {
        delay: i32,
        compteur: i32,
    },
    Click {
        button: i8,
        double_click: bool,
    },
    Group {
        id: u16,
        flags: u16,
        name: String,
    },
    GroupPointer {
        pointer: i32,
        id: u16,
    },
    Expressions {
        comparison: i16,
        tokens: Vec<ExpressionToken>,
    },
    Variables {
        entries: Vec<PackedVariableEntry>,
    },
    ChildEvent {
        object_infos: Vec<u16>,
    },
    Extension {
        size: u16,
        ext_type: u16,
        ext_code: u16,
        raw_len: usize,
    },
    Raw {
        len: usize,
        hex_preview: String,
    },
}

/// Entry inside a Fusion 2.5+ packed variable comparison (`code == 68`).
#[derive(Debug, Clone, Serialize)]
pub struct PackedVariableEntry {
    pub index: i32,
    pub comparison: u8,
    pub is_global: bool,
    pub value: ScalarValue,
}

/// A single token inside a Clickteam `ParameterExpressions` stream.
#[derive(Debug, Clone, Serialize)]
pub struct ExpressionToken {
    pub object_type: i16,
    pub num: i16,
    pub object_info: u16,
    pub object_info_list: i16,
    pub data: ExpressionData,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "value")]
pub enum ExpressionData {
    None,
    Int(i32),
    Double(f64),
    String(String),
    Short(i16),
    VariableIndex(u16),
    ExtensionShort(i16),
}

/// Returns the human-readable built-in name for a Clickteam `ObjectType` ID.
#[must_use]
pub fn builtin_object_type_name(object_type: i16) -> &'static str {
    match object_type {
        -7 => "Player",
        -6 => "Keyboard/Mouse",
        -5 => "Create",
        -4 => "Timer",
        -3 => "Storyboard",
        -2 => "Sound",
        -1 => "Special",
        0 => "QuickBackdrop",
        1 => "Backdrop",
        2 => "Active",
        3 => "String",
        4 => "Question",
        5 => "Score",
        6 => "Lives",
        7 => "Counter",
        8 => "RTF",
        9 => "SubApplication",
        n if n >= 32 => "Extension",
        _ => "Unknown",
    }
}
