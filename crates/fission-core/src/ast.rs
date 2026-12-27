// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

use serde::Serialize;

/// Player control configuration stored in `AppHeader` (`0x2223`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerControl {
    pub control_type: u16,
    pub keys: [u16; 8],
}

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
    #[serde(skip)]
    pub player_controls: [PlayerControl; 4],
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

impl ExtensionInfo {
    /// File name of the extension module, always ending in `.mfx`.
    #[must_use]
    pub fn module_name(&self) -> String {
        if self.name.to_ascii_lowercase().ends_with(".mfx") {
            self.name.clone()
        } else {
            format!("{}.mfx", self.name)
        }
    }
}

/// Object definition (Active, Backdrop, Counter, String, Extension, etc.).
#[derive(Debug, Clone, Default, Serialize)]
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
    /// Whether the object is shown when its frame starts.
    pub visible_at_start: bool,
    /// What the object looks like, for the types whose appearance is understood.
    pub visual: Option<ObjectVisual>,
    pub common_size: usize,
}

impl ObjectInfo {
    /// Case-insensitive match against this object's name or type name.
    #[must_use]
    pub fn matches_query(&self, needle_lower: &str) -> bool {
        needle_lower.is_empty()
            || self.name.to_lowercase().contains(needle_lower)
            || self.type_name.to_lowercase().contains(needle_lower)
    }

    /// Number of the built-in ink effect, where 0 is none, 1 semi-transparent, and 9 add.
    #[must_use]
    pub const fn ink_effect_number(&self) -> u16 {
        (self.ink_effect & 0x0FFF) as u16
    }

    /// How opaque the object starts out, from 0 to 1.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        const SEMI_TRANSPARENT: u16 = 1;
        let param = self.ink_effect_param;
        match (self.ink_effect_number(), param) {
            // The classic effect counts transparency from 0 to 128.
            (SEMI_TRANSPARENT, 0..=128) => 1.0 - param as f32 / 128.0,
            (_, 0) => 1.0,
            _ => (param >> 24) as f32 / 255.0,
        }
    }
}

