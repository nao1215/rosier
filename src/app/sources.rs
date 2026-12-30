//! The folders of the library, added and taken out by the user.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, PathPromptOptions};

use super::{Mark, Rosier, Screen};
use crate::jobs;
use crate::library::Scope;
use crate::{db, desktop, i18n};

impl Rosier {
    /// Whether the library holds the file at `path`, or the book it is a page of.
    pub(crate) fn held(&self, path: &std::path::Path) -> bool {
        crate::library::held_by(&self.lib.sources, &self.lib.excluded, path)
    }

    /// What the log says for the file at `path`. Nothing seen in private mode is named there.
    pub(crate) fn name_in_log(&self, path: &std::path::Path) -> String {
        if self.saver.private || self.in_private_source(path) {
            "a private file".into()
        } else {
            path.display().to_string()
        }
    }

    /// Whether the file at `path` is in a folder added in private mode. What is
    /// made of it stays off the disk after the mode too, as the folder is
    /// forgotten on quit.
    pub(crate) fn in_private_source(&self, path: &std::path::Path) -> bool {
        self.ingest.private_files.has(path, || self.held(path))
    }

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
        let any = !self.ingest.private_files.added().is_empty() || !self.browser.tagging.private.is_empty();
        if any && self.ingest.private_files.forget() {
            self.save(Mark::ForgetPrivate(
                self.ingest.private_files.added().to_vec(),
                self.browser.tagging.private.clone(),
            ));
        }
    }

    pub(crate) fn add_folders(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::t("onboard.folders.add").into()),
        });
        jobs::wait(cx, rx, |this: &mut Self, picked, cx| {
            if let Ok(Ok(Some(paths))) = picked
                && !paths.is_empty()
            {
                this.folders_picked(paths, cx);
            }
        });
    }

    pub(crate) fn folders_picked(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.screen == Screen::Onboarding {
            for p in paths {
                if !self.ingest.pending_sources.contains(&p) {
                    self.ingest.pending_sources.push(p);
                }
            }
            cx.notify();
        } else {
            self.ingest
                .private_files
                .keep(paths.iter().map(|p| rosier_media::media::canonical_or_original(p)).collect());
            self.load_library(paths, cx);
        }
    }

    /// Onboarding: register the picked folders and start indexing.
    pub(crate) fn finish_folder_step(&mut self, cx: &mut Context<Self>) {
        let add = std::mem::take(&mut self.ingest.pending_sources);
        if self.window.register_app && desktop::supported() {
            // Off the UI thread: Windows starts PowerShell for the shortcut.
            std::thread::spawn(|| {
                if let Err(e) = desktop::install() {
                    eprintln!("adding rosier to the app menu failed: {e}");
                }
            });
        }
        // Reading is quick; the library fills in as it goes.
        self.screen = Screen::Browse;
        self.viewer.controls.leave_bar();
        self.load_library(add, cx);
        cx.notify();
    }

    /// Forgets a source folder (the files on disk are untouched).
    pub(crate) fn remove_source(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(src) = self.lib.sources.iter().find(|s| s.id == id)
            && matches!(&self.browser.scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.browser.list(Scope::All);
        }
        let dir = self.lib.sources.iter().find(|s| s.id == id).map(|s| s.path.clone());
        let dir_asked = dir.clone();
        let gone = move |this: &mut Self, files: Vec<rosier_media::media::Entry>| {
            let ids: HashSet<i64> = files.iter().map(|e| e.id).collect();
            crate::thumb::forget_all(files);
            this.lib.source_removed(&ids);
            if let Some(dir) = &dir {
                this.forget_recent_under(dir);
                if this.ingest.private_files.added().contains(dir) {
                    rosier_media::turn::forget_in(dir);
                }
                this.ingest.private_files.retain_kept(|k| !k.starts_with(dir));
            }
            this.saver.unsaved.forget(&ids);
        };
        // Another rosier may have taken it out, and added one that has its number.
        let same = move |s: &db::Source| s.id == id && dir_asked.as_ref() == Some(&s.path);
        let remove = move |conn: &rusqlite::Connection| {
            if db::sources(conn)?.iter().any(same) { db::remove_source(conn, id) } else { Ok(Vec::new()) }
        };
        self.change_db(remove, gone, cx);
    }
}
