//! Fields needed to post one account-closing entry.

use kolo_core::{LedgerId, Money};

pub(super) struct ClosingLine {
    pub(super) reference: String,
    pub(super) description: String,
    pub(super) lines: Vec<(LedgerId, Money, bool)>,
}
