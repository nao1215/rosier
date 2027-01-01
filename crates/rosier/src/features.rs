//! The features that the settings turn off as a whole, decided here in one place.
//!
//! `Settings::features` says which are on, as a `Features` that is copied around. An action
//! that the user asks for of a feature takes an `On` of it, which only this module makes, from
//! a `Features` that has it on. So a key, a menu, a button or a drop of a feature turned off has
//! nothing to call. The lists and the panes of one turned off go through `list` and `pane`. What
//! a feature left on files stays.

use crate::library::Scope;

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

    /// `scope`, or all files where it is the list of a feature turned off.
    pub fn list(self, scope: Scope) -> Scope {
        if scope.feature().is_some_and(|f| !self.has(f)) { Scope::All } else { scope }
    }
}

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
        assert!(with(&[]).is_empty() && !with(&[Feature::Tags]).is_empty());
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
}
