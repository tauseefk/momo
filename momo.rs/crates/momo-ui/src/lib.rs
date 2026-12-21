mod animation;
pub mod theme;
pub use animation::{SaveAnimation, mail_backdrop, mail_stamp};
pub use theme::{Icon, Kit};

use gpui::{
    App, BorderStyle, Bounds, BoxShadow, Div, OperatingSystem, Pixels, Point, RenderImage, Role,
    Stateful, Window, black, canvas, div, fill, img, outline, point, prelude::*, px, rgb, size,
    white,
};
use std::{rc::Rc, sync::Arc};
use theme::{BLUSH, COCOA, DESK, DOT, HONEY, INKS, MILK, PAPER, TIPS, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Undo,
    Redo,
    Open,
    #[cfg(target_os = "macos")]
    ToggleCollaboration,
    Save,
    SaveAs,
    New,
    Export,
    Clear,
    Pen,
    Eraser,
    Diameter(u16),
    Ink(u32),
    Borders,
    Border(usize),
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Robot {
    Off,
    Sharing,
    Failed(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Tools {
    pub erasing: bool,
    pub diameter: u16,
    pub ink: u32,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            erasing: false,
            diameter: TIPS[1].1,
            ink: COCOA,
        }
    }
}

pub fn desk() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, (), window, _| {
            window.paint_quad(fill(bounds, rgb(DESK)));
            let mut y = bounds.top() + px(10.);
            while y < bounds.bottom() {
                let mut x = bounds.left() + px(10.);
                while x < bounds.right() {
                    window.paint_quad(
                        fill(Bounds::new(point(x, y), size(px(2.5), px(2.5))), rgb(DOT))
                            .corner_radii(px(1.25)),
                    );
                    x += px(21.);
                }
                y += px(21.);
            }
        },
    )
    .absolute()
    .inset_0()
}

pub fn brush_cursor(window: &mut Window, center: Point<Pixels>, diameter: Pixels) {
    // Each ring needs at least one device pixel on both sides of the brush.
    let scale = window.scale_factor();
    let diameter = (diameter * scale).round().max(px(4.)) / scale;
    let width = if diameter < px(6.) {
        px(1.) / scale
    } else {
        px(1.)
    };
    let outer = Bounds::centered_at(center, size(diameter, diameter));
    for (bounds, color) in [(outer, black()), (outer.inset(width), white())] {
        window.paint_quad(
            outline(bounds, color, BorderStyle::Solid)
                .corner_radii(bounds.size.width / 2.)
                .border_widths(width),
        );
    }
}

pub fn row() -> Div {
    text().flex().items_center().flex_none()
}

pub fn tray() -> Div {
    row()
        .justify_center()
        .border_2()
        .border_color(rgb(COCOA))
        .rounded(px(28.))
        .bg(rgb(MILK))
        .shadow(vec![BoxShadow::new(px(0.), px(4.), rgb(COCOA).into())])
        .p(px(10.))
}

pub fn border_picker() -> Div {
    tray().absolute().bottom(px(14.)).gap(px(8.)).occlude()
}

fn border_corner(preview: Arc<RenderImage>, side: Pixels) -> impl IntoElement {
    img(preview).size(side).rounded(side / 5.).bg(rgb(PAPER))
}

pub fn separator() -> Div {
    div()
        .w(px(2.))
        .h(px(27.))
        .rounded_full()
        .bg(rgb(0xdfd5ca))
        .mx(px(8.))
        .flex_none()
}

type Listener = dyn Fn(&Choice, &mut Window, &mut App);
pub struct Controls<'a> {
    kit: &'a Kit,
    choose: Rc<Listener>,
}

impl Kit {
    pub fn controls(
        &self,
        choose: impl Fn(&Choice, &mut Window, &mut App) + 'static,
    ) -> Controls<'_> {
        Controls {
            kit: self,
            choose: Rc::new(choose),
        }
    }
}

