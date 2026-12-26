use gpui::{
    Action, App, ClipboardItem, Context, Div, InteractiveElement, OperatingSystem, Pixels,
    Stateful, Window, actions,
};

use super::{
    Edit, Reveal, TextInput, TextInputEvent,
    layout::{
        Leap::{self, Page, Paragraph, Row},
        Place,
    },
    words,
};
use crate::keys;

pub(crate) const CONTEXT: &str = "AirshipTextInput";
pub(super) const MULTI_LINE: &str = "multi_line";
const MULTI_LINE_CONTEXT: &str = "AirshipTextInput && mode == multi_line";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// To the end of the word, not to the start of the next one.
    WordEnd,
    Up(Leap),
    Down(Leap),
    RowStart,
    RowEnd,
    Start,
    End,
}

impl Motion {
    /// What a key for this motion does in a field whose text runs from right to left.
    fn in_text_from_right_to_left(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::WordLeft if cfg!(windows) => Self::WordRight,
            Self::WordLeft => Self::WordEnd,
            Self::WordRight | Self::WordEnd => Self::WordLeft,
            motion => motion,
        }
    }
}

/// Moves the cursor, or the end of the selection.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = airship_ui, no_json)]
struct Move {
    motion: Motion,
    select: bool,
}

/// Deletes the selection or, without one, up to where the motion leads.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = airship_ui, no_json)]
struct Erase(Motion);

