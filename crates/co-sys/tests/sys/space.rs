//! What a disk has free, and how a person is told of bytes.

use co_sys::{
    Bytes,
    FreeSpace as _,
};
use rustix::fs::statvfs;
use tempfile::TempDir;

/// Breaks: count 1024 in a unit, and the last rows change; choose the unit before the rounding, and one reads "1000 MB".
#[test]
fn bytes_are_told_in_units_of_a_thousand() {
    for (bytes, told) in [
        (0, "0 bytes"),
        (999, "999 bytes"),
        (1_000, "1 KB"),
        (339_001, "340 KB"),
        (999_000, "999 KB"),
        (999_001, "1 MB"),
        (1_000_001, "2 MB"),
        (999_000_000, "999 MB"),
        (999_000_001, "1.0 GB"),
        (1_000_000_000, "1.0 GB"),
        (43_599_999_999, "43.5 GB"),
        (1_048_576_000, "1.0 GB"),
        (54 << 30, "57.9 GB"),
    ] {
        assert_eq!(Bytes(bytes).to_string(), told);
    }
}

/// Break: write past the formatter's width, and a column of sizes stands ragged.
#[test]
fn bytes_fill_the_width_they_are_given() {
    assert_eq!(
        format!("{:>9}|{:<9}|", Bytes(4_300_000_000), Bytes(12_000_000)),
        "   4.3 GB|12 MB    |"
    );
}

/// Break: answer the disk's size, and more is free than the disk holds.
#[test]
fn a_folder_tells_what_its_disk_has_free_and_a_lost_one_an_error() {
    let folder = TempDir::new().expect("a folder");
    let disk = statvfs(folder.path()).expect("the disk");
    let free = folder.path().free_space().expect("its free space");
    assert!(free > 0 && free < disk.f_blocks * disk.f_frsize, "{free}");
    assert!(folder.path().join("gone").free_space().is_err());
}
