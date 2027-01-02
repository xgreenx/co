//! The checkouts that cargo made of a repository at each commit that some lock file named. Cargo makes one again from what it
//! fetched, without a network.

use std::{
    cell::LazyCell,
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;
use jiff::SignedDuration;
use serde::Deserialize;

use super::{
    Ends,
    Finished,
    Round,
};
use crate::{
    builds::Held,
    log::RunLog,
    look::{
        Disk,
        KindName,
        Stay,
    },
};

/// The file by which a clone names the commit of each package that it takes from git.
const LOCKFILE: &str = "Cargo.lock";
/// The files that cargo locks in its home: while it fetches, and while it builds from what is there.
const LOCKS: [&str; 2] = [".package-cache", ".package-cache-mutate"];

/// `[finished.checkouts]` of `disk.toml`: which of cargo's checkouts go.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct Checkouts {
    /// How long ago one was made at least.
    unused: SignedDuration,
    /// The folders with the checkouts of one repository each, `git/checkouts/<name>` in a home of cargo's.
    folders: Vec<PathBuf>,
    /// The folders, beside the members', in which a clone at any depth may name a commit.
    pinned_in: Vec<PathBuf>,
}

/// [`Checkouts`] as the settings write them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    unused: SignedDuration,
    folders: Vec<PathBuf>,
    pinned_in: Vec<PathBuf>,
}

impl TryFrom<Written> for Checkouts {
    type Error = String;

    fn try_from(
        Written {
            unused,
            folders,
            pinned_in,
        }: Written,
    ) -> Result<Checkouts, String> {
        if !unused.is_positive() {
            return Err("`unused` of `[finished.checkouts]` is a time above 0".to_owned());
        }
        if let Some(other) = folders
            .iter()
            .find(|folder| OfRepository::at(folder).is_none())
        {
            return Err(format!(
                "`folders` of `[finished.checkouts]` names {}, which is no `git/checkouts/<name>` in a home of cargo's",
                other.display()
            ));
        }
        Ok(Checkouts {
            unused,
            folders,
            pinned_in,
        })
    }
}

/// The checkouts of one repository, and what cargo has beside them.
struct OfRepository<'f> {
    folder: &'f Path,
    /// What cargo fetched of it, from which it makes each checkout.
    fetched: PathBuf,
    cargo_home: &'f Path,
}

impl OfRepository<'_> {
    /// Those in `folder`; none where its path is not one of cargo's.
    fn at(folder: &Path) -> Option<OfRepository<'_>> {
        let checkouts = folder.parent()?;
        let git = checkouts.parent()?;
        let named = checkouts.file_name() == Some(OsStr::new("checkouts"))
            && git.file_name() == Some(OsStr::new("git"));
        if !named {
            return None;
        }
        Some(OfRepository {
            folder,
            fetched: git.join("db").join(folder.file_name()?),
            cargo_home: git.parent()?,
        })
    }
}

/// The commits that lock files name, or why they are not known.
type Pins<'f> = LazyCell<
    Result<BTreeSet<String>, String>,
    Box<dyn FnOnce() -> Result<BTreeSet<String>, String> + 'f>,
>;

