//! One command per line. Points are the final polyline, just as in a saved stamp.

use std::borrow::Cow;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Batch, Command, Stroke, Tool, format, schema::Schema, validate_batch};

const SCHEMA: Schema = Schema {
    name: "command",
    migrations: &[],
};

#[derive(Deserialize)]
struct Header {
    #[serde(default = "v1")]
    version: u64,
}

const fn v1() -> u64 {
    1
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Op<'a> {
    Stroke {
        #[serde(default = "v1")]
        version: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<Cow<'a, str>>,
        ink: String,
        diameter: f32,
        points: Cow<'a, [[f32; 2]]>,
    },
    Erase {
        #[serde(default = "v1")]
        version: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<Cow<'a, str>>,
        diameter: f32,
        points: Cow<'a, [[f32; 2]]>,
    },
    Clear {
        #[serde(default = "v1")]
        version: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<Cow<'a, str>>,
    },
    Border {
        #[serde(default = "v1")]
        version: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<Cow<'a, str>>,
        id: String,
    },
}

fn validate_group_id(id: &str) -> Result<()> {
    ensure!(
        format::valid_id(id),
        "group_id must be 1-64 ASCII letters, digits, hyphens or underscores"
    );
    Ok(())
}

fn parse(line: &[u8], batch_group: &mut Option<String>) -> Result<Command> {
    let header: Header = serde_json::from_slice(line)?;
    let (group_id, command) = match SCHEMA.decode(line, header.version)? {
        Op::Stroke {
            group_id,
            ink,
            diameter,
            points,
            ..
        } => (
            group_id,
            Command::Stroke(Stroke {
                tool: Tool::Pen(format::rgb(&ink)?),
                diameter,
                points: points.into_owned(),
            }),
        ),
        Op::Erase {
            group_id,
            diameter,
            points,
            ..
        } => (
            group_id,
            Command::Stroke(Stroke {
                tool: Tool::Eraser,
                diameter,
                points: points.into_owned(),
            }),
        ),
        Op::Clear { group_id, .. } => (group_id, Command::Clear),
        Op::Border { group_id, id, .. } => (group_id, Command::SetBorder(id)),
    };
    if let Some(id) = group_id {
        if let Some(current) = batch_group {
            ensure!(current == &id, "conflicting group_id in one batch");
        } else {
            validate_group_id(&id)?;
            *batch_group = Some(id.into_owned());
        }
    }
    Ok(command)
}

/// A group ID on any JSONL record applies to the whole atomic batch.
///
/// # Errors
/// Reject empty, oversized, malformed or unsupported streams and conflicting IDs.
pub fn decode(bytes: &[u8]) -> Result<Batch> {
    ensure!(bytes.len() <= format::MAX_BYTES, "stream exceeds 16 MiB");
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    ensure!(!bytes.is_empty(), "empty command stream");
    let mut group_id = None;
    let mut commands = Vec::new();
    for (i, line) in bytes.split(|&b| b == b'\n').enumerate() {
        ensure!(i < format::MAX_STROKES, "line {}: too many commands", i + 1);
        commands
            .push(parse(line, &mut group_id).map_err(|e| anyhow::anyhow!("line {}: {e}", i + 1))?);
    }
    Ok(Batch { commands, group_id })
}

