//! The daemon's copies of each toolchain's cargo and of forge, which a session starts for the light commands and the format
//! of a commit while the lock refuses the originals: one folder for each, with the copy and the original's stamp at the time
//! it was laid.

use std::{
    ffi::OsStr,
    fmt,
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Read,
        Seek as _,
        Write as _,
    },
    os::unix::{
        ffi::OsStrExt as _,
        fs::PermissionsExt as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    process::{
        self,
        Command,
    },
    str::FromStr,
};

use co_core::{
    Env,
    FileStamp,
    Home,
    IfThere as _,
    Refuses,
    StartsAlone as _,
    daemon::Route,
};
use co_sys::PlainFolder;
use rustix::io::Errno;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{
    ProgramFolders,
    ProgramRelease,
};

/// The program a toolchain builds with, in its folder `bin`.
pub(crate) const CARGO: &str = "cargo";

/// The program that knows which toolchain a folder asks for.
pub const RUSTUP: &str = "rustup";

/// Foundry's program that builds and tests contracts.
pub(crate) const FORGE: &str = "forge";

/// The folder below the user's home where Foundry keeps its releases, each in a folder with a `v` before its number.
const FOUNDRIES: &str = ".foundry/versions";

/// The words that have `cp` clone folders without copying their bytes, where the file system can.
#[cfg(target_os = "macos")]
const CLONE: [&str; 2] = ["-c", "-R"];
#[cfg(not(target_os = "macos"))]
const CLONE: [&str; 2] = ["--reflink=auto", "-R"];

/// The file beside a copy that holds the original's stamp.
const STAMP: &str = "stamp.json";

/// A toolchain of rustup by its folder's name, such as `nightly-2026-08-10-aarch64-apple-darwin`: one part of a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Toolchain(String);

/// A text that names no toolchain's folder.
#[derive(Debug, Error)]
#[error(
    "`{0}` is no toolchain of rustup: a folder's name without `/`, and neither `.` nor `..`"
)]
pub struct NoToolchain(String);

impl Toolchain {
    /// The toolchain that `rustup which` names in `folder`, or for `named`, such as `nightly-2026-08-10`, with the
    /// session's own settings of rustup, cargo and rustc left out and nothing installed. One that lies outside `toolchains`,
    /// the folder of them in rustup's own, is refused.
    pub fn of(
        rustup: &Path,
        toolchains: &Path,
        (folder, named): (&Path, Option<&str>),
    ) -> Result<Toolchain, KeptError> {
        let mut which = Command::new(rustup);
        which.arg("which");
        if let Some(named) = named {
            which.args(["--toolchain", named]);
        }
        let said = which
            .arg(CARGO)
            .current_dir(folder)
            .env_clear()
            .envs(Env::current().without_toolchain().0)
            .envs(toolchains.parent().map(|home| ("RUSTUP_HOME", home)))
            .env("RUSTUP_AUTO_INSTALL", "0")
            .output_alone()
            .doing("start", rustup)?;
        if !said.status.success() {
            let why = String::from_utf8_lossy(&said.stderr).trim().to_owned();
            return Err(KeptError::Unnamed(why));
        }
        let named = Path::new(OsStr::from_bytes(said.stdout.trim_ascii()));
        let root = toolchains.canonicalize().doing("resolve", toolchains)?;
        let elsewhere = || KeptError::Elsewhere(named.to_owned(), toolchains.to_owned());
        let real = named.canonicalize().map_err(|_| elsewhere())?;
        let mut inside = real
            .strip_prefix(&root)
            .map_err(|_| elsewhere())?
            .components();
        match (inside.next(), inside.next(), inside.next(), inside.next()) {
            (Some(Component::Normal(name)), Some(bin), Some(cargo), None)
                if bin.as_os_str() == "bin" && cargo.as_os_str() == CARGO =>
            {
                name.to_str()
                    .and_then(|name| name.parse().ok())
                    .ok_or_else(elsewhere)
            }
            _ => Err(elsewhere()),
        }
    }
}

impl FromStr for Toolchain {
    type Err = NoToolchain;

    fn from_str(name: &str) -> Result<Toolchain, NoToolchain> {
        let part = !name.is_empty()
            && name != "."
            && name != ".."
            && !name.contains(['/', '\0']);
        part.then(|| Toolchain(name.to_owned()))
            .ok_or_else(|| NoToolchain(name.to_owned()))
    }
}

impl TryFrom<String> for Toolchain {
    type Error = NoToolchain;

    fn try_from(name: String) -> Result<Toolchain, NoToolchain> {
        name.parse()
    }
}

impl From<Toolchain> for String {
    fn from(toolchain: Toolchain) -> String {
        toolchain.0
    }
}

