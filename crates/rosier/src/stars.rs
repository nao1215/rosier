//! The five stars a file is rated with. The tiles, the bar of the files chosen and the player's
//! bar each have a row of them. They light up to the star under the pointer, and a click gives
//! that many, all alike.

use crate::entries::EntryIx;

/// A row of five stars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    Tile(EntryIx),
    /// The bar of the files chosen.
    Chosen,
    /// The player's bar of a pane.
    Pane(usize),
}

/// The star under the pointer, and its row.
#[derive(Default)]
pub(crate) struct Over(Option<(Row, u8)>);

impl Over {
    /// The star of `row` under the pointer.
    pub(crate) fn at(&self, row: Row) -> Option<u8> {
        self.0.filter(|(at, _)| *at == row).map(|(_, n)| n)
    }

    /// The pointer came on star `n` of `row`, or left it.
    pub(crate) fn hover(&mut self, row: Row, n: u8, on: bool) {
        if on {
            self.0 = Some((row, n));
        } else {
            self.0.take_if(|at| *at == (row, n));
        }
    }

    /// The pointer is on none, as the row is gone.
    pub(crate) fn leave(&mut self) {
        self.0 = None;
    }

    /// The row `row` is gone, and the pointer with it.
    pub(crate) fn leave_row(&mut self, row: Row) {
        self.0.take_if(|(at, _)| *at == row);
    }
}

/// How many stars are lit in a row: up to the one under the pointer, which is what a click
/// gives, else as many as the file has.
pub(crate) fn lit(rating: u8, over: Option<u8>) -> u8 {
    over.unwrap_or(rating)
}

/// What a click on star `n` leaves a file that has `now`: that many, or none on the one it has.
pub(crate) fn after_click(now: u8, n: u8) -> u8 {
    if now == n { 0 } else { n }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_lights_up_to_the_star_under_the_pointer() {
        assert_eq!(lit(4, None), 4);
        assert_eq!(lit(4, Some(2)), 2);
        assert_eq!(lit(0, Some(5)), 5);
    }

    #[test]
    fn a_click_gives_so_many_stars_or_takes_them_away() {
        assert_eq!(after_click(4, 5), 5);
        assert_eq!(after_click(4, 4), 0);
        assert_eq!(after_click(0, 3), 3);
    }

    #[test]
    fn only_the_row_under_the_pointer_lights_up() {
        let mut over = Over::default();
        over.hover(Row::Chosen, 3, true);
        assert_eq!((over.at(Row::Chosen), over.at(Row::Pane(0))), (Some(3), None));
        // Leaving another star leaves this one lit.
        over.hover(Row::Chosen, 2, false);
        assert_eq!(over.at(Row::Chosen), Some(3));
        over.hover(Row::Chosen, 3, false);
        assert_eq!(over.at(Row::Chosen), None);
    }
}
