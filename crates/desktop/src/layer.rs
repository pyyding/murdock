//! GPUI draws every `deferred` element of a frame after the page, sorted by its priority alone:
//! one raised from inside another — a split button's ▾ menu in the merge dialog, a hover card in
//! a flow card — is **not** drawn over the thing that raised it unless its number is higher.

pub const DIALOG: usize = 2;
pub const OVER_DIALOG: usize = 3;
pub const INTERRUPT: usize = 4;
pub const TIP: usize = murdock_kit::popup::TIP;
