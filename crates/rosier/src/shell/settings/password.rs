//! The lock on the Privacy page: its picture, and the dialogs that set, change
//! and turn off its password.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Div, Entity, ObjectFit, RenderImage, SharedString, Stateful,
    Window, div, img, prelude::*, px,
};

use super::super::{Lock, Shell};
use super::pages::small_button;
use super::{group, heading, row, switch};
use crate::app::{Base, Rosier};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::jobs;
use crate::lock::{self, Password};
use crate::prefs::{Background, Settings};
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::{icon, identified, modal_backdrop, round_button};
use crate::ui_secret::{SecretEvent, SecretInput};
use crate::viewer::ui::menus::menu_row;
use crate::window::MainWindow;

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

impl LockPage {
    /// Frees the pictures it shows.
    pub(super) fn leave(&mut self, cx: &mut Context<Rosier>) {
        let page = std::mem::take(self);
        drop_images(page.previews.into_iter().map(|(_, p)| p).collect(), cx);
    }

    fn drop_own_preview(&mut self, cx: &mut Context<Rosier>) {
        let gone = self.previews.extract_if(.., |(b, _)| b.is_none()).map(|(_, p)| p).collect();
        drop_images(gone, cx);
    }

    /// Takes the user's picture off the page.
    pub(in crate::shell) fn forget_own(&mut self, cx: &mut Context<Rosier>) {
        self.drop_own_preview(cx);
        self.own = false;
    }

    /// Puts the pictures for the lock screen on the Privacy page as it opens.
    /// The user's own comes a moment later, also after another was picked. `pick` tells the one
    /// picked now.
    pub(super) fn load_previews(&mut self, db_path: &Path, pick: u32, cx: &mut Context<Rosier>) {
        let own = lock::picture_file(db_path);
        self.own = own.exists();
        self.loading = self.own;
        if self.previews.is_empty() {
            let small = |b| Some((Some(b), to_render_image(lock::builtin_small(b)?)?));
            self.previews = Background::ALL.into_iter().filter_map(small).collect();
        }
        if !self.own {
            return;
        }
        let read = async move { lock::small(&own, PREVIEW_LONG).ok().and_then(to_render_image) };
        jobs::run(cx, read, move |this: &mut Rosier, read, cx| {
            let Some(window) = this.shell.settings_window.as_mut() else { return };
            if window.page == super::Page::Privacy && this.shell.lock.pick() == pick {
                let page = &mut window.lock;
                page.drop_own_preview(cx);
                page.previews.extend(read.map(|p| (None, p)));
                page.loading = false;
                cx.notify();
            }
        });
    }

    pub(crate) fn close_dialog(&mut self, main: &mut MainWindow, cx: &mut Context<Rosier>) {
        if self.dialog.take().is_some() {
            main.give_keys_back();
            cx.notify();
        }
    }

    pub(crate) fn open_dialog(&mut self, change: Change, cx: &mut Context<Rosier>) {
        const IDS: [&str; 3] = ["password-0", "password-1", "password-2"];
        let fields: Vec<_> =
            IDS.iter().take(change.labels().len()).map(|id| cx.new(|cx| SecretInput::new(id, cx))).collect();
        fields[0].update(cx, |input, _| input.wants_keys = true);
        let events = fields
            .iter()
            .enumerate()
            .map(|(k, input)| {
                cx.subscribe(input, move |this, _, ev, cx| match ev {
                    SecretEvent::Enter => this.shell.password_entered(k, &this.base, cx),
                    SecretEvent::Leave => this.shell.close_password_dialog(&mut this.base, cx),
                    SecretEvent::Next(back) => {
                        if let Some(d) = this.shell.password_dialog() {
                            d.go_on(k, *back, cx);
                        }
                    }
                    SecretEvent::Changed => {
                        if let Some(d) = this.shell.password_dialog() {
                            d.differs = false;
                            d.wrong = false;
                        }
                        cx.notify();
                    }
                })
            })
            .collect();
        self.dialog = Some(PasswordDialog {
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

    pub(super) fn render_dialog(&self, lock: &Lock, window: &Window, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let d = self.dialog.as_ref()?;
        let fields = d.fields.iter().zip(d.change.labels()).enumerate().map(|(k, (input, label))| {
            let line = if d.change.first_new() == Some(k) {
                Some(password_rule(input.read(cx).text()))
            } else if d.change.current() == Some(k) {
                lock.password_line(d.wrong, window)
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
                                .child(small_button("password-cancel", t("remove.cancel")).on_click(cx.listener(
                                    |this, _: &ClickEvent, _, cx| this.shell.close_password_dialog(&mut this.base, cx),
                                )))
                                .child(accent(small_button("password-ok", t(d.change.button()))).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(d) = this.shell.password_dialog() {
                                            d.go(this.base.saver.db_path(), cx);
                                        }
                                    }),
                                )),
                        ),
                )
                .into_any_element(),
        )
    }

