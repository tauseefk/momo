#[cfg(target_os = "macos")]
mod cli;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    use gpui::{
        App, Bounds, KeyBinding, Menu, MenuItem, WindowBounds, WindowOptions, prelude::*, px, size,
    };
    use momo::{ClearCanvas, Open, Quit, Redo, Save, SaveAs, Undo};

    let mut args = cli::command().get_matches();
    if let Some((name, options)) = args.remove_subcommand() {
        return cli::run(&name, options);
    }
    let assets = args.remove_one("assets");
    let server = args
        .get_flag("collaborate")
        .then(momo::collaboration::Server::bind)
        .transpose()?;
    gpui_platform::application().run(move |cx: &mut App| {
        momo::bind_editor_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([
            Menu::new("Momo Post").items([MenuItem::action("Quit Momo Post", Quit)]),
            Menu::new("File").items([
                MenuItem::action("Open…", Open),
                MenuItem::action("Save", Save),
                MenuItem::action("Save As…", SaveAs),
            ]),
            Menu::new("Edit").items([
                MenuItem::action("Undo", Undo),
                MenuItem::action("Redo", Redo),
                MenuItem::separator(),
                MenuItem::action("Clear Drawing", ClearCanvas),
            ]),
        ]);
        let bounds = Bounds::centered(None, size(px(980.), px(736.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(320.), px(440.))),
                ..Default::default()
            },
            move |window, cx| momo::open_editor(window, cx, assets, server),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("GPUI 0.3 only supports the native canvas view on macOS.");
}
