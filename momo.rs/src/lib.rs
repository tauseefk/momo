pub mod assets;
pub mod document;
#[cfg(target_os = "macos")]
mod macos;
pub mod renderer;
#[cfg(target_os = "macos")]
use macos as host;
#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
mod paint;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web as host;

gpui::actions!(
    paint,
    [
        #[derive(Eq)]
        Open,
        #[derive(Eq)]
        Save,
        #[derive(Eq)]
        SaveAs,
        #[derive(Eq)]
        Undo,
        #[derive(Eq)]
        Redo,
        #[derive(Eq)]
        ClearCanvas,
        #[derive(Eq)]
        Quit
    ]
);

pub fn bind_editor_keys(cx: &mut gpui::App) {
    use gpui::KeyBinding;
    cx.set_cursor_hide_mode(gpui::CursorHideMode::Never);
    let mac = cx.platform_info().is_mac();
    let shortcut = |cmd, ctrl| if mac { cmd } else { ctrl };
    cx.bind_keys([
        KeyBinding::new(shortcut("cmd-o", "ctrl-o"), Open, None),
        KeyBinding::new(shortcut("cmd-s", "ctrl-s"), Save, None),
        KeyBinding::new(shortcut("cmd-shift-s", "ctrl-shift-s"), SaveAs, None),
        KeyBinding::new(shortcut("cmd-z", "ctrl-z"), Undo, None),
        KeyBinding::new(shortcut("cmd-shift-z", "ctrl-shift-z"), Redo, None),
        KeyBinding::new(
            shortcut("cmd-backspace", "ctrl-backspace"),
            ClearCanvas,
            None,
        ),
    ]);
}

#[cfg(target_os = "macos")]
pub use macos::{collaboration, open_editor};
