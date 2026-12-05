/// Trusted classification of a journal posting.
///
/// Set by the service handler, never read from the wire. A caller-supplied
/// `source` or `is_reversal` alone must not obtain a period-lock or policy
/// exemption.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostingKind {
    Standard,
    Closing,
    Reversal,
}
