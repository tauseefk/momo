//! External border catalog. Hosts read or fetch only the path returned by `border`.

use std::collections::{BTreeMap, btree_map::Entry};
use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, Limits, RgbaImage, codecs::png::PngDecoder};
use thiserror::Error;

use crate::document::{HEIGHT, INSET, WIDTH};

#[derive(Debug, PartialEq, Eq)]
pub struct Border {
    pub id: &'static str,
    pub name: &'static str,
    pub path: &'static str,
}

/// Saved documents refer to IDs, not positions. Add a new ID and path for a redesign.
pub const BORDERS: &[Border] = &[
    Border {
        id: "postage-v1",
        name: "Postage",
        path: "borders/postage-v1.png",
    },
    Border {
        id: "hearts-v1",
        name: "Hearts",
        path: "borders/hearts-v1.png",
    },
    Border {
        id: "airmail-v1",
        name: "Airmail",
        path: "borders/airmail-v1.png",
    },
];

#[derive(Debug, Error)]
pub enum BorderError {
    #[error("Unknown border ID: {0:?}")]
    UnknownId(String),
    #[error("Missing border: {0}")]
    Missing(&'static str),
    #[error("Cannot decode PNG {path}: {source}")]
    CorruptPng {
        path: &'static str,
        source: image::ImageError,
    },
    #[error("Border {path} is {width}×{height}; expected {WIDTH}×{HEIGHT}")]
    WrongSize {
        path: &'static str,
        width: u32,
        height: u32,
    },
    #[error("Border {0} needs a transparent exterior and opening with visible trim")]
    InvalidFrame(&'static str),
}

/// # Errors
/// Returns `UnknownId` unless `id` exactly matches a catalog entry.
pub fn border(id: &str) -> Result<&'static Border, BorderError> {
    BORDERS
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| BorderError::UnknownId(id.to_owned()))
}