impl fmt::Display for Toolchain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A program the daemon keeps a copy of, which a session starts while the lock refuses the original.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    /// The cargo of one of rustup's toolchains.
    Cargo(Toolchain),
    /// Foundry's forge, the one in a folder of programs.
    Forge,
    /// The forge of one of Foundry's releases.
    ForgeOf(ProgramRelease),
}

impl Kept {
    /// The program's name, which its copy bears too.
    fn name(&self) -> &'static str {
        match self {
            Kept::Cargo(_) => CARGO,
            Kept::Forge | Kept::ForgeOf(_) => FORGE,
        }
    }
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kept::Cargo(toolchain) => write!(f, "cargo of the toolchain `{toolchain}`"),
            Kept::Forge => f.write_str(FORGE),
            Kept::ForgeOf(release) => write!(f, "forge of Foundry's release {release}"),
        }
    }
}

/// `kept.lay`: the daemon lays the copy of a program where the original changed or no copy stands, and answers where
/// it lies.
pub struct LayRoute;

impl Route for LayRoute {
    const NAME: &'static str = "kept.lay";
    type Ask = Kept;
    type Answer = PathBuf;
    const WRITES: bool = true;
}

/// Why no copy of a program is laid or started.
#[derive(Debug, Error)]
pub enum KeptError {
    /// The program, or its toolchain's folder, is a link or lies outside its folder, as `rustup toolchain link` makes
    /// one.
    #[error(
        "{0} lies outside {1}, or is a link: co starts the programs of rustup's own toolchains and of Foundry's folder alone"
    )]
    Outside(Kept, PathBuf),
    /// The program is not installed.
    #[error("{0} is not installed: whoever runs this machine installs it")]
    Missing(Kept),
    /// The copy's bytes differ from the original's after the copy.
    #[error("the copy of {0} differs from the original after the copy; nothing was laid")]
    Differs(Kept),
    /// The file system refused a read or a write.
    #[error("{what} {path}: {source}")]
    Io {
        /// What was done.
        what: &'static str,
        /// The file it was done on.
        path: PathBuf,
        /// The file system's answer.
        source: io::Error,
    },
    /// The stamp of a copy is not put into words.
    #[error("the stamp {0} is not written: {1}")]
    Stamp(PathBuf, serde_json::Error),
    /// rustup named no toolchain for the folder.
    #[error("rustup names no toolchain here: {0}")]
    Unnamed(String),
    /// rustup named a toolchain by a path of its own, as `path =` of `rust-toolchain.toml` does.
    #[error(
        "rustup names {0} here, which is no toolchain of {1}: co starts programs of rustup's own toolchains alone"
    )]
    Elsewhere(PathBuf, PathBuf),
    /// The clone of the shared registry for sessions failed.
    #[error("the clone of {0} for the sessions' own CARGO_HOME failed: {1}")]
    Cloned(PathBuf, String),
}

impl Refuses for KeptError {}

/// What an IO error happened on.
trait Doing<T> {
    fn doing(self, what: &'static str, path: &Path) -> Result<T, KeptError>;
}

impl<T> Doing<T> for io::Result<T> {
    fn doing(self, what: &'static str, path: &Path) -> Result<T, KeptError> {
        self.map_err(|source| KeptError::Io {
            what,
            path: path.to_owned(),
            source,
        })
    }
}

/// The copies of cargo and forge: rustup's folder of toolchains, the folders of programs, and the daemon's folder of
/// copies, which only it writes.
#[derive(Clone, Debug)]
pub struct KeptPrograms {
    /// rustup's folder of toolchains, `~/.rustup/toolchains`.
    pub toolchains: PathBuf,
    /// The home, in which `folders` lie.
    pub home: PathBuf,
    /// The folders of programs, of which the first that holds forge gives it.
    pub folders: ProgramFolders,
    /// The daemon's folder of copies: one folder in it for each toolchain's cargo, one for forge, and one for the
    /// forge of each release.
    pub copies: PathBuf,
}

impl KeptPrograms {
    /// The copies in the daemon's folder `state`, of the programs under `home`. `RUSTUP_HOME` and `FOUNDRY_DIR` are not
    /// read: a session sets them.
    pub fn of(home: &Home, state: &Path, folders: ProgramFolders) -> KeptPrograms {
        KeptPrograms {
            toolchains: KeptPrograms::toolchains_of(home),
            home: home.path().to_owned(),
            folders,
            copies: state.join("kept"),
        }
    }

    /// rustup's folder of toolchains under `home`.
    pub fn toolchains_of(home: &Home) -> PathBuf {
        home.path().join(".rustup").join("toolchains")
    }

