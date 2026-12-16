use crate::{
    TerminalView,
    keys::option_as_meta,
    text::{InputBuffer, utf8_range},
};
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window,
};
use std::ops::Range;

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = utf8_range(&self.input.text, range);
        *actual = Some(self.input.utf16(bytes.clone()));
        Some(self.input.text[bytes].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.input.utf16(self.input.selection.clone()),
            reversed: self.input.reversed,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.selection = utf8_range(&self.input.text, range);
        self.input.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        self.redraw(cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.marked.clone().map(|r| self.input.utf16(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.marked = None;
        if !self.find.open && self.copy_mode.is_none() {
            self.input = InputBuffer::default();
        }
        window.notify_text_input_changed(&self.focus);
        self.redraw(cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.copy_mode.as_ref().is_some_and(|m| !m.editing_search) {
            return;
        }
        if self.find.open || self.copy_mode.is_some() {
            self.input
                .replace(range, &text.replace(['\r', '\n'], " "), false, None);
            self.local_input_changed();
            window.notify_text_input_changed(&self.focus);
            self.redraw(cx);
        } else {
            let had_local_input = !self.input.text.is_empty() || self.input.marked.is_some();
            self.input.replace(range, text, false, None);
            let committed = std::mem::take(&mut self.input.text);
            self.input = InputBuffer::default();
            self.send(committed.as_bytes());
            // Plain committed input goes straight to the PTY; the echoed output
            // repaints the grid. Only repaint early when local composition was visible.
            if had_local_input {
                window.notify_text_input_changed(&self.focus);
                self.redraw(cx);
            }
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        self.input
            .replace(range, &text.replace(['\r', '\n'], " "), true, selected);
        self.local_input_changed();
        window.notify_text_input_changed(&self.focus);
        self.redraw(cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bytes = utf8_range(&self.input.text, range);
        if let Some(line) = &self.input_layout
            && line.text.as_ref() == self.input.text
        {
            let left = line.x_for_index(bytes.start);
            let right = line.x_for_index(bytes.end);
            Some(Bounds::new(
                self.input_origin + gpui::point(left, gpui::px(0.)),
                gpui::size((right - left).max(gpui::px(1.)), self.cell.height),
            ))
        } else {
            Some(Bounds::new(self.input_origin, self.cell))
        }
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let line = self.input_layout.as_ref()?;
        if line.text.as_ref() != self.input.text {
            return None;
        }
        let index = line.closest_index_for_x(point.x - self.input_origin.x);
        Some(
            self.input.text[..index.min(self.input.text.len())]
                .encode_utf16()
                .count(),
        )
    }
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        if self.prefix_pending && self.input.marked.is_none() {
            return false;
        }
        if self.copy_mode.as_ref().is_some_and(|m| !m.editing_search) {
            return false;
        }
        if self.find.open || self.copy_mode.is_some() {
            return true;
        }
        !option_as_meta(
            cfg!(target_os = "macos"),
            self.settings.option_as_alt,
            window.modifiers(),
            self.input.marked.is_some(),
        )
    }
    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_item(item, cx);
    }
}
