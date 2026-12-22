//! 单行文本框，支持中文输入法。改写自 GPUI 0.3 的 `examples/input.rs`（Apache-2.0）。

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, fill,
    point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

actions!(
    text_input,
    [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Submit, Escape]
);

pub fn bind_keys(cx: &mut App) {
    let k = Some("TextInput");
    #[cfg(target_os = "macos")]
    let [all, paste, copy, cut] = ["cmd-a", "cmd-v", "cmd-c", "cmd-x"];
    #[cfg(not(target_os = "macos"))]
    let [all, paste, copy, cut] = ["ctrl-a", "ctrl-v", "ctrl-c", "ctrl-x"];
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, k),
        KeyBinding::new("delete", Delete, k),
        KeyBinding::new("left", Left, k),
        KeyBinding::new("right", Right, k),
        KeyBinding::new("shift-left", SelectLeft, k),
        KeyBinding::new("shift-right", SelectRight, k),
        KeyBinding::new("home", Home, k),
        KeyBinding::new("end", End, k),
        KeyBinding::new("enter", Submit, k),
        KeyBinding::new("escape", Escape, k),
        KeyBinding::new(all, SelectAll, k),
        KeyBinding::new(paste, Paste, k),
        KeyBinding::new(copy, Copy, k),
        KeyBinding::new(cut, Cut, k),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Changed,
    Submit,
}

