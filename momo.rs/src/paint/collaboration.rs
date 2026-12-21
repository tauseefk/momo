use anyhow::{Result, ensure};
use gpui::{AppContext as _, Context, Task};
use momo_ui::{
    Robot,
    theme::{INKS, TIPS},
};
use serde::Serialize;

use super::{Change, Paint};
use crate::{
    assets::BORDERS,
    document::{Batch, HEIGHT, INSET, WIDTH, format},
    host::collaboration::{Server, install_cli},
    renderer::encode_png,
};

#[derive(Serialize)]
struct Inspection<'a> {
    revision: String,
    document: format::File<'a>,
    opening: [u16; 4],
    tools: [&'static str; 2],
    inks: Vec<String>,
    diameters: Vec<u16>,
    borders: Vec<&'static str>,
}

pub struct Snapshot {
    pub json: Vec<u8>,
    pub png: Vec<u8>,
}

impl Paint {
    pub(super) const fn robot(&self) -> Robot {
        match (self.sharing.is_some(), self.sharing_failures) {
            (true, _) => Robot::Sharing,
            (false, 0) => Robot::Off,
            (false, attempt) => Robot::Failed(attempt),
        }
    }

    pub(crate) fn set_collaboration(&mut self, server: Option<Server>, cx: &Context<Self>) {
        self.sharing = server.map(|server| server.serve(cx.weak_entity(), cx));
        self.sharing_failures = 0;
        self.session.history.finish_group();
        // A revision from the previous sharing session must not authorize a new edit.
        self.session.instance = None;
    }

    pub(super) fn toggle_collaboration(&mut self, cx: &Context<Self>) {
        if self.sharing.is_some() {
            self.set_collaboration(None, cx);
            return;
        }
        match Server::bind() {
            Ok(server) => self.set_collaboration(Some(server), cx),
            Err(error) => {
                eprintln!("Momo Post: cannot start local collaboration: {error:#}");
                self.sharing_failures += 1;
                return;
            }
        }
        if let Err(error) = install_cli() {
            eprintln!("Momo Post: could not install CLI: {error:#}");
        }
    }

    pub(crate) fn collaboration_failed(&mut self, error: &std::io::Error, cx: &mut Context<Self>) {
        eprintln!("Momo Post: local collaboration stopped: {error}");
        self.set_collaboration(None, cx);
        self.sharing_failures += 1;
        cx.notify();
    }

    /// Capture the document and optional pixels before releasing the editor for other edits.
    ///
    /// # Errors
    /// Reject inspection during a gesture or file operation. Encoding runs on a worker.
    pub fn inspect(&mut self, png: bool, cx: &Context<Self>) -> Result<Task<Result<Snapshot>>> {
        let revision = self.session.token(self.drag.is_some())?;
        let document = self.session.history.document().clone();
        let borders = BORDERS
            .iter()
            .filter(|b| self.resources.images.get(b.id).is_some())
            .map(|b| b.id)
            .collect();
        let pixels = png.then(|| self.renderer.snapshot());
        Ok(cx.background_spawn(async move {
            let json = serde_json::to_vec(&Inspection {
                revision,
                document: format::file(&document),
                opening: [INSET, INSET, WIDTH - 2 * INSET, HEIGHT - 2 * INSET],
                tools: ["pen", "eraser"],
                inks: INKS.iter().map(|(_, rgb)| format!("#{rgb:06X}")).collect(),
                diameters: TIPS.iter().map(|&(_, d, _)| d).collect(),
                borders,
            })?;
            let png = match pixels {
                Some(readback) => encode_png(&readback.await?)?,
                None => Vec::new(),
            };
            Ok(Snapshot { json, png })
        }))
    }

    /// # Errors
    /// Reject stale, busy or invalid submissions without interrupting the user's work.
    pub fn submit(
        &mut self,
        revision: &str,
        batch: Batch,
        cx: &mut Context<Self>,
    ) -> Result<String> {
        ensure!(
            self.session.token(self.drag.is_some())? == revision,
            "Stale revision. Inspect again and adapt the drawing to the current stamp."
        );
        self.apply(Change::Batch(batch))?;
        self.mailed_stamp = None;
        cx.notify();
        self.session.token(false)
    }
}