    /// rustup, in the first folder of programs that holds it.
    pub fn rustup(&self) -> Option<PathBuf> {
        let folder = self.folders.holding(RUSTUP, &self.home).next();
        folder.map(|folder| folder.join(RUSTUP))
    }

    /// The toolchain of `folder`, or the `named` one, as [`Toolchain::of`] has it from `rustup`.
    pub fn toolchain(
        &self,
        rustup: &Path,
        folder: &Path,
        named: Option<&str>,
    ) -> Result<Toolchain, KeptError> {
        Toolchain::of(rustup, &self.toolchains, (folder, named))
    }

    /// The folder of `toolchain`'s own programs, rustc and rustfmt among them, once it is one of rustup's toolchains.
    pub fn programs(&self, toolchain: &Toolchain) -> Result<PathBuf, KeptError> {
        let kept = Kept::Cargo(toolchain.clone());
        self.original(&kept)?;
        let (folder, below) = self.place(&kept)?;
        Ok(folder.join(below))
    }

    /// The copy of `kept`, if it stands and the original is the file it was copied from: one opening of the original and
    /// one read of the stamp. None asks the daemon to lay it.
    pub fn ready(&self, kept: &Kept) -> Result<Option<PathBuf>, KeptError> {
        let original = self.original(kept)?;
        let folder = self.folder(kept);
        let stamp = folder.join(STAMP);
        let Some(laid) = fs::read(&stamp).if_there().doing("read", &stamp)? else {
            return Ok(None);
        };
        // A stamp that does not read, as a power cut may leave one, counts as none: the next lay writes it anew.
        let laid: Option<FileStamp> = serde_json::from_slice(&laid).ok();
        let copy = folder.join(kept.name());
        Ok((laid == Some(original.stamp()?) && copy.is_file()).then_some(copy))
    }

    /// Lays the copy of `kept` where it is not [`ready`](KeptPrograms::ready): the original, opened once, is copied to a
    /// new file, then both are hashed and compared, then the copy is moved in place with the original's stamp beside it.
    /// Where it lies.
    pub fn lay(&self, kept: &Kept) -> Result<PathBuf, KeptError> {
        if let Some(copy) = self.ready(kept)? {
            return Ok(copy);
        }
        let mut original = self.original(kept)?;
        let folder = self.folder(kept);
        fs::create_dir_all(&folder).doing("create", &folder)?;
        let stamp = original.stamp()?;
        // A file of its own for each lay, so that two at once never write into the one the other moves in place.
        let mut fresh = NamedTempFile::new_in(&folder).doing("create", &folder)?;
        io::copy(&mut original.file, &mut fresh).doing("copy", &original.path)?;
        original
            .file
            .rewind()
            .and_then(|()| fresh.rewind())
            .doing("read", &original.path)?;
        let read = (&original.file).sha256().doing("read", &original.path)?;
        if fresh.as_file().sha256().doing("read", fresh.path())? != read {
            return Err(KeptError::Differs(kept.clone()));
        }
        fresh
            .as_file()
            .set_permissions(Permissions::from_mode(0o755))
            .doing("open to all", fresh.path())?;
        // The stamp of the time it was read: a change of the original during the copy makes the next start lay it again.
        let written = serde_json::to_vec(&stamp)
            .map_err(|error| KeptError::Stamp(folder.join(STAMP), error))?;
        let mut stamped = NamedTempFile::new_in(&folder).doing("create", &folder)?;
        stamped.write_all(&written).doing("write", stamped.path())?;
        let copy = folder.join(kept.name());
        fresh
            .persist(&copy)
            .map_err(|error| error.error)
            .doing("move", &copy)?;
        let stamp = folder.join(STAMP);
        stamped
            .persist(&stamp)
            .map_err(|error| error.error)
            .doing("move", &stamp)?;
        Ok(copy)
    }

    /// The daemon's folder of the copy of `kept`.
    fn folder(&self, kept: &Kept) -> PathBuf {
        match kept {
            Kept::Cargo(toolchain) => self.copies.join(CARGO).join(&toolchain.0),
            Kept::Forge => self.copies.join(FORGE),
            Kept::ForgeOf(release) => {
                self.copies.join("foundry").join(release.to_string())
            }
        }
    }

    /// The folder of the originals of `kept`'s kind, and the folder of this one below it.
    fn place(&self, kept: &Kept) -> Result<(PathBuf, PathBuf), KeptError> {
        Ok(match kept {
            Kept::Cargo(toolchain) => {
                let below = Path::new(&toolchain.0).join("bin");
                (self.toolchains.clone(), below)
            }
            Kept::Forge => {
                let holding = self.folders.holding(FORGE, &self.home).next();
                let folder = holding.ok_or_else(|| KeptError::Missing(kept.clone()))?;
                (folder, PathBuf::new())
            }
            Kept::ForgeOf(release) => {
                (self.home.join(FOUNDRIES), format!("v{release}").into())
            }
        })
    }

