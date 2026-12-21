pub mod format;
mod schema;
pub mod stream;

use std::mem;

use anyhow::{Result, ensure};

pub const WIDTH: u16 = 1248;
pub const HEIGHT: u16 = 1008;
pub const INSET: u16 = 76;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Opaque sRGB ink, packed as 0xRRGGBB.
    Pen(u32),
    Eraser,
}

/// Diameter and points are in stamp pixels, measured from the top left.
/// A single point represents a dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub diameter: f32,
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Drawing {
    strokes: Vec<Stroke>,
}

#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    paper: u32,
    drawing: Drawing,
    border: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    stamp: Stamp,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            stamp: Stamp {
                paper: 0xff_f0_bc,
                drawing: Drawing::default(),
                border: "postage-v1".into(),
            },
        }
    }
}

impl Document {
    #[must_use]
    pub fn strokes(&self) -> &[Stroke] {
        &self.stamp.drawing.strokes
    }

    #[must_use]
    pub fn border(&self) -> &str {
        &self.stamp.border
    }

    #[must_use]
    pub const fn paper(&self) -> u32 {
        self.stamp.paper
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Stroke(Stroke),
    Clear,
    SetBorder(String),
}

#[derive(Debug, PartialEq)]
pub struct Batch {
    pub commands: Vec<Command>,
    pub group_id: Option<String>,
}

impl From<Vec<Command>> for Batch {
    fn from(commands: Vec<Command>) -> Self {
        Self {
            commands,
            group_id: None,
        }
    }
}

fn validate_batch(commands: &[Command], existing: &[Stroke]) -> Result<()> {
    let mut count = existing.len();
    let mut points = existing.iter().map(|s| s.points.len()).sum::<usize>();
    for (i, command) in commands.iter().enumerate() {
        let line = i + 1;
        match command {
            Command::Stroke(stroke) => {
                count += 1;
                points += stroke.points.len();
                ensure!(
                    count <= format::MAX_STROKES,
                    "line {line}: too many strokes"
                );
                ensure!(points <= format::MAX_POINTS, "line {line}: too many points");
                format::validate_stroke(stroke)
            }
            Command::SetBorder(id) => format::validate_border(id),
            Command::Clear => {
                count = 0;
                points = 0;
                Ok(())
            }
        }
        .map_err(|e| anyhow::anyhow!("line {line}: {e}"))?;
    }
    Ok(())
}

enum Edit {
    Push(Stroke),
    Pop,
    Drawing(Drawing),
    Border(String),
}

impl Edit {
    // Return the inverse, moving strokes between the document and history.
    fn apply(self, stamp: &mut Stamp) -> Self {
        match self {
            Self::Push(stroke) => {
                stamp.drawing.strokes.push(stroke);
                Self::Pop
            }
            Self::Pop => Self::Push(
                stamp
                    .drawing
                    .strokes
                    .pop()
                    .expect("undo a committed stroke"),
            ),
            Self::Drawing(drawing) => Self::Drawing(mem::replace(&mut stamp.drawing, drawing)),
            Self::Border(border) => Self::Border(mem::replace(&mut stamp.border, border)),
        }
    }
}

struct Entry {
    revision: u64,
    drawing_revision: u64,
    edits: Vec<Edit>,
}

/// Revisions identify edits, not undo depths: branching never reuses a saved ID.
#[derive(Default)]
pub struct History {
    document: Document,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    active_group: Option<String>,
    latest: u64,
    saved: u64,
}

impl History {
    #[must_use]
    pub fn new(document: Document) -> Self {
        Self {
            document,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn document(&self) -> &Document {
        &self.document
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.undo.last().map_or(0, |entry| entry.revision)
    }

    /// A batch can replace the ink without changing the number of strokes.
    #[must_use]
    pub fn drawing_revision(&self) -> u64 {
        self.undo.last().map_or(0, |entry| entry.drawing_revision)
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.revision() != self.saved
    }

    /// Pass the revision captured with the snapshot, not the one at save completion.
    pub fn mark_saved(&mut self, revision: u64) {
        self.finish_group();
        self.saved = revision;
    }

    pub(crate) fn finish_group(&mut self) {
        self.active_group = None;
    }

    /// Returns false for an invalid command or a no-op.
    pub fn execute(&mut self, command: Command) -> bool {
        matches!(self.execute_batch(vec![command]), Ok(true))
    }

    /// Consecutive batches with the same group ID share an undo step. Each
    /// committed batch still advances the revision seen by collaborators.
    ///
    /// # Errors
    /// Reject invalid artwork before changing the document or either history stack.
    pub fn execute_batch(&mut self, batch: impl Into<Batch>) -> Result<bool> {
        let Batch { commands, group_id } = batch.into();
        validate_batch(&commands, self.document.strokes())?;
        let mut inverses = Vec::with_capacity(commands.len());
        for command in commands {
            let edit = match command {
                Command::Stroke(stroke) => Edit::Push(stroke),
                Command::Clear if !self.document.strokes().is_empty() => {
                    Edit::Drawing(Drawing::default())
                }
                Command::SetBorder(id) if id != self.document.border() => Edit::Border(id),
                _ => continue,
            };
            inverses.push(edit.apply(&mut self.document.stamp));
        }
        if inverses.is_empty() {
            return Ok(false);
        }
        self.latest += 1;
        let drawing_revision = if inverses.iter().all(|edit| matches!(edit, Edit::Border(_))) {
            self.drawing_revision()
        } else {
            self.latest
        };
        if group_id.is_some()
            && group_id == self.active_group
            && let Some(entry) = self.undo.last_mut()
        {
            entry.revision = self.latest;
            entry.drawing_revision = drawing_revision;
            entry.edits.extend(inverses);
        } else {
            self.undo.push(Entry {
                revision: self.latest,
                drawing_revision,
                edits: inverses,
            });
            self.active_group = group_id;
        }
        self.redo.clear();
        Ok(true)
    }

    #[must_use]
    pub const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[must_use]
    pub const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.traverse(true)
    }

    pub fn redo(&mut self) -> bool {
        self.traverse(false)
    }

    fn traverse(&mut self, undo: bool) -> bool {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(mut entry) = from.pop() else {
            return false;
        };
        entry.edits = entry
            .edits
            .into_iter()
            .rev()
            .map(|edit| edit.apply(&mut self.document.stamp))
            .collect();
        to.push(entry);
        self.finish_group();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grouped(id: &str, commands: Vec<Command>) -> Batch {
        Batch {
            commands,
            group_id: Some(id.into()),
        }
    }

    #[test]
    fn grouped_batches_advance_revisions_but_undo_and_redo_together() -> Result<()> {
        let mut history = History::default();
        let dot = |x| {
            Command::Stroke(Stroke {
                tool: Tool::Pen(7),
                diameter: 8.,
                points: vec![[x, 203.]],
            })
        };
        history.execute(dot(100.));
        history.mark_saved(history.revision());
        let before = history.document().clone();
        history.execute_batch(grouped("cat", vec![dot(200.)]))?;
        let first = history.revision();
        assert!(!history.execute_batch(grouped(
            "other",
            vec![Command::SetBorder("postage-v1".into())]
        ))?);
        assert!(
            history
                .execute_batch(grouped("cat", vec![Command::Clear, dot(1248.)]))
                .is_err()
        );
        assert_eq!(history.revision(), first);
        assert_eq!(history.document().strokes().len(), 2);
        history.execute_batch(grouped("cat", vec![Command::Clear, dot(300.)]))?;
        let ink = history.drawing_revision();
        assert_ne!(ink, first);
        history.execute_batch(grouped("cat", vec![Command::SetBorder("hearts-v1".into())]))?;
        let last = history.revision();
        assert_ne!(last, ink);
        assert_eq!(history.drawing_revision(), ink);
        let after = history.document().clone();
        assert!(history.undo());
        assert_eq!(history.document(), &before);
        assert!(!history.is_dirty());
        assert!(history.redo());
        assert_eq!(history.document(), &after);
        assert_eq!(history.revision(), last);
        assert_eq!(history.drawing_revision(), ink);
        assert!(!history.can_redo());
        Ok(())
    }

    #[test]
    fn reusing_a_group_id_never_absorbs_intervening_edits_or_checkpoints() -> Result<()> {
        let mut history = History::default();
        let border = |group, id: &str| grouped(group, vec![Command::SetBorder(id.into())]);
        history.execute_batch(border("a", "first"))?;
        history.execute_batch(border("b", "second"))?;
        history.execute_batch(border("a", "third"))?;
        history.execute(Command::SetBorder("manual".into()));
        history.execute_batch(border("a", "saved"))?;
        history.mark_saved(history.revision());
        history.execute_batch(border("a", "later"))?;
        assert!(history.undo());
        assert!(!history.is_dirty());
        assert!(history.redo());
        history.execute_batch(border("a", "after-redo"))?;
        assert!(history.undo());
        assert_eq!(history.document().border(), "later");
        history.execute_batch(border("a", "branch"))?;
        assert!(!history.can_redo());
        for expected in [
            "later",
            "saved",
            "manual",
            "third",
            "second",
            "first",
            "postage-v1",
        ] {
            assert!(history.undo());
            assert_eq!(history.document().border(), expected);
        }
        assert!(!history.can_undo());
        Ok(())
    }

    #[test]
    fn batch_is_atomic_across_clear_undo_redo_and_branching() -> Result<()> {
        let mut history = History::default();
        let dot = |x, tool| {
            Command::Stroke(Stroke {
                tool,
                diameter: 8.,
                points: vec![[x, 203.5]],
            })
        };
        history.execute(dot(117., Tool::Pen(8)));
        let before = history.document().clone();
        history.mark_saved(history.revision());
        let commands = vec![
            Command::Clear,
            dot(300., Tool::Pen(1)),
            dot(400., Tool::Pen(2)),
            dot(500., Tool::Pen(3)),
            dot(400., Tool::Eraser),
            Command::SetBorder("hearts-v1".into()),
        ];
        assert!(history.execute_batch(commands)?);
        let after = history.document().clone();
        assert_eq!(after.strokes().len(), 4);
        assert_eq!(after.strokes()[3].tool, Tool::Eraser);
        assert_eq!(after.border(), "hearts-v1");
        assert!(history.undo());
        assert_eq!(history.document(), &before);
        assert!(!history.is_dirty());
        let invalid = vec![Command::Clear, dot(1248., Tool::Eraser)];
        assert!(history.execute_batch(invalid).is_err());
        assert_eq!(history.document(), &before);
        assert!(!history.is_dirty());
        assert!(history.redo());
        assert_eq!(history.document(), &after);
        assert!(history.undo());
        assert!(history.execute_batch(vec![Command::Clear, dot(210., Tool::Pen(7))])?);
        assert!(!history.can_redo());
        assert!(history.is_dirty());
        Ok(())
    }

    #[test]
    fn drawing_revision_tracks_replacements_but_skips_border_edits() -> Result<()> {
        let mut history = History::default();
        let dot = |x| {
            Command::Stroke(Stroke {
                tool: Tool::Pen(0),
                diameter: 8.,
                points: vec![[x, 123.]],
            })
        };
        history.execute(dot(100.));
        let first = history.drawing_revision();
        history.execute(Command::SetBorder("hearts-v1".into()));
        assert_eq!(history.drawing_revision(), first);
        history.execute_batch(vec![
            Command::Clear,
            dot(200.),
            Command::SetBorder("airmail-v1".into()),
        ])?;
        let second = history.drawing_revision();
        assert_ne!(second, first);
        assert!(history.undo());
        assert_eq!(history.drawing_revision(), first);
        assert!(history.redo());
        assert_eq!(history.drawing_revision(), second);
        Ok(())
    }

    #[test]
    fn replay_preserves_dot_and_overlapping_gestures_in_order() {
        let crossing = [327.5, 203.25];
        let strokes = [
            Stroke {
                tool: Tool::Pen(0x50_34_3b),
                diameter: 8.,
                points: vec![[432., 166.]],
            },
            Stroke {
                tool: Tool::Pen(0xf1_5f_72),
                diameter: 40.,
                points: vec![[100., 203.25], crossing, [470., 203.25]],
            },
            Stroke {
                tool: Tool::Eraser,
                diameter: 18.,
                points: vec![[327.5, 135.], crossing, [327.5, 259.]],
            },
            Stroke {
                tool: Tool::Pen(0x87_b6_ff),
                diameter: 8.,
                points: vec![crossing, [410., 289.]],
            },
        ];
        let mut history = History::default();
        for stroke in &strokes {
            assert!(history.execute(Command::Stroke(stroke.clone())));
        }
        for end in (0..strokes.len()).rev() {
            assert!(history.undo());
            assert_eq!(history.document().strokes(), &strokes[..end]);
        }
        for end in 1..=strokes.len() {
            assert!(history.redo());
            assert_eq!(history.document().strokes(), &strokes[..end]);
        }
    }

    #[test]
    fn clear_and_border_edits_are_reversible_after_open() {
        let mut original = History::default();
        original.execute(Command::Stroke(Stroke {
            tool: Tool::Pen(0),
            diameter: 8.,
            points: vec![[320., 180.]],
        }));
        let mut history = History::new(original.document().clone());
        assert!(!history.can_undo());
        assert!(!history.is_dirty());
        assert!(history.execute(Command::SetBorder("another-v1".into())));
        assert!(history.execute(Command::Clear));
        assert_eq!(history.document().strokes(), []);
        assert_eq!(history.document().border(), "another-v1");
        assert!(!history.execute(Command::Clear));
        assert!(history.undo());
        assert_eq!(history.document().strokes(), original.document().strokes());
        assert!(history.undo());
        assert_eq!(history.document(), original.document());
        assert!(!history.is_dirty());
        assert!(history.redo());
        assert!(history.redo());
        assert_eq!(history.document().strokes(), []);
        assert_eq!(history.document().border(), "another-v1");
    }

    #[test]
    fn save_tracks_the_snapshot_across_undo_redo_and_branching() {
        let mut history = History::default();
        assert!(!history.undo());
        history.execute(Command::SetBorder("a-v1".into()));
        let saved = history.revision();
        history.execute(Command::SetBorder("b-v1".into()));
        history.mark_saved(saved);
        assert!(history.is_dirty());
        assert!(history.undo());
        assert!(!history.is_dirty());
        assert!(history.redo());
        assert!(history.is_dirty());
        assert!(history.undo());
        assert!(history.undo());
        assert!(!history.execute(Command::SetBorder("postage-v1".into())));
        assert!(!history.execute(Command::Stroke(Stroke {
            tool: Tool::Eraser,
            diameter: 18.,
            points: vec![]
        })));
        assert!(history.can_redo());
        assert!(history.execute(Command::SetBorder("c-v1".into())));
        assert_ne!(history.revision(), saved);
        assert!(history.is_dirty());
        assert!(!history.can_redo());
        assert!(!history.redo());
    }
}
