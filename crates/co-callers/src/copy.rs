//! The copy of a checkout in which a project compiles. Its build scripts may write there, and the checkout stays as the
//! commit has it.
//!
//! What a script wrote is never trusted: no link in the copy is followed, no git runs there, and each compile gets a new one.

use crate::{
    checkout::{
        CHECKOUT,
        CheckoutError,
        GIT as GIT_TIME,
    },
    fenced::Written as _,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    RunError,
};
use co_sys::{
    PlainFile as _,
    PlainFolder,
};
use std::{
    collections::BTreeSet,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        File,
        Metadata,
        Permissions,
    },
    io::{
        self,
        Read,
    },
    os::unix::fs::{
        MetadataExt as _,
        PermissionsExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::SystemTime,
};

/// The folder of the copy, in that of a build. Cargo names files by it, so each copy stands there.
pub(crate) const CODE: &str = "code";
/// The folder beside it to which an old copy goes until it is removed.
const GONE: &str = "gone";
/// The folder that git keeps in a checkout and in each submodule. A script that asks git for something may write there.
const GIT: &str = ".git";
/// How a lock file's name begins until it is whole.
const SPARE: &str = ".lock-";
/// How many bytes of two files are compared at once.
const PIECE: u64 = 64 * 1024;

/// The copy of one build's checkout.
#[derive(Debug)]
pub(crate) struct Copy {
    /// The checkout, where nothing of the project runs.
    checkout: PathBuf,
    /// The copy.
    at: PathBuf,
    /// Where old ones go.
    gone: PathBuf,
    /// When it was whole, by the clock of the disk; none before the first one.
    laid: Option<Changed>,
    /// Whether a compile ran in it.
    ran: bool,
}

/// When the entry of a file last changed: no program sets that time.
type Changed = (i64, i64);

/// What a copy has otherwise than its checkout, each by its path there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Differing {
    /// The files of the checkout that have other bytes in the copy, or are gone.
    pub(crate) changed: BTreeSet<String>,
    /// The files and folders that the checkout lacks.
    pub(crate) added: BTreeSet<String>,
}

impl Differing {
    pub(crate) fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty()
    }

    pub(crate) fn join(&mut self, more: Differing) {
        self.changed.extend(more.changed);
        self.added.extend(more.added);
    }

    /// Whether the text of `file` is another one than the commit's.
    pub(crate) fn holds(&self, file: &str) -> bool {
        let mut above = Path::new(file).ancestors().filter_map(Path::to_str);
        self.changed.contains(file) || above.any(|above| self.added.contains(above))
    }
}

impl Copy {
    /// That of the build in `folder`; nothing is laid yet.
    pub(crate) fn of(folder: &Path) -> Copy {
        Copy {
            checkout: folder.join(CHECKOUT),
            at: folder.join(CODE),
            gone: folder.join(GONE),
            laid: None,
            ran: false,
        }
    }

    /// The checkout.
    pub(crate) fn checkout(&self) -> &Path {
        &self.checkout
    }

    /// Whether the `.gitignore` files of the checkout keep out each of the `paths`, which nothing holds there. No ignore file of
    /// this machine counts, and a path at which git stops is not kept out.
    pub(crate) fn are_ignored(
        &self,
        paths: &BTreeSet<&str>,
        runner: &dyn CommandRunner,
    ) -> Result<bool, RunError> {
        let ask = [
            "-c",
            "core.excludesFile=/dev/null",
            "check-ignore",
            "-z",
            "--stdin",
        ];
        let ask = Command::git(ask, GIT_TIME)
            .cwd(&self.checkout)
            .env(Env::current().real().own_git())
            .input(
                paths
                    .iter()
                    .flat_map(|path| [path, "\0"])
                    .collect::<String>(),
            );
        let done = runner.run(&ask)?;
        let told = String::from_utf8_lossy(&done.stdout);
        let told: BTreeSet<&str> = told.split_terminator('\0').collect();
        Ok(done.succeeded() && told == *paths)
    }

    /// Whether a compile ran in it since it was laid.
    pub(crate) fn has_run(&self) -> bool {
        self.ran
    }

    /// Tells that a compile runs in it from now on.
    pub(crate) fn runs(&mut self) {
        self.ran = true;
    }

    /// Lays it anew. Nothing runs in the one before.
    pub(crate) fn fresh(&mut self) -> Result<(), CheckoutError> {
        self.leave()?;
        let laid = self.checkout.copied_to(&self.at);
        let laid = laid.and_then(|()| Ok(self.at.symlink_metadata()?.changed()));
        self.laid = Some(laid.map_err(CheckoutError::at(&self.at))?);
        self.ran = false;
        Ok(())
    }

