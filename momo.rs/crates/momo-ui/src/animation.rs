use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use futures_channel::oneshot;
use gpui::{
    Animation, AnimationExt, App, Bounds, BoxShadow, ContentMask, Div, PathBuilder, Pixels, Point,
    RenderImage, Stateful, Window, canvas, deferred, div, ease_in_out, fill, point, prelude::*, px,
    rgb, size,
};

#[cfg(target_os = "macos")]
use crate::Robot;
use crate::{
    Choice, Controls, Icon, desk, header_height,
    theme::{BLUSH, COCOA, HONEY, MILK},
};

const MAIL_MS: u64 = 1560;
const BURST_MS: u64 = 500;
const SLIDE_MS: u64 = 550;

#[derive(Default)]
pub struct SaveAnimation {
    press: usize,
    done: Rc<Cell<Option<oneshot::Sender<()>>>>,
}

impl SaveAnimation {
    pub fn play(&mut self, cx: &App) -> oneshot::Receiver<()> {
        let (done, finished) = oneshot::channel();
        if cx.reduce_motion() {
            let _ = done.send(());
        } else {
            self.press += 1;
            self.done = Rc::new(Cell::new(Some(done)));
        }
        finished
    }
}

// Let GPUI schedule the frames, but choreograph the beats in milliseconds.
fn timeline(duration: u64) -> Animation {
    Animation::new(Duration::from_millis(duration)).with_easing(move |t| t * duration as f32)
}

fn phase(ms: f32, delay: f32, duration: f32) -> f32 {
    ((ms - delay) / duration).clamp(0., 1.)
}

fn pop(ms: f32, delay: f32, rise: f32, fall: f32) -> f32 {
    ease_in_out(phase(ms, delay, rise)) - ease_in_out(phase(ms, delay + rise, fall))
}

impl Controls<'_> {
    #[cfg(target_os = "macos")]
    pub(super) fn robot_button(&self, state: Robot) -> Stateful<Div> {
        const SIDE: f32 = 24.;
        let button = self
            .button("Local collaboration", Choice::ToggleCollaboration, true)
            .aria_toggled((state == Robot::Sharing).into())
            .aria_description("Allow apps running as you to read and edit stamps in this window.");
        if state == Robot::Off {
            return button.child(self.kit.icon(Icon::RobotOff, SIDE));
        }
        if let Robot::Failed(attempt) = state {
            let robot = self.kit.icon(Icon::RobotOff, SIDE).relative();
            let shake = robot.with_animation(
                ("robot-shake", attempt),
                Animation::new(Duration::from_millis(360)),
                |icon, t| {
                    let offset = -5. * (1. - t) * (3. * std::f32::consts::TAU * t).sin();
                    icon.left(px(offset))
                },
            );
            return button
                .aria_label("Local collaboration. Sharing failed. Try again.")
                .child(shake);
        }

        let robot = self.kit.icon(Icon::Robot, SIDE).absolute().with_animation(
            "robot-bounce",
            timeline(BURST_MS),
            |icon, ms| {
                let scale = 1. + 0.35 * pop(ms, 0., 140., 140.) - 0.1 * pop(ms, 205., 75., 120.);
                icon.size(px(SIDE * scale))
            },
        );
        button.relative().child(robot).child(stars("robot-stars"))
    }

    pub(super) fn save_button(&self, tiny: bool, animation: &SaveAnimation) -> Stateful<Div> {
        let press = animation.press;
        let button = self
            .raised("Save image as PNG", Choice::Export)
            .ml(px(4.))
            .when(tiny, |b| b.px(px(6.)));
        let icon = self.kit.icon(Icon::Export, 20.);
        let button = if press == 0 {
            button.child(icon)
        } else {
            button
                .relative()
                .child(save_picture(icon, animation))
                .child(stars(("save-stars", press)))
        };
        button.when(!tiny, |b| b.child("Save"))
    }
}

