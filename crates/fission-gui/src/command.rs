// SPDX-FileCopyrightText: 2026 Jed Ace
//
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the user can ask for, and the keyboard shortcuts that ask for it.

use std::path::PathBuf;

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

use crate::icons::{self, Icon};
use crate::place::{Place, Section};

/// Requests handled by the application, whichever view is open.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    ChooseFile,
    Open(PathBuf),
    /// Navigates somewhere, remembering the current place.
    Go(Place),
    Section(Section),
    Back,
    Forward,
    Export(Export),
    Copy {
        text: String,
        what: &'static str,
    },
    PlaySound(usize),
    TogglePlayback,
    SaveProject,
    CloseProject,
    ToggleSidebar,
    ToggleShortcuts,
    Quit,
}

/// Something that can be saved to a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Image(usize),
    Sound(usize),
    Events(usize),
    Shader(usize),
    Chunk(usize),
    AnimationGif {
        object: u16,
        sequence: usize,
        direction: usize,
    },
    AnimationSheet {
        object: u16,
        sequence: usize,
        direction: usize,
    },
    AnimationFrames {
        object: u16,
        sequence: usize,
        direction: usize,
    },
    ObjectAnimations {
        object: u16,
    },
    AllImages,
    AllAnimations,
    AllSounds,
    AllShaders,
    AllAssets,
}

/// Requests that mean something only to the open view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewCommand {
    Filter,
    Next,
    Previous,
    SwitchTab,
    Export,
    Copy,
    TogglePlay,
    StepBack,
    StepForward,
    Fit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    ToggleHidden,
    Deselect,
}

/// View commands from this pass's keyboard shortcuts, consumed by the open view.
#[derive(Debug, Default)]
pub struct ViewInput(Vec<ViewCommand>);

impl ViewInput {
    pub fn take(&mut self, command: ViewCommand) -> bool {
        let found = self.0.iter().position(|c| *c == command);
        found.map(|i| self.0.remove(i)).is_some()
    }
}

/// Where an [`Action`] is routed and when its shortcut is available.
#[derive(Debug, Clone, PartialEq)]
enum ActionTarget {
    /// Always available, even while typing.
    Global(Command),
    /// Only available while no text field or menu has the keyboard.
    View(ViewCommand),
}

pub struct Action {
    pub label: &'static str,
    target: ActionTarget,
    shortcuts: &'static [KeyboardShortcut],
}

impl Action {
    const fn global(
        label: &'static str,
        command: Command,
        shortcuts: &'static [KeyboardShortcut],
    ) -> Self {
        Self {
            label,
            target: ActionTarget::Global(command),
            shortcuts,
        }
    }

    const fn view(
        label: &'static str,
        command: ViewCommand,
        shortcuts: &'static [KeyboardShortcut],
    ) -> Self {
        Self {
            label,
            target: ActionTarget::View(command),
            shortcuts,
        }
    }

    pub fn shortcut_text(&self, ctx: &egui::Context) -> String {
        /// Punctuation reads better as the symbol on the key, and arrows as words.
        fn on_keycap(key: Key) -> &'static str {
            match key {
                Key::Comma | Key::Period | Key::Equals | Key::Plus => key.symbol_or_name(),
                _ => key.name(),
            }
        }
        self.shortcuts
            .iter()
            .map(|shortcut| {
                let text = ctx.format_shortcut(shortcut);
                let name = shortcut.logical_key.name();
                match text.strip_suffix(name) {
                    Some(modifiers) => format!("{modifiers}{}", on_keycap(shortcut.logical_key)),
                    None => text,
                }
            })
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn consume(&self, ctx: &egui::Context) -> bool {
        ctx.input_mut(|i| self.shortcuts.iter().any(|key| i.consume_shortcut(key)))
    }

    /// An icon button that queues a global command, with the shortcut in its tooltip.
    pub fn button(&self, ui: &mut egui::Ui, icon: Icon, commands: &mut Vec<Command>) {
        let tooltip = self.tooltip(ui.ctx());
        if icons::button(ui, icon, &tooltip, false).clicked()
            && let ActionTarget::Global(command) = &self.target
        {
            commands.push(command.clone());
        }
    }

    pub fn tooltip(&self, ctx: &egui::Context) -> String {
        format!("{} · {}", self.label, self.shortcut_text(ctx))
    }
}

const fn key(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::NONE, key)
}

const fn ctrl(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}

const fn alt(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::ALT, key)
}

const fn ctrl_shift(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(
        Modifiers {
            shift: true,
            ..Modifiers::COMMAND
        },
        key,
    )
}

pub const SAVE_PROJECT: Action = Action::global(
    "Save as project",
    Command::SaveProject,
    &[ctrl_shift(Key::S)],
);
pub const OPEN: Action = Action::global("Open file", Command::ChooseFile, &[ctrl(Key::O)]);
pub const CLOSE_PROJECT: Action =
    Action::global("Close file", Command::CloseProject, &[ctrl(Key::W)]);
