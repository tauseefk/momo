mod camera;
#[cfg(target_os = "macos")]
pub mod collaboration;
mod files;
mod input;
#[cfg(any(target_arch = "wasm32", test))]
mod touch;

use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context as _, Result};
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Pixels, Render, RenderImage, Window, div,
    prelude::*, px, rgb,
};
use momo_ui::{
    Choice, Kit, SaveAnimation, Tools, border_picker, desk,
    theme::{MILK, border_preview, text},
};

use crate::{
    ClearCanvas,
    assets::{BORDERS, BorderImages},
    document::{Batch, Command, Stroke},
    host::{Canvas, HiddenCursor},
    renderer::Renderer,
};
use camera::Camera;
use files::{Next, Session};
use input::Drag;

pub struct MainWindow(pub Result<Entity<Paint>>);

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.0 {
            Ok(editor) => editor.clone().into_any_element(),
            Err(error) => text()
                .size_full()
                .bg(rgb(MILK))
                .p(px(32.))
                .child(format!("Momo Post could not start.\n\n{error:#}"))
                .on_action(|_: &crate::Quit, window, _| window.remove_window())
                .into_any_element(),
        }
    }
}

pub struct Resources {
    kit: Kit,
    images: BorderImages,
    previews: BTreeMap<&'static str, Arc<RenderImage>>,
    errors: Vec<String>,
}

impl Resources {
    pub fn load(cx: &App, mut read: impl FnMut(&str) -> Result<Vec<u8>>) -> Result<Self> {
        let kit = Kit::load(cx, &mut read)?;
        let mut images = BorderImages::default();
        let mut errors = Vec::new();
        let mut previews = BTreeMap::new();
        for preset in BORDERS {
            let bytes = read(preset.path);
            match images.load(preset.id, bytes.as_deref().ok()) {
                Ok(image) => {
                    previews.insert(preset.id, border_preview(image));
                }
                Err(error) => errors.push(error.to_string()),
            }
        }
        Ok(Self {
            kit,
            images,
            previews,
            errors,
        })
    }
}

enum Change {
    Finished(Stroke),
    Batch(Batch),
    Undo,
    Redo,
}

pub struct Paint {
    canvas: Canvas,
    renderer: Renderer,
    resources: Resources,
    camera: Camera,
    session: Session,
    focus: FocusHandle,
    tools: Tools,
    borders_open: bool,
    message: Option<String>,
    save_animation: SaveAnimation,
    mailed_stamp: Option<Arc<RenderImage>>,
    space: bool,
    hovered: bool,
    hidden_cursor: Option<HiddenCursor>,
    drag: Option<Drag>,
    #[cfg(target_os = "macos")]
    sharing: Option<gpui::Subscription>,
    #[cfg(target_os = "macos")]
    sharing_failures: usize,
    #[cfg(target_arch = "wasm32")]
    touches: touch::Touches,
}