pub struct TextInput {
    focus: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// 文字比框长时向左滚动的距离
    scroll: Pixels,
    dragging: bool,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            scroll: px(0.),
            dragging: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selected = self.content.len()..self.content.len();
        self.marked = None;
        self.scroll = px(0.);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = at..at;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = at;
        } else {
            self.selected.end = at;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn before(&self, at: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < at).then_some(i)).unwrap_or(0)
    }

    fn after(&self, at: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > at).then_some(i)).unwrap_or(self.content.len())
    }

    fn index_at(&self, p: Point<Pixels>) -> usize {
        match (&self.bounds, &self.layout) {
            (Some(b), Some(line)) if !self.content.is_empty() => line.closest_index_for_x(p.x - b.left() + self.scroll),
            _ => 0,
        }
    }

    fn utf8_offset(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.content.char_indices() {
            if units >= offset {
                return i;
            }
            units += c.len_utf16();
        }
        self.content.len()
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.content[..offset].encode_utf16().count()
    }

    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }

    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        self.utf8_offset(r.start)..self.utf8_offset(r.end)
    }

    fn splice(&mut self, range: Option<Range<usize>>, text: &str) -> usize {
        let range = range.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or_else(|| self.selected.clone());
        self.content = format!("{}{text}{}", &self.content[..range.start], &self.content[range.end..]).into();
        range.start
    }

    fn erase(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(to, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range8(&range);
        actual.replace(self.range16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range8(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.splice(range, text);
        self.selected = start + text.len()..start + text.len();
        self.reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.splice(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        let (base, len) = (self.to_utf16(start), text.encode_utf16().count());
        self.selected = match selected {
            Some(s) => self.range8(&(base + s.start.min(len)..base + s.end.min(len))),
            None => start + text.len()..start + text.len(),
        };
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.layout.as_ref().filter(|l| l.text == self.content)?;
        let range = self.range8(&range);
        let x = |i| bounds.left() + line.x_for_index(i) - self.scroll;
        Some(Bounds::from_corners(point(x(range.start), bounds.top()), point(x(range.end), bounds.bottom())))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let line = self.layout.as_ref().filter(|l| l.text == self.content)?;
        let local = self.bounds?.localize(&p)?;
        Some(self.to_utf16(line.closest_index_for_x(local.x + self.scroll)))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gpui::div()
            .key_context("TextInput")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_action(cx.listener(|this, _: &Backspace, w, cx| this.erase(this.before(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &Delete, w, cx| this.erase(this.after(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &Left, w, cx| {
                let to = if this.selected.is_empty() { this.before(this.cursor()) } else { this.selected.start };
                this.move_to(to, w, cx)
            }))
            .on_action(cx.listener(|this, _: &Right, w, cx| {
                let to = if this.selected.is_empty() { this.after(this.cursor()) } else { this.selected.end };
                this.move_to(to, w, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, w, cx| this.select_to(this.before(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, w, cx| this.select_to(this.after(this.cursor()), w, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, w, cx| {
                this.move_to(0, w, cx);
                this.select_to(this.content.len(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &Home, w, cx| this.move_to(0, w, cx)))
            .on_action(cx.listener(|this, _: &End, w, cx| this.move_to(this.content.len(), w, cx)))
            .on_action(cx.listener(|this, _: &Paste, w, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    this.replace_text_in_range(None, &text.replace(['\n', '\r'], " "), w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if !this.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.content[this.selected.clone()].into()));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, w, cx| {
                if !this.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.content[this.selected.clone()].into()));
                    this.replace_text_in_range(None, "", w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Submit, _, cx| {
                // 输入法组字时的回车只用来上屏，不能当作发送。
                if this.marked.is_none() {
                    cx.emit(InputEvent::Submit);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, w, cx| {
                if this.content.is_empty() {
                    w.blur(cx);
                } else {
                    this.set_text("", cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.dragging = true;
                    w.focus(&this.focus, cx);
                    let at = this.index_at(e.position);
                    if e.modifiers.shift { this.select_to(at, w, cx) } else { this.move_to(at, w, cx) }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if this.dragging {
                    this.select_to(this.index_at(e.position), w, cx);
                }
            }))
            .child(Line(cx.entity()))
    }
}

struct Line(Entity<TextInput>);

struct Prepared {
    line: ShapedLine,
    scroll: Pixels,
    quad: Option<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Option<Prepared>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.0.read(cx);
        let style = window.text_style();
        let empty = input.content.is_empty();
        let text = if empty { input.placeholder.clone() } else { input.content.clone() };
        let run = |len| TextRun {
            len,
            font: style.font(),
            color: if empty { theme::mist().into() } else { style.color },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked.clone().filter(|_| !empty) {
            Some(m) => {
                let underline = UnderlineStyle { color: Some(style.color), thickness: px(1.), wavy: false };
                [run(m.start), TextRun { underline: Some(underline), ..run(m.end - m.start) }, run(text.len() - m.end)]
                    .into_iter()
                    .filter(|r| r.len > 0)
                    .collect()
            }
            None => vec![run(text.len())],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);

        let width = bounds.size.width;
        let caret = if empty { px(0.) } else { line.x_for_index(input.cursor()) };
        let mut scroll = input.scroll;
        if caret - scroll > width - px(2.) {
            scroll = caret - width + px(2.);
        }
        scroll = scroll.min(caret).max(px(0.));

        let x = |i| bounds.left() + line.x_for_index(i) - scroll;
        let quad = if input.selected.is_empty() {
            let at = point(bounds.left() + caret - scroll, bounds.top() + px(1.));
            input
                .focus
                .is_focused(window)
                .then(|| fill(Bounds::new(at, size(px(1.5), bounds.size.height - px(2.))), theme::paper()))
        } else {
            let area =
                Bounds::from_corners(point(x(input.selected.start), bounds.top()), point(x(input.selected.end), bounds.bottom()));
            Some(fill(area, theme::alpha(theme::paper(), 0.22)))
        };
        Some(Prepared { line, scroll, quad })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(Prepared { line, scroll, quad }) = prepared.take() else { return };
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(quad) = quad {
                window.paint_quad(quad);
            }
            let origin = point(bounds.left() - scroll, bounds.top());
            let _ = line.paint(origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
        });
        self.0.update(cx, |input, _| {
            input.layout = Some(line);
            input.bounds = Some(bounds);
            input.scroll = scroll;
        });
    }
}