fn save_picture(icon: gpui::Img, animation: &SaveAnimation) -> Div {
    let press = animation.press;
    let done = animation.done.clone();
    let slot = div()
        .absolute()
        .top(px(20.))
        .h(px(4.))
        .rounded_full()
        .bg(rgb(COCOA))
        .with_animation(("save-slot", press), timeline(300), |slot, ms| {
            let open = ease_in_out(phase(ms, 0., 65.)) - ease_in_out(phase(ms, 205., 95.));
            let width = px(24. * open);
            slot.left(px(10.) - width / 2.).w(width).opacity(open)
        });
    let slide = icon.absolute().with_animation(
        ("save-slide", press),
        timeline(SLIDE_MS),
        move |icon, ms| {
            // GPUI can render the final frame again on subsequent redraws.
            if ms >= SLIDE_MS as f32
                && let Some(done) = done.take()
            {
                let _ = done.send(());
            }
            if ms < 330. {
                return icon.top(px(22. * ease_in_out(phase(ms, 40., 165.))));
            }
            let appear = ease_in_out(phase(ms, 330., 220.));
            let inset = px(6. * (1. - appear));
            icon.left(inset)
                .top(inset)
                .size(px(20.) - inset * 2.)
                .opacity(appear)
        },
    );
    // Clip at the slot's center without moving the label or the hit area.
    div()
        .relative()
        .size(px(20.))
        .flex_none()
        .child(slot)
        .child(
            div()
                .absolute()
                .inset_0()
                .bottom(-px(2.))
                .overflow_hidden()
                .child(slide),
        )
}

fn stars(id: impl Into<gpui::ElementId>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .with_animation(id, timeline(BURST_MS), |layer, ms| {
            layer.when(ms < BURST_MS as f32, |s| s.child(burst(ms)))
        })
}