    /// Takes it away. A script can keep what it wrote from being removed, but not its folder from being put aside: what stays
    /// of it is never built on, and is tried again the next time.
    pub(crate) fn leave(&mut self) -> Result<(), CheckoutError> {
        let old = self.at.symlink_metadata().if_there();
        if old.map_err(CheckoutError::at(&self.at))?.is_some() {
            fs::create_dir_all(&self.gone).map_err(CheckoutError::at(&self.gone))?;
            let mut names = (0_u32..).map(|number| self.gone.join(number.to_string()));
            let aside = names.find(|name| name.symlink_metadata().is_err());
            let aside = aside.unwrap_or_else(|| self.gone.clone());
            fs::rename(&self.at, aside).map_err(CheckoutError::at(&self.at))?;
        }
        let removed = fs::remove_dir_all(&self.gone).if_there();
        let removed = removed.or_else(|_| {
            self.gone.open_up();
            fs::remove_dir_all(&self.gone).if_there()
        });
        if let Err(error) = removed {
            tracing::warn!(%error, folder = %self.gone.display(), "a copy that a build wrote to stays");
        }
        Ok(())
    }

    /// What it has otherwise than the checkout, without what git keeps; nothing where one of the two is not there. Nothing
    /// runs in it now.
    pub(crate) fn differing(&self) -> Result<Differing, CheckoutError> {
        let mut differing = Differing::default();
        if !self.checkout.is_folder() || !self.at.is_folder() {
            return Ok(differing);
        }
        let copy = Some(self.at.as_path());
        self.compare(&self.checkout, copy, "", &mut differing)
            .map_err(CheckoutError::at(&self.checkout))?;
        Ok(differing)
    }

    /// Compares the folder `own` of the checkout, at `below` in it, with the one of the `copy`; none where no folder stands
    /// there.
    fn compare(
        &self,
        own: &Path,
        copy: Option<&Path>,
        below: &str,
        differing: &mut Differing,
    ) -> io::Result<()> {
        let path = |name: &OsStr| match below {
            "" => name.to_string_lossy().into_owned(),
            below => format!("{below}/{}", name.to_string_lossy()),
        };
        let mut names: BTreeSet<OsString> = BTreeSet::new();
        for entry in fs::read_dir(own)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == GIT {
                continue;
            }
            let there = copy.map(|copy| copy.join(&name));
            if entry.file_type()?.is_dir() {
                let there = there.filter(|there| there.is_folder());
                self.compare(&entry.path(), there.as_deref(), &path(&name), differing)?;
            } else if !there.is_some_and(|there| self.is_same(&entry.path(), &there)) {
                differing.changed.insert(path(&name));
            }
            names.insert(name);
        }
        // One that a script closed tells nothing of what else it holds; its files count as changed already.
        let there = copy.and_then(|copy| fs::read_dir(copy).ok());
        for entry in there.into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name != GIT && !names.contains(&name) {
                differing.added.insert(path(&name));
            }
        }
        Ok(())
    }

    /// Whether the file or link `own` of the checkout is the one that stands `there` in the copy.
    fn is_same(&self, own: &Path, there: &Path) -> bool {
        let (Ok(ours), Ok(theirs)) = (own.symlink_metadata(), there.symlink_metadata())
        else {
            return false;
        };
        if ours.file_type() != theirs.file_type() || ours.len() != theirs.len() {
            return false;
        }
        if ours.is_symlink() {
            return fs::read_link(own).ok() == fs::read_link(there).ok();
        }
        // A script can set back the time at which it wrote, but not the one at which the entry changed.
        let is_untouched = (ours.mtime(), ours.mtime_nsec())
            == (theirs.mtime(), theirs.mtime_nsec())
            && self.laid.is_some_and(|laid| theirs.changed() <= laid);
        is_untouched || own.holds_the_same(there).unwrap_or(false)
    }

    /// Gives the `file` of the checkout the time of now, so that cargo takes what was made from it for old. A link of the
    /// commit is left as it is, and so is what it leads to.
    pub(crate) fn renew(&self, file: &str) -> Result<(), CheckoutError> {
        let at = self.checkout.join(file);
        // The path may be a manifest's word for a script, and git's own files are none of the commit's.
        let is_gits = Path::new(file)
            .iter()
            .any(|part| part.eq_ignore_ascii_case(GIT));
        let opened = at.open_below(&self.checkout).filter(|_| !is_gits);
        match opened {
            Some(opened) => opened
                .set_modified(SystemTime::now())
                .map_err(CheckoutError::at(&at)),
            None => Ok(()),
        }
    }

    /// Does so with each file of the checkout that the copy changed: the crate that was compiled from it is none of the
    /// commit's.
    pub(crate) fn renew_changed(
        &self,
        differing: &Differing,
    ) -> Result<(), CheckoutError> {
        differing
            .changed
            .iter()
            .try_for_each(|file| self.renew(file))
    }

    /// Hands the file `name` of `folder` on to the checkout, up to `most` bytes, as cargo wrote it while no script had run:
    /// each later copy has it. A link of that name in the commit is replaced.
    pub(crate) fn hand_on(
        &self,
        folder: &str,
        name: &str,
        most: u64,
    ) -> Result<(), CheckoutError> {
        let read = |root: &Path| -> io::Result<Option<Vec<u8>>> {
            let Some(file) = root.join(folder).join(name).open_below(root) else {
                return Ok(None);
            };
            let mut bytes = Vec::new();
            file.take(most).read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        };
        let written = read(&self.at).map_err(CheckoutError::at(&self.at))?;
        let at = || CheckoutError::at(&self.checkout);
        let Some(written) = written else {
            return Ok(());
        };
        if read(&self.checkout).map_err(at())?.as_ref() == Some(&written) {
            return Ok(());
        }
        PlainFolder::below(&self.checkout, Path::new(folder))
            .and_then(|own| own.replace(OsStr::new(name), SPARE, &written))
            .map_err(at())
    }
}

