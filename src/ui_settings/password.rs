//! The lock on the Privacy page: its picture, and the dialogs that set, change
//! and turn off its password.

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Div, Entity, ObjectFit, RenderImage, SharedString, Stateful,
    Window, div, img, prelude::*, px,
};

use super::pages::small_button;
use super::{group, heading, row};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::lock::{self, Password};
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::{icon, identified, modal_backdrop};
use crate::ui_secret::{SecretEvent, SecretInput};

/// The size of the lock screen as drawn on its card.
const PREVIEW: (f32, f32) = (104.0, 62.0);

/// What of the lock the Privacy page shows.
#[derive(Default)]
pub(crate) struct LockPage {
    has_picture: bool,
    /// The picture kept, small. It comes a moment after the page.
    pub(crate) preview: Option<Arc<RenderImage>>,
    pub(crate) loading: bool,
    /// The file picked last is not a picture rosier can read.
    pub(crate) bad_picture: bool,
    pub(crate) dialog: Option<PasswordDialog>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Change {
    /// A password where there was none.
    Set,
    Another,
    Off,
}

pub(crate) struct PasswordDialog {
    pub(crate) change: Change,
    pub(crate) fields: Vec<Entity<SecretInput>>,
    /// The two new ones differ.
    differs: bool,
    /// The one given as the password in use is not.
    wrong: bool,
    /// Why the change could not be kept.
    failed: Option<SharedString>,
    busy: bool,
    _events: Vec<gpui::Subscription>,
}

impl Change {
    /// The name of each box, from the top.
    fn labels(self) -> &'static [&'static str] {
        match self {
            Change::Set => &["lock.password", "lock.again"],
            Change::Another => &["lock.current", "lock.new", "lock.new-again"],
            Change::Off => &["lock.password"],
        }
    }

    fn title(self) -> &'static str {
        match self {
            Change::Set => "lock.set-title",
            Change::Another => "lock.change-title",
            Change::Off => "lock.off-title",
        }
    }

    fn button(self) -> &'static str {
        match self {
            Change::Set => "lock.set",
            Change::Another => "lock.change-it",
            Change::Off => "lock.off",
        }
    }

    /// Which box asks for the password in use.
    fn current(self) -> Option<usize> {
        (self != Change::Set).then_some(0)
    }

    /// Which box takes the new one. The next takes it again.
    fn first_new(self) -> Option<usize> {
        match self {
            Change::Set => Some(0),
            Change::Another => Some(1),
            Change::Off => None,
        }
    }
}

impl Rosier {
    fn lock_page_mut(&mut self) -> Option<&mut LockPage> {
        self.settings_window.as_mut().map(|w| &mut w.lock)
    }

