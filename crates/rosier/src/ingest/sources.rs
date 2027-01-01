//! The folders of the library, added and taken out by the user.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, PathPromptOptions};

use crate::app::Rosier;
use crate::browser::Browser;
use crate::home::Home;
use crate::jobs;
use crate::library::{Library, Scope};
use crate::prefs::Settings;
use crate::private_mode::{Origin, PrivateMode};
use crate::record::Record;
use crate::{db, desktop, i18n};

impl crate::ingest::Ingest {}

/// What the log says for the file at `path`. Nothing seen in private mode is named there.
pub(crate) fn name_in_log(private: &PrivateMode, lib: &Library, path: &std::path::Path) -> String {
    if private.on() || private.in_private_source(lib, path) {
        "a private file".into()
    } else {
        path.display().to_string()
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
    pub(crate) fn remove_source(
        &mut self,
        lib: &mut Library,
        settings: &Settings,
        record: &Record,
        home: &Home,
        id: i64,
        cx: &mut Context<Rosier>,
    ) {
        if let Some(src) = lib.source(id)
            && matches!(&self.listing().scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.list(Scope::All, settings.features());
            lib.settle_hidden();
        }
        let dir = lib.source(id).map(|s| s.path.clone());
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
        crate::app::marks::change_db(home, record, move |conn| db::remove_source(conn, id), gone, cx);
    }
}