trait Entry {
    /// When it last changed.
    fn changed(&self) -> Changed;
}

impl Entry for Metadata {
    fn changed(&self) -> Changed {
        (self.ctime(), self.ctime_nsec())
    }
}

/// A file that is compared, or a folder that is copied or goes.
trait Tree {
    /// Whether a folder stands there, and no link to one.
    fn is_folder(&self) -> bool;

    /// Whether this file and the one `there`, of the same length, hold the same bytes.
    fn holds_the_same(&self, there: &Path) -> io::Result<bool>;

    /// Copies it to `to`, where nothing stands: links as links, and all with their times, by which cargo tells what is new.
    fn copied_to(&self, to: &Path) -> io::Result<()>;

    /// Gives each folder in `to`, a copy of it, the time that it has here.
    #[cfg(target_os = "macos")]
    fn times_to(&self, to: &Path) -> io::Result<()>;

    /// Lets this user into each folder of it, as far as the system does.
    fn open_up(&self);
}

impl Tree for Path {
    fn is_folder(&self) -> bool {
        self.symlink_metadata().is_ok_and(|found| found.is_dir())
    }

    fn holds_the_same(&self, there: &Path) -> io::Result<bool> {
        let (Some(mut own), Some(mut there)) = (self.open_plain()?, there.open_plain()?)
        else {
            return Ok(false);
        };
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        loop {
            ours.clear();
            theirs.clear();
            own.by_ref().take(PIECE).read_to_end(&mut ours)?;
            there.by_ref().take(PIECE).read_to_end(&mut theirs)?;
            if ours != theirs {
                return Ok(false);
            }
            if ours.is_empty() {
                return Ok(true);
            }
        }
    }

    /// One call clones the whole folder, and leaves the times of its folders alone behind.
    #[cfg(target_os = "macos")]
    fn copied_to(&self, to: &Path) -> io::Result<()> {
        use rustix::fs::{
            CWD,
            CloneFlags,
            Mode,
            OFlags,
            fclonefileat,
            open,
        };

        let folder =
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let own = open(self, folder, Mode::empty())?;
        fclonefileat(own, CWD, to, CloneFlags::empty())?;
        self.times_to(to)
    }

    #[cfg(not(target_os = "macos"))]
    fn copied_to(&self, to: &Path) -> io::Result<()> {
        fs::create_dir(to)?;
        for entry in fs::read_dir(self)? {
            let entry = entry?;
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            let kind = entry.file_type()?;
            if kind.is_dir() {
                from.copied_to(&to)?;
            } else if kind.is_symlink() {
                std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
            } else {
                fs::copy(&from, &to)?;
                File::open(&to)?.set_modified(entry.metadata()?.modified()?)?;
            }
        }
        File::open(to)?.set_modified(self.metadata()?.modified()?)
    }

    #[cfg(target_os = "macos")]
    fn times_to(&self, to: &Path) -> io::Result<()> {
        for entry in fs::read_dir(self)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                entry.path().times_to(&to.join(entry.file_name()))?;
            }
        }
        File::open(to)?.set_modified(self.metadata()?.modified()?)
    }

    fn open_up(&self) {
        if !self.is_folder() {
            return;
        }
        // Whatever stays closed is told by the removal.
        fs::set_permissions(self, Permissions::from_mode(0o700)).ok();
        for entry in fs::read_dir(self).into_iter().flatten().flatten() {
            entry.path().open_up();
        }
    }
}
