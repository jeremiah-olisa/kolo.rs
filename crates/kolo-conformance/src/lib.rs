//! Real differential conformance harness for the C# v3 hash oracle.
//!
//! Every [`CorpusCase`] is one line of the append-only corpus exported by
//! `Kolo.Ledger`: the exact `JournalEntryV3` fields, the HMAC key bytes and the
//! **oracle's** expected hash. This crate replays those cases through
//! [`kolo_core::hash`] and reports the result.
//!
//! This is evidence, **not** a second implementation of the hash chain. No
//! preimage, HMAC or hex logic lives here; all of it belongs to
//! `kolo_core::hash`. A passing run is a claim only about the cases in the
//! corpus: the gate is at least 10,000 cases at 100.000% (zero failures).
//!
//! Layout: [`CorpusCase`] is one corpus line, [`load_corpus`] parses JSON Lines,
//! [`verify_case`] compares one case, [`replay`] tallies a whole corpus into a
//! [`ReplaySummary`]. Thresholds and encoding constants live in `constants`.

mod constants;
mod corpus;
mod corpus_case;
mod replay;
mod replay_summary;

#[cfg(test)]
mod tests;

pub use constants::{BOM_CHAR, CORPUS_PATH_ENV, GOLDEN_PATH_ENV, MAX_PRINTED_FAILURES, MIN_CASES};
pub use corpus::load_corpus;
pub use corpus_case::CorpusCase;
pub use replay::{replay, verify_case};
pub use replay_summary::ReplaySummary;