fn burst(ms: f32) -> impl IntoElement {
    deferred(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                // Emit from the perimeter of both the labeled and compact buttons.
                for (x, y, dx, dy, radius, delay, color) in [
                    (0.07, 0.18, -16., -15., 6., 0., HONEY),
                    (0.44, 0.04, -4., -14., 4., 65., MILK),
                    (0.87, 0.12, 18., -14., 6., 30., BLUSH),
                    (0.96, 0.73, 17., 16., 5., 95., HONEY),
                    (0.61, 0.94, 3., 19., 6., 10., MILK),
                    (0.17, 0.89, -12., 17., 5., 60., BLUSH),
                ] {
                    let p = phase(ms, delay, 400.);
                    let travel = 1. - (1. - p).powi(3);
                    let start =
                        bounds.origin + point(bounds.size.width * x, bounds.size.height * y);
                    let margin = px(radius + 4.);
                    let flight = point(
                        px(dx).min(window.viewport_size().width - start.x - margin),
                        px(dy).max(margin - start.y),
                    );
                    let at = start + flight * travel;
                    sparkle(window, at, radius * pop(p, 0., 0.32, 0.68), color);
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

fn sparkle(window: &mut Window, at: Point<Pixels>, radius: f32, color: u32) {
    if radius < 1. {
        return;
    }
    for (r, ink) in [(radius + 3., COCOA), (radius, color)] {
        let p = |x, y| at + point(px(x * r), px(y * r));
        let mut star = PathBuilder::fill();
        star.move_to(p(0., -1.15));
        star.curve_to(p(1., 0.), p(0.16, -0.16));
        star.curve_to(p(0., 1.15), p(0.16, 0.16));
        star.curve_to(p(-1., 0.), p(-0.16, 0.16));
        star.curve_to(p(0., -1.15), p(-0.16, -0.16));
        star.close();
        window.paint_path(star.build().expect("closed sparkle"), rgb(ink));
    }
}

fn fade(ms: f32) -> f32 {
    ease_in_out(phase(ms, 20., 195.)) - ease_in_out(phase(ms, 1330., 230.))
}

/// Fade out the original drawing beneath the tool tray while its copy flies.
pub fn mail_backdrop(stamp: &RenderImage, width: Pixels) -> impl IntoElement + use<> {
    div()
        .absolute()
        .inset_0()
        .top(-header_height(width))
        .child(desk())
        .with_animation(("mail-desk", stamp.id.0), timeline(MAIL_MS), |layer, ms| {
            layer.opacity(fade(ms))
        })
}

/// A paint-only layer. The next stroke can start before the stamp finishes falling.
pub fn mail_stamp(
    stamp: Arc<RenderImage>,
    done: impl Fn(&mut App) + Clone + 'static,
) -> impl IntoElement {
    div().absolute().inset_0().with_animation(
        ("mail-stamp", stamp.id.0),
        timeline(MAIL_MS),
        move |layer, ms| {
            let stamp = stamp.clone();
            let done = done.clone();
            layer.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        if ms >= MAIL_MS as f32 {
                            done(cx);
                        } else {
                            paint_mail(window, bounds, stamp, ms);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        },
    )
}

fn paint_mail(window: &mut Window, screen: Bounds<Pixels>, stamp: Arc<RenderImage>, ms: f32) {
    window.paint_quad(fill(screen, rgb(0x332842).alpha(0.28 * fade(ms))));
    let center = screen.center();
    let width = (screen.size.width * 0.65)
        .min(screen.size.height * 0.47)
        .min(px(375.));
    let pixels = stamp.size(0);
    let height = width * (pixels.height.0 as f32 / pixels.width.0 as f32);

    let enter = 1. - (1. - phase(ms, 145., 365.)).powi(3);
    let squash = pop(ms, 325., 85., 100.);
    let tada = pop(ms, 405., 155., 185.) - 0.2 * pop(ms, 745., 55., 80.);
    let lift = pop(ms, 885., 115., 140.);
    let fall = phase(ms, 1000., 385.).powf(1.65);
    let scale = 0.84 + 0.16 * enter + 0.16 * tada - 0.2 * ease_in_out(phase(ms, 945., 240.));
    let slot_y = screen.bottom() - px(24.);
    let y = center.y - (center.y - screen.top() + height * 0.55) * (1. - enter)
        + height * (0.045 * squash - 0.045 * tada - 0.065 * lift)
        + (slot_y - center.y + height * 0.46) * fall;
    let bounds = Bounds::centered_at(
        point(center.x, y),
        size(
            width * (scale + 0.055 * squash),
            height * (scale - 0.08 * squash),
        ),
    );

    let open = ease_in_out(phase(ms, 825., 205.)) - ease_in_out(phase(ms, 1385., 175.));
    if open > 0. {
        let at = point(center.x, slot_y + px(52.) * (1. - open));
        let slot = Bounds::centered_at(at, size(width * 0.96, px(14.)));
        let mut mailbox = slot.dilate(px(18.));
        mailbox.size.height += px(24.);
        window.paint_drop_shadows(
            mailbox,
            px(23.).into(),
            &[BoxShadow::new(px(0.), -px(3.), rgb(COCOA).alpha(0.26).into()).blur_radius(px(10.))],
        );
        window.paint_quad(
            fill(mailbox, rgb(BLUSH))
                .corner_radii(px(23.))
                .border_widths(px(3.))
                .border_color(rgb(COCOA)),
        );
        window.paint_quad(fill(slot, rgb(COCOA)).corner_radii(px(7.)));
    }
    let mask = ContentMask {
        bounds: Bounds::from_corners(screen.origin, point(screen.right(), slot_y)),
    };
    window.with_content_mask(Some(mask), |window| {
        let shadow =
            BoxShadow::new(px(0.), px(10.), rgb(0x301a32).alpha(0.42).into()).blur_radius(px(14.));
        window.paint_drop_shadows(bounds.inset(px(3.)), px(10.).into(), &[shadow]);
        let _ = window.paint_image(bounds, bounds, Default::default(), stamp, 0, false);
    });
    for (x, y, radius, delay, color) in [
        (-0.59, -0.48, 17., 410., HONEY),
        (-0.66, -0.27, 8., 480., MILK),
        (0.6, -0.32, 13., 470., MILK),
        (0.55, 0.48, 16., 510., HONEY),
        (-0.48, 0.58, 10., 530., BLUSH),
        (0.37, -0.61, 9., 400., BLUSH),
    ] {
        let spread = 1. + 0.17 * phase(ms, delay, 430.);
        let at = center + point(width * x, height * y) * spread;
        sparkle(window, at, radius * pop(ms, delay, 140., 290.), color);
    }
}