    /// What of the lock is set. `after` chooses when rosier locks by itself.
    pub(super) fn render(&self, base: &Base, lock: &Lock, after: Div, cx: &mut Context<Rosier>) -> Div {
        let own = self.own;
        let picks = Background::ALL.into_iter().map(Some).chain(own.then_some(None));
        let screens = picks.map(|pick| {
            let on = if own && base.settings.own_background {
                pick.is_none()
            } else {
                pick == Some(base.settings.background)
            };
            let preview = self.previews.iter().find(|(b, _)| *b == pick).map(|(_, p)| p.clone());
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
                .on_click(cx.listener(move |this, _, _, cx| this.shell.set_background(&mut this.base, pick, cx)))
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
                            this.shell.lock.pick_anew();
                            this.shell.remove_lock_picture(&mut this.base, cx);
                        }))
                }))
        });
        let screen = div().flex().flex_row().flex_wrap().gap(px(6.0)).children(screens);
        let choose =
            small_button("lock-picture", t("lock.picture")).on_click(cx.listener(|_, _, _, cx| ask_for_picture(cx)));
        let now = small_button("lock-now", t("lock.lock")).on_click(cx.listener(|this, _, _, cx| this.lock(cx)));
        let on = lock.has_password();
        let switch = switch("lock-password", on, cx, move |this, cx| {
            if let Some(page) = this.shell.lock_page_mut() {
                page.open_dialog(if on { Change::Off } else { Change::Set }, cx);
            }
        });
        let password = div()
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .children(on.then(|| {
                small_button("lock-change", t("lock.change")).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(page) = this.shell.lock_page_mut() {
                        page.open_dialog(Change::Another, cx);
                    }
                }))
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
                self.bad_picture.then(|| {
                    div().px_1().pt(px(5.0)).text_xs().text_color(theme::danger()).child(t("lock.picture-bad"))
                }),
            )
            .child(heading(t("lock.lock")))
            .child(group(vec![
                row("lock-row-now", t("lock.now"), Some(tf("lock.now-about", &[("key", "Q".to_string())]).into()), now),
                row("lock-row-after", t("lock.after"), Some(t("lock.after-about").into()), after),
                row("lock-row-password", t("lock.password"), Some(t("lock.password-about").into()), password),
            ]))
    }
}

impl PasswordDialog {
    /// Tells the dialog from another one.
    fn id(&self) -> gpui::EntityId {
        self.fields[0].entity_id()
    }

    /// Gives the keys to the box after the `k`th, or to the one before.
    fn go_on(&self, k: usize, back: bool, cx: &mut Context<Rosier>) {
        let n = self.fields.len();
        let to = if back { (k + n - 1) % n } else { (k + 1) % n };
        self.fields[to].clone().update(cx, |input, cx| {
            input.wants_keys = true;
            cx.notify();
        });
    }

    /// Marks the `k`th box, which keeps the change from being done.
    fn stop_at(&self, k: usize, cx: &mut Context<Rosier>) {
        self.fields[k].clone().update(cx, |input, cx| {
            input.refuse(cx);
            input.wants_keys = true;
        });
        cx.notify();
    }

    /// Does what the dialog is for, or marks the box that keeps it from being
    /// done.
    pub(crate) fn go(&mut self, db_path: &Path, cx: &mut Context<Rosier>) {
        if self.busy {
            return;
        }
        let text = |k: usize| self.fields[k].read(cx).text().to_owned();
        let new = self.change.first_new().map(|k| (k, text(k), text(k + 1)));
        let current = self.change.current().map(text);
        if current.as_ref().is_some_and(String::is_empty) {
            return self.stop_at(0, cx);
        }
        if let Some((k, one, two)) = &new {
            if !lock::valid(one) {
                return self.stop_at(*k, cx);
            }
            if one != two {
                self.differs = true;
                return self.stop_at(k + 1, cx);
            }
        }
        self.busy = true;
        self.failed = None;
        let asked = self.id();
        let new = new.map(|(_, one, _)| one);
        let Some(current) = current else { return keep_new_password(new, asked, cx) };
        Lock::check_password(db_path, current, cx, move |this, right, cx| {
            // Closed meanwhile, also when another is open by now.
            let Some(d) = this.shell.password_dialog().filter(|d| d.id() == asked) else { return };
            if right == Some(true) {
                return keep_new_password(new, asked, cx);
            }
            d.busy = false;
            d.wrong = right == Some(false);
            d.fields[0].clone().update(cx, |input, cx| input.clear(cx));
            d.stop_at(0, cx);
        });
    }
}

