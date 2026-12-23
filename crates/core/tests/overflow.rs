use std::hint::black_box;

// Run under --release too: wrapping a counter must not silently restart it at zero.
#[test]
#[should_panic(expected = "attempt to add with overflow")]
fn counter_overflow_traps() {
    black_box(black_box(u64::MAX) + 1);
}
