//! The folders of the library, added and taken out by the user.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, PathPromptOptions};

use crate::app::{Base, Order, Rosier, Screen};
use crate::browser::Browser;
use crate::jobs;
use crate::library::{Library, Scope};
use crate::{db, desktop, i18n};

impl crate::ingest::Ingest {
    /// Whether the file at `path` is in a folder added in private mode. What is
    /// made of it stays off the disk after the mode too, as the folder is
    /// forgotten on quit.
    pub(crate) fn in_private_source(&self, lib: &Library, path: &std::path::Path) -> bool {
        self.private_files.has(path, || lib.holds(path))
    }
}

impl Base {
    /// What the log says for the file at `path`. Nothing seen in private mode is named there.
    pub(crate) fn name_in_log(&self, path: &std::path::Path) -> String {
        if self.saver.private() || self.ingest.in_private_source(&self.lib, path) {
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
        let any = !self.ingest.private_files.added().is_empty() || !self.tagging.made_in_private().is_empty();
        if any && self.ingest.private_files.forget() {
            self.saver.order(Order::ForgetPrivate(
                self.ingest.private_files.added().to_vec(),
                self.tagging.made_in_private().to_vec(),
            ));
        }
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
        jobs::pick(cx, folders, Self::folders_picked);
    }

    pub(crate) fn folders_picked(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.base.screen == Screen::Onboarding {
            for p in paths {
                if !self.base.ingest.pending_sources.contains(&p) {
                    self.base.ingest.pending_sources.push(p);
                }
            }
            cx.notify();
        } else {
            self.base
                .ingest
                .private_files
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
        self.base.screen = Screen::Browse;
        self.viewer.controls.leave_bar();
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
            self.list(Scope::All);
            base.lib.marks.settle_hidden();
        }
        let dir = base.lib.source(id).map(|s| s.path.clone());
        let dir_asked = dir.clone();
        let gone = move |this: &mut Rosier, files: Vec<rosier_media::media::Entry>| {
            let ids: HashSet<i64> = files.iter().map(|e| e.id).collect();
            crate::thumb::forget_all(files);
            this.base.lib.source_removed(&ids);
            if let Some(dir) = &dir {
                this.base.lib.kept.forget_opened_under(dir, crate::app::now_ms());
                if this.base.ingest.private_files.added().contains(dir) {
                    rosier_media::turn::forget_in(dir);
                }
                this.base.ingest.private_files.retain_kept(|k| !k.starts_with(dir));
            }
            this.base.saver.forget_files(&ids);
        };
        // Another rosier may have taken it out, and added one that has its number. It must not do
        // so between the look and the removal either.
        let same = move |s: &db::Source| s.id == id && dir_asked.as_ref() == Some(&s.path);
        let remove = move |conn: &rusqlite::Connection| {
            let alone = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            let there = db::sources(&alone)?.iter().any(same);
            let files = if there { db::remove_source(&alone, id)? } else { Vec::new() };
            alone.commit()?;
            Ok(files)
        };
        base.change_db(remove, gone, cx);
    }
}