impl Finished<'_> {
    /// Ends the checkouts of each repository of the settings that no lock file names and nobody uses.
    pub(crate) fn end_checkouts(&self, round: &mut Round, log: Option<&RunLog>) {
        let Some(rules) = &self.rules.checkouts else {
            return;
        };
        // Read for the first repository with an old checkout: that takes most of a minute.
        let pins: Pins<'_> = LazyCell::new(Box::new(|| {
            self.pins(rules)
                .map_err(|why| format!("we can't tell which commits are named: {why}"))
        }));
        for folder in &rules.folders {
            let folder = self.disk.home.join(folder);
            let name = self.disk.name(&folder);
            match self.end_of(&folder, &name, (rules, &pins), log) {
                Ok(Ok(Some(ends))) => round.ends.push(ends),
                Ok(Ok(None)) => {}
                Ok(Err(why)) => round.stays.push(Stay { name, why }),
                Err(error) => round.stays.push(Stay {
                    name,
                    why: format!("it does not read: {error}"),
                }),
            }
        }
    }

    /// What goes of the checkouts in `folder`, none where nothing does, or why all stay.
    fn end_of(
        &self,
        folder: &Path,
        name: &str,
        (rules, pins): (&Checkouts, &Pins<'_>),
        log: Option<&RunLog>,
    ) -> io::Result<Result<Option<Ends>, String>> {
        if fs::symlink_metadata(folder).if_there()?.is_none() {
            return Ok(Ok(None));
        }
        if let Some(why) = self.disk.fenced(folder)? {
            return Ok(Err(why));
        }
        let Some(of) = OfRepository::at(folder).filter(|of| of.fetched.is_dir()) else {
            return Ok(Err("cargo could not make them again".to_owned()));
        };
        if self.old(&of, rules)?.is_empty() {
            return Ok(Ok(None));
        }
        let pins = match &**pins {
            Ok(pins) => pins,
            Err(why) => return Ok(Err(why.clone())),
        };
        let Some(held) = Held::of(LOCKS.iter().map(|lock| of.cargo_home.join(lock)))?
        else {
            return Ok(Err("cargo works with it".to_owned()));
        };
        // Listed again: cargo may have made one anew before the locks were taken.
        let mut old = self.old(&of, rules)?;
        old.retain(|(_, commit)| {
            let mut from = pins.range(commit.clone()..);
            !from.next().is_some_and(|pin| pin.starts_with(commit))
        });
        if old.is_empty() {
            return Ok(Ok(None));
        }
        let users = (self.users)();
        if let Err(why) = &users {
            return Ok(Err(format!("we can't tell who uses it: {why}")));
        }
        old.retain(|(path, _)| Disk::used(path, &users).is_none());
        if old.is_empty() {
            return Ok(Ok(None));
        }
        let mut ends = Ends {
            name: name.to_owned(),
            why: format!("no clone names these checkouts: {}", old.len()),
            bytes: None,
        };
        let Some(log) = log else {
            return Ok(Ok(Some(ends)));
        };
        if (self.stopped)() {
            return Ok(Err("all work is stopped".to_owned()));
        }
        let paths = old.into_iter().map(|(path, _)| path).collect();
        let take = log.move_aside(KindName::Folders, name, folder, paths)?;
        // Cargo goes on in the folder while the rest is deleted beside it.
        drop(held);
        ends.bytes = Some(log.delete(&take)?);
        Ok(Ok(Some(ends)))
    }

    /// The checkouts that were made long enough ago, each with the first letters of its commit, by which cargo names it.
    fn old(
        &self,
        of: &OfRepository<'_>,
        rules: &Checkouts,
    ) -> io::Result<Vec<(PathBuf, String)>> {
        let mut old = Vec::new();
        for entry in fs::read_dir(of.folder)? {
            let entry = entry?;
            let commit = entry.file_name().to_string_lossy().into_owned();
            if commit.chars().all(|letter| letter.is_ascii_hexdigit())
                && entry.file_type()?.is_dir()
                && !self.is_new(&entry.metadata()?, rules.unused)
            {
                old.push((entry.path(), commit));
            }
        }
        old.sort();
        Ok(old)
    }

    /// The commits that the lock files name in the members' folders and in those of `rules`, at any depth.
    fn pins(&self, rules: &Checkouts) -> io::Result<BTreeSet<String>> {
        let tops = self.disk.rules.clones.iter().chain(&rules.pinned_in);
        let mut left: Vec<PathBuf> = tops.map(|top| self.disk.home.join(top)).collect();
        let is_entered =
            |last: &str| last != ".git" && !self.rules.rebuilt.contains(last);
        let mut pins = BTreeSet::new();
        while let Some(folder) = left.pop() {
            let named = |error: io::Error| {
                io::Error::new(error.kind(), format!("{}: {error}", folder.display()))
            };
            let entries = Checkouts::readable(fs::read_dir(&folder)).map_err(named)?;
            for entry in entries.into_iter().flatten() {
                let entry = entry.map_err(named)?;
                let last = entry.file_name();
                let is_folder = entry.file_type().map_err(named)?.is_dir();
                if is_folder && is_entered(&last.to_string_lossy()) {
                    left.push(entry.path());
                } else if !is_folder && last == LOCKFILE {
                    let text =
                        Checkouts::readable(fs::read(entry.path())).map_err(named)?;
                    pins.extend(Checkouts::named(&text.unwrap_or_default()));
                }
            }
        }
        Ok(pins)
    }
}

impl Checkouts {
    /// The answer of a read; none for what is gone, and for what is closed to this user, from which their cargo builds nothing.
    fn readable<T>(read: io::Result<T>) -> io::Result<Option<T>> {
        match read {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(None),
            read => read.if_there(),
        }
    }

    /// The commits in the lock file `text`, where each ends the address of its repository behind a `#`. Read by letters, so that
    /// one in a merge conflict keeps the commits of both sides.
    fn named(text: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(text);
        let after = text.split('#').skip(1);
        after
            .map(|after| {
                let letters = after.chars();
                letters
                    .take_while(char::is_ascii_hexdigit)
                    .collect::<String>()
            })
            .filter(|commit| !commit.is_empty())
            .collect()
    }
}
