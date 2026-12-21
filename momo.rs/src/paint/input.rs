use crate::{
    document::{HEIGHT, INSET, Tool, WIDTH},
    renderer::LiveStroke,
};
use gpui::{
    Context, CursorStyle, HitboxBehavior, HoverListenerMode, KeyDownEvent, KeyUpEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent,
    ScrollSource, Window, canvas, div, prelude::*, px,
};

use super::{Change, Paint};

pub(super) enum Drag {
    Pan(Point<Pixels>),
    Stroke(LiveStroke),
}

fn on_paper([x, y]: [f32; 2]) -> bool {
    (f32::from(INSET)..f32::from(WIDTH - INSET)).contains(&x)
        && (f32::from(INSET)..f32::from(HEIGHT - INSET)).contains(&y)
}

impl Paint {
    pub(super) fn finish_drag(&mut self) {
        if let Some(Drag::Stroke(live)) = self.drag.take() {
            let stroke = self.renderer.brush.finish(live);
            self.edit(Change::Finished(stroke));
        }
    }

    fn start_drag(
        &mut self,
        position: Point<Pixels>,
        touch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.borders_open = false;
        self.mailed_stamp = None;
        self.hovered = !touch;
        self.focus.focus(window, cx);
        self.finish_drag();
        let at = self.camera.position(position);
        let paper = on_paper(at);
        if self.space || (touch && !paper) {
            self.drag = Some(Drag::Pan(position));
        } else if paper {
            let tool = if self.tools.erasing {
                Tool::Eraser
            } else {
                Tool::Pen(self.tools.ink)
            };
            let diameter = f32::from(self.tools.diameter);
            self.drag = Some(Drag::Stroke(self.renderer.brush.start(at, tool, diameter)));
        }
    }

    fn drag_to(&mut self, position: Point<Pixels>) {
        match &mut self.drag {
            Some(Drag::Pan(previous)) => {
                self.camera.pan(position - *previous);
                *previous = position;
            }
            Some(Drag::Stroke(live)) => {
                self.renderer
                    .brush
                    .extend(live, self.camera.position(position));
            }
            None => (),
        }
    }

