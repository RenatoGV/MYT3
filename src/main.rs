mod app;
mod download;
mod editor;
mod text_input;
mod video;

use gpui::{App, AppContext, Application, Bounds, KeyBinding, WindowBounds, WindowOptions, px, size};

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("backspace", text_input::Backspace, Some("UrlInput")),
            KeyBinding::new("delete", text_input::Delete, Some("UrlInput")),
            KeyBinding::new("left", text_input::Left, Some("UrlInput")),
            KeyBinding::new("right", text_input::Right, Some("UrlInput")),
            KeyBinding::new("shift-left", text_input::SelectLeft, Some("UrlInput")),
            KeyBinding::new("shift-right", text_input::SelectRight, Some("UrlInput")),
            KeyBinding::new("secondary-a", text_input::SelectAll, Some("UrlInput")),
            KeyBinding::new("secondary-c", text_input::Copy, Some("UrlInput")),
            KeyBinding::new("secondary-x", text_input::Cut, Some("UrlInput")),
            KeyBinding::new("secondary-v", text_input::Paste, Some("UrlInput")),
            KeyBinding::new("home", text_input::Home, Some("UrlInput")),
            KeyBinding::new("end", text_input::End, Some("UrlInput")),
            KeyBinding::new("enter", text_input::Submit, Some("UrlInput")),
        ]);
        let bounds = Bounds::centered(None, size(px(1120.0), px(760.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                let url_input = cx.new(text_input::UrlInput::new);
                cx.new(|cx| app::AppView::new(url_input, cx))
            },
        )
        .expect("No se pudo abrir la ventana principal");
        cx.activate(true);
    });
}