impl Paint {
    pub fn new(
        canvas: Canvas,
        mut renderer: Renderer,
        resources: Resources,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<gpui::Entity<Self>> {
        let session = Session::default();
        let border = resources
            .images
            .get(session.history.document().border())
            .with_context(|| resources.errors.join("\n"))?;
        renderer.set_border(border)?;
        Ok(cx.new(|cx: &mut Context<Self>| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            #[cfg(target_os = "macos")]
            {
                let entity = cx.weak_entity();
                window.on_window_should_close(cx, move |window, cx| {
                    let _ = entity.update(cx, |this, cx| this.request(Next::Close, window, cx));
                    false
                });
                // AppKit can exit before GPUI drops the editor.
                cx.on_app_quit(|paint, _| {
                    paint.sharing = None;
                    std::future::ready(())
                })
                .detach();
            }
            #[cfg(target_arch = "wasm32")]
            crate::host::listen_for_touches(window, cx);
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.hidden_cursor = None;
                    this.space = false;
                    #[cfg(target_os = "macos")]
                    this.canvas.trackpad.cancel_pinch();
                    #[cfg(target_arch = "wasm32")]
                    this.cancel_touches(window, cx);
                    this.finish_drag();
                    cx.notify();
                }
            })
            .detach();
            let message = resources.errors.first().cloned();
            Self {
                canvas,
                renderer,
                resources,
                session,
                focus,
                message,
                save_animation: SaveAnimation::default(),
                mailed_stamp: None,
                camera: Camera::new(Bounds::default()),
                tools: Tools::default(),
                borders_open: false,
                space: false,
                hovered: false,
                hidden_cursor: None,
                drag: None,
                #[cfg(target_os = "macos")]
                sharing: None,
                #[cfg(target_os = "macos")]
                sharing_failures: 0,
                #[cfg(target_arch = "wasm32")]
                touches: touch::Touches::default(),
            }
        }))
    }

    fn apply(&mut self, change: Change) -> Result<()> {
        let history = &mut self.session.history;
        let drawing = history.drawing_revision();
        let border = history.document().border().to_owned();
        match change {
            Change::Finished(stroke) => {
                // The live gesture already painted its final segments. Replay only on rejection.
                if let Err(error) = history.execute_batch(vec![Command::Stroke(stroke)]) {
                    self.renderer.brush.replay(history.document().strokes());
                    return Err(error);
                }
                return Ok(());
            }
            Change::Batch(batch) => {
                for (i, command) in batch.commands.iter().enumerate() {
                    if let Command::SetBorder(id) = command {
                        anyhow::ensure!(
                            self.resources.images.get(id).is_some(),
                            "line {}: unavailable border {id:?}",
                            i + 1
                        );
                    }
                }
                history.execute_batch(batch)?;
            }
            Change::Undo => {
                history.undo();
            }
            Change::Redo => {
                history.redo();
            }
        }
        let document = history.document();
        if document.border() != border {
            let pixels = self
                .resources
                .images
                .get(document.border())
                .expect("history only references loaded borders");
            self.renderer
                .set_border(pixels)
                .expect("validated border dimensions");
        }
        if history.drawing_revision() != drawing {
            self.renderer.brush.replay(document.strokes());
        }
        Ok(())
    }

    fn edit(&mut self, change: Change) {
        if let Err(error) = self.apply(change) {
            self.message = Some(error.to_string());
        }
    }

    fn choose(&mut self, choice: &Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.message = None;
        self.finish_drag();
        self.mailed_stamp = None;
        self.borders_open = *choice == Choice::Borders && !self.borders_open;
        match *choice {
            Choice::Borders if self.borders_open => {
                self.message = self.resources.errors.first().cloned();
            }
            Choice::Borders => (),
            Choice::New => self.request(Next::New, window, cx),
            Choice::Open => self.request(Next::Open, window, cx),
            #[cfg(target_os = "macos")]
            Choice::ToggleCollaboration => self.toggle_collaboration(cx),
            Choice::Save | Choice::SaveAs => self.save(*choice, None, window, cx),
            Choice::Export => self.export_png(cx),
            Choice::Pen => self.tools.erasing = false,
            Choice::Eraser => self.tools.erasing = true,
            Choice::Diameter(d) => self.tools.diameter = d,
            Choice::Ink(ink) => {
                self.tools.ink = ink;
                self.tools.erasing = false;
            }
            Choice::Clear => self.edit(Change::Batch(vec![Command::Clear].into())),
            Choice::Undo => self.edit(Change::Undo),
            Choice::Redo => self.edit(Change::Redo),
            Choice::Border(index) => {
                let border = Command::SetBorder(BORDERS[index].id.into());
                self.edit(Change::Batch(vec![border].into()));
            }
        }
        cx.notify();
    }

    fn present(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Pixels> {
        if bounds.is_empty() {
            self.hidden_cursor = None;
            return None;
        }
        let scale = window.scale_factor();
        let size = bounds.size.to_device_pixels(scale);
        if let Err(error) = self.renderer.draw(
            size.width.into(),
            size.height.into(),
            self.camera.quad_rect(bounds),
            scale,
            [10., 10. - f32::from(bounds.top())],
        ) {
            let message = error.to_string();
            if self.message.as_ref() != Some(&message) {
                self.message = Some(message);
                cx.notify();
            }
        }
        if self.hovered
            && !self.space
            && window.is_window_active()
            && bounds.contains(&window.mouse_position())
        {
            self.hidden_cursor.get_or_insert_with(HiddenCursor::hide);
            Some(self.camera.scale() * f32::from(self.tools.diameter))
        } else {
            self.hidden_cursor = None;
            None
        }
    }
}

impl Render for Paint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let history = &self.session.history;
        let (undo, redo) = (history.can_undo(), history.can_redo());
        let border = history.document().border();
        let previews = &self.resources.previews;
        window.set_window_edited(history.is_dirty());
        let ui = self.resources.kit.controls(cx.listener(Self::choose));
        let column = || {
            div()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .w_full()
                .flex_1()
                .min_h_0()
        };
        let workspace = column().overflow_hidden();
        #[cfg(target_os = "macos")]
        let workspace = workspace.child(div().absolute().inset_0().child(self.canvas.view.clone()));
        let workspace = workspace.when_some(self.mailed_stamp.as_ref(), |s, stamp| {
            s.child(momo_ui::mail_backdrop(stamp, width))
        });
        let fit = column()
            .child(Self::canvas_overlay(cx))
            .when_some(self.message.clone(), |s, message| {
                s.child(
                    text()
                        .absolute()
                        .top_0()
                        .w_full()
                        .occlude()
                        .p(px(6.))
                        .text_center()
                        .bg(rgb(MILK))
                        .child(message),
                )
            })
            .when(self.borders_open, |s| {
                s.child(
                    border_picker().children(BORDERS.iter().enumerate().map(|(i, preset)| {
                        ui.border(
                            i,
                            preset.name,
                            previews.get(preset.id).cloned(),
                            border == preset.id,
                        )
                    })),
                )
            });
        let preview = previews[border].clone();
        let tray = ui
            .tools(width, self.tools, preview, self.borders_open)
            .occlude()
            .mb(px(20.));
        text()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_action(
                cx.listener(|this, _: &crate::Open, w, cx| this.choose(&Choice::Open, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::Save, w, cx| this.choose(&Choice::Save, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::SaveAs, w, cx| this.choose(&Choice::SaveAs, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::Undo, w, cx| this.choose(&Choice::Undo, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::Redo, w, cx| this.choose(&Choice::Redo, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ClearCanvas, w, cx| this.choose(&Choice::Clear, w, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::Quit, w, cx| this.request(Next::Close, w, cx)))
            .when(cfg!(target_os = "macos"), |s| s.child(desk()))
            .child(ui.header(
                undo,
                redo,
                #[cfg(target_os = "macos")]
                self.robot(),
                &self.save_animation,
                window,
                cx,
            ))
            .child(workspace.child(self.input(cx)).child(fit).child(tray))
            .when_some(self.mailed_stamp.clone(), |s, stamp| {
                let editor = cx.weak_entity();
                s.child(momo_ui::mail_stamp(stamp, move |cx| {
                    let _ = editor.update(cx, |this, _| this.mailed_stamp = None);
                }))
            })
    }
}
