use gpui::{App, Div, FontWeight, Image, ImageFormat, RenderImage, div, img, prelude::*, px, rgb};
use std::{collections::HashMap, sync::Arc};

pub const COCOA: u32 = 0x50343b;
pub const MILK: u32 = 0xfffdf5;
pub const BLUSH: u32 = 0xff91a6;
pub const HONEY: u32 = 0xffda75;
pub const PAPER: u32 = 0xfff0bc;
pub const DESK: u32 = 0xe2ebff;
pub const DOT: u32 = 0xbdccec;
pub const INKS: [(&str, u32); 9] = [
    ("Cocoa", COCOA),
    ("Berry", 0xf15f72),
    ("Blush", BLUSH),
    ("Apricot", 0xffac66),
    ("Honey", HONEY),
    ("Mint", 0x77cbb4),
    ("Sky", 0x87b6ff),
    ("Lilac", 0xb59aee),
    ("Milk", MILK),
];
pub const TIPS: [(&str, u16, f32); 3] = [("Fine", 8, 5.), ("Medium", 18, 10.), ("Broad", 40, 18.)];

pub fn text() -> Div {
    div()
        .font_family("Nunito")
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_size(px(15.))
        .text_color(rgb(COCOA))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Logo,
    Pen,
    Eraser,
    Undo,
    Redo,
    New,
    Export,
    Save,
    Load,
    #[cfg(target_os = "macos")]
    Robot,
    #[cfg(target_os = "macos")]
    RobotOff,
    Clear,
}

pub const FONT: &str = "fonts/Nunito-ExtraBold.ttf";
pub const ICONS: &[(Icon, &str)] = &[
    (Icon::Logo, "icons/logo.png"),
    (Icon::Pen, "icons/pen.png"),
    (Icon::Eraser, "icons/eraser.png"),
    (Icon::Undo, "icons/undo.png"),
    (Icon::Redo, "icons/redo.png"),
    (Icon::New, "icons/new.png"),
    (Icon::Export, "icons/export.png"),
    (Icon::Save, "icons/save.png"),
    (Icon::Load, "icons/file.png"),
    #[cfg(target_os = "macos")]
    (Icon::Robot, "icons/robot.png"),
    #[cfg(target_os = "macos")]
    (Icon::RobotOff, "icons/robot-off.png"),
    (Icon::Clear, "icons/clear.png"),
];

pub fn border_preview(image: &image::RgbaImage) -> Arc<RenderImage> {
    // The upper left shows the trim without the denomination on the right.
    let side = image.width() / 8;
    render_image(image::imageops::crop_imm(image, 0, 0, side, side).to_image())
}

pub fn render_image(mut image: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI RenderImage uses BGRA.
    }
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}

pub struct Kit(HashMap<Icon, Arc<RenderImage>>);

impl Kit {
    pub fn load(
        cx: &App,
        mut read: impl FnMut(&str) -> anyhow::Result<Vec<u8>>,
    ) -> anyhow::Result<Self> {
        cx.text_system().add_fonts(vec![read(FONT)?.into()])?;
        let mut icons = HashMap::new();
        for &(icon, path) in ICONS {
            let image = Image::from_bytes(ImageFormat::Png, read(path)?);
            icons.insert(icon, image.to_image_data(cx.svg_renderer())?);
        }
        Ok(Self(icons))
    }

    pub fn icon(&self, icon: Icon, width: f32) -> gpui::Img {
        let height = if icon == Icon::Logo {
            width * 57. / 270.
        } else {
            width
        };
        img(self.0[&icon].clone())
            .w(px(width))
            .h(px(height))
            .flex_none()
    }
}