/// Encode a replayable batch as UTF-8 JSON Lines.
///
/// # Errors
/// Reject empty, invalid or oversized batches.
pub fn encode(batch: &Batch) -> Result<Vec<u8>> {
    let Batch { commands, group_id } = batch;
    ensure!(!commands.is_empty(), "empty command stream");
    ensure!(commands.len() <= format::MAX_STROKES, "too many commands");
    if let Some(id) = group_id {
        validate_group_id(id)?;
    }
    validate_batch(commands, &[])?;
    let mut bytes = Vec::new();
    let version = SCHEMA.version();
    for command in commands {
        let group_id = group_id.as_deref().map(Cow::Borrowed);
        let op = match command {
            Command::Stroke(stroke) => {
                let diameter = stroke.diameter;
                let points = Cow::Borrowed(stroke.points.as_slice());
                match stroke.tool {
                    Tool::Pen(rgb) => Op::Stroke {
                        version,
                        group_id,
                        ink: format!("#{rgb:06X}"),
                        diameter,
                        points,
                    },
                    Tool::Eraser => Op::Erase {
                        version,
                        group_id,
                        diameter,
                        points,
                    },
                }
            }
            Command::Clear => Op::Clear { version, group_id },
            Command::SetBorder(id) => Op::Border {
                version,
                group_id,
                id: id.clone(),
            },
        };
        serde_json::to_writer(&mut bytes, &op)?;
        bytes.push(b'\n');
        ensure!(bytes.len() <= format::MAX_BYTES, "stream exceeds 16 MiB");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::History;

    const V1: &str = include_str!("../../tests/fixtures/v1.jsonl");

    #[test]
    fn v1_recording_preserves_group_boundaries() -> Result<()> {
        let mut history = History::default();
        for line in V1.lines() {
            let batch = decode(line.as_bytes())?;
            let mut unversioned: serde_json::Value = serde_json::from_str(line)?;
            unversioned.as_object_mut().unwrap().remove("version");
            assert_eq!(decode(&serde_json::to_vec(&unversioned)?)?, batch);
            assert_eq!(decode(&encode(&batch)?)?, batch);
            history.execute_batch(batch)?;
        }
        let after = history.document().clone();
        assert_eq!(after.border(), "hearts-v1");
        assert_eq!(after.strokes().len(), 2);
        assert_eq!(after.strokes()[0].points, [[432., 166.5]]);
        assert_eq!(after.strokes()[1].tool, Tool::Eraser);
        assert!(history.undo());
        assert_eq!(history.document().border(), "postage-v1");
        assert_eq!(history.document().strokes().len(), 1);
        assert_eq!(history.document().strokes()[0].tool, Tool::Pen(0x05_34_3b));
        assert!(history.undo());
        assert!(!history.can_undo());
        assert!(history.redo());
        assert!(history.redo());
        assert_eq!(history.document(), &after);
        Ok(())
    }

    #[test]
    fn future_operation_rejects_the_entire_batch_before_replay() -> Result<()> {
        let mut history = History::default();
        history.execute_batch(decode(V1.as_bytes())?)?;
        let before = history.document().clone();
        let revision = history.revision();
        let input = br#"{"op":"clear"}
{"op":"future","version":42,"unknown":true}"#;
        let result = decode(input).and_then(|batch| history.execute_batch(batch));
        assert_eq!(
            result.unwrap_err().to_string(),
            "line 2: unsupported command version 42"
        );
        assert_eq!(history.revision(), revision);
        assert_eq!(history.document(), &before);
        assert!(history.undo());
        assert!(!history.can_undo());
        Ok(())
    }

    #[test]
    fn stream_replays_final_points_and_order() -> Result<()> {
        let commands = decode(
            br##"{"op":"clear"}
{"op":"stroke","ink":"#0033FF","diameter":8,"points":[[107.5,105],[230,301],[500,144]]}
{"op":"erase","diameter":18,"points":[[230,301]]}
{"op":"border","id":"hearts-v1"}"##,
        )?;
        let bytes = encode(&commands)?;
        let decoded = decode(&bytes)?;
        assert_eq!(decoded, commands);
        assert_eq!(decoded.group_id, None);
        let mut history = History::default();
        history.execute_batch(decoded)?;
        let doc = history.document();
        assert_eq!(
            doc.strokes()[0].points,
            [[107.5, 105.], [230., 301.], [500., 144.]]
        );
        assert_eq!(doc.strokes()[0].tool, Tool::Pen(0x00_33_ff));
        assert_eq!(doc.strokes()[1].tool, Tool::Eraser);
        assert_eq!(doc.border(), "hearts-v1");
        Ok(())
    }

    #[test]
    fn one_group_id_per_batch_survives_replay() -> Result<()> {
        let input = br#"{"op":"clear"}
{"op":"border","id":"hearts-v1","group_id":"cat_1"}"#;
        let batch = decode(input)?;
        assert_eq!(batch.group_id.as_deref(), Some("cat_1"));
        let bytes = encode(&batch)?;
        assert_eq!(decode(&bytes)?, batch);
        for line in bytes.split_inclusive(|&b| b == b'\n') {
            assert_eq!(decode(line)?.group_id, batch.group_id);
        }
        let conflicting = br#"{"op":"clear","group_id":"cat_2"}
{"op":"border","id":"hearts-v1","group_id":"cat_1"}"#;
        let error = decode(conflicting).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("line 2: conflicting group_id")
        );
        Ok(())
    }

    #[test]
    fn errors_identify_the_offending_record() {
        let oversized = format!(r#"{{"op":"clear","group_id":"{}"}}"#, "a".repeat(65));
        for bad in [
            oversized.as_str(),
            r#"{"op":"clear","version":0}"#,
            r#"{"op":"clear","version":null}"#,
            r#"{"op":"clear","version":"1"}"#,
            r#"{"op":"clear","version":2}"#,
            r#"{"op":"clear","group_id":""}"#,
            r#"{"op":"clear","group_id":"two words"}"#,
            r#"{"op":"erase","diameter":1,"points":[],"ink":"red"}"#,
            r#"{"op":"clear","extra":true}"#,
            "{",
            "null",
        ] {
            let input = format!("{{\"op\":\"clear\"}}\r\n{bad}\n");
            let error = decode(input.as_bytes()).unwrap_err();
            assert!(error.to_string().starts_with("line 2:"), "{error}");
        }
        assert!(decode(&[]).is_err());
        assert!(decode(&vec![b' '; format::MAX_BYTES + 1]).is_err());
    }
}
