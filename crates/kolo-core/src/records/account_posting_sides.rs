use serde::{Deserialize, Serialize};

/// Which journal-line sides an account accepts.
///
/// Orthogonal to [`super::AccountType`]: the account type still decides the
/// normal balance side and reporting classification. The default `Both`
/// preserves the behaviour of every account created before this policy existed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountPostingSides {
    #[default]
    Both,
    DebitOnly,
    CreditOnly,
}

impl AccountPostingSides {
    /// Text codec for `finance."Accounts"."AllowedPostingSides"`.
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::DebitOnly => "DebitOnly",
            Self::CreditOnly => "CreditOnly",
        }
    }

    /// Inverse of [`Self::as_db_str`]. An unknown stored value is a data error,
    /// never a silent default.
    pub fn from_db_str(value: &str) -> Option<Self> {
        match value {
            "Both" => Some(Self::Both),
            "DebitOnly" => Some(Self::DebitOnly),
            "CreditOnly" => Some(Self::CreditOnly),
            _ => None,
        }
    }

    /// Whether a line on the supplied side is permitted.
    pub const fn permits(self, is_debit: bool) -> bool {
        match self {
            Self::Both => true,
            Self::DebitOnly => is_debit,
            Self::CreditOnly => !is_debit,
        }
    }
}
