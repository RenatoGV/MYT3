//! Campo de texto pequeño basado en el ejemplo oficial de entrada de GPUI.
//! Mantiene la selección en bytes UTF-8 y traduce los rangos UTF-16 que usa Windows.
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, Style,
    TextRun, UTF16Selection, Window, actions, div, fill, hsla, point, prelude::*,
    px, relative, rgba,
};

actions!(url_input, [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Submit]);

pub struct UrlInput {
    pub content: String,
    pub placeholder: String,
    focus_handle: FocusHandle,
    selected: Range<usize>,
    selection_reversed: bool,
    marked: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    selecting: bool,
}

impl UrlInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            content: String::new(),
            placeholder: "Pega o escribe una URL de YouTube…".into(),
            focus_handle: cx.focus_handle(),
            selected: 0..0,
            selection_reversed: false,
            marked: None,
            last_layout: None,
            last_bounds: None,
            selecting: false,
        }
    }

    fn cursor(&self) -> usize {
        if self.selection_reversed { self.selected.start } else { self.selected.end }
    }
    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }
    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed { self.selected.start = offset; } else { self.selected.end = offset; }
        if self.selected.end < self.selected.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }
    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.char_indices().take_while(|(i, _)| *i < offset).last().map(|(i, _)| i).unwrap_or(0)
    }
    fn next_boundary(&self, offset: usize) -> usize {
        self.content.char_indices().find_map(|(i, _)| (i >= offset).then(|| i + self.content[i..].chars().next().map(char::len_utf8).unwrap_or(0))).unwrap_or(self.content.len())
    }
    fn index_for_mouse(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (&self.last_bounds, &self.last_layout) else { return 0; };
        if position.x <= bounds.left() { 0 }
        else if position.x >= bounds.right() { self.content.len() }
        else { line.closest_index_for_x(position.x - bounds.left()).min(self.content.len()) }
    }
    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.content.replace_range(range.clone(), text);
        let caret = range.start + text.len();
        self.selected = caret..caret;
        self.selection_reversed = false;
        self.marked = None;
        cx.notify();
    }
    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut bytes = 0;
        let mut units = 0;
        for ch in self.content.chars() {
            if units >= offset { break; }
            units += ch.len_utf16(); bytes += ch.len_utf8();
        }
        bytes
    }
    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())].chars().map(char::len_utf16).sum()
    }
    fn from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() { self.move_to(self.previous_boundary(self.cursor()), cx); }
        else { self.move_to(self.selected.start, cx); }
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() { self.move_to(self.next_boundary(self.cursor()), cx); }
        else { self.move_to(self.selected.end, cx); }
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) { self.select_to(self.previous_boundary(self.cursor()), cx); }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) { self.select_to(self.next_boundary(self.cursor()), cx); }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) { self.selected = 0..self.content.len(); self.selection_reversed = false; cx.notify(); }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) { self.move_to(0, cx); }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) { self.move_to(self.content.len(), cx); }
    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() { self.selected = self.previous_boundary(self.cursor())..self.cursor(); }
        self.replace(self.selected.clone(), "", cx);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() { self.selected = self.cursor()..self.next_boundary(self.cursor()); }
        self.replace(self.selected.clone(), "", cx);
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_from_clipboard(cx);
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        self.cut_selection(cx);
    }
    fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) { self.replace(self.selected.clone(), &text.replace(['\n', '\r'], " "), cx); }
        cx.notify();
    }
    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() { cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string())); }
        cx.notify();
    }
    fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
            self.replace(self.selected.clone(), "", cx);
        }
        cx.notify();
    }
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        let index = self.index_for_mouse(event.position);
        if event.button == MouseButton::Right {
            if !self.selected.contains(&index) { self.move_to(index, cx); }
            match show_native_edit_menu() {
                1 => self.paste_from_clipboard(cx),
                2 => self.copy_selection(cx),
                3 => self.cut_selection(cx),
                4 => { self.selected = 0..self.content.len(); self.selection_reversed = false; cx.notify(); }
                _ => {}
            }
            return;
        }
        if event.click_count >= 2 {
            self.selected = 0..self.content.len();
            self.selection_reversed = false;
            self.selecting = false;
            cx.notify();
            return;
        }
        self.selecting = true;
        if event.modifiers.shift { self.select_to(index, cx); } else { self.move_to(index, cx); }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) { self.selecting = false; }
    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting { self.select_to(self.index_for_mouse(event.position), cx); }
    }
}

