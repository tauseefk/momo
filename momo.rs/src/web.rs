mod prompt;

use std::path::PathBuf;

use anyhow::{Result, anyhow, ensure};
use gpui::{
    App, Context, Hitbox, Pixels, Task, TouchPhase, Window, WindowBackgroundAppearance,
    WindowOptions, point, prelude::*,
};
use image::RgbaImage;
use js_sys::{Map, Uint8Array};
use momo_ui::theme::{FONT, ICONS};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, HtmlCanvasElement, PointerEvent};

use crate::{
    assets::BORDERS,
    document::{Document, HEIGHT, WIDTH, format},
    paint::{MainWindow, Paint, Resources},
    renderer::{self, Renderer},
};

#[wasm_bindgen(js_name = assetPaths)]
pub fn asset_paths() -> Vec<String> {
    std::iter::once(FONT)
        .chain(ICONS.iter().map(|&(_, path)| path))
        .chain(BORDERS.iter().map(|preset| preset.path))
        .map(str::to_owned)
        .collect()
}

#[wasm_bindgen]
pub async fn start(element: HtmlCanvasElement, assets: Map) -> Result<(), JsError> {
    gpui_platform::web_init();
    let instance = wgpu::util::new_instance_with_webgpu_detection(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    )
    .await;
    let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(element.clone()))?;
    let renderer = Renderer::new(&instance, surface)
        .await
        .map_err(|error| JsError::new(&error.to_string()))?;
    let canvas = Canvas {
        element,
        workspace: None,
    };
    let (ready, opened) = futures_channel::oneshot::channel();
    gpui_platform::single_threaded_web().run(move |cx| {
        crate::bind_editor_keys(cx);
        let reduced = web_sys::window()
            .and_then(|browser| {
                browser
                    .match_media("(prefers-reduced-motion: reduce)")
                    .ok()
                    .flatten()
            })
            .is_some_and(|query| query.matches());
        cx.set_reduce_motion(reduced);
        prompt::install(cx);
        let resources = Resources::load(cx, |path| {
            let data = assets.get(&path.into());
            ensure!(!data.is_undefined(), "Missing asset: {path}");
            Ok(Uint8Array::new(&data).to_vec())
        });
        let resources = match resources {
            Ok(resources) => resources,
            Err(error) => {
                let _ = ready.send(Task::ready(Err(error)));
                return;
            }
        };
        // Keep the GPUI cursor, border picker and prompts above the drawing surface.
        let options = WindowOptions {
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let result = cx.open_window(options, move |window, cx| {
            let editor = Paint::new(canvas, renderer, resources, window, cx);
            cx.new(|_| MainWindow(editor))
        });
        let _ = ready.send(result);
    });
    opened
        .await?
        .await
        .map_err(|error| JsError::new(&error.to_string()))?;
    Ok(())
}

// GPUI 0.3 only recognizes one finger. Route touches before its pointer
// listeners so a second contact can cancel either a stroke or a control tap.
pub fn listen_for_touches(window: &Window, cx: &Context<Paint>) {
    const EVENTS: [&str; 5] = [
        "pointerdown",
        "pointermove",
        "pointerup",
        "pointercancel",
        "lostpointercapture",
    ];
    let browser = web_sys::window().unwrap();
    let editor = cx.weak_entity();
    let mut target = window.to_async(cx);
    let handle = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
        if event.pointer_type() != "touch" {
            return;
        }
        let Some(canvas) = event
            .target()
            .and_then(|t| t.dyn_into::<HtmlCanvasElement>().ok())
        else {
            return;
        };
        let phase = match event.type_().as_str() {
            "pointerdown" => TouchPhase::Started,
            "pointermove" => TouchPhase::Moved,
            "pointerup" => TouchPhase::Ended,
            _ => TouchPhase::Cancelled,
        };
        let id = event.pointer_id();
        let position = point(
            Pixels::from(f64::from(event.offset_x())),
            Pixels::from(f64::from(event.offset_y())),
        );
        event.prevent_default();
        event.stop_propagation();
        if phase == TouchPhase::Started {
            let _ = canvas.set_pointer_capture(id);
        }
        let _ = editor.update_in(&mut target, |this, window, cx| {
            this.touch(id, phase, position, window, cx);
        });
    });
    for name in EVENTS {
        browser
            .add_event_listener_with_callback_and_bool(name, handle.as_ref().unchecked_ref(), true)
            .unwrap();
    }
    cx.on_release(move |_, _| {
        for name in EVENTS {
            let _ = browser.remove_event_listener_with_callback_and_bool(
                name,
                handle.as_ref().unchecked_ref(),
                true,
            );
        }
    })
    .detach();
}

