//! `.momo` v1: at most 16 MiB of UTF-8 JSON, 16,384 strokes and 500,000 points.
//!
//! Coordinates are in `[0, width) × [0, height)`; the renderer clips ink to the
//! opening. Diameters are positive and at most one stamp width. A border ID is
//! 1–64 ASCII letters, digits, hyphens or underscores, never an asset path.

use std::borrow::Cow;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::{Document, Drawing, HEIGHT, Stamp, Stroke, Tool, WIDTH, schema::Schema};

const FORMAT: &str = "momo-post";
const SCHEMA: Schema = Schema {
    name: ".momo",
    migrations: &[],
};
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_STROKES: usize = 16_384;
pub(super) const MAX_POINTS: usize = 500_000;

#[derive(Deserialize)]
struct Header {
    format: String,
    version: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct File<'a> {
    format: String,
    version: u64,
    stamp: FileStamp<'a>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileStamp<'a> {
    size: [u16; 2],
    paper: String,
    drawing: FileDrawing<'a>,
    border: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDrawing<'a> {
    strokes: Vec<FileStroke<'a>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileStroke<'a> {
    tool: FileTool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ink: Option<String>,
    diameter: f32,
    // Borrow the point buffers on save; transfer ownership on open.
    points: Cow<'a, [[f32; 2]]>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FileTool {
    Pen,
    Eraser,
}

/// Encode just the editable artwork as UTF-8 JSON.
///
/// # Errors
/// Returns an error if the document violates the v1 constraints.
pub fn encode(document: &Document) -> Result<Vec<u8>> {
    validate(document)?;
    let bytes = serde_json::to_vec(&file(document))?;
    ensure!(bytes.len() <= MAX_BYTES, "stamp exceeds 16 MiB");
    Ok(bytes)
}

pub(crate) fn file(document: &Document) -> File<'_> {
    let strokes = document
        .strokes()
        .iter()
        .map(|stroke| {
            let (tool, ink) = match stroke.tool {
                Tool::Pen(rgb) => (FileTool::Pen, Some(format!("#{rgb:06X}"))),
                Tool::Eraser => (FileTool::Eraser, None),
            };
            FileStroke {
                tool,
                ink,
                diameter: stroke.diameter,
                points: Cow::Borrowed(&stroke.points),
            }
        })
        .collect();
    File {
        format: FORMAT.into(),
        version: SCHEMA.version(),
        stamp: FileStamp {
            size: [WIDTH, HEIGHT],
            paper: format!("#{:06X}", document.paper()),
            drawing: FileDrawing { strokes },
            border: document.border().into(),
        },
    }
}

/// Decode artwork without resolving the border in the host's catalog.
///
/// # Errors
/// Rejects malformed, oversized or unsupported files and invalid artwork.
pub fn decode(bytes: &[u8]) -> Result<Document> {
    ensure!(bytes.len() <= MAX_BYTES, "stamp exceeds 16 MiB");
    // Ignore the payload until we know which schema applies, even if a future
    // format replaces the stamp field entirely.
    let header: Header = serde_json::from_slice(bytes)?;
    ensure!(header.format == FORMAT, "not a momo-post file");
    let stamp = SCHEMA.decode::<File>(bytes, header.version)?.stamp;
    ensure!(
        stamp.size == [WIDTH, HEIGHT],
        "expected a {WIDTH} × {HEIGHT} stamp"
    );
    let mut strokes = Vec::with_capacity(stamp.drawing.strokes.len());
    for stroke in stamp.drawing.strokes {
        let tool = match (stroke.tool, stroke.ink) {
            (FileTool::Pen, Some(ink)) => Tool::Pen(rgb(&ink)?),
            (FileTool::Eraser, None) => Tool::Eraser,
            (FileTool::Pen, None) => bail!("pen requires ink"),
            (FileTool::Eraser, Some(_)) => bail!("eraser cannot have ink"),
        };
        strokes.push(Stroke {
            tool,
            diameter: stroke.diameter,
            points: stroke.points.into_owned(),
        });
    }
    let document = Document {
        stamp: Stamp {
            paper: rgb(&stamp.paper)?,
            drawing: Drawing { strokes },
            border: stamp.border,
        },
    };
    validate(&document)?;
    Ok(document)
}

pub(super) fn rgb(color: &str) -> Result<u32> {
    let digits = color.strip_prefix('#').unwrap_or_default();
    ensure!(
        digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected a #RRGGBB color"
    );
    Ok(u32::from_str_radix(digits, 16)?)
}

pub(super) fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(super) fn validate_border(border: &str) -> Result<()> {
    ensure!(valid_id(border), "invalid border ID");
    Ok(())
}

pub(super) fn validate_stroke(stroke: &Stroke) -> Result<()> {
    if let Tool::Pen(ink) = stroke.tool {
        ensure!(ink <= 0xff_ff_ff, "invalid ink");
    }
    ensure!(
        stroke.diameter > 0. && stroke.diameter <= f32::from(WIDTH),
        "invalid diameter"
    );
    ensure!(!stroke.points.is_empty(), "empty stroke");
    ensure!(
        stroke.points.iter().all(|[x, y]| {
            (0.0..f32::from(WIDTH)).contains(x) && (0.0..f32::from(HEIGHT)).contains(y)
        }),
        "invalid point"
    );
    Ok(())
}

fn validate(document: &Document) -> Result<()> {
    ensure!(document.paper() <= 0xff_ff_ff, "invalid paper color");
    validate_border(document.border())?;
    ensure!(document.strokes().len() <= MAX_STROKES, "too many strokes");
    let mut total = 0;
    for (index, stroke) in document.strokes().iter().enumerate() {
        total += stroke.points.len();
        ensure!(total <= MAX_POINTS, "too many points");
        validate_stroke(stroke).map_err(|e| anyhow::anyhow!("stroke {index}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const V1: &str = include_str!("../../tests/fixtures/v1.momo");

    #[test]
    fn v1_fixture_reopens_with_only_the_editable_tree() -> Result<()> {
        let strokes = vec![
            Stroke {
                tool: Tool::Pen(0x05_34_3b),
                diameter: 8.,
                points: vec![[432., 166.5]],
            },
            Stroke {
                tool: Tool::Pen(0xf1_5f_72),
                diameter: 40.,
                points: vec![[140., 320.5], [310.25, 320.5], [754., 320.5]],
            },
            Stroke {
                tool: Tool::Eraser,
                diameter: 18.,
                points: vec![[310.25, 180.], [310.25, 480.]],
            },
            Stroke {
                tool: Tool::Pen(0x87_b6_ff),
                diameter: 8.,
                points: vec![[310.25, 320.5], [410., 420.]],
            },
        ];
        let expected = Document {
            stamp: Stamp {
                paper: 0xff_eb_c2,
                drawing: Drawing { strokes },
                border: "postage-v1".into(),
            },
        };
        let document = decode(V1.as_bytes())?;
        assert_eq!(document, expected);
        let bytes = encode(&document)?;
        // Exact field equality also rules out paths, textures, GPU and UI state.
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes)?,
            serde_json::from_str::<Value>(V1)?
        );
        assert_eq!(decode(&bytes)?, expected);
        Ok(())
    }

    #[test]
    fn blank_stamp_and_unknown_border_need_no_asset_catalog() -> Result<()> {
        let mut document = Document::default();
        assert_eq!(document.paper(), 0xff_f0_bc);
        assert_eq!(document.border(), "postage-v1");
        document.stamp.border = "new-preset-v2".into();
        assert_eq!(decode(&encode(&document)?)?, document);
        Ok(())
    }

    #[test]
    fn dispatches_before_examining_the_payload() {
        let future = br#"{"format":"momo-post","version":42,"somethingElse":true}"#;
        assert_eq!(
            decode(future).unwrap_err().to_string(),
            "unsupported .momo version 42"
        );
    }

    #[test]
    fn rejects_missing_malformed_and_truncated_files() {
        for text in [
            "",
            "{}",
            r#"{"version":1}"#,
            r#"{"format":"momo-post"}"#,
            r#"{"format":"momo-post","version":1}"#,
            "not JSON",
            &V1[..V1.len() / 2],
        ] {
            assert!(decode(text.as_bytes()).is_err(), "accepted {text}");
        }
        assert!(decode(&[0xff]).is_err());
    }

    #[test]
    fn rejects_invalid_v1_data() -> Result<()> {
        for (path, value) in [
            ("/format", json!("not-momo")),
            ("/version", json!(1.0)),
            ("/version", json!("1")),
            ("/stamp/size", json!([1008, 1248])),
            ("/stamp/paper", json!("FFFFFF")),
            ("/stamp/border", json!("")),
            ("/stamp/border", json!("borders/other.png")),
            ("/stamp/border", json!("x".repeat(65))),
            ("/stamp/drawing/strokes/0/tool", json!("unknown")),
            ("/stamp/drawing/strokes/0/tool", json!("eraser")),
            ("/stamp/drawing/strokes/2/tool", json!("pen")),
            ("/stamp/drawing/strokes/0/ink", json!("#+01234")),
            ("/stamp/drawing/strokes/0/ink", json!("#12345678")),
            ("/stamp/drawing/strokes/0/diameter", json!(0)),
            ("/stamp/drawing/strokes/0/diameter", json!(1249)),
            ("/stamp/drawing/strokes/0/points", json!([])),
            ("/stamp/drawing/strokes/0/points", json!([[1, 2, 3]])),
            ("/stamp/drawing/strokes/0/points", json!([[0, -1]])),
            ("/stamp/drawing/strokes/0/points", json!([[1248, 500]])),
            ("/stamp/drawing/strokes/0/points", json!([[500, 1008]])),
            ("/stamp/drawing/strokes/0/points", json!([[1e100, 80]])),
        ] {
            let mut file: Value = serde_json::from_str(V1)?;
            *file.pointer_mut(path).unwrap() = value;
            assert!(
                decode(&serde_json::to_vec(&file)?).is_err(),
                "accepted {path}: {file}"
            );
        }
        Ok(())
    }

    #[test]
    fn refuses_to_save_invalid_or_nonfinite_strokes() -> Result<()> {
        let mut document = decode(V1.as_bytes())?;
        document.stamp.drawing.strokes[0].points[0][0] = f32::NAN;
        assert!(encode(&document).is_err());
        document.stamp.drawing.strokes[0].points[0][0] = 0.;
        document.stamp.drawing.strokes[0].diameter = f32::INFINITY;
        assert!(encode(&document).is_err());
        document.stamp.drawing.strokes[0].diameter = 8.;
        document.stamp.drawing.strokes[0].tool = Tool::Pen(0xff_12_34_56);
        assert!(encode(&document).is_err());
        Ok(())
    }

    #[test]
    fn enforces_file_and_replay_limits() -> Result<()> {
        let mut bytes = V1.as_bytes().to_vec();
        bytes.resize(MAX_BYTES + 1, b' ');
        assert!(decode(&bytes).is_err());
        let mut document = decode(V1.as_bytes())?;
        let dot = document.strokes()[0].clone();
        document.stamp.drawing.strokes[0]
            .points
            .resize(MAX_POINTS, [250., 300.]);
        assert!(encode(&document).is_err());
        document.stamp.drawing.strokes = vec![dot; MAX_STROKES + 1];
        assert!(encode(&document).is_err());
        Ok(())
    }
}
