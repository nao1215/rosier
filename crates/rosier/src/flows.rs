//! The actions that change more than one of the things rosier keeps.
//!
//! Each borrows only what it changes, and knows nothing of gpui or the window. It returns what is
//! left to do there, such as reading a file again.

pub(crate) mod hide;
pub(crate) mod lists;