    fn drag_outside(&mut self, position: Point<Pixels>) {
        if let Some(Drag::Stroke(live)) = &mut self.drag {
            let to = self.camera.position(position);
            // Don't draw behind controls when the paper is zoomed underneath them.
            if on_paper(to) {
                self.finish_drag();
            } else {
                self.renderer.brush.extend(live, to);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn cancel_drag(&mut self) {
        if let Some(Drag::Stroke(_)) = self.drag.take() {
            self.renderer
                .brush
                .replay(self.session.history.document().strokes());
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn cancel_touches(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.touches.active() {
            self.cancel_drag();
        }
        if let Some(id) = self.touches.reset() {
            Self::control_touch(
                id,
                gpui::TouchPhase::Cancelled,
                Point::default(),
                window,
                cx,
            );
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn control_touch(
        id: gpui::TouchId,
        phase: gpui::TouchPhase,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // A tap can invoke a button's listener, which needs to borrow Paint again.
        window.defer(cx, move |window, cx| {
            let touch = gpui::TouchEvent {
                id,
                phase,
                position,
                ..Default::default()
            };
            window.dispatch_event(gpui::PlatformInput::Touch(touch), cx);
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn touch(
        &mut self,
        id: i32,
        phase: gpui::TouchPhase,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::touch::Gesture;
        use gpui::TouchPhase::{Cancelled, Ended, Moved, Started};

        let inside = self
            .canvas
            .workspace
            .as_ref()
            .is_some_and(|hitbox| hitbox.is_hovered_at(position, window));
        match self.touches.update(id, phase, position, inside) {
            Gesture::Control(id, phase) => {
                Self::control_touch(id, phase, position, window, cx);
                return;
            }
            Gesture::Ignore => return,
            Gesture::Drag(Started) => self.start_drag(position, true, window, cx),
            Gesture::Drag(phase @ (Moved | Ended)) => {
                if inside {
                    self.drag_to(position);
                } else {
                    self.drag_outside(position);
                }
                if phase == Ended {
                    self.finish_drag();
                }
            }
            Gesture::Drag(Cancelled) => self.cancel_drag(),
            Gesture::Pinch { anchor, pan, delta } => {
                self.mailed_stamp = None;
                self.camera.pinch(anchor, delta);
                self.camera.pan(pan);
            }
        }
        cx.notify();
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        momo_ui::tab(event, window, cx);
        match event.keystroke.key.as_str() {
            "escape" => {
                self.borders_open = false;
                self.mailed_stamp = None;
                self.message = None;
                self.focus.focus(window, cx);
            }
            "space" if !self.space && self.focus.is_focused(window) => {
                self.space = true;
                if self.drag.is_some() {
                    self.finish_drag();
                    self.drag = Some(Drag::Pan(window.mouse_position()));
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && self.space {
            self.space = false;
            self.finish_drag();
            cx.notify();
        }
    }

    pub(super) fn canvas_overlay(cx: &Context<Self>) -> impl IntoElement + use<> {
        let outside = cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            if this.drag.is_some() {
                this.drag_outside(event.position);
                cx.notify();
            }
        });
        canvas(
            cx.processor(|this, fit, window, cx| {
                // Fit above the tray, but draw to the full workspace clip below the header.
                this.camera.resize(fit);
                let surface = window.content_mask().bounds;
                let hitbox = window.insert_hitbox(surface, HitboxBehavior::Normal);
                let id = hitbox.id;
                #[cfg(target_arch = "wasm32")]
                this.canvas.place(hitbox);
                (id, this.present(surface, window, cx))
            }),
            move |_, (id, diameter), window, _| {
                // Include drags over occluding controls as well as outside the window.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && event.dragging() && !id.is_hovered(window) {
                        outside(event, window, cx);
                    }
                });
                if let Some(diameter) = diameter {
                    momo_ui::brush_cursor(window, window.mouse_position(), diameter);
                }
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let cursor = if matches!(self.drag, Some(Drag::Pan(_))) {
            CursorStyle::ClosedHand
        } else if self.space {
            CursorStyle::OpenHand
        } else {
            CursorStyle::Arrow
        };
        div()
            .id("workspace")
            .absolute()
            .inset_0()
            .occlude()
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.start_drag(event.position, false, window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.hovered = true;
                if event.dragging() {
                    this.drag_to(event.position);
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.drag_to(event.position);
                    this.finish_drag();
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    if this.drag.is_some() {
                        this.drag_outside(event.position);
                        this.finish_drag();
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                // On the web, GPUI touch scrolls can only originate on controls.
                // Their momentum must not pan the paper after a dialog closes.
                #[cfg(target_arch = "wasm32")]
                if event.source == ScrollSource::Touch || this.touches.active() {
                    return;
                }
                let delta = event.delta.pixel_delta(px(16.));
                if event.source == ScrollSource::Touch {
                    this.finish_drag();
                    this.camera.pan(delta);
                } else {
                    #[cfg(target_os = "macos")]
                    if this.canvas.trackpad.ignore_wheel() {
                        return;
                    }
                    if delta.y == px(0.) {
                        return;
                    }
                    this.finish_drag();
                    this.camera
                        .wheel(event.position, delta.y, event.modifiers.control);
                }
                this.mailed_stamp = None;
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                this.mailed_stamp = None;
                this.hovered = true;
                this.finish_drag();
                this.camera.pinch(event.position, event.delta);
                cx.notify();
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, hovered, _, cx| {
                // GPUI retains the last in-window position on MouseExited. Only
                // resume the preview on a real pointer event, not a layout pass.
                if !hovered {
                    this.hovered = false;
                    this.hidden_cursor = None;
                    if matches!(this.drag, Some(Drag::Pan(_))) {
                        this.finish_drag();
                    }
                    cx.notify();
                }
            }))
    }
}
