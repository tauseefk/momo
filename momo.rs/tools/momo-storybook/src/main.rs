use gpui::{
    App, Bounds, Context, FocusHandle, Render, RenderImage, Window, WindowBounds, WindowOptions,
    canvas, div, img, prelude::*, px, rgb, size,
};
use momo_ui::{
    Choice, Kit, SaveAnimation, Tools, border_picker, brush_cursor, desk, row, separator,
    theme::{self, text},
    tray,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

struct Sample {
    name: &'static str,
    corner: Arc<RenderImage>,
    stamp: Arc<RenderImage>,
}

fn load_samples(root: &Path) -> [Sample; 3] {
    let drawing = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/drawing.png"))
        .expect("Load sample drawing")
        .into_rgba8();
    [
        ("Postage", "postage-v1"),
        ("Hearts", "hearts-v1"),
        ("Airmail", "airmail-v1"),
    ]
    .map(|(name, id)| {
        let border = image::open(root.join(format!("borders/{id}.png")))
            .expect("Load border")
            .into_rgba8();
        let mut stamp = drawing.clone();
        image::imageops::overlay(&mut stamp, &border, 0, 0);
        Sample {
            name,
            corner: theme::border_preview(&border),
            stamp: theme::render_image(stamp),
        }
    })
}

struct Book {
    kit: Kit,
    samples: [Sample; 3],
    selected: usize,
    focus: FocusHandle,
    tools: Tools,
    borders: bool,
    #[cfg(target_os = "macos")]
    sharing: bool,
    save_animation: SaveAnimation,
    last: Option<Choice>,
}

impl Book {
    fn choose(&mut self, choice: &Choice, _: &mut Window, cx: &mut Context<Self>) {
        self.last = Some(*choice);
        self.borders = *choice == Choice::Borders && !self.borders;
        match *choice {
            Choice::Export => drop(self.save_animation.play(cx)),
            #[cfg(target_os = "macos")]
            Choice::ToggleCollaboration => self.sharing = !self.sharing,
            Choice::Eraser => self.tools.erasing = true,
            Choice::Ink(ink) => {
                self.tools.ink = ink;
                self.tools.erasing = false;
            }
            Choice::Pen => self.tools.erasing = false,
            Choice::Diameter(d) => self.tools.diameter = d,
            Choice::Border(index) => self.selected = index,
            Choice::New => {
                self.tools = Tools::default();
                self.selected = 0;
            }
            _ => (),
        }
        cx.notify();
    }
}

impl Render for Book {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let w = viewport.width;
        let compact = w <= px(725.);
        let stamp = (w - px(20.)).min(
            (viewport.height - px(if compact { 278. } else { 260. })).max(px(100.))
                * (1248. / 1008.),
        );
        let ui = self.kit.controls(cx.listener(Self::choose));
        let selected = &self.samples[self.selected];
        let borders = || {
            self.samples.iter().enumerate().map(|(i, sample)| {
                ui.border(
                    i,
                    sample.name,
                    Some(sample.corner.clone()),
                    i == self.selected,
                )
            })
        };
        let examples = text()
            .id("examples")
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(24.))
            .py(px(36.))
            .child(text().text_size(px(24.)).child("The tool box"))
            .child("Hover, press or Tab through the controls.")
            .child(
                tray()
                    .gap(px(10.))
                    .child(ui.button("Quiet", Choice::Open, true).child("Quiet"))
                    .child(separator())
                    .child(ui.raised("Raised", Choice::Save).child("Raised"))
                    .child(ui.button("Disabled", Choice::Undo, false).child("Disabled")),
            )
            .child(tray().gap(px(8.)).children(borders()).child(ui.border(
                self.samples.len(),
                "Unavailable",
                None,
                false,
            )))
            .child("Loading border…")
            .child(
                tray()
                    .gap(px(12.))
                    .child("Brush cursor")
                    .children(theme::TIPS.map(|(_, diameter, _)| {
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                brush_cursor(window, bounds.center(), px(f32::from(diameter)));
                            },
                        )
                        .size(px(48.))
                        .rounded(px(12.))
                        .bg(rgb(theme::PAPER))
                    })),
            )
            .child(text().text_size(px(24.)).child("Inks on paper"))
            .child(
                row()
                    .max_w(w - px(20.))
                    .p(px(16.))
                    .flex_wrap()
                    .justify_center()
                    .gap(px(12.))
                    .rounded(px(20.))
                    .bg(rgb(theme::PAPER))
                    .children(theme::INKS.map(|(name, color)| {
                        text()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(div().rounded_full().size(px(30.)).bg(rgb(color)))
                            .child(name)
                    })),
            )
            .child(self.last.map_or_else(
                || "Choose any control to see its value".into(),
                |c| format!("Last choice: {c:?}"),
            ));
        text()
            .id("book")
            .track_focus(&self.focus)
            .on_key_down(momo_ui::tab)
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .relative()
                    .child(desk())
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .items_center()
                            .h(viewport.height)
                            .child(ui.header(
                                true,
                                false,
                                #[cfg(target_os = "macos")]
                                if self.sharing {
                                    momo_ui::Robot::Sharing
                                } else {
                                    momo_ui::Robot::Off
                                },
                                &self.save_animation,
                                window,
                                cx,
                            ))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        img(selected.stamp.clone())
                                            .w(stamp)
                                            .max_h_full()
                                            .h(stamp * (1008. / 1248.))
                                            .object_fit(gpui::ObjectFit::Contain),
                                    )
                                    .when(self.borders, |s| {
                                        s.child(border_picker().id("panel").children(borders()))
                                    }),
                            )
                            .child(
                                ui.tools(w, self.tools, selected.corner.clone(), self.borders)
                                    .mb(px(20.)),
                            ),
                    )
                    .child(examples),
            )
    }
}

fn main() {
    let mut args = env::args_os().skip(1);
    let root = if args.next().as_deref() == Some("--assets".as_ref()) {
        PathBuf::from(args.next().expect("--assets needs a directory"))
    } else {
        PathBuf::from("assets")
    };
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let kit = Kit::load(cx, |path| Ok(fs::read(root.join(path))?))
            .expect("Load assets with --assets ./assets");
        let samples = load_samples(&root);
        let bounds = Bounds::centered(None, size(px(980.), px(736.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(320.), px(400.))),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("Momo Storybook");
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    Book {
                        kit,
                        samples,
                        selected: 0,
                        focus,
                        tools: Tools::default(),
                        borders: false,
                        #[cfg(target_os = "macos")]
                        sharing: false,
                        save_animation: SaveAnimation::default(),
                        last: None,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
