//! Cargo's packages unpacked below its home, as a locked command meets them. A package that cargo left half unpacked
//! may hold a file of a name the lock closes, which no locked command overwrites, so each unpack again fails. Such a
//! package goes aside first, under the same lock, and cargo unpacks it anew.

use std::{
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::SystemTime,
};

use co_core::IfThere as _;
use co_sys::FileLock;

/// Where cargo unpacks the packages of each registry, below its home.
const SOURCES: &str = "registry/src";
/// Where a half unpacked package goes, below cargo's home and outside its sources.
const ASIDE: &str = "registry/aside";
/// The file whose lock cargo holds while it downloads and unpacks.
const LOCK: &str = ".package-cache";
/// The file cargo writes into a package once it is unpacked whole.
const WHOLE: &str = ".cargo-ok";

/// Cargo's home.
#[derive(Debug, Clone)]
pub struct PackageCache(PathBuf);

impl PackageCache {
    /// The home that `CARGO_HOME` names, else `.cargo` in `home`.
    pub fn of(cargo_home: Option<&OsStr>, home: &Path) -> PackageCache {
        let named = cargo_home.filter(|named| !named.is_empty());
        PackageCache(named.map_or_else(|| home.join(".cargo"), PathBuf::from))
    }

    /// Moves aside each package below the sources that has no `.cargo-ok`, while it holds cargo's lock on its cache, so
    /// no cargo unpacks meanwhile: where each one went. While another cargo holds the lock it moves none: that one may be
    /// unpacking them.
    pub fn aside(&self) -> io::Result<Vec<PathBuf>> {
        let sources = self.0.join(SOURCES);
        let Some(registries) = fs::read_dir(&sources).if_there()? else {
            return Ok(Vec::new());
        };
        let Some(_held) = FileLock::try_open(&self.0.join(LOCK))? else {
            return Ok(Vec::new());
        };
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut moved = Vec::new();
        for registry in registries {
            let registry = registry?;
            if !registry.file_type()?.is_dir() {
                continue;
            }
            for package in fs::read_dir(registry.path())? {
                let package = package?;
                if !package.file_type()?.is_dir() || package.path().join(WHOLE).exists() {
                    continue;
                }
                let place = self.0.join(ASIDE).join(registry.file_name());
                fs::create_dir_all(&place)?;
                let mut name = package.file_name();
                name.push(format!("-{time}"));
                let to = place.join(name);
                fs::rename(package.path(), &to)?;
                moved.push(to);
            }
        }
        Ok(moved)
    }
}