impl Controls<'_> {
    pub fn button(&self, label: &'static str, choice: Choice, enabled: bool) -> Stateful<Div> {
        self.base(label, choice, enabled).when(enabled, |b| {
            b.hover(|s| s.bg(rgb(0xf8eedc)))
                .active(|s| s.bg(rgb(0xf6d9ca)))
        })
    }

    fn base(&self, label: &'static str, choice: Choice, enabled: bool) -> Stateful<Div> {
        let button = row()
            .id(label)
            .role(Role::Button)
            .aria_label(label)
            .justify_center()
            .gap(px(6.))
            .h(px(40.))
            .min_w(px(33.))
            .rounded(px(13.));
        if !enabled {
            return button.opacity(0.35);
        }
        let choose = self.choose.clone();
        button
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| {
                s.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), rgb(0x5644a6).into()).spread_radius(px(3.)),
                ])
            })
            .on_click(move |_, window, cx| choose(&choice, window, cx))
    }

    pub fn raised(&self, label: &'static str, choice: Choice) -> Stateful<Div> {
        self.base(label, choice, true)
            .px(px(12.))
            .border_2()
            .border_color(rgb(COCOA))
            .bg(rgb(BLUSH))
            .shadow(vec![BoxShadow::new(px(0.), px(3.), rgb(COCOA).into())])
            .hover(|s| s.bg(rgb(0xffa8b8)))
            .active(|s| s.shadow(vec![]).bg(rgb(0xfc839e)))
    }

    pub fn header(
        &self,
        undo: bool,
        redo: bool,
        #[cfg(target_os = "macos")] robot: Robot,
        save: &SaveAnimation,
        window: &Window,
        cx: &App,
    ) -> Div {
        let width = window.viewport_size().width;
        let mobile = matches!(
            cx.platform_info().os,
            OperatingSystem::Ios | OperatingSystem::Android
        );
        let narrow = width <= px(725.);
        let compact = width <= px(600.);
        let robot_width = if cfg!(target_os = "macos") { 34. } else { 0. };
        let tiny = width < px(430. + robot_width);
        let logo = if compact {
            let reserved = if mobile { 168. } else { 236. + robot_width };
            (f32::from(width) - reserved).min(135.)
        } else if narrow {
            168.
        } else {
            207.
        };
        let actions = row()
            .gap(px(if compact { 1. } else { 5. }))
            .child(
                self.button("Undo", Choice::Undo, undo)
                    .child(self.kit.icon(Icon::Undo, 22.)),
            )
            .child(
                self.button("Redo", Choice::Redo, redo)
                    .child(self.kit.icon(Icon::Redo, 22.)),
            )
            .when(!compact, |s| s.child(separator()))
            .when(!mobile, |s| {
                s.child(
                    self.button("Save", Choice::Save, true)
                        .child(self.kit.icon(Icon::Save, 21.)),
                )
                .child(
                    self.button("Load", Choice::Open, true)
                        .child(self.kit.icon(Icon::Load, 21.)),
                )
            });
        #[cfg(target_os = "macos")]
        let actions = actions.child(self.robot_button(robot));
        let actions = actions
            .child(
                self.button("New stamp", Choice::New, true)
                    .child(self.kit.icon(Icon::New, 20.))
                    .when(!compact, |b| b.px(px(8.)).child("New")),
            )
            .child(self.save_button(tiny, save));
        row()
            .w_full()
            .h(header_height(width))
            .justify_between()
            .bg(rgb(MILK))
            .border_b_2()
            .border_color(rgb(COCOA))
            .px(px(if compact {
                10.
            } else if narrow {
                14.
            } else {
                28.
            }))
            .child(self.kit.icon(Icon::Logo, logo))
            .child(actions)
    }

    pub fn tool(&self, label: &'static str, choice: Choice, selected: bool) -> Stateful<Div> {
        self.button(label, choice, true)
            .size(px(48.))
            .rounded(px(17.))
            .aria_selected(selected)
            .when(selected, |s| {
                s.bg(rgb(HONEY)).border_2().border_color(rgb(COCOA))
            })
    }

    pub fn swatch(
        &self,
        label: &'static str,
        ink: u32,
        selected: bool,
        diameter: Pixels,
    ) -> Stateful<Div> {
        self.button(label, Choice::Ink(ink), true)
            .aria_selected(selected)
            .rounded_full()
            .min_w(px(0.))
            .size(diameter)
            .when(selected, |s| s.border_2().border_color(rgb(COCOA)))
            .child(
                div()
                    .rounded_full()
                    .size(diameter - px(8.))
                    .bg(rgb(ink))
                    .when(!selected, |s| s.border_2().border_color(rgb(COCOA))),
            )
    }

    pub fn tip(
        &self,
        label: &'static str,
        diameter: u16,
        dot: f32,
        selected: bool,
    ) -> Stateful<Div> {
        self.button(label, Choice::Diameter(diameter), true)
            .aria_selected(selected)
            .rounded_full()
            .size(px(37.))
            .when(selected, |s| s.bg(rgb(0xebe3dc)))
            .child(div().size(px(dot)).rounded_full().bg(rgb(COCOA)))
    }

    pub fn tools(
        &self,
        width: Pixels,
        tools: Tools,
        border: Arc<RenderImage>,
        borders_open: bool,
    ) -> Div {
        let compact = width <= px(725.);
        let dense = width < px(375.) || (!compact && width < px(805.));
        let compact_width = (width - px(20.)).min(px(410.));
        let inner_width = compact_width - px(12.); // 4 px padding and 2 px border per side
        let diameter = (inner_width / INKS.len() as f32).min(px(39.));
        let colors = row()
            .when(compact, |s| s.w_full().justify_between())
            .when(!compact, |s| s.gap(px(3.)))
            .children(INKS.map(|(name, ink)| self.swatch(name, ink, ink == tools.ink, diameter)));

        let tool = |label, choice, selected| {
            self.tool(label, choice, selected)
                .when(dense, |b| b.size(px(40.)))
        };
        let divider = || separator().when(compact || dense, |s| s.mx(px(2.)));
        let actions = row()
            .when(compact, |s| s.w_full().justify_between())
            .when(!compact && !dense, |s| s.gap(px(3.)))
            .children(TIPS.map(|(name, d, dot)| {
                self.tip(name, d, dot, tools.diameter == d)
                    .when(dense, |b| b.size(px(33.)))
            }))
            .child(divider())
            .child(
                tool("Felt pen", Choice::Pen, !tools.erasing).child(self.kit.icon(Icon::Pen, 34.)),
            )
            .child(
                tool("Eraser", Choice::Eraser, tools.erasing)
                    .child(self.kit.icon(Icon::Eraser, 34.)),
            )
            .child(divider())
            .child(
                tool("Borders", Choice::Borders, borders_open)
                    .child(border_corner(border, px(32.))),
            )
            .child(divider())
            .child(
                self.button("Clear", Choice::Clear, true)
                    .w(px(40.))
                    .child(self.kit.icon(Icon::Clear, 26.)),
            );
        tray()
            .when(compact, |s| {
                s.flex_col().gap(px(5.)).w(compact_width).px(px(4.))
            })
            .child(colors)
            .when(!compact, |s| s.child(separator()))
            .child(actions)
    }

    pub fn border(
        &self,
        index: usize,
        label: &'static str,
        preview: Option<Arc<RenderImage>>,
        selected: bool,
    ) -> Stateful<Div> {
        self.button(label, Choice::Border(index), preview.is_some())
            .aria_selected(selected)
            .size(px(56.))
            .when(selected, |s| {
                s.bg(rgb(HONEY)).border_2().border_color(rgb(COCOA))
            })
            .map(|s| match preview {
                Some(image) => s.child(border_corner(image, px(46.))),
                None => s.text_size(px(12.)).child("Missing"),
            })
    }
}

pub fn header_height(width: Pixels) -> Pixels {
    if width <= px(725.) { px(65.) } else { px(76.) }
}

pub fn tab(event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App) {
    if event.keystroke.key == "tab" {
        if event.keystroke.modifiers.shift {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        cx.stop_propagation();
    }
}