pub struct Canvas {
    element: HtmlCanvasElement,
    pub workspace: Option<Hitbox>,
}

impl Canvas {
    pub fn place(&mut self, workspace: Hitbox) {
        let bounds = workspace.bounds;
        // Hitbox IDs change on redraw even when the drawing surface stays put.
        if self
            .workspace
            .replace(workspace)
            .is_some_and(|old| old.bounds == bounds)
        {
            return;
        }
        self.element.style().set_css_text(&format!(
            "left:{}px;top:{}px;width:{}px;height:{}px",
            f32::from(bounds.left()),
            f32::from(bounds.top()),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        ));
    }
}

pub struct HiddenCursor(web_sys::DomTokenList);

impl HiddenCursor {
    pub fn hide() -> Self {
        let classes = web_sys::window()
            .unwrap()
            .document()
            .unwrap()
            .body()
            .unwrap()
            .class_list();
        classes.add_1("brush").unwrap();
        Self(classes)
    }
}

impl Drop for HiddenCursor {
    fn drop(&mut self) {
        self.0.remove_1("brush").unwrap();
    }
}

#[wasm_bindgen(raw_module = "../src/files.ts")]
extern "C" {
    #[wasm_bindgen(catch, js_name = pickStamp)]
    async fn pick_stamp() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn download(name: &str, bytes: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = downloadPng)]
    async fn download_png(module: JsValue, rgba: &[u8]) -> Result<(), JsValue>;
}

pub fn open(cx: &App) -> Task<Result<Option<(Document, PathBuf)>>> {
    cx.spawn(async |_| {
        let selected = pick_stamp().await.map_err(|e| anyhow!("{e:?}"))?;
        if selected.is_undefined() {
            return Ok(None);
        }
        let file = File::from(selected);
        ensure!(
            file.size() <= f64::from(u32::try_from(format::MAX_BYTES)?),
            "Stamp exceeds 16 MiB"
        );
        let data = JsFuture::from(file.array_buffer())
            .await
            .map_err(|e| anyhow!("Cannot read stamp: {e:?}"))?;
        let doc = format::decode(&Uint8Array::new(&data).to_vec())?;
        Ok(Some((doc, file.name().into())))
    })
}

pub fn save(
    cx: &App,
    current: Option<PathBuf>,
    bytes: Task<Result<Vec<u8>>>,
) -> Task<Result<Option<PathBuf>>> {
    cx.spawn(async move |_| {
        let mut name = current.unwrap_or_else(|| "My stamp".into());
        name.set_extension("momo");
        download(&name.to_string_lossy(), &bytes.await?)
            .map_err(|e| anyhow!("Cannot download: {e:?}"))?;
        Ok(Some(name))
    })
}

pub fn export_png(
    cx: &App,
    snapshot: impl Future<Output = Result<RgbaImage>> + 'static,
    _animation: futures_channel::oneshot::Receiver<()>,
) -> Task<Result<Option<RgbaImage>>> {
    cx.spawn(async move |_| {
        let image = snapshot.await?;
        download_png(wasm_bindgen::module(), &image)
            .await
            .map_err(|error| {
                web_sys::console::error_1(&error);
                anyhow!("Your drawing is still open. Try saving again.")
            })?;
        Ok(Some(image))
    })
}

/// Called by the PNG worker, which has its own Wasm memory and no editor.
#[wasm_bindgen(js_name = encodePng)]
pub fn encode_png(rgba: Vec<u8>) -> Result<Vec<u8>, JsError> {
    let image = RgbaImage::from_raw(WIDTH.into(), HEIGHT.into(), rgba)
        .ok_or_else(|| JsError::new("Incomplete stamp snapshot"))?;
    Ok(renderer::encode_png(&image)?)
}