    /// Reads the picture for its card, as the Privacy page opens and as one is
    /// picked.
    pub(super) fn load_lock_preview(&mut self, cx: &mut Context<Self>) {
        let has_picture = lock::picture_file(&self.db_path).exists();
        let Some(page) = self.lock_page_mut() else { return };
        page.has_picture = has_picture;
        page.loading = has_picture;
        if !has_picture {
            return self.show_lock_preview(None, cx);
        }
        let (pick, db_path) = (self.lock_pick, self.db_path.clone());
        cx.spawn(async move |this, cx| {
            let small = |b| crate::resize::fit(b, 2 * PREVIEW.0 as u32).ok();
            let read = async move { lock::read_picture(&db_path).and_then(small).and_then(to_render_image) };
            let preview = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                let here = this.settings_window.as_ref().is_some_and(|w| w.page == super::Page::Privacy);
                if here && this.lock_pick == pick {
                    this.show_lock_preview(preview, cx);
                }
            });
        })
        .detach();
    }

    fn show_lock_preview(&mut self, preview: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        let Some(page) = self.lock_page_mut() else { return };
        page.loading = false;
        let before = std::mem::replace(&mut page.preview, preview);
        drop_images(before.into_iter().collect(), cx);
        cx.notify();
    }

    pub(super) fn leave_lock_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.lock_page_mut() else { return };
        let page = std::mem::take(page);
        drop_images(page.preview.into_iter().collect(), cx);
    }

    fn pick_lock_picture(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("lock.picture-pick").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.lock_picture_picked(path, cx));
            }
        })
        .detach();
    }

    pub(crate) fn lock_picture_picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.lock_pick += 1;
        let pick = self.lock_pick;
        cx.spawn(async move |this, cx| {
            let picture = cx.background_executor().spawn(async move { lock::picture_of(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                // Another was picked meanwhile, or the plain screen.
                if this.lock_pick != pick {
                    return;
                }
                let kept = picture.and_then(|jpeg| lock::keep_picture(&this.db_path, &jpeg));
                if let Err(e) = &kept {
                    log::info!("a picture for the lock screen: {e:#}");
                }
                if let Some(page) = this.lock_page_mut() {
                    page.bad_picture = kept.is_err();
                    this.load_lock_preview(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn lock_settings(&self, cx: &mut Context<Self>) -> Div {
        let page = self.settings_window.as_ref().map(|w| &w.lock);
        let preview = page.and_then(|p| p.preview.clone());
        let has_picture = page.is_some_and(|p| p.has_picture);
        let screen = self.cards(
            ("settings-lock-screen", has_picture),
            &[(false, t("lock.plain")), (true, t("lock.picture"))],
            false,
            cx,
            |picture, _| {
                let [r, g, b] = lock::PLAIN;
                div()
                    .w(px(PREVIEW.0))
                    .h(px(PREVIEW.1))
                    .rounded(px(5.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme::line())
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|d| match (picture, preview.clone()) {
                        (false, _) => d.bg(gpui::rgb(u32::from_be_bytes([0, r, g, b]))),
                        (true, Some(p)) => d.child(img(p).size_full().rounded(px(4.0)).object_fit(ObjectFit::Cover)),
                        (true, None) => d.child(icon(Icon::Image, 22.0, theme::text_faint())),
                    })
            },
            |this, picture, cx| {
                if picture {
                    return this.pick_lock_picture(cx);
                }
                this.lock_pick += 1;
                lock::forget_picture(&this.db_path);
                if let Some(page) = this.lock_page_mut() {
                    page.bad_picture = false;
                }
                this.load_lock_preview(cx);
            },
        );
        let bad = page.is_some_and(|p| p.bad_picture);
        let now = small_button("lock-now", t("lock.lock")).on_click(cx.listener(|this, _, _, cx| this.lock(cx)));
        let on = self.password.is_some();
        let switch = self.switch("lock-password", on, cx, move |this, cx| {
            this.open_password_dialog(if on { Change::Off } else { Change::Set }, cx);
        });
        let password = div()
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .children(on.then(|| {
                small_button("lock-change", t("lock.change"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_password_dialog(Change::Another, cx)))
            }))
            .child(switch);
        div()
            .child(heading(t("lock.screen")).pt_0())
            .child(screen)
            .children(
                bad.then(|| {
                    div().px_1().pt(px(5.0)).text_xs().text_color(theme::danger()).child(t("lock.picture-bad"))
                }),
            )
            .child(heading(t("lock.lock")))
            .child(group(vec![
                row("lock-row-now", t("lock.now"), Some(tf("lock.now-about", &[("key", "Q".to_string())]).into()), now),
                row("lock-row-password", t("lock.password"), Some(t("lock.password-about").into()), password),
            ]))
    }

    pub(crate) fn open_password_dialog(&mut self, change: Change, cx: &mut Context<Self>) {
        const IDS: [&str; 3] = ["password-0", "password-1", "password-2"];
        let fields: Vec<_> =
            IDS.iter().take(change.labels().len()).map(|id| cx.new(|cx| SecretInput::new(id, cx))).collect();
        fields[0].update(cx, |input, _| input.wants_keys = true);
        let events = fields
            .iter()
            .enumerate()
            .map(|(k, input)| {
                cx.subscribe(input, move |this, _, ev, cx| match ev {
                    SecretEvent::Enter => this.password_entered(k, cx),
                    SecretEvent::Leave => this.close_password_dialog(cx),
                    SecretEvent::Next(back) => this.password_field(k, *back, cx),
                    SecretEvent::Changed => {
                        if let Some(d) = this.lock_page_mut().and_then(|p| p.dialog.as_mut()) {
                            d.differs = false;
                            d.wrong = false;
                        }
                        cx.notify();
                    }
                })
            })
            .collect();
        let Some(page) = self.lock_page_mut() else { return };
        page.dialog = Some(PasswordDialog {
            change,
            fields,
            differs: false,
            wrong: false,
            failed: None,
            busy: false,
            _events: events,
        });
        cx.notify();
    }

    pub(crate) fn close_password_dialog(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.lock_page_mut() {
            page.dialog = None;
            self.keys_back = true;
            cx.notify();
        }
    }

    /// Enter goes to the next box, and in the last one does it.
    fn password_entered(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(d) = self.lock_page_mut().and_then(|p| p.dialog.as_ref()) else { return };
        if k + 1 < d.fields.len() { self.password_field(k, false, cx) } else { self.change_password(cx) }
    }

    fn password_field(&mut self, k: usize, back: bool, cx: &mut Context<Self>) {
        let Some(d) = self.lock_page_mut().and_then(|p| p.dialog.as_ref()) else { return };
        let n = d.fields.len();
        let to = if back { (k + n - 1) % n } else { (k + 1) % n };
        d.fields[to].clone().update(cx, |input, cx| {
            input.wants_keys = true;
            cx.notify();
        });
    }

    /// Does what the dialog is for, or marks the box that keeps it from being
    /// done.
    pub(crate) fn change_password(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.lock_page_mut().and_then(|p| p.dialog.as_mut()).filter(|d| !d.busy) else { return };
        let change = d.change;
        let text = |k: usize| d.fields[k].read(cx).text().to_owned();
        let new = change.first_new().map(|k| (k, text(k), text(k + 1)));
        let current = change.current().map(text);
        let stop = |k: usize, d: &PasswordDialog, cx: &mut Context<Self>| {
            d.fields[k].clone().update(cx, |input, cx| {
                input.wrong = true;
                input.wants_keys = true;
                cx.notify();
            });
            cx.notify();
        };
        if current.as_ref().is_some_and(String::is_empty) {
            return stop(0, d, cx);
        }
        if let Some((k, one, two)) = &new {
            if !lock::valid(one) {
                return stop(*k, d, cx);
            }
            if one != two {
                d.differs = true;
                return stop(k + 1, d, cx);
            }
        }
        d.busy = true;
        d.failed = None;
        let asked = d.fields[0].entity_id();
        let new = new.map(|(_, one, _)| one);
        match current {
            None => self.keep_new_password(new, cx),
            Some(current) => self.check_password(current, cx, move |this, right, cx| {
                // Closed meanwhile, also when another is open by now.
                if this.password_dialog() != Some(asked) {
                    return;
                }
                if right == Some(true) {
                    return this.keep_new_password(new, cx);
                }
                let Some(d) = this.lock_page_mut().and_then(|p| p.dialog.as_mut()) else { return };
                d.busy = false;
                d.wrong = right == Some(false);
                d.fields[0].clone().update(cx, |input, cx| input.clear(cx));
                stop(0, d, cx);
            }),
        }
    }

    /// The dialog that is open, told from another by its first box.
    fn password_dialog(&self) -> Option<gpui::EntityId> {
        Some(self.settings_window.as_ref()?.lock.dialog.as_ref()?.fields[0].entity_id())
    }

    fn keep_new_password(&mut self, new: Option<String>, cx: &mut Context<Self>) {
        let asked = self.password_dialog();
        cx.spawn(async move |this, cx| {
            let made = cx.background_executor().spawn(async move { new.map(|p| Password::new(&p)).transpose() }).await;
            let _ = this.update(cx, |this, cx| {
                if this.password_dialog() != asked {
                    return;
                }
                let kept = made.and_then(|password| this.set_password(password));
                match kept {
                    Ok(()) => this.close_password_dialog(cx),
                    Err(e) => {
                        if let Some(d) = this.lock_page_mut().and_then(|p| p.dialog.as_mut()) {
                            d.busy = false;
                            d.failed = Some(tf("status.save_error", &[("error", format!("{e:#}"))]).into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_password_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.settings_window.as_ref()?.lock.dialog.as_ref()?;
        let fields = d.fields.iter().zip(d.change.labels()).enumerate().map(|(k, (input, label))| {
            let line = if d.change.first_new() == Some(k) {
                Some(password_rule(input.read(cx).text()))
            } else if d.change.current() == Some(k) {
                self.password_line(d.wrong, window)
            } else {
                d.differs
                    .then(|| div().text_xs().text_color(theme::danger()).child(t("lock.differs")).into_any_element())
            };
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(div().px(px(2.0)).text_xs().text_color(theme::text_dim()).child(t(label)))
                .child(input.clone())
                .children(line.map(|line| div().px(px(2.0)).child(line)))
        });
        let accent = |b: Stateful<Div>| {
            b.bg(theme::accent()).text_color(gpui::white()).border_color(theme::accent()).hover(|s| s.opacity(0.9))
        };
        Some(
            modal_backdrop("password-over")
                .rounded(px(super::R_INNER))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    identified("password-dialog")
                        .w(px(360.0))
                        .max_w_full()
                        .p(px(20.0))
                        .rounded(px(theme::R_PANEL))
                        .bg(gpui::Rgba { a: 1.0, ..theme::card() })
                        .border_1()
                        .border_color(theme::glass_edge())
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div().text_size(px(16.0)).font_weight(gpui::FontWeight::MEDIUM).child(t(d.change.title())),
                        )
                        .children(fields)
                        .children(d.failed.clone().map(|e| div().text_xs().text_color(theme::danger()).child(e)))
                        .child(
                            div()
                                .pt(px(4.0))
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_end()
                                .gap_2()
                                .child(small_button("password-cancel", t("remove.cancel")).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| this.close_password_dialog(cx)),
                                ))
                                .child(
                                    accent(small_button("password-ok", t(d.change.button())))
                                        .on_click(cx.listener(|this, _, _, cx| this.change_password(cx))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

/// What a password is made of, in green once `text` is one and in red while it
/// is too short.
fn password_rule(text: &str) -> AnyElement {
    let missing = lock::MIN_LEN.saturating_sub(text.len());
    let (color, text) = match (text.is_empty(), missing) {
        (true, _) => (theme::text_dim(), SharedString::from(t("lock.rule"))),
        (false, 0) => (theme::good(), t("lock.rule").into()),
        (false, n) => (theme::danger(), tf("lock.rule-short", &[("n", n.to_string())]).into()),
    };
    let met = color == theme::good();
    identified("password-rule")
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(color)
        .children(met.then(|| icon(Icon::Check, 12.0, color)))
        // On two lines where a language needs them.
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}
