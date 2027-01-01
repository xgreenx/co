//! `HeldMemory::of`: the counted tables ordered with the largest first, and the footprint bytes that no table names.

use co_core::daemon::{
    CountsMemory,
    HeldMemory,
    MemoryKind,
    MemoryTable,
};

/// A holder that reports the tables it was built with.
struct Holder(Vec<MemoryTable>);

impl CountsMemory for Holder {
    fn held(&self) -> Vec<MemoryTable> {
        self.0.clone()
    }
}

fn table(bytes: usize) -> MemoryTable {
    MemoryTable {
        kind: MemoryKind::GitHubFiles,
        entries: 1,
        open: None,
        bytes,
        largest: Some(bytes),
    }
}

#[test]
fn the_tables_stand_largest_first_and_the_footprint_leaves_the_rest_unnamed() {
    let small = Holder(vec![table(10)]);
    let big = Holder(vec![table(100)]);
    let held = HeldMemory::of(Some(1000), &[&small as &dyn CountsMemory, &big]);
    let bytes: Vec<usize> = held.tables.iter().map(|table| table.bytes).collect();
    assert_eq!(bytes, [100, 10], "the largest table first");
    assert_eq!(
        held.unnamed(),
        Some(890),
        "1000 footprint less 100 and 10 counted"
    );
}

#[test]
fn without_a_footprint_nothing_is_unnamed() {
    let held = HeldMemory::of(None, &[&Holder(vec![table(10)]) as &dyn CountsMemory]);
    assert_eq!(held.unnamed(), None);
}

#[test]
fn counted_bytes_past_the_footprint_leave_no_negative_unnamed() {
    let held = HeldMemory::of(Some(5), &[&Holder(vec![table(10)]) as &dyn CountsMemory]);
    assert_eq!(held.unnamed(), Some(0));
}