impl EntityInputHandler for UrlInput {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let bytes = self.from_utf16(&range);
        actual.replace(self.to_utf16(&bytes));
        Some(self.content[bytes].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.to_utf16(&self.selected), reversed: self.selection_reversed })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> { self.marked.as_ref().map(|r| self.to_utf16(r)) }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) { self.marked = None; }
    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.as_ref().map(|r| self.from_utf16(r)).or_else(|| self.marked.clone()).unwrap_or_else(|| self.selected.clone());
        self.replace(range, text, cx);
    }
    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected_utf16: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let replaced = range.as_ref().map(|r| self.from_utf16(r)).or_else(|| self.marked.clone()).unwrap_or_else(|| self.selected.clone());
        self.content.replace_range(replaced.clone(), text);
        self.marked = (!text.is_empty()).then_some(replaced.start..replaced.start + text.len());
        let caret = replaced.start + text.len();
        self.selected = selected_utf16.map(|r| { let r = self.from_utf16(&r); replaced.start + r.start..replaced.start + r.end }).unwrap_or(caret..caret);
        cx.notify();
    }
    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?; let range = self.from_utf16(&range);
        Some(Bounds::from_corners(point(bounds.left() + line.x_for_index(range.start), bounds.top()), point(bounds.left() + line.x_for_index(range.end), bounds.bottom())))
    }
    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?; let line = self.last_layout.as_ref()?;
        Some(self.offset_to_utf16(line.index_for_x(local.x)?))
    }
}

struct TextElement { input: Entity<UrlInput> }
struct TextPrepaint { line: ShapedLine, cursor: Option<PaintQuad>, selection: Option<PaintQuad> }
impl IntoElement for TextElement { type Element = Self; fn into_element(self) -> Self { self } }
impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = TextPrepaint;
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default(); style.size.width = relative(1.).into(); style.size.height = window.line_height().into(); (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> TextPrepaint {
        let input = self.input.read(cx); let style = window.text_style();
        let (shown, color) = if input.content.is_empty() { (input.placeholder.as_str(), hsla(0., 0., 0.55, 1.)) } else { (input.content.as_str(), style.color) };
        let run = TextRun { len: shown.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(shown.to_string().into(), style.font_size.to_pixels(window.rem_size()), &[run], None);
        let cursor_at = if input.content.is_empty() { 0 } else { input.cursor() };
        let (selection, cursor) = if input.selected.is_empty() {
            (None, Some(fill(Bounds::new(point(bounds.left() + line.x_for_index(cursor_at), bounds.top()), gpui::size(px(1.5), bounds.bottom() - bounds.top())), gpui::rgb(0x57d6a1))))
        } else {
            (Some(fill(Bounds::from_corners(point(bounds.left() + line.x_for_index(input.selected.start), bounds.top()), point(bounds.left() + line.x_for_index(input.selected.end), bounds.bottom())), rgba(0x990078d4))), None)
        };
        TextPrepaint { line, cursor, selection }
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), state: &mut TextPrepaint, window: &mut Window, cx: &mut App) {
        let focus = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        if let Some(selection) = state.selection.take() { window.paint_quad(selection); }
        state.line.paint(bounds.origin, window.line_height(), window, cx).unwrap();
        if focus.is_focused(window) { if let Some(cursor) = state.cursor.take() { window.paint_quad(cursor); } }
        self.input.update(cx, |input, _| { input.last_layout = Some(state.line.clone()); input.last_bounds = Some(bounds); });
    }
}

impl Render for UrlInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        div().flex().flex_col().key_context("UrlInput").track_focus(&self.focus_handle).cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace)).on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left)).on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left)).on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all)).on_action(cx.listener(Self::home)).on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste)).on_action(cx.listener(Self::copy)).on_action(cx.listener(Self::cut))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down)).on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down)).on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up)).on_mouse_move(cx.listener(Self::mouse_move))
            .w_full().rounded_lg().border_1().border_color(if focused { gpui::rgb(0x57d6a1) } else { gpui::rgb(0x344252) })
            .bg(gpui::rgb(0x0d1117)).px(px(14.)).py(px(12.))
            .line_height(px(20.)).text_size(px(14.))
            .child(div().w_full().h(px(20.)).overflow_hidden().child(TextElement { input: cx.entity() }))
    }
}
impl Focusable for UrlInput { fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() } }

#[cfg(target_os = "windows")]
fn show_native_edit_menu() -> u32 {
    use std::ffi::c_void;
    #[repr(C)] struct Point { x: i32, y: i32 }
    #[repr(C)] struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreatePopupMenu() -> *mut c_void;
        fn AppendMenuW(menu: *mut c_void, flags: u32, item: usize, text: *const u16) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn GetForegroundWindow() -> *mut c_void;
        fn TrackPopupMenu(menu: *mut c_void, flags: u32, x: i32, y: i32, reserved: i32, owner: *mut c_void, rect: *const Rect) -> u32;
        fn DestroyMenu(menu: *mut c_void) -> i32;
    }
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() { return 0; }
        for (id, label) in [(1usize, "Pegar"), (2, "Copiar"), (3, "Cortar"), (4, "Seleccionar todo")] {
            let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            AppendMenuW(menu, 0, id, wide.as_ptr());
        }
        let mut point = Point { x: 0, y: 0 };
        GetCursorPos(&mut point);
        let selected = TrackPopupMenu(menu, 0x0100 | 0x0002, point.x, point.y, 0, GetForegroundWindow(), std::ptr::null());
        DestroyMenu(menu);
        selected
    }
}

#[cfg(not(target_os = "windows"))]
fn show_native_edit_menu() -> u32 { 0 }
