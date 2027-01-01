//! What only macOS does.

use std::path::Path;

use co_disk::Users;
use co_sys::LSOF;

use super::Lsof;

/// Break: start `lsof` by its name alone: launchd's search path has no `/usr/sbin`, and everything stays.
#[test]
fn lsof_is_started_without_a_search_path() {
    let there = Path::new(LSOF);
    assert!(there.is_absolute() && there.exists(), "{LSOF}");
    assert_eq!(
        Users::now(&Lsof(Some(0), "p1\ncinit\nn/\n"), None)
            .expect("a list")
            .open
            .len(),
        1
    );
}