/// How an object is drawn. Images are referenced by bank handle.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind")]
pub enum ObjectVisual {
    Backdrop {
        width: u32,
        height: u32,
        image: u16,
    },
    QuickBackdrop {
        width: u32,
        height: u32,
        border_size: u16,
        border_color: u32,
        shape: BackdropShape,
        fill: BackdropFill,
    },
    Active {
        animations: Vec<Animation>,
    },
    Text {
        width: u32,
        height: u32,
        font: u16,
        color: u32,
    },
    Counter {
        width: u32,
        height: u32,
        display: CounterDisplay,
        /// Digits `0`-`9` then `-`, `+`, `.`, `e` for numbers; otherwise animation steps.
        images: Vec<u16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BackdropShape {
    Line,
    Rectangle,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind")]
pub enum BackdropFill {
    None,
    Solid { color: u32 },
    Gradient { from: u32, to: u32, vertical: bool },
    Image { image: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CounterDisplay {
    Hidden,
    Numbers,
    VerticalBar,
    HorizontalBar,
    Animation,
    Text,
}

/// One animation sequence of an Active object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Animation {
    /// Sequence number; see [`animation_name`](crate::format::animation_name).
    pub index: u16,
    pub directions: Vec<AnimationDirection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnimationDirection {
    /// Direction from 0 (right), counting counterclockwise in 32 steps.
    pub direction: u8,
    /// Speed from 0 to 100, where 100 shows one image per tick.
    pub min_speed: u8,
    pub max_speed: u8,
    /// Number of times the sequence plays, or 0 to loop forever.
    pub repeat: u16,
    /// Frame to return to when looping.
    pub back_to: u16,
    /// Image handles.
    pub frames: Vec<u16>,
}

impl ObjectVisual {
    /// The image shown before any event runs.
    #[must_use]
    pub fn first_image(&self) -> Option<u16> {
        match self {
            Self::Backdrop { image, .. }
            | Self::QuickBackdrop {
                fill: BackdropFill::Image { image },
                ..
            } => Some(*image),
            Self::Active { animations } => animations
                .iter()
                .flat_map(|a| &a.directions)
                .find_map(|d| d.frames.first().copied()),
            Self::Counter { images, .. } => images.first().copied(),
            Self::QuickBackdrop { .. } | Self::Text { .. } => None,
        }
    }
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

/// A replacement for a filename stripped from a compiled shader.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum ShaderAlias {
    /// The same bytecode and source were found together under this name.
    Matched(&'static str),
    /// A unique filename based on the shader index.
    Generated(String),
}

/// A pixel shader assembled from the primary (`0x2243`) and DirectX 9 (`0x225A`) shader banks.
#[derive(Debug, Clone, Serialize)]
pub struct ShaderEntry {
    pub index: usize,
    /// File name, or an empty string when the build stripped it.
    pub name: String,
    /// Only populated when the original name is empty.
    pub alias: Option<ShaderAlias>,
    /// HLSL source, when either bank carries it.
    pub source: Option<String>,
    /// Compiled DirectX 11 variants (`DXBC` containers).
    #[serde(skip)]
    pub bytecode: Vec<Vec<u8>>,
    /// What the first compiled variant says about itself.
    pub reflection: Option<DxbcInfo>,
    /// Whether the shader samples the background behind the object.
    pub uses_background: bool,
    pub parameters: Vec<ShaderParam>,
}

impl ShaderEntry {
    /// The filename used by project effects, or none for an empty bank slot.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        match &self.alias {
            Some(ShaderAlias::Matched(name)) => Some(name),
            Some(ShaderAlias::Generated(name)) => Some(name),
            None => (!self.name.is_empty()).then_some(self.name.as_str()),
        }
    }

    #[must_use]
    pub fn label(&self) -> String {
        self.file_name()
            .map_or_else(|| format!("Shader#{}", self.index), str::to_owned)
    }

    /// Safe filename stem for exporting this shader's source or bytecode.
    #[must_use]
    pub fn export_stem(&self) -> String {
        let label = self.label();
        let stem = crate::export::sanitize_file_stem(label.strip_suffix(".fx").unwrap_or(&label));
        if self.alias.is_some() {
            stem
        } else {
            format!("{:03}_{stem}", self.index)
        }
    }
}

/// Metadata read from a compiled `DXBC` container without disassembling it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DxbcInfo {
    /// Shader model such as `ps_4_0`.
    pub shader_model: Option<String>,
    /// Four-character code of every part in the container.
    pub parts: Vec<String>,
    pub instruction_count: Option<u32>,
    /// Textures, samplers, and constant buffers bound by name.
    pub resources: Vec<String>,
    /// Constant buffer variables.
    pub constants: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShaderParam {
    pub name: String,
    pub param_type: u8,
}

/// Parsed Frame (`0x3333`) with layers, instances, qualifiers, and events.
#[derive(Debug, Clone, Default, Serialize)]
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

impl Frame {
    /// Unpacks `background_color` (`0x00BBGGRR`) into `[r, g, b]`.
    #[must_use]
    pub const fn background_rgb(&self) -> [u8; 3] {
        let [r, g, b, _] = self.background_color.to_le_bytes();
        [r, g, b]
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameLayer {
    pub index: usize,
    pub name: String,
    pub flags: u32,
    pub x_coeff: f32,
    pub y_coeff: f32,
}

impl FrameLayer {
    #[must_use]
    pub const fn is_hidden_at_start(&self) -> bool {
        (self.flags & 0x0002_0000) != 0
    }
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

impl FrameEvents {
    /// Replaces every reference to an object, for sheets that number objects their own way.
    pub fn renumber_objects(&mut self, new_handle: impl Fn(u16) -> u16) {
        for event in &mut self.events {
            event.visit_object_refs_mut(|handle| *handle = new_handle(*handle));
        }
    }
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

    /// True when this event runs the child events that follow it.
    #[must_use]
    pub fn has_children(&self) -> bool {
        self.actions
            .iter()
            .any(|a| (a.object_type, a.num) == RUN_CHILD_EVENTS)
    }

    /// True for the marker that closes a run of child events. Its actions belong to the parent and
    /// run after the children.
    #[must_use]
    pub fn ends_children(&self) -> bool {
        self.conditions
            .first()
            .is_some_and(|c| (c.object_type, c.num) == END_CHILD_EVENTS)
    }

    /// Visits every object/qualifier handle referenced by this event's conditions, actions,
    /// parameters, placements, scopes, and expressions.
    pub fn visit_object_refs(&self, mut visit: impl FnMut(u16)) {
        for condition in &self.conditions {
            if condition.object_type >= 0 {
                visit(condition.object_info);
            }
        }
        for action in &self.actions {
            if action.object_type >= 0 {
                visit(action.object_info);
            }
        }
        let conditions = self.conditions.iter().map(|c| &c.parameters);
        let actions = self.actions.iter().map(|a| &a.parameters);
        for parameter in conditions.chain(actions).flatten() {
            match &parameter.value {
                ParameterValue::Object {
                    object_type,
                    object_info,
                    ..
                } if *object_type >= 0 => visit(*object_info),
                ParameterValue::Position(placement) => {
                    if let Some(parent) = placement.relative_to {
                        visit(parent);
                    }
                }
                ParameterValue::Create {
                    object_info,
                    placement,
                }
                | ParameterValue::Shoot {
                    object_info,
                    placement,
                    ..
                } => {
                    visit(*object_info);
                    if let Some(parent) = placement.relative_to {
                        visit(parent);
                    }
                }
                ParameterValue::ObjectScope { object_infos } => {
                    for &handle in object_infos {
                        visit(handle);
                    }
                }
                ParameterValue::Expressions { tokens, .. } => {
                    for token in tokens {
                        if is_object(token.object_type) {
                            visit(token.object_info);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Visits every mutable object/qualifier handle referenced by this event.
    pub fn visit_object_refs_mut(&mut self, mut visit: impl FnMut(&mut u16)) {
        for condition in &mut self.conditions {
            if condition.object_type >= 0 {
                visit(&mut condition.object_info);
            }
        }
        for action in &mut self.actions {
            if action.object_type >= 0 {
                visit(&mut action.object_info);
            }
        }
        let conditions = self.conditions.iter_mut().map(|c| &mut c.parameters);
        let actions = self.actions.iter_mut().map(|a| &mut a.parameters);
        for parameter in conditions.chain(actions).flatten() {
            match &mut parameter.value {
                ParameterValue::Object {
                    object_type,
                    object_info,
                    ..
                } if *object_type >= 0 => visit(object_info),
                ParameterValue::Position(placement) => {
                    if let Some(parent) = &mut placement.relative_to {
                        visit(parent);
                    }
                }
                ParameterValue::Create {
                    object_info,
                    placement,
                }
                | ParameterValue::Shoot {
                    object_info,
                    placement,
                    ..
                } => {
                    visit(object_info);
                    if let Some(parent) = &mut placement.relative_to {
                        visit(parent);
                    }
                }
                ParameterValue::ObjectScope { object_infos } => {
                    for handle in object_infos {
                        visit(handle);
                    }
                }
                ParameterValue::Expressions { tokens, .. } => {
                    for token in tokens {
                        if is_object(token.object_type) {
                            visit(&mut token.object_info);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Distinct non-qualifier object handles mentioned by this event, in appearance order.
    #[must_use]
    pub fn object_handles(&self) -> Vec<u16> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        self.visit_object_refs(|handle| {
            if !is_qualifier(handle) && seen.insert(handle) {
                out.push(handle);
            }
        });
        out
    }
}

/// Bit set on object handles that stand for a qualifier rather than a concrete object.
pub const QUALIFIER_BIT: u16 = 0x8000;

/// True when `handle` identifies a qualifier (`handle & 0x8000 != 0`).
#[must_use]
pub const fn is_qualifier(handle: u16) -> bool {
    (handle & QUALIFIER_BIT) != 0
}

/// True when an ACE with this `object_type` stores an `object_info` / player handle.
#[must_use]
pub const fn has_instance_handle(object_type: i16) -> bool {
    object_type == -7 || object_type >= 0
}

/// `(object_type, num)` of the condition that opens an event group.
pub const GROUP_START: (i16, i16) = (-1, -10);
/// `(object_type, num)` of the condition that closes an event group.
pub const GROUP_END: (i16, i16) = (-1, -11);
/// `(object_type, num)` of the action that runs an event's children.
pub const RUN_CHILD_EVENTS: (i16, i16) = (-1, 43);
/// `(object_type, num)` of the condition that closes a run of child events.
pub const END_CHILD_EVENTS: (i16, i16) = (-1, -42);
/// `(object_type, num)` of the condition that restores the parent's object selection.
pub const INHERIT_SELECTION: (i16, i16) = (-1, -43);
/// `(object_type, num)` of the placeholder action stored on structural events.
pub const NO_OPERATION: (i16, i16) = (-1, 0);

/// Built-in Clickteam Fusion `ObjectType` IDs.
pub mod object_type {
    pub const QUICK_BACKDROP: i16 = 0;
    pub const BACKDROP: i16 = 1;
    pub const ACTIVE: i16 = 2;
    pub const STRING: i16 = 3;
    pub const QUESTION: i16 = 4;
    pub const SCORE: i16 = 5;
    pub const LIVES: i16 = 6;
    pub const COUNTER: i16 = 7;
    pub const RTF: i16 = 8;
    pub const SUB_APPLICATION: i16 = 9;
    pub const FIRST_EXTENSION: i16 = 32;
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

/// Placement shared by position, create, and shoot parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Placement {
    /// `ObjectInfo` handle the coordinates are relative to, or `None` for absolute placement.
    pub relative_to: Option<u16>,
    pub flags: u16,
    pub x: i16,
    pub y: i16,
    pub slope: i16,
    pub angle: i16,
    pub direction: i32,
    pub layer: i16,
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
    String(String),
    Color(u32),
    /// Index of an application-wide Global Value.
    GlobalValue(u16),
    /// Index of an application-wide Global String.
    GlobalString(u16),
    /// Index of an Alterable Value on the owning object.
    AlterableValue(u16),
    /// Index of an Alterable String on the owning object.
    AlterableString(u16),
    /// Fast loop referenced by number because the build stripped its name.
    Loop(u16),
    /// Windows virtual-key code.
    Key(u16),
    /// Bitmask of joystick directions and buttons.
    Joystick(u16),
    /// Target frame, identified by handle.
    Frame(u16),
    /// Animation sequence number.
    Animation(u16),
    /// Bitmask of the 32 object directions.
    Directions(u32),
    /// Built-in ink effect number, or `0x1000 | shader index`.
    Effect(u16),
    Sample {
        handle: u16,
        flags: u16,
        name: String,
    },
    Position(Placement),
    Create {
        object_info: u16,
        placement: Placement,
    },
    Shoot {
        object_info: u16,
        speed: i16,
        placement: Placement,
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
        button: u8,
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
    /// A comment line. Only project files have them, and they store the text separately.
    Comment {
        id: u16,
    },
    Expressions {
        comparison: i16,
        tokens: Vec<ExpressionToken>,
    },
    /// Flag and Alterable Value tests that 2.5+ merges into one condition.
    PackedTests {
        /// Bit `n` set means flag `n` is tested.
        flag_mask: u32,
        /// Required state of each tested flag.
        flag_states: u32,
        entries: Vec<PackedVariableEntry>,
    },
    /// Objects whose selection is passed from a parent event to its child events.
    ObjectScope {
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

/// One Alterable Value comparison inside [`ParameterValue::PackedTests`].
#[derive(Debug, Clone, Serialize)]
pub struct PackedVariableEntry {
    pub index: u32,
    pub comparison: i16,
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

/// Object types that carry Alterable Values, flags, and the shared object ACEs.
#[must_use]
pub const fn is_object(object_type: i16) -> bool {
    object_type >= 2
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
