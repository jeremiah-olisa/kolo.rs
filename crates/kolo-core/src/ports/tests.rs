use super::*;

#[test]
fn monotonic_ids_are_nonzero_and_unique() {
    let source = MonotonicIdSource::default();
    let first = source.new_id();
    let second = source.new_id();
    assert!(!first.is_zero());
    assert!(!second.is_zero());
    assert_ne!(first, second);
    assert_eq!(first.to_string().len(), 36);
}

#[test]
fn independent_id_sources_never_collide() {
    // Two doors are separate processes, each with its own source whose
    // counter starts at 1. A time-only prefix made their first ids equal,
    // which surfaced as duplicate-key 500s. Build two sources back to back
    // (the worst case for a clock-based prefix) and compare the sequences.
    let first = MonotonicIdSource::default();
    let second = MonotonicIdSource::default();

    let mut seen = std::collections::HashSet::new();
    for source in [&first, &second] {
        for _ in 0..64 {
            assert!(seen.insert(source.new_id()), "duplicate id across sources");
        }
    }
}
