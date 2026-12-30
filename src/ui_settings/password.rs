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
use crate::prefs::Background;
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::{icon, identified, modal_backdrop, round_button};
use crate::ui_menus::menu_row;
use crate::ui_secret::{SecretEvent, SecretInput};

/// How tall the pictures for the lock screen are here, and the least width of
/// one before they go on another line.
const PREVIEW_H: f32 = 58.0;
const PREVIEW_MIN_W: f32 = 78.0;
/// The longer side they are drawn with, for a screen of twice the density.
const PREVIEW_LONG: u32 = 240;

/// The pictures to pick from, small. None is the user's own.
type Previews = Vec<(Option<Background>, Arc<RenderImage>)>;

/// What of the lock the Privacy page shows.
#[derive(Default)]
pub(crate) struct LockPage {
    /// A picture of the user's is kept.
    own: bool,
    pub(crate) previews: Previews,
    /// It is still read.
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
        self.shell.settings_window.as_mut().map(|w| &mut w.lock)
    }

    /// Puts the pictures for the lock screen on the Privacy page as it opens.
    /// The user's own comes a moment later, also after another was picked.
    pub(super) fn load_lock_previews(&mut self, cx: &mut Context<Self>) {
        let own = lock::picture_file(&self.saver.db_path);
        let Some(page) = self.lock_page_mut() else { return };
        page.own = own.exists();
        page.loading = page.own;
        if page.previews.is_empty() {
            let small = |b| Some((Some(b), to_render_image(lock::builtin_small(b)?)?));
            page.previews = Background::ALL.into_iter().filter_map(small).collect();
        }
        if !page.own {
            return;
        }
        let pick = self.shell.lock_pick;
        cx.spawn(async move |this, cx| {
            let read = async move { lock::small(&own, PREVIEW_LONG).ok().and_then(to_render_image) };
            let read = cx.background_executor().spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                let here = this.shell.settings_window.as_ref().is_some_and(|w| w.page == super::Page::Privacy);
                if here && this.shell.lock_pick == pick {
                    this.drop_own_preview(cx);
                    let Some(page) = this.lock_page_mut() else { return };
                    page.previews.extend(read.map(|p| (None, p)));
                    page.loading = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn drop_own_preview(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.lock_page_mut() else { return };
        let gone = page.previews.extract_if(.., |(b, _)| b.is_none()).map(|(_, p)| p).collect();
        drop_images(gone, cx);
    }

    pub(super) fn leave_lock_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.lock_page_mut() else { return };
        let page = std::mem::take(page);
        drop_images(page.previews.into_iter().map(|(_, p)| p).collect(), cx);
    }

    /// Takes one of the pictures that come with rosier, or the user's own. That
    /// one stays there to pick again.
    fn set_background(&mut self, pick: Option<Background>, cx: &mut Context<Self>) {
        self.settings.own_background = pick.is_none();
        if let Some(background) = pick {
            self.settings.background = background;
        }
        // One still being read is no longer wanted.
        self.shell.lock_pick += 1;
        if let Some(page) = self.lock_page_mut() {
            page.bad_picture = false;
            if page.loading {
                self.load_lock_previews(cx);
            }
        }
        cx.notify();
    }

    /// Takes the user's picture off the page.
    pub(crate) fn forget_own_preview(&mut self, cx: &mut Context<Self>) {
        self.drop_own_preview(cx);
        if let Some(page) = self.lock_page_mut() {
            page.own = false;
        }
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
        self.shell.lock_pick += 1;
        let pick = self.shell.lock_pick;
        cx.spawn(async move |this, cx| {
            let from = path.clone();
            let picture = cx.background_executor().spawn(async move { lock::picture_of(&from) }).await;
            let _ = this.update(cx, |this, cx| {
                // Another was picked meanwhile, or one of rosier's own.
                if this.shell.lock_pick != pick {
                    return;
                }
                // A look for the file of the one before, still going on, is not
                // about this one.
                this.shell.lock_pick += 1;
                let kept = picture.and_then(|jpeg| lock::keep_picture(&this.saver.db_path, &jpeg, &path));
                match &kept {
                    Ok(()) => this.settings.own_background = true,
                    Err(e) => log::info!("a picture for the lock screen: {e:#}"),
                }
                if let Some(page) = this.lock_page_mut() {
                    page.bad_picture = kept.is_err();
                    this.load_lock_previews(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn lock_settings(&self, cx: &mut Context<Self>) -> Div {
        let page = self.shell.settings_window.as_ref().map(|w| &w.lock);
        let own = page.is_some_and(|p| p.own);
        let picks = Background::ALL.into_iter().map(Some).chain(own.then_some(None));
        let screens = picks.map(|pick| {
            let on = if own && self.settings.own_background {
                pick.is_none()
            } else {
                pick == Some(self.settings.background)
            };
            let preview = page.and_then(|p| p.previews.iter().find(|(b, _)| *b == pick)).map(|(_, p)| p.clone());
            let id = pick.map_or("own", Background::key);
            identified(SharedString::from(format!("lock-screen-{id}")))
                .relative()
                .flex_1()
                .min_w(px(PREVIEW_MIN_W))
                .h(px(PREVIEW_H))
                .p(px(2.0))
                .rounded(px(9.0))
                .border(px(1.5))
                .border_color(if on { theme::text() } else { gpui::transparent_black().into() })
                .cursor_pointer()
                .child(
                    // Out of the layout, where a tall picture would be as
                    // tall as its own shape and show its top alone.
                    div().relative().size_full().rounded(px(6.0)).overflow_hidden().bg(theme::raised()).children(
                        preview.map(|p| img(p).absolute().size_full().rounded(px(6.0)).object_fit(ObjectFit::Cover)),
                    ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_background(pick, cx)))
                .children(pick.is_none().then(|| {
                    round_button("lock-screen-remove", 18.0)
                        .absolute()
                        .top(px(4.0))
                        .right(px(4.0))
                        .bg(gpui::rgba(0x000000b0))
                        .hover(|s| s.bg(gpui::black()))
                        .child(icon(Icon::Close, 11.0, gpui::rgb(0xffffff)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.shell.lock_pick += 1;
                            this.remove_lock_picture(cx);
                        }))
                }))
        });
        let screen = div().flex().flex_row().flex_wrap().gap(px(6.0)).children(screens);
        let choose = small_button("lock-picture", t("lock.picture"))
            .on_click(cx.listener(|this, _, _, cx| this.pick_lock_picture(cx)));
        let bad = page.is_some_and(|p| p.bad_picture);
        let now = small_button("lock-now", t("lock.lock")).on_click(cx.listener(|this, _, _, cx| this.lock(cx)));
        let on = self.shell.password.is_some();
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .pb(px(5.0))
                    .child(heading(t("lock.screen")).p_0().px_1())
                    .child(choose),
            )
            .child(screen)
            .children(
                bad.then(|| {
                    div().px_1().pt(px(5.0)).text_xs().text_color(theme::danger()).child(t("lock.picture-bad"))
                }),
            )
            .child(heading(t("lock.lock")))
            .child(group(vec![
                row("lock-row-now", t("lock.now"), Some(tf("lock.now-about", &[("key", "Q".to_string())]).into()), now),
                row("lock-row-after", t("lock.after"), Some(t("lock.after-about").into()), self.lock_after_choice(cx)),
                row("lock-row-password", t("lock.password"), Some(t("lock.password-about").into()), password),
            ]))
    }

    /// After how many minutes rosier locks by itself.
    fn lock_after_choice(&self, cx: &mut Context<Self>) -> Div {
        let name = |n: u8| match n {
            0 => SharedString::from(t("lock.after-off")),
            n => tf("lock.after-min", &[("n", n.to_string())]).into(),
        };
        let now = self.settings.lock_after;
        self.choice_list("lock-after", name(now), cx, |cx| {
            div().children([0, 1, 5, 10, 15, 30].map(|n| {
                menu_row(format!("lock-after-{n}").into(), name(n).to_string(), n == now).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.settings.lock_after = n;
                        this.close_list(cx);
                    },
                ))
            }))
        })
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
        if self.lock_page_mut().is_some_and(|page| page.dialog.take().is_some()) {
            self.shell.keys_back = true;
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
                input.refuse(cx);
                input.wants_keys = true;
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
        Some(self.shell.settings_window.as_ref()?.lock.dialog.as_ref()?.fields[0].entity_id())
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
        let d = self.shell.settings_window.as_ref()?.lock.dialog.as_ref()?;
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
