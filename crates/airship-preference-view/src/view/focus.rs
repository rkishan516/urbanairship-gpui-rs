//! Focus and scrolling with the keyboard.

use std::collections::HashSet;

use gpui::{Context, FocusHandle, KeyDownEvent, SharedString, Window, px};

use super::PreferenceCenterView;
use crate::rows::Row;

/// How far an arrow key scrolls.
const LINE: gpui::Pixels = px(40.);

impl PreferenceCenterView {
    pub(super) fn control_focus(
        &mut self,
        key: &SharedString,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let handle = self.controls.entry(key.clone());
        handle.or_insert_with(|| cx.focus_handle()).clone()
    }

    pub(super) fn focused_control(&self, window: &Window) -> Option<SharedString> {
        let mut controls = self.controls.iter();
        let (key, _) = controls.find(|(_, handle)| handle.is_focused(window))?;
        Some(key.clone())
    }

    /// Lets go of the controls that are not drawn any more. If one of them had focus, or
    /// would get it back from a dialog that has just closed, the view takes it. Otherwise the
    /// keyboard would stop working here.
    pub(super) fn keep_controls(
        &mut self,
        drawn: &HashSet<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut lost_focus = false;
        self.controls.retain(|key, handle| {
            let keep = drawn.contains(key);
            lost_focus |= !keep && handle.is_focused(window);
            keep
        });
        if self.addresses.dialog.is_none()
            && let Some(opener) = self.dialog_opener.take()
        {
            lost_focus |= !drawn.contains(&opener);
        }
        if lost_focus {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    /// Scrolls to the control that the keyboard has just reached.
    pub(super) fn reveal_focused(&mut self, rows: &[Row], window: &Window) {
        let focused = self.focused_control(window);
        if focused == self.focused {
            return;
        }
        self.focused = focused;
        let Some(key) = self
            .focused
            .as_ref()
            .filter(|_| window.last_input_was_keyboard())
        else {
            return;
        };
        let row = rows
            .iter()
            .position(|row| row.control_keys().any(|control| control == key));
        if let Some(row) = row {
            self.scroll.scroll_to_item(row);
        }
    }

    pub(super) fn scroll_by_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified() || self.addresses.dialog.is_some() {
            return;
        }
        let page = self.scroll.bounds().size.height * 0.9;
        let end = self.scroll.max_offset().y;
        let mut offset = self.scroll.offset();
        let wanted = match event.keystroke.key.as_str() {
            "up" => offset.y + LINE,
            "down" => offset.y - LINE,
            "pageup" => offset.y + page,
            "pagedown" => offset.y - page,
            "home" => px(0.),
            "end" => -end,
            _ => return,
        };
        offset.y = wanted.clamp(-end, px(0.));
        self.scroll.set_offset(offset);
        cx.stop_propagation();
        cx.notify();
    }
}
