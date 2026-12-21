use std::path::PathBuf;

use crate::{
    assets::BorderImages,
    document::{Document, History, format},
    host,
};
use anyhow::{Result, ensure};
use gpui::{AppContext as _, Bounds, Context, PromptLevel, Window};
use momo_ui::Choice;

use super::{Camera, Paint};

#[derive(Default)]
pub(super) struct Session {
    pub history: History,
    path: Option<PathBuf>,
    busy: bool,
    #[cfg(target_os = "macos")]
    pub(super) instance: Option<uuid::Uuid>,
}

#[derive(Clone, Copy)]
pub(super) enum Next {
    New,
    Open,
    Close,
}

impl Session {
    #[cfg(target_os = "macos")]
    pub(super) fn token(&mut self, dragging: bool) -> Result<String> {
        ensure!(
            !self.busy && !dragging,
            "Editor busy. Finish the gesture or file operation and inspect again."
        );
        let id = self.instance.get_or_insert_with(uuid::Uuid::new_v4);
        Ok(format!("{id}:{}", self.history.revision()))
    }

    // Serialize file requests, but let drawing continue while the host is working.
    fn replace(
        &mut self,
        revision: u64,
        document: Document,
        path: Option<PathBuf>,
        images: &mut BorderImages,
        stage: impl FnOnce(&Document, &[u8]) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.history.revision() == revision,
            "The stamp changed. Open the file again to replace it."
        );
        let border = images.load(document.border(), None)?;
        stage(&document, border)?;
        *self = Self {
            history: History::new(document),
            path,
            ..Self::default()
        };
        Ok(())
    }

    fn saved(&mut self, revision: u64, result: Result<Option<PathBuf>>) -> Result<bool> {
        let Some(path) = result? else {
            return Ok(false);
        };
        if self.history.revision() != revision {
            // An in-place write changed what is on disk even if we just undid it.
            if self.path.as_ref() == Some(&path) {
                self.history.mark_saved(revision);
            }
            anyhow::bail!("Saved an earlier drawing. Save again to include your latest edits.");
        }
        self.path = Some(path);
        self.history.mark_saved(revision);
        Ok(true)
    }
}