actions!(
    airship_ui,
    [
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        InsertNewline,
        Submit,
        ShowCharacterPalette
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    use Motion::*;

    let platform = cx.platform_info();
    let mac = platform.is_mac();
    let next_word = if platform.os == OperatingSystem::Windows {
        WordRight
    } else {
        WordEnd
    };
    let word = if mac { "alt" } else { "ctrl" };
    let word_left = format!("{word}-left");
    let word_right = format!("{word}-right");
    bind_motions(
        CONTEXT,
        &[
            ("left", Left),
            ("right", Right),
            (&word_left, WordLeft),
            (&word_right, next_word),
            ("home", RowStart),
            ("end", RowEnd),
            ("up", Up(Row)),
            ("down", Down(Row)),
        ],
        cx,
    );
    let platform_motions: &[(&str, Motion)] = if mac {
        &[
            ("cmd-left", RowStart),
            ("cmd-right", RowEnd),
            ("cmd-up", Start),
            ("cmd-down", End),
        ]
    } else {
        &[
            ("ctrl-home", Start),
            ("ctrl-end", End),
            ("ctrl-up", Up(Paragraph)),
            ("ctrl-down", Down(Paragraph)),
            ("pageup", Up(Page)),
            ("pagedown", Down(Page)),
        ]
    };
    bind_motions(CONTEXT, platform_motions, cx);

    let erase_word_left = format!("{word}-backspace");
    let erase_word_right = format!("{word}-delete");
    let bindings: [(&str, Box<dyn Action>); 13] = [
        ("backspace", Box::new(Erase(Left))),
        ("shift-backspace", Box::new(Erase(Left))),
        ("delete", Box::new(Erase(Right))),
        (&erase_word_left, Box::new(Erase(WordLeft))),
        (&erase_word_right, Box::new(Erase(next_word))),
        ("secondary-a", Box::new(SelectAll)),
        ("secondary-c", Box::new(Copy)),
        ("secondary-x", Box::new(Cut)),
        ("secondary-v", Box::new(Paste)),
        ("secondary-z", Box::new(Undo)),
        ("secondary-shift-z", Box::new(Redo)),
        ("enter", Box::new(Submit)),
        ("secondary-enter", Box::new(Submit)),
    ];
    keys::bind(CONTEXT, bindings, cx);
    let platform_bindings: Vec<(&str, Box<dyn Action>)> = if mac {
        vec![
            ("cmd-backspace", Box::new(Erase(RowStart))),
            ("ctrl-cmd-space", Box::new(ShowCharacterPalette)),
        ]
    } else {
        vec![
            ("ctrl-y", Box::new(Redo)),
            ("ctrl-insert", Box::new(Copy)),
            ("shift-insert", Box::new(Paste)),
            ("shift-delete", Box::new(Cut)),
        ]
    };
    keys::bind(CONTEXT, platform_bindings, cx);
    let newlines: [(&str, Box<dyn Action>); 2] = [
        ("enter", Box::new(InsertNewline)),
        ("shift-enter", Box::new(InsertNewline)),
    ];
    keys::bind(MULTI_LINE_CONTEXT, newlines, cx);
}

/// Binds each motion as it is to move, and with shift to select.
fn bind_motions(context: &str, motions: &[(&str, Motion)], cx: &mut App) {
    let bindings = motions.iter().flat_map(|&(keys, motion)| {
        [(keys.to_owned(), false), (format!("shift-{keys}"), true)]
            .map(|(keys, select)| (keys, Box::new(Move { motion, select }) as Box<dyn Action>))
    });
    keys::bind(context, bindings, cx);
}

impl TextInput {
    pub(super) fn on_actions(&self, root: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(Self::move_cursor))
            .on_action(cx.listener(Self::erase))
            .on_action(cx.listener(|input, _: &SelectAll, window, cx| {
                input.buffer.select(0, input.text().len());
                input.selection_changed(window, cx);
                input.reveal = None;
            }))
            .on_action(cx.listener(|input, _: &Copy, _, cx| input.copy_selection(cx)))
            .on_action(cx.listener(|input, _: &Cut, window, cx| {
                input.copy_selection(cx);
                // As in a browser, the areas around the field stay, and so they do for undo.
                input.edit(window, cx, |buffer| {
                    buffer.replace(buffer.selection(), "", Edit::Whole)
                });
            }))
            .on_action(cx.listener(|input, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    input.insert(&text, window, cx);
                }
            }))
            .on_action(cx.listener(|input, _: &Undo, window, cx| {
                input.edit(window, cx, |buffer| buffer.undo());
            }))
            .on_action(cx.listener(|input, _: &Redo, window, cx| {
                input.edit(window, cx, |buffer| buffer.redo());
            }))
            .on_action(cx.listener(|input, _: &InsertNewline, window, cx| {
                input.insert("\n", window, cx);
            }))
            .on_action(cx.listener(|input, _: &Submit, window, cx| {
                if input.buffer.marked().is_some() {
                    input.edit(window, cx, |buffer| buffer.commit());
                } else {
                    cx.emit(TextInputEvent::Submitted);
                }
            }))
            .on_action(|_: &ShowCharacterPalette, window, _| window.show_character_palette())
    }

    fn copy_selection(&self, cx: &mut App) {
        let selected = self.buffer.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
        }
    }

    fn move_cursor(&mut self, action: &Move, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.buffer.selection();
        let (before, reveal) = (self.caret(), self.reveal);
        let motion = if self.bar.is_rtl {
            action.motion.in_text_from_right_to_left()
        } else {
            action.motion
        };
        let is_vertical = matches!(motion, Motion::Up(_) | Motion::Down(_));
        let is_page = matches!(motion, Motion::Up(Page) | Motion::Down(Page));
        let goal_x = is_vertical.then(|| self.goal_x());
        let target = match motion {
            Motion::Left | Motion::Right if !action.select && !selection.is_empty() => {
                // The left or the right end of the letters, whatever the field's direction.
                let layout = self.current_layout();
                let is_rtl = layout.is_some_and(|it| it.runs_from_right_to_left(&selection));
                let to_start = (action.motion == Motion::Left) != is_rtl;
                let end = if to_start {
                    selection.start
                } else {
                    selection.end
                };
                end.into()
            }
            motion => self.target(motion),
        };
        if action.select {
            self.buffer.select_to(target.offset);
        } else {
            self.buffer.move_to(target.offset);
        }
        if is_page && self.buffer.selection() == selection {
            // The key scrolls the page around the field.
            cx.propagate();
            return;
        }
        self.goal_x = goal_x;
        self.selection_changed(window, cx);
        self.stay_on_row(target);
        let has_moved = self.caret() != before || self.buffer.selection() != selection;
        self.reveal = if !has_moved {
            reveal
        } else if is_page && !self.buffer.is_multi_line() {
            // No page key moves the caret of a single line in a browser, so none shows it.
            Some(Reveal::InField)
        } else if is_page && !action.select {
            Some(Reveal::AtTop)
        } else {
            Some(Reveal::Nearest)
        };
    }

    fn erase(&mut self, Erase(motion): &Erase, window: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.buffer.selection();
        let mut edit = Edit::Whole;
        if range.is_empty() {
            let caret = self.buffer.cursor();
            let mut target = self.target(*motion).offset;
            if *motion == Motion::WordLeft && target == caret {
                // The word key stays at the start of a line, but this one takes the newline.
                target = self.buffer.previous_grapheme(caret);
            }
            range = range.start.min(target)..range.end.max(target);
            edit = Edit::Deleting;
        }
        self.edit_in_view(window, cx, |buffer| buffer.replace(range, "", edit));
    }

    fn goal_x(&self) -> Pixels {
        self.goal_x.unwrap_or_else(|| {
            self.current_layout()
                .map_or(Pixels::ZERO, |layout| layout.position(self.caret()).x)
        })
    }

    fn target(&self, motion: Motion) -> Place {
        let buffer = &self.buffer;
        let caret = self.caret();
        let cursor = caret.offset;
        let row_ends = || {
            self.current_layout().map_or_else(
                || {
                    let line = buffer.line_at(cursor);
                    [line.start.into(), line.end.into()]
                },
                |layout| layout.row_ends(caret),
            )
        };
        let vertical = |leap, down| {
            self.current_layout().map_or(caret, |layout| {
                let from = (caret, self.goal_x());
                layout.vertical(from, leap, down, self.frame.size.height)
            })
        };
        let offset = match motion {
            Motion::Up(leap) => return vertical(leap, false),
            Motion::Down(leap) => return vertical(leap, true),
            Motion::RowStart => return row_ends()[0],
            Motion::RowEnd => return row_ends()[1],
            Motion::Left => buffer.previous_grapheme(cursor),
            Motion::Right => buffer.next_grapheme(cursor),
            Motion::WordLeft => words::previous(buffer.text(), cursor),
            Motion::WordRight => words::next(buffer.text(), cursor),
            Motion::WordEnd => words::next_end(buffer.text(), cursor),
            Motion::Start => 0,
            Motion::End => buffer.text().len(),
        };
        offset.into()
    }
}