pub const TOGGLE_SIDEBAR: Action = Action::global(
    "Toggle sidebar",
    Command::ToggleSidebar,
    &[ctrl(Key::Backslash)],
);
pub const BACK: Action = Action::global("Back", Command::Back, &[alt(Key::ArrowLeft)]);
pub const FORWARD: Action = Action::global("Forward", Command::Forward, &[alt(Key::ArrowRight)]);
pub const SHORTCUTS: Action = Action::global(
    "Keyboard shortcuts",
    Command::ToggleShortcuts,
    &[key(Key::F1)],
);
pub const PLAYBACK: Action = Action::global(
    "Play or pause sound",
    Command::TogglePlayback,
    &[ctrl(Key::P)],
);
const QUIT: Action = Action::global("Quit", Command::Quit, &[ctrl(Key::Q)]);

const FILTER: Action = Action::view("Filter the open view", ViewCommand::Filter, &[ctrl(Key::F)]);
const PREVIOUS: Action = Action::view("Previous item", ViewCommand::Previous, &[key(Key::ArrowUp)]);
const NEXT: Action = Action::view("Next item", ViewCommand::Next, &[key(Key::ArrowDown)]);
pub const SWITCH_TAB: Action = Action::view(
    "Switch between layout and events",
    ViewCommand::SwitchTab,
    &[ctrl(Key::E)],
);
pub const EXPORT: Action = Action::view("Save selection", ViewCommand::Export, &[ctrl(Key::S)]);
pub const COPY: Action = Action::view(
    "Copy selection as text",
    ViewCommand::Copy,
    &[ctrl_shift(Key::C)],
);
pub const PLAY: Action = Action::view(
    "Play or pause selection",
    ViewCommand::TogglePlay,
    &[key(Key::Space)],
);
pub const STEP_BACK: Action = Action::view(
    "Previous image",
    ViewCommand::StepBack,
    &[key(Key::ArrowLeft), key(Key::Comma)],
);
pub const STEP_FORWARD: Action = Action::view(
    "Next image",
    ViewCommand::StepForward,
    &[key(Key::ArrowRight), key(Key::Period)],
);
pub const FIT: Action = Action::view(
    "Fit to window",
    ViewCommand::Fit,
    &[key(Key::F), key(Key::Num0)],
);
pub const ACTUAL_SIZE: Action =
    Action::view("Actual size", ViewCommand::ActualSize, &[key(Key::Num1)]);
pub const ZOOM_IN: Action = Action::view(
    "Zoom in",
    ViewCommand::ZoomIn,
    &[key(Key::Equals), key(Key::Plus)],
);
pub const ZOOM_OUT: Action = Action::view("Zoom out", ViewCommand::ZoomOut, &[key(Key::Minus)]);
pub const TOGGLE_HIDDEN: Action = Action::view(
    "Show hidden objects",
    ViewCommand::ToggleHidden,
    &[key(Key::H)],
);
const DESELECT: Action = Action::view(
    "Clear selection",
    ViewCommand::Deselect,
    &[key(Key::Escape)],
);

/// Shortcuts in the order the help window lists them.
pub const GROUPS: [(&str, &[Action]); 4] = [
    (
        "Application",
        &[
            OPEN,
            CLOSE_PROJECT,
            SAVE_PROJECT,
            TOGGLE_SIDEBAR,
            BACK,
            FORWARD,
            PLAYBACK,
            SHORTCUTS,
            QUIT,
        ],
    ),
    (
        "Selection",
        &[FILTER, PREVIOUS, NEXT, DESELECT, EXPORT, COPY],
    ),
    ("Animation", &[PLAY, STEP_BACK, STEP_FORWARD]),
    (
        "Canvas",
        &[
            SWITCH_TAB,
            FIT,
            ACTUAL_SIZE,
            ZOOM_IN,
            ZOOM_OUT,
            TOGGLE_HIDDEN,
        ],
    ),
];

/// Turns this pass's key presses into global and view commands.
pub fn read_keyboard(ctx: &egui::Context, modal_open: bool) -> (Vec<Command>, ViewInput) {
    let mut commands = Vec::new();
    let mut view = Vec::new();
    let typing = ctx.text_edit_focused() || egui::Popup::is_any_open(ctx);

    for action in GROUPS.iter().flat_map(|(_, actions)| *actions) {
        match &action.target {
            ActionTarget::Global(command) => {
                let available = !modal_open || *command == Command::ToggleShortcuts;
                if available && action.consume(ctx) {
                    commands.push(command.clone());
                }
            }
            ActionTarget::View(command) => {
                let available = !modal_open && (!typing || *command == ViewCommand::Filter);
                if available && action.consume(ctx) {
                    view.push(*command);
                }
            }
        }
    }
    if !modal_open {
        for section in Section::ALL {
            if ctx.input_mut(|i| i.consume_shortcut(&ctrl(section.key()))) {
                commands.push(Command::Section(section));
            }
        }
    }
    (commands, ViewInput(view))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{GROUPS, ViewCommand, ViewInput};

    #[test]
    fn view_commands_are_consumed_once() {
        let mut input = ViewInput(vec![ViewCommand::Fit, ViewCommand::Next]);
        assert!(input.take(ViewCommand::Fit));
        assert!(!input.take(ViewCommand::Fit));
        assert!(input.take(ViewCommand::Next));
        assert!(!input.take(ViewCommand::Next));
    }

    #[test]
    fn shortcuts_are_unique() {
        let mut seen = HashSet::new();
        for action in GROUPS.iter().flat_map(|(_, actions)| *actions) {
            for shortcut in action.shortcuts {
                assert!(
                    seen.insert(format!("{shortcut:?}")),
                    "{} reuses {shortcut:?}",
                    action.label
                );
            }
        }
    }
}
