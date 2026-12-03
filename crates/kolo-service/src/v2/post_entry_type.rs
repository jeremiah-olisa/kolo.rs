//! Debit/credit marker used by [`crate::v2::PostBuilder`].

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PostEntryType {
    Debit,
    Credit,
}

impl PostEntryType {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Debit => "Debit",
            Self::Credit => "Credit",
        }
    }
}