/// Makes `new` the password, or none, unless the dialog `asked` is closed meanwhile.
fn keep_new_password(new: Option<String>, asked: gpui::EntityId, cx: &mut Context<Rosier>) {
    let made = async move { new.map(|p| Password::new(&p)).transpose() };
    jobs::run(cx, made, move |this: &mut Rosier, made, cx| {
        if this.shell.password_dialog().is_none_or(|d| d.id() != asked) {
            return;
        }
        let db_path = this.base.saver.db_path();
        match made.and_then(|password| this.shell.lock.set_password(db_path, password)) {
            Ok(()) => this.shell.close_password_dialog(&mut this.base, cx),
            Err(e) => {
                if let Some(d) = this.shell.password_dialog() {
                    d.busy = false;
                    d.failed = Some(tf("status.save_error", &[("error", format!("{e:#}"))]).into());
                }
            }
        }
        cx.notify();
    });
}

/// Has the user pick a file for the lock screen.
fn ask_for_picture(cx: &mut Context<Rosier>) {
    let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("lock.picture-pick").into()),
    });
    jobs::wait(cx, rx, |this: &mut Rosier, picked, cx| {
        if let Ok(Ok(Some(paths))) = picked
            && let Some(path) = paths.into_iter().next()
        {
            this.shell.lock.take_picture(path, cx);
        }
    });
}

impl super::SettingsWindow {
    /// After how many minutes rosier locks by itself.
    pub(super) fn lock_after_choice(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        let name = |n: u8| match n {
            0 => SharedString::from(t("lock.after-off")),
            n => tf("lock.after-min", &[("n", n.to_string())]).into(),
        };
        let now = settings.lock_after;
        self.choice_list("lock-after", name(now), cx, |cx| {
            div().children([0, 1, 5, 10, 15, 30].map(|n| {
                menu_row(format!("lock-after-{n}").into(), name(n).to_string(), n == now).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.base.settings.lock_after = n;
                        this.shell.close_list(cx);
                    },
                ))
            }))
        })
    }
}

impl Lock {
    /// Has the picture in the file `path` on the lock screen, once it is read.
    pub(crate) fn take_picture(&mut self, path: PathBuf, cx: &mut Context<Rosier>) {
        let pick = self.pick_anew();
        let from = path.clone();
        jobs::run(cx, async move { lock::picture_of(&from) }, move |this: &mut Rosier, picture, cx| {
            // Another was picked meanwhile, or one of rosier's own.
            if this.shell.lock.pick() != pick {
                return;
            }
            // A look for the file of the one before, still going on, is not
            // about this one.
            let pick = this.shell.lock.pick_anew();
            let db_path = this.base.saver.db_path();
            let kept = picture.and_then(|jpeg| lock::keep_picture(db_path, &jpeg, &path));
            match &kept {
                Ok(()) => this.base.settings.own_background = true,
                Err(e) => log::info!("a picture for the lock screen: {e:#}"),
            }
            if let Some(page) = this.shell.lock_page_mut() {
                page.bad_picture = kept.is_err();
                page.load_previews(db_path, pick, cx);
            }
        });
    }
}

impl Shell {
    fn password_dialog(&mut self) -> Option<&mut PasswordDialog> {
        self.lock_page_mut()?.dialog.as_mut()
    }

    pub(crate) fn close_password_dialog(&mut self, base: &mut Base, cx: &mut Context<Rosier>) {
        if let Some(page) = self.lock_page_mut() {
            page.close_dialog(&mut base.window, cx);
        }
    }

    /// Enter goes to the next box, and in the last one does it.
    fn password_entered(&mut self, k: usize, base: &Base, cx: &mut Context<Rosier>) {
        let Some(d) = self.password_dialog() else { return };
        if k + 1 < d.fields.len() { d.go_on(k, false, cx) } else { d.go(base.saver.db_path(), cx) }
    }

    /// Takes one of the pictures that come with rosier, or the user's own. That
    /// one stays there to pick again.
    fn set_background(&mut self, base: &mut Base, picked: Option<Background>, cx: &mut Context<Rosier>) {
        base.settings.own_background = picked.is_none();
        if let Some(background) = picked {
            base.settings.background = background;
        }
        // One still being read is no longer wanted.
        let pick = self.lock.pick_anew();
        if let Some(page) = self.lock_page_mut() {
            page.bad_picture = false;
            if page.loading {
                page.load_previews(base.saver.db_path(), pick, cx);
            }
        }
        cx.notify();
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