impl Paint {
    pub(super) fn request(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.busy {
            return;
        }
        self.finish_drag();
        if !self.session.history.is_dirty() {
            self.proceed(next, window, cx);
            return;
        }
        self.session.busy = true;
        let revision = self.session.history.revision();
        let decision = window.prompt(
            PromptLevel::Warning,
            "Save changes to this stamp?",
            Some("Discarding loses your unsaved drawing and border changes."),
            &["Save", "Discard", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = decision.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.session.busy = false;
                if this.session.history.revision() != revision || this.drag.is_some() {
                    return;
                }
                match answer {
                    Ok(0) => this.save(Choice::Save, Some(next), window, cx),
                    Ok(1) => this.proceed(next, window, cx),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn proceed(&mut self, next: Next, window: &mut Window, cx: &Context<Self>) {
        let revision = self.session.history.revision();
        match next {
            Next::Close => window.remove_window(),
            Next::New => self.install(revision, Document::default(), None),
            Next::Open => {
                self.session.busy = true;
                let open = host::open(cx);
                cx.spawn_in(window, async move |this, cx| {
                    let result = open.await;
                    let _ = this.update(cx, |this, cx| {
                        this.session.busy = false;
                        match result {
                            Ok(Some((doc, path))) => {
                                this.finish_drag();
                                this.install(revision, doc, Some(path));
                            }
                            Ok(None) => (),
                            Err(error) => {
                                this.message = Some(format!("Cannot open stamp: {error:#}"));
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    fn install(&mut self, revision: u64, document: Document, path: Option<PathBuf>) {
        let result = self.session.replace(
            revision,
            document,
            path,
            &mut self.resources.images,
            |doc, border| {
                self.renderer.set_border(border)?;
                self.renderer.paper = doc.paper();
                self.renderer.brush.replay(doc.strokes());
                Ok(())
            },
        );
        match result {
            Ok(()) => self.camera = Camera::new(Bounds::default()),
            Err(error) => self.message = Some(format!("Cannot replace stamp: {error:#}")),
        }
    }

    pub(super) fn export_png(&mut self, cx: &Context<Self>) {
        if self.session.busy {
            return;
        }
        self.session.busy = true;
        let revision = self.session.history.revision();
        let animation = self.save_animation.play(cx);
        let export = host::export_png(cx, self.renderer.snapshot(), animation);
        cx.spawn(async move |this, cx| {
            let result = export.await;
            let _ = this.update(cx, |this, cx| {
                this.session.busy = false;
                match result {
                    Ok(Some(image))
                        if !cx.reduce_motion()
                            && this.drag.is_none()
                            && this.session.history.revision() == revision =>
                    {
                        this.mailed_stamp = Some(momo_ui::theme::render_image(image));
                    }
                    Ok(_) => (),
                    Err(error) => this.message = Some(format!("Cannot export PNG: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save(
        &mut self,
        choice: Choice,
        next: Option<Next>,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.session.busy {
            return;
        }
        let revision = self.session.history.revision();
        let path = if choice == Choice::Save {
            self.session.path.clone()
        } else {
            None
        };
        let doc = self.session.history.document().clone();
        let bytes = cx.background_spawn(async move { format::encode(&doc) });
        self.session.busy = true;
        let save = host::save(cx, path, bytes);
        cx.spawn_in(window, async move |this, cx| {
            let result = save.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.session.busy = false;
                if result.as_ref().is_ok_and(Option::is_some) {
                    this.finish_drag();
                }
                match this.session.saved(revision, result) {
                    Ok(true) => {
                        if let Some(next) = next {
                            this.proceed(next, window, cx);
                        }
                    }
                    Ok(false) => (),
                    Err(error) => this.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Command;

    #[cfg(target_os = "macos")]
    #[test]
    fn inspection_tracks_document_identity_and_rejects_busy_edits() -> Result<()> {
        let mut session = Session::default();
        let original = session.token(false)?;
        assert!(session.token(true).is_err());
        session.busy = true;
        assert!(session.token(false).is_err());
        session.busy = false;
        assert_eq!(session.token(false)?, original);
        session
            .history
            .execute(Command::SetBorder("hearts-v1".into()));
        assert_ne!(session.token(false)?, original);
        session.history.undo();
        let mut images = BorderImages::default();
        images.load(
            "postage-v1",
            Some(&std::fs::read("assets/borders/postage-v1.png")?),
        )?;
        session.replace(0, Document::default(), None, &mut images, |_, _| Ok(()))?;
        assert_ne!(session.token(false)?, original);
        Ok(())
    }

    #[test]
    fn failed_and_stale_operations_cannot_replace_a_dirty_stamp() {
        let mut session = Session {
            path: Some("first.momo".into()),
            ..Session::default()
        };
        session
            .history
            .execute(Command::SetBorder("hearts-v1".into()));
        let old = session.history.document().clone();
        let revision = session.history.revision();
        let path = Some(PathBuf::from("other.momo"));
        let mut images = BorderImages::default();
        let incoming = Document::default();
        assert!(
            session
                .replace(
                    revision,
                    incoming.clone(),
                    path.clone(),
                    &mut images,
                    |_, _| unreachable!()
                )
                .is_err()
        );
        images
            .load(
                incoming.border(),
                Some(&std::fs::read("assets/borders/postage-v1.png").unwrap()),
            )
            .unwrap();
        assert!(
            session
                .replace(
                    0,
                    incoming.clone(),
                    path.clone(),
                    &mut images,
                    |_, _| unreachable!()
                )
                .is_err()
        );
        assert!(
            session
                .replace(
                    revision,
                    incoming,
                    path.clone(),
                    &mut images,
                    |_, _| anyhow::bail!("stage failed")
                )
                .is_err()
        );
        assert!(!session.saved(revision, Ok(None)).unwrap());
        assert!(
            session
                .saved(revision, Err(anyhow::anyhow!("write failed")))
                .is_err()
        );
        assert!(session.saved(0, Ok(path.clone())).is_err());
        assert!(session.history.is_dirty());
        assert_eq!(session.history.document(), &old);
        assert_eq!(session.path, Some("first.momo".into()));
        assert!(session.saved(revision, Ok(path.clone())).unwrap());
        assert_eq!(session.path, path);
        assert!(!session.history.is_dirty());

        session
            .history
            .execute(Command::SetBorder("airmail-v1".into()));
        let writing = session.history.revision();
        session.history.undo();
        assert!(session.saved(writing, Ok(path)).is_err());
        assert!(session.history.is_dirty());
        session.history.redo();
        assert!(!session.history.is_dirty());
    }
}
