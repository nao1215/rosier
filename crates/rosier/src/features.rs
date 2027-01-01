//! The features that the settings turn off as a whole, decided here in one place.
//!
//! `Settings::features` says which are on, as a `Features` that is copied around. An action
//! that the user asks for of a feature takes an `On` of it, which only this module makes, from
//! a `Features` that has it on. So a key, a menu, a button or a drop of a feature turned off has
//! nothing to call. The lists and the panes of one turned off go through `list` and `pane`. What
//! a feature left on files stays.

use std::marker::PhantomData;
use std::path::PathBuf;

use crate::library::{ListOf, PaneSource, Scope};

/// What can be turned off as a whole, and is gone from the screen and the keys then. What it
/// left on files stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Favorites,
    Stars,
    Tags,
    FolderColors,
    Boards,
    SeekFrames,
}

impl Feature {
    pub const ALL: [Feature; 6] = [
        Feature::Favorites,
        Feature::Stars,
        Feature::Tags,
        Feature::FolderColors,
        Feature::Boards,
        Feature::SeekFrames,
    ];

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Which features are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features(u8);

impl Features {
    /// Those that `on` says are.
    pub fn of(on: impl Fn(Feature) -> bool) -> Self {
        Features(Feature::ALL.into_iter().filter(|&f| on(f)).fold(0, |all, f| all | f.bit()))
    }

    pub fn has(self, feature: Feature) -> bool {
        self.0 & feature.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Those on here that are not in `other`.
    pub fn without(self, other: Features) -> Features {
        Features(self.0 & !other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Feature> {
        Feature::ALL.into_iter().filter(move |&f| self.has(f))
    }

    /// The proof that `F` is on, for an action of it.
    pub fn on<F: Switch>(self) -> Option<On<F>> {
        self.has(F::FEATURE).then_some(On(PhantomData))
    }

    pub fn favorites(self) -> Option<On<Favorites>> {
        self.on()
    }

    pub fn stars(self) -> Option<On<Stars>> {
        self.on()
    }

    pub fn tags(self) -> Option<On<Tags>> {
        self.on()
    }

    pub fn folder_colors(self) -> Option<On<FolderColors>> {
        self.on()
    }

    pub fn boards(self) -> Option<On<Boards>> {
        self.on()
    }

    pub fn seek_frames(self) -> Option<On<SeekFrames>> {
        self.on()
    }

    /// `scope`, or all files where it is the list of a feature turned off.
    pub fn list(self, scope: Scope) -> Scope {
        if scope.feature().is_some_and(|f| !self.has(f)) { Scope::All } else { scope }
    }

    /// Whether a pane from `source` through `list` goes through a feature turned off.
    pub fn leaves_pane(self, source: &PaneSource, list: Option<&ListOf>) -> bool {
        let off = |f: Option<Feature>| f.is_some_and(|f| !self.has(f));
        off(source.feature()) || off(list.and_then(|l| l.scope.feature()))
    }

    /// Where a pane goes from `source` through `list`. A list of a feature turned off is
    /// gone, and the favorites turned off are the folder of its file, `folder`. None when that
    /// is not known.
    pub fn pane(
        self,
        source: PaneSource,
        list: Option<ListOf>,
        folder: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<(PaneSource, Option<ListOf>)> {
        let list = list.filter(|l| l.scope.feature().is_none_or(|f| self.has(f)));
        let source = match source.feature() {
            Some(f) if !self.has(f) => PaneSource::Folder(folder()?),
            _ => source,
        };
        Some((source, list))
    }
}

/// A feature that an action asks to be on.
pub trait Switch {
    const FEATURE: Feature;
}

/// That feature `F` is on. Only `Features` makes one, where it is.
pub struct On<F>(PhantomData<F>);

impl<F> Clone for On<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F> Copy for On<F> {}

/// A test that calls an action itself, as the keys and buttons would that have the feature on.
#[cfg(test)]
impl<F> On<F> {
    pub fn test() -> Self {
        On(PhantomData)
    }
}

macro_rules! switches {
    ($($name:ident),*) => {$(
        /// The feature of that name, for `On`.
        pub enum $name {}

        impl Switch for $name {
            const FEATURE: Feature = Feature::$name;
        }
    )*};
}

switches!(Favorites, Stars, Tags, FolderColors, Boards, SeekFrames);

#[cfg(test)]
mod tests {
    use super::*;

    fn with(on: &[Feature]) -> Features {
        Features::of(|f| on.contains(&f))
    }

    #[test]
    fn each_feature_is_on_alone() {
        for f in Feature::ALL {
            let one = with(&[f]);
            assert_eq!(one.iter().collect::<Vec<_>>(), [f]);
            assert!(Feature::ALL.iter().all(|&g| one.has(g) == (g == f)));
        }
        assert!(with(&[]).is_empty() && with(&[]).stars().is_none());
        assert!(with(&[Feature::Stars]).stars().is_some() && with(&[Feature::Stars]).tags().is_none());
    }

    #[test]
    fn what_is_turned_off_is_what_was_on() {
        let before = with(&[Feature::Stars, Feature::Tags]);
        let after = with(&[Feature::Tags, Feature::Boards]);
        assert_eq!(before.without(after).iter().collect::<Vec<_>>(), [Feature::Stars]);
        assert_eq!(after.without(before).iter().collect::<Vec<_>>(), [Feature::Boards]);
    }

    #[test]
    fn a_list_turned_off_is_all_files() {
        let none = with(&[]);
        for scope in [Scope::Favorites, Scope::Rated, Scope::Tag(None), Scope::Tag(Some("a".into())), Scope::Boards] {
            assert_eq!(none.list(scope.clone()), Scope::All, "{scope:?}");
            assert_eq!(Features::of(|_| true).list(scope.clone()), scope);
        }
        assert_eq!(none.list(Scope::Hidden), Scope::Hidden);
    }

    #[test]
    fn a_pane_turned_off_goes_through_its_folder() {
        use crate::library::{KindFilter, Orientation, SortBy, Subfolders};
        let list = |scope| ListOf {
            scope,
            subfolders: Subfolders::Included,
            kind: KindFilter::All,
            orientation: Orientation::All,
            sort: SortBy::Name,
            dir: None,
            query: Default::default(),
        };
        let dir = || Some(PathBuf::from("/a"));
        let none = with(&[]);
        let folder = PaneSource::Folder("/b".into());
        assert_eq!(none.pane(folder.clone(), Some(list(Scope::Rated)), dir), Some((folder.clone(), None)));
        assert_eq!(none.pane(PaneSource::Favorites, None, dir), Some((PaneSource::Folder("/a".into()), None)));
        assert_eq!(none.pane(PaneSource::Favorites, None, || None), None);
        let kept = Some(list(Scope::All));
        assert_eq!(none.pane(folder.clone(), kept.clone(), dir), Some((folder.clone(), kept.clone())));
        let all = Features::of(|_| true);
        assert_eq!(all.pane(PaneSource::Favorites, None, dir), Some((PaneSource::Favorites, None)));
        assert!(none.leaves_pane(&PaneSource::Favorites, None));
        assert!(none.leaves_pane(&folder, Some(&list(Scope::Tag(None)))));
        assert!(!none.leaves_pane(&folder, kept.as_ref()) && !all.leaves_pane(&PaneSource::Favorites, None));
    }
}
