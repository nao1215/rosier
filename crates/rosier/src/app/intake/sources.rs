//! The folders added to the library and taken out of it.

use std::collections::HashSet;

use crate::app::Rosier;
use crate::browser::Browser;
use crate::db;
use crate::home::Home;
use crate::jobs;
use crate::library::{Library, Scope};
use crate::prefs::Settings;
use crate::private_mode::Origin;
use crate::record::Record;
use crate::{desktop, i18n};
use gpui::{Context, PathPromptOptions};
use std::path::PathBuf;

impl Rosier {
    pub(crate) fn add_folders(&mut self, cx: &mut Context<Self>) {
        let folders = PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::t("onboard.folders.add").into()),
        };
        let origin = self.record.private().origin();
        jobs::pick(cx, folders, move |this, paths, cx| this.folders_picked(paths, origin, cx));
    }

    /// Folders picked in the dialog, in private mode or not as `origin` says. In it
    /// they go with it, as a folder dropped then does.
    pub(crate) fn folders_picked(&mut self, paths: Vec<PathBuf>, origin: Origin, cx: &mut Context<Self>) {
        if self.nav.onboarding() {
            paths.into_iter().for_each(|p| self.ingest.pick_source(p));
            cx.notify();
        } else if !origin.is_public() {
            self.take_dropped(crate::app::Dropped::of_folders(paths).asked_in(origin), None, false, cx);
        } else {
            self.record
                .private_mut()
                .files_mut()
                .keep(paths.iter().map(|p| rosier_media::media::canonical_or_original(p)).collect());
            self.load_library(paths, cx);
        }
    }

    /// Onboarding: register the picked folders and start indexing.
    pub(crate) fn finish_folder_step(&mut self, cx: &mut Context<Self>) {
        let add = self.ingest.take_picked_sources();
        if self.window.registers_app() && desktop::supported() {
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
            this.lib.source_removed(&ids);
            if let Some(dir) = &dir {
                this.lib.forget_opened_under(dir, crate::app::now_ms());
                if this.record.private_mut().files_mut().added().contains(dir) {
                    rosier_media::turn::forget_in(dir);
                }
                this.record.private_mut().files_mut().retain_kept(|k| !k.starts_with(dir));
            }
            this.record.forget_files(&ids);
        };
        crate::app::marks::change_db(home, record, move |conn| db::remove_source(conn, id), gone, cx);
    }
}