/// One set per host asset root. Thumbnails and textures borrow the same decoded pixels.
#[derive(Default)]
pub struct BorderImages(BTreeMap<&'static str, RgbaImage>);

impl BorderImages {
    /// Reuse a successful decode. On a cache miss, `None` means the host found no file.
    ///
    /// # Errors
    /// Rejects unknown IDs and missing, corrupt, mis-sized or misaligned images.
    /// Failed loads do not populate the cache and may be retried.
    pub fn load(&mut self, id: &str, bytes: Option<&[u8]>) -> Result<&RgbaImage, BorderError> {
        let preset = border(id)?;
        let slot = match self.0.entry(preset.id) {
            Entry::Occupied(hit) => return Ok(hit.into_mut()),
            Entry::Vacant(slot) => slot,
        };
        let path = preset.path;
        let bytes = bytes.ok_or(BorderError::Missing(path))?;
        let corrupt = |source| BorderError::CorruptPng { path, source };
        let decoder =
            PngDecoder::with_limits(Cursor::new(bytes), Limits::default()).map_err(corrupt)?;
        let (width, height) = decoder.dimensions();
        if (width, height) != (u32::from(WIDTH), u32::from(HEIGHT)) {
            return Err(BorderError::WrongSize {
                path,
                width,
                height,
            });
        }
        let image = DynamicImage::from_decoder(decoder)
            .map_err(corrupt)?
            .into_rgba8();

        // Spot-check host replacements. Tests check the full opening of shipped borders.
        let inset = u32::from(INSET);
        let (x, y) = (width / 2, height / 2);
        let clear = [
            (0, 0),
            (width - 1, 0),
            (0, height - 1),
            (width - 1, height - 1),
            (x, y),
        ];
        let trim = [
            (inset, y),
            (width - inset, y),
            (x, inset),
            (x, height - inset),
        ];
        if clear.into_iter().any(|p| image[p][3] != 0) || trim.into_iter().any(|p| image[p][3] == 0)
        {
            return Err(BorderError::InvalidFrame(path));
        }
        Ok(slot.insert(image))
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&RgbaImage> {
        self.0.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};
    use std::{fs, path::Path};

    fn read(preset: &Border) -> Vec<u8> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        fs::read(root.join(preset.path)).unwrap()
    }

    #[test]
    fn v1_paths_are_stable_and_never_taken_from_a_document() {
        for id in ["postage-v1", "hearts-v1", "airmail-v1"] {
            let preset = border(id).unwrap();
            assert_eq!(preset.path, format!("borders/{id}.png"));
            assert_ne!(preset.name, "");
        }
        for id in ["unknown", "../postage-v1", "borders/postage-v1.png"] {
            assert!(matches!(border(id), Err(BorderError::UnknownId(_))));
        }
    }

    #[test]
    fn shipped_borders_share_the_same_opening_and_transparent_exterior() {
        let mut images = BorderImages::default();
        let inset = u32::from(INSET);
        for preset in BORDERS {
            let bytes = read(preset);
            let image = images.load(preset.id, Some(&bytes)).unwrap();
            let (w, h) = image.dimensions();
            assert_eq!((w, h), (u32::from(WIDTH), u32::from(HEIGHT)));
            for (x, y, pixel) in image.enumerate_pixels() {
                let dx = x.min(w - 1 - x);
                let dy = y.min(h - 1 - y);
                // The 6.8 px stroke straddles a 14 px radius rounded rectangle.
                let interior = dx.min(dy) >= inset + 4 && dx.max(dy) >= inset + 14;
                let value = (960..1140).contains(&x) && (120..200).contains(&y);
                if dx.min(dy) < 16 || (interior && !value) {
                    assert_eq!(pixel[3], 0, "{} at {x},{y}", preset.id);
                }
                if dx.min(dy) == inset && dx.max(dy) >= inset + 14 {
                    assert_eq!(pixel[3], 255, "{} trim at {x},{y}", preset.id);
                }
            }
            assert_eq!(image[(80, 80)][3], 255);
            assert_eq!(image[(84, 84)][3], 0);
            assert_ne!(image[(990, 160)][3], 0);
        }
        let postage = images.get("postage-v1").unwrap();
        assert_eq!(postage[(48, 24)][3], 0); // perforation
        assert_eq!(postage[(70, 24)], Rgba([80, 52, 59, 255]));
        for p in [
            (1072, 152),
            (1089, 142),
            (1107, 147),
            (1117, 162),
            (1094, 168),
        ] {
            assert_eq!(postage[p], Rgba([80, 52, 59, 224])); // four toes and pad
        }
        assert_eq!(
            images.get("hearts-v1").unwrap()[(1094, 168)],
            Rgba([255, 145, 166, 255])
        );
        assert_eq!(
            images.get("airmail-v1").unwrap()[(1094, 168)],
            Rgba([255, 253, 245, 255])
        );
    }

    #[test]
    fn only_successful_loads_are_cached_and_shared() {
        let mut images = BorderImages::default();
        let id = "postage-v1";
        let bytes = read(border(id).unwrap());
        assert!(matches!(
            images.load("unknown", Some(&bytes)),
            Err(BorderError::UnknownId(_))
        ));
        assert!(matches!(
            images.load(id, None),
            Err(BorderError::Missing(_))
        ));
        for corrupt in [&bytes[..bytes.len() / 2], b"not PNG"] {
            assert!(matches!(
                images.load(id, Some(corrupt)),
                Err(BorderError::CorruptPng { .. })
            ));
        }
        assert!(images.get(id).is_none());
        let original = images.load(id, Some(&bytes)).unwrap().as_ptr();
        assert_eq!(images.load(id, None).unwrap().as_ptr(), original);
        assert!(matches!(
            images.load("hearts-v1", None),
            Err(BorderError::Missing(_))
        ));
    }

    #[test]
    fn wrong_size_and_obscured_drawing_are_distinct_errors() {
        let mut images = BorderImages::default();
        let id = "hearts-v1";
        let mut image = image::load_from_memory(&read(border(id).unwrap())).unwrap();
        let mut png = Cursor::new(Vec::new());
        image
            .crop_imm(0, 0, 32, 16)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        assert!(matches!(
            images.load(id, Some(png.get_ref())),
            Err(BorderError::WrongSize {
                width: 32,
                height: 16,
                ..
            })
        ));
        let mut png = Cursor::new(Vec::new());
        image.as_mut_rgba8().unwrap()[(624, 504)][3] = 255;
        image.write_to(&mut png, ImageFormat::Png).unwrap();
        assert!(matches!(
            images.load(id, Some(png.get_ref())),
            Err(BorderError::InvalidFrame(_))
        ));
        assert!(images.get(id).is_none());
    }
}
