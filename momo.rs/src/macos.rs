pub mod collaboration;
mod trackpad;

pub use trackpad::Trackpad;

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    ptr::NonNull,
};

use anyhow::{Context as _, Result, ensure};
use gpui::{App, Entity, NativeView, PathPromptOptions, Task, Window, prelude::*, rgb};
use image::RgbaImage;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSCursor, NSView};
use objc2_quartz_core::CAMetalLayer;

use crate::{
    document::{Document, format},
    paint::{MainWindow, Paint, Resources},
    renderer::{Renderer, encode_png},
};

pub struct Canvas {
    pub view: NativeView,
    // Drop after the view: Trackpad retains the NSWindow GPUI needs to detach it.
    pub trackpad: Trackpad,
}

// GPUI 0.3 has no hidden cursor style. AppKit counts hide calls, so each
// brush preview owns one hide until it leaves the workspace or the window closes.
pub struct HiddenCursor(());

impl HiddenCursor {
    pub fn hide() -> Self {
        NSCursor::hide();
        Self(())
    }
}

impl Drop for HiddenCursor {
    fn drop(&mut self) {
        NSCursor::unhide();
    }
}

pub fn open_editor(
    window: &mut Window,
    cx: &mut App,
    assets: Option<PathBuf>,
    server: Option<collaboration::Server>,
) -> Entity<MainWindow> {
    window.set_window_title("Momo Post");
    cx.set_reduce_motion(
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion(),
    );
    let editor = editor(window, cx, assets);
    if let (Ok(paint), Some(server)) = (&editor, server) {
        paint.update(cx, |paint, cx| paint.set_collaboration(Some(server), cx));
    }
    cx.new(|_| MainWindow(editor))
}

fn asset_root() -> Result<PathBuf> {
    let adjacent = std::env::current_exe()?
        .canonicalize()?
        .with_file_name("assets");
    if adjacent.is_dir() {
        Ok(adjacent)
    } else {
        Ok("assets".into())
    }
}

fn editor(window: &mut Window, cx: &mut App, assets: Option<PathBuf>) -> Result<Entity<Paint>> {
    let root = assets.map_or_else(asset_root, Ok)?;
    let resources = Resources::load(cx, |path| {
        let file = root.join(path);
        std::fs::read(&file)
            .with_context(|| format!("Check {} or pass --assets <directory>", file.display()))
    })?;
    let instance = wgpu::Instance::default();
    let (view, surface) = attach_canvas(&instance, window, cx)?;
    let renderer =
        pollster::block_on(Renderer::new(&instance, surface)).context("Cannot start Metal")?;
    let trackpad = trackpad::install(window, cx)?;
    Paint::new(Canvas { view, trackpad }, renderer, resources, window, cx)
}

fn attach_canvas(
    instance: &wgpu::Instance,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<(NativeView, wgpu::Surface<'static>)> {
    let view = NSView::new(MainThreadMarker::new().expect("GPUI windows run on the main thread"));
    let layer = CAMetalLayer::new();
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);

    // SAFETY: The NSView is live and unattached. GPUI retains it and manages its frame.
    let native = unsafe { NativeView::new(NonNull::from(&*view).cast(), window, cx)? };
    native.set_background(rgb(momo_ui::theme::DESK), cx);
    // SAFETY: wgpu's Metal backend retains this CAMetalLayer. It belongs to the
    // child view, so presentation never targets GPUI's own window layer.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            NonNull::from(&*layer).cast().as_ptr(),
        ))?
    };
    Ok((native, surface))
}

fn read_stamp(path: &Path) -> Result<Document> {
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(format::MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    format::decode(&data)
}

pub fn open(cx: &App) -> Task<Result<Option<(Document, PathBuf)>>> {
    let selected = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Open stamp".into()),
    });
    cx.spawn(async move |cx| {
        let Some(path) = selected.await??.and_then(|mut paths| paths.pop()) else {
            return Ok(None);
        };
        cx.background_spawn(async move {
            let doc = read_stamp(&path).with_context(|| path.display().to_string())?;
            Ok(Some((doc, path)))
        })
        .await
    })
}