    /// The original of `kept`, opened: the file itself, never what a link in its place or in that of a folder leads to.
    fn original(&self, kept: &Kept) -> Result<Original, KeptError> {
        let (folder, below) = self.place(kept)?;
        let path = folder.join(&below).join(kept.name());
        let outside = || KeptError::Outside(kept.clone(), folder.clone());
        let opened = PlainFolder::below(&folder, &below)
            .and_then(|folder| folder.open_plain(OsStr::new(kept.name())));
        match opened {
            Ok(file) => {
                let file = file.ok_or_else(outside)?;
                Ok(Original { file, path })
            }
            Err(error) => Err(match Errno::from_io_error(&error) {
                Some(Errno::NOENT) => KeptError::Missing(kept.clone()),
                // A link in the place of the file, or of a folder, as Linux and macOS name it.
                Some(Errno::LOOP | Errno::NOTDIR) => outside(),
                _ => KeptError::Io {
                    what: "open",
                    path,
                    source: error,
                },
            }),
        }
    }
}

/// A program of rustup or Foundry, open: all that is told of it is of this one file.
struct Original {
    file: File,
    /// Where it was opened, for what is said of it.
    path: PathBuf,
}

impl Original {
    /// How it stands.
    fn stamp(&self) -> Result<FileStamp, KeptError> {
        let stamp = self.file.metadata();
        stamp
            .and_then(|meta| FileStamp::told_by(&meta))
            .doing("stat", &self.path)
    }
}

/// What is read to its end, hashed.
trait Hashed {
    /// The sha256 of its bytes, from where it stands.
    fn sha256(self) -> io::Result<Vec<u8>>;
}

impl<R: Read> Hashed for R {
    fn sha256(self) -> io::Result<Vec<u8>> {
        let mut read = BufReader::new(self);
        let mut hash = Sha256::new();
        loop {
            let part = read.fill_buf()?;
            if part.is_empty() {
                return Ok(hash.finalize().to_vec());
            }
            hash.update(part);
            let taken = part.len();
            read.consume(taken);
        }
    }
}

/// The variables of the environment by which a caller would choose the toolchain, cargo's settings or the compiler.
pub trait WithoutToolchain {
    /// It without `RUSTUP_*`, `CARGO*` and `RUSTC*`.
    fn without_toolchain(self) -> Env;
}

impl WithoutToolchain for Env {
    fn without_toolchain(mut self) -> Env {
        self.0.retain(|name, _| {
            let name = name.as_bytes();
            !(name.starts_with(b"RUSTUP_")
                || name.starts_with(b"CARGO")
                || name.starts_with(b"RUSTC"))
        });
        self
    }
}

/// The CARGO_HOME that sessions' light commands write: a clone of the shared registry's index and downloads, made
/// once, so that the shared one, which the queue's builds read outside the lock, takes no file of a session.
#[derive(Clone, Debug)]
pub struct SessionsCargo {
    /// The shared CARGO_HOME, `~/.cargo`.
    pub shared: PathBuf,
    /// The sessions' own.
    pub own: PathBuf,
}

impl SessionsCargo {
    /// The sessions' own CARGO_HOME, cloned from the shared one where it is not there yet: APFS's clones take no room.
    pub fn laid(&self) -> Result<&Path, KeptError> {
        if self.own.is_dir() {
            return Ok(&self.own);
        }
        let fresh = self.own.with_extension(format!("new-{}", process::id()));
        let registry = fresh.join("registry");
        fs::create_dir_all(&registry).doing("create", &registry)?;
        let shared = self.shared.join("registry");
        let parts: Vec<PathBuf> = ["index", "cache"]
            .iter()
            .map(|part| shared.join(part))
            .filter(|part| part.is_dir())
            .collect();
        if !parts.is_empty() {
            let cloned = Command::new("cp")
                .args(CLONE)
                .args(&parts)
                .arg(&registry)
                .output_alone()
                .doing("start", Path::new("cp"))?;
            if !cloned.status.success() {
                fs::remove_dir_all(&fresh).doing("remove", &fresh)?;
                let why = String::from_utf8_lossy(&cloned.stderr).trim().to_owned();
                return Err(KeptError::Cloned(shared, why));
            }
        }
        // Another session that laid it first wins; this clone goes.
        if fs::rename(&fresh, &self.own).is_err() {
            fs::remove_dir_all(&fresh).doing("remove", &fresh)?;
        }
        Ok(&self.own)
    }
}
