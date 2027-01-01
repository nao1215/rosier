//! The folders of the library, added and taken out by the user.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, PathPromptOptions};

use crate::app::{Base, Rosier};
use crate::browser::Browser;
use crate::jobs;
use crate::library::Scope;
use crate::private_mode::Origin;
use crate::{db, desktop, i18n};

impl crate::ingest::Ingest {}

impl Base {
    /// What the log says for the file at `path`. Nothing seen in private mode is named there.
    pub(crate) fn name_in_log(&self, path: &std::path::Path) -> String {
        if self.record.private().on() || self.record.private().in_private_source(&self.lib, path) {
            "a private file".into()
        } else {
            path.display().to_string()
        }
    }
}

impl Base {
    /// Forgets the folders a drop added in private mode (see `dropped`), as
    /// rosier quits.
    ///
    /// The writer of the marks does it, after the marks given before. A
    /// bookmark made just before is kept by path, and stayed when it was saved
    /// after the folder went.
    ///
    /// The list of them stays, as the session is written once more after this
    /// and leaves them out.
    pub(crate) fn forget_private_sources(&mut self) {
        self.record.forget_private_sources();
    }
}

impl Rosier {
    pub(crate) fn add_folders(&mut self, cx: &mut Context<Self>) {
        let folders = PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::t("onboard.folders.add").into()),
        };
        let origin = self.base.record.private().origin();
        jobs::pick(cx, folders, move |this, paths, cx| this.folders_picked(paths, origin, cx));
    }

    /// Folders picked in the dialog, in private mode or not as `origin` says. In it
    /// they go with it, as a folder dropped then does.
    pub(crate) fn folders_picked(&mut self, paths: Vec<PathBuf>, origin: Origin, cx: &mut Context<Self>) {
        if self.base.nav.onboarding() {
            for p in paths {
                if !self.base.ingest.pending_sources.contains(&p) {
                    self.base.ingest.pending_sources.push(p);
                }
            }
            cx.notify();
        } else if !origin.is_public() {
            self.take_dropped(crate::app::Dropped::of_folders(paths).asked_in(origin), None, false, cx);
        } else {
            self.base
                .record
                .private_mut()
                .files_mut()
                .keep(paths.iter().map(|p| rosier_media::media::canonical_or_original(p)).collect());
            self.load_library(paths, cx);
        }
    }

    /// Onboarding: register the picked folders and start indexing.
    pub(crate) fn finish_folder_step(&mut self, cx: &mut Context<Self>) {
        let add = std::mem::take(&mut self.base.ingest.pending_sources);
        if self.base.window.registers_app() && desktop::supported() {
            // Off the UI thread: Windows starts PowerShell for the shortcut.
            std::thread::spawn(|| {
                if let Err(e) = desktop::install() {
                    eprintln!("adding rosier to the app menu failed: {e}");
                }
            });
        }
        // Reading is quick; the library fills in as it goes.
        self.screens().go(crate::navigation::To::Browse, cx);
        self.load_library(add, cx);
        cx.notify();
    }
}

impl Browser {
    /// Forgets a source folder (the files on disk are untouched).
    pub(crate) fn remove_source(&mut self, base: &mut Base, id: i64, cx: &mut Context<Rosier>) {
        if let Some(src) = base.lib.source(id)
            && matches!(&self.listing().scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.list(Scope::All, base.settings.features());
            base.lib.settle_hidden();
        }
        let dir = base.lib.source(id).map(|s| s.path.clone());
        let gone = move |this: &mut Rosier, files: Vec<rosier_media::media::Entry>| {
            let ids: HashSet<i64> = files.iter().map(|e| e.id).collect();
            crate::thumb::forget_all(files);
            this.base.lib.source_removed(&ids);
            if let Some(dir) = &dir {
                this.base.lib.forget_opened_under(dir, crate::app::now_ms());
                if this.base.record.private_mut().files_mut().added().contains(dir) {
                    rosier_media::turn::forget_in(dir);
                }
                this.base.record.private_mut().files_mut().retain_kept(|k| !k.starts_with(dir));
            }
            this.base.record.forget_files(&ids);
        };
        base.change_db(move |conn| db::remove_source(conn, id), gone, cx);
    }
}