fn write_stamp(path: &Path, data: &[u8]) -> Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing parent directory")?)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn destination(
    cx: &App,
    current: Option<PathBuf>,
    extension: &'static str,
) -> impl Future<Output = Result<Option<PathBuf>>> + use<> {
    let picker = current.is_none().then(|| {
        let root = std::env::home_dir().unwrap_or_default();
        cx.prompt_for_new_path(&root, Some(&format!("My stamp.{extension}")))
    });
    async move {
        let path = if let Some(picker) = picker {
            picker.await??
        } else {
            current
        };
        let Some(path) = path else { return Ok(None) };
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)),
            "Use a .{extension} filename and save again."
        );
        Ok(Some(path))
    }
}

pub fn save(
    cx: &App,
    current: Option<PathBuf>,
    bytes: Task<Result<Vec<u8>>>,
) -> Task<Result<Option<PathBuf>>> {
    let destination = destination(cx, current, "momo");
    cx.background_spawn(async move {
        let Some(path) = destination.await? else {
            return Ok(None);
        };
        write_stamp(&path, &bytes.await?)
            .with_context(|| format!("Cannot save {}", path.display()))?;
        Ok(Some(path))
    })
}

pub fn export_png(
    cx: &App,
    snapshot: impl Future<Output = Result<RgbaImage>> + Send + 'static,
    animation: futures_channel::oneshot::Receiver<()>,
) -> Task<Result<Option<RgbaImage>>> {
    let encoded = cx.background_spawn(async move {
        let image = snapshot.await?;
        let png = encode_png(&image)?;
        Ok::<_, anyhow::Error>((image, png))
    });
    cx.spawn(async move |cx| {
        // Creating the first NSSavePanel blocks the main thread, even before we await it.
        animation.await?;
        let picker = cx.update(|cx| destination(cx, None, "png"));
        let Some(path) = picker.await? else {
            return Ok(None);
        };
        let (image, png) = encoded.await?;
        cx.background_spawn(async move {
            write_stamp(&path, &png).with_context(|| format!("Cannot save {}", path.display()))
        })
        .await?;
        Ok(Some(image))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Command, History};
    use std::fs;

    #[gpui::test]
    fn png_picker_waits_for_the_last_button_frame(cx: &mut gpui::TestAppContext) {
        use momo_ui::{Kit, Robot, SaveAnimation};
        use std::time::Duration;

        struct Header(Kit, SaveAnimation);
        impl Render for Header {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                self.0
                    .controls(|_, _, _| ())
                    .header(false, false, Robot::Off, &self.1, window, cx)
            }
        }

        let mut animation = SaveAnimation::default();
        let export =
            cx.update(|cx| export_png(cx, async { Ok(RgbaImage::new(1, 1)) }, animation.play(cx)));
        let window = cx.add_window(|_, cx| {
            let kit = Kit::load(cx, |path| Ok(fs::read(Path::new("assets").join(path))?)).unwrap();
            Header(kit, animation)
        });
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path());

        // The stars finish at 500 ms, but the icon is still sliding until 550 ms.
        for (elapsed_ms, finished) in [(520, false), (60, true)] {
            cx.executor()
                .advance_clock(Duration::from_millis(elapsed_ms));
            assert!(!cx.did_prompt_for_new_path());
            window
                .update(cx, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap();
            cx.run_until_parked();
            assert_eq!(cx.did_prompt_for_new_path(), finished);
        }
        cx.simulate_new_path_selection(|_| None);
        assert!(
            cx.foreground_executor()
                .block_test(export)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn save_reopen_edit_and_replace() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stamp.momo");
        let mut history = History::new(read_stamp(Path::new("tests/fixtures/v1.momo"))?);
        history.execute(Command::SetBorder("hearts-v1".into()));
        write_stamp(&path, &format::encode(history.document())?)?;
        let mut reopened = History::new(read_stamp(&path)?);
        assert_eq!(reopened.document(), history.document());
        reopened.execute(Command::Clear);
        write_stamp(&path, &format::encode(reopened.document())?)?;
        assert_eq!(read_stamp(&path)?, *reopened.document());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn cannot_truncate_an_existing_file_if_the_sibling_write_fails() -> Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stamp.momo");
        fs::write(&path, b"original")?;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500))?;
        let write = write_stamp(&path, b"replacement");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
        assert!(write.is_err());
        assert_eq!(fs::read(&path)?, b"original");
        Ok(())
    }
}
