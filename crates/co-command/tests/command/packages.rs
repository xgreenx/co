//! Cargo's packages that a locked command meets: one left half unpacked goes aside before cargo starts.

use std::{
    error::Error,
    fs,
    path::Path,
};

use co_command::lock::packages::PackageCache;
use co_sys::FileLock;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The sources of one registry below a cargo home.
const SOURCES: &str = "registry/src/index.crates.io-0123456789abcdef";

/// A cargo home with a package unpacked whole and one that cargo left half unpacked, a closed name in it.
fn home() -> Result<TempDir, Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let whole = home.path().join(SOURCES).join("whole-1.0.0");
    fs::create_dir_all(&whole)?;
    fs::write(whole.join(".cargo-ok"), r#"{"v":1}"#)?;
    let half = home.path().join(SOURCES).join("half-1.2.2");
    fs::create_dir_all(&half)?;
    fs::write(half.join(".env"), "")?;
    Ok(home)
}

/// Break: move a package that has `.cargo-ok`, or none at all, and cargo unpacks the whole one again or meets the half
/// one's closed file once more.
#[test]
fn a_half_unpacked_package_goes_aside_and_a_whole_one_stays() -> Outcome {
    let home = home()?;
    let cache = PackageCache::of(Some(home.path().as_os_str()), Path::new("/nowhere"));

    let moved = cache.aside()?;

    assert_eq!(moved.len(), 1, "{moved:?}");
    assert!(
        moved[0].starts_with(home.path().join("registry/aside")),
        "{moved:?}"
    );
    assert!(moved[0].join(".env").exists(), "the package moved whole");
    assert!(!home.path().join(SOURCES).join("half-1.2.2").exists());
    assert!(
        home.path()
            .join(SOURCES)
            .join("whole-1.0.0/.cargo-ok")
            .exists()
    );
    Ok(())
}

/// Break: move the packages without cargo's lock, and a package that another cargo unpacks just then goes aside under
/// its hands.
#[test]
fn a_package_that_another_cargo_unpacks_stays() -> Outcome {
    let home = home()?;
    let cache = PackageCache::of(Some(home.path().as_os_str()), Path::new("/nowhere"));
    let _unpacking = FileLock::open(&home.path().join(".package-cache"))?;

    let moved = cache.aside()?;

    assert!(moved.is_empty(), "{moved:?}");
    assert!(home.path().join(SOURCES).join("half-1.2.2/.env").exists());
    Ok(())
}

/// Break: make the home or its lock where cargo made none, and a computer without cargo gets a cargo home.
#[test]
fn without_cargo_s_sources_nothing_is_made() -> Outcome {
    let home = tempfile::tempdir()?;
    let cache = PackageCache::of(None, home.path());

    assert!(cache.aside()?.is_empty());
    assert!(!home.path().join(".cargo").exists());
    Ok(())
}
