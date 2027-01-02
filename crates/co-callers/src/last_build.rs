//! What cargo compiled of packages that change often. Cargo names a package anew where its version or one that it uses changes,
//! and leaves what it compiled by the name before.

use crate::{
    fenced::Written as _,
    lints::Lock,
};
use co_core::IfThere as _;
use co_sys::OwnFolder as _;
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsString,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::SystemTime,
};

/// The file by which cargo takes a checkout for whole.
const LAID: &str = ".cargo-ok";

/// The last build of a folder, with nothing of it running.
#[derive(Clone, Copy, Debug)]
pub struct LastBuild<'b> {
    /// The folder that cargo compiled to, by its path without links.
    pub target: &'b Path,
    /// The folder in it of the profile that cargo built by.
    pub profile: &'b str,
    /// What cargo told of it, by `--message-format=json`.
    pub told: &'b [u8],
}

/// A line of what cargo tells of a part of a package.
#[derive(Deserialize)]
pub(crate) struct Part {
    package_id: String,
    #[serde(default)]
    filenames: Vec<PathBuf>,
    manifest_path: Option<PathBuf>,
    /// The folder that its build script wrote to, whose path the package may be compiled with.
    pub(crate) out_dir: Option<PathBuf>,
    target: Option<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

/// What the build took of a package.
#[derive(Default)]
struct Took {
    /// The name of its folder.
    folder: Option<String>,
    /// Whether what earlier builds compiled of it goes.
    renews: bool,
    /// The folders in that, one for each part.
    parts: BTreeSet<String>,
    /// Its programs, which cargo tells of by the copies beside all folders.
    programs: BTreeSet<String>,
}

impl Part {
    /// Each of cargo's lines `told`.
    fn all(told: &[u8]) -> impl Iterator<Item = Part> {
        told.split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<Part>(line).ok())
    }

    /// Those of the checkout's own packages.
    pub(crate) fn own(told: &[u8]) -> impl Iterator<Item = Part> {
        Part::all(told).filter(Part::is_own)
    }

    fn is_own(&self) -> bool {
        self.package_id.contains("path+file:")
    }

    /// Whether it is of a package that a commit of its repository names.
    fn is_by_commit(&self) -> bool {
        self.package_id.starts_with("git+")
    }
}

impl LastBuild<'_> {
    /// Removes what builds before it compiled of the checkout's packages, and all incremental files. What is compiled of
    /// packages from elsewhere stays.
    pub fn stays_alone(&self) -> io::Result<()> {
        let Some(build) = self.build()? else {
            return Ok(());
        };
        build.with_file_name("incremental").leave()?;
        self.renew(&build, Part::is_own, &BTreeSet::new())
    }

    /// Removes what builds before it compiled of the checkout's packages and of those that a commit of their repository names:
    /// with each new commit cargo compiles all of such a repository again beside the old. Those of a registry stay.
    /// So does all of each package that is `named` by a workspace that it did not read whole: which of its folders that one
    /// takes is not known.
    pub fn stays_of_commits(&self, named: &BTreeSet<&str>) -> io::Result<()> {
        let Some(build) = self.build()? else {
            return Ok(());
        };
        self.renew(&build, |part| part.is_own() || part.is_by_commit(), named)
    }

    /// Removes each checkout below `store`, the cargo home of these builds alone, of a commit from which it took nothing and
    /// that none of the `unread` names. What git fetched stays, so cargo lays one that is named again without a network.
    pub(crate) fn checkouts_stay(&self, store: &Path, unread: &[Lock]) -> io::Result<()> {
        let checkouts = store.join("git/checkouts");
        // Build scripts of packages from git may write there.
        if !checkouts.exists() || checkouts.canonicalize()? != checkouts {
            return Ok(());
        }
        // Each lies in the folder of its repository.
        let mut named: BTreeMap<OsString, BTreeSet<String>> = BTreeMap::new();
        for manifest in Part::all(self.told).filter_map(|part| part.manifest_path) {
            let real = manifest.canonicalize().unwrap_or(manifest);
            let mut below = real.strip_prefix(&checkouts).into_iter().flatten();
            if let (Some(repository), Some(commit)) = (below.next(), below.next()) {
                let commits = named.entry(repository.to_owned()).or_default();
                commits.insert(commit.to_string_lossy().into_owned());
            }
        }
        for repository in fs::read_dir(&checkouts)? {
            let repository = repository?;
            if !repository.file_type()?.is_dir() {
                continue;
            }
            let mut stays = named.remove(&repository.file_name()).unwrap_or_default();
            let repository = repository.path();
            repository.open_own();
            for checkout in fs::read_dir(&repository)? {
                let checkout = checkout?;
                let name = checkout.file_name().to_string_lossy().into_owned();
                // Cargo names it by the first letters of its commit.
                let mut commits = unread.iter().flat_map(Lock::commits);
                if commits.any(|commit| commit.starts_with(name.as_str())) {
                    stays.insert(name);
                } else if !stays.contains(&name) && checkout.file_type()?.is_dir() {
                    // Without it cargo lays the checkout anew, where the removal is cut short.
                    checkout.path().open_own();
                    fs::remove_file(checkout.path().join(LAID)).if_there()?;
                }
            }
            let stays: Vec<&str> = stays.iter().map(String::as_str).collect();
            repository.keep_only(&stays)?;
        }
        Ok(())
    }

    /// The folder of what cargo compiled, a folder in it for each package; none where there is none, or a link in its place.
    fn build(&self) -> io::Result<Option<PathBuf>> {
        let build = self.target.join(self.profile).join("build");
        // The code that was compiled writes there too, and a link of its would lead out of the folder.
        let is_own = build.exists() && build.canonicalize()? == build;
        Ok(is_own.then_some(build))
    }

    /// Removes from the folder `build` what it did not take of each package of which a part `renews` and that is not
    /// `named`.
    fn renew(
        &self,
        build: &Path,
        renews: impl Fn(&Part) -> bool,
        named: &BTreeSet<&str>,
    ) -> io::Result<()> {
        for (package, took) in self.took(build, renews) {
            if !took.renews || named.contains(&*package) {
                continue;
            }
            let package = build.join(package);
            let mut stays = took.parts;
            for program in &took.programs {
                stays.extend(LastBuild::newest(&package, program)?);
            }
            let stays: Vec<&str> = stays.iter().map(String::as_str).collect();
            package.keep_only(&stays)?;
        }
        Ok(())
    }

    /// The same, where a build is no worse for what earlier ones left: what does not go is told in the log.
    pub(crate) fn stays_alone_or_tells(&self) {
        if let Err(error) = self.stays_alone() {
            tracing::warn!(folder = %self.target.display(), %error, "what earlier builds compiled stays");
        }
    }

    /// What it took from the folder `build`, by the packages' folders there: two versions of one package share theirs.
    fn took(
        &self,
        build: &Path,
        renews: impl Fn(&Part) -> bool,
    ) -> BTreeMap<String, Took> {
        let mut each: BTreeMap<String, Took> = BTreeMap::new();
        for part in Part::all(self.told) {
            let renews = renews(&part);
            let took = each.entry(part.package_id).or_default();
            took.renews |= renews;
            for path in part.filenames.iter().chain(&part.out_dir) {
                // Cargo names it by the links that lead to its folder, where it was given them.
                let real = path.canonicalize();
                let path = real.as_ref().unwrap_or(path);
                let below = path.strip_prefix(build).ok().and_then(Path::to_str);
                let mut names = below.into_iter().flat_map(|below| below.split('/'));
                match (names.next(), names.next(), &part.target) {
                    (Some(package), Some(name), _) => {
                        took.folder = Some(package.to_owned());
                        took.parts.insert(name.to_owned());
                    }
                    (_, _, Some(target)) => {
                        took.programs.insert(target.name.clone());
                    }
                    (_, _, None) => {}
                }
            }
        }
        let mut all: BTreeMap<String, Took> = BTreeMap::new();
        for mut took in each.into_values() {
            let Some(folder) = took.folder.take() else {
                continue;
            };
            let of = all.entry(folder).or_default();
            of.renews |= took.renews;
            of.parts.append(&mut took.parts);
            of.programs.append(&mut took.programs);
        }
        all
    }

    /// The folder in `package` of the `program` that was compiled last.
    fn newest(package: &Path, program: &str) -> io::Result<Option<String>> {
        let mut newest: Option<(SystemTime, String)> = None;
        for one in fs::read_dir(package)? {
            let one = one?;
            let marks = one.path().join("fingerprint");
            if !marks.join(format!("bin-{program}")).exists() {
                continue;
            }
            let compiled = marks.join("invoked.timestamp").metadata()?.modified()?;
            let name = one.file_name().to_string_lossy().into_owned();
            newest = newest.max(Some((compiled, name)));
        }
        Ok(newest.map(|(_, name)| name))
    }
}
