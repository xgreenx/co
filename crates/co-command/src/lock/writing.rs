//! What a locked command can write all the same: a kept file by a second name outside the kept places, and a program that
//! launchd starts outside the lock.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read as _,
    },
    os::unix::fs::{
        MetadataExt as _,
        PermissionsExt as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    IfThere as _,
    OfPath as _,
};
use co_shlex::Lexer;
use nix::unistd::{
    AccessFlags,
    Uid,
    access,
};
use regex::Regex;
use serde::Deserialize;

use super::{
    Lock,
    OnePath,
    each_below,
};

/// How long macOS has to spell all job files as JSON.
const SPELLS: Duration = Duration::from_secs(10);
/// How many links of one path are followed, as many as macOS follows.
const LINKS: usize = 32;
/// The bit of a folder in which each entry is its owner's alone to replace.
const STICKY: u32 = 0o1000;
/// How much of a program's start is read for its `#!` line.
const FIRST_LINE: u64 = 512;

/// What a locked command can write of what the lock keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writable {
    /// Each kept file that has a name outside the kept places too, by one of its names in them.
    pub second: Vec<PathBuf>,
    /// Each program that a job of launchd starts or finds, and each folder it looks for one in, where a locked command
    /// writes.
    pub programs: Vec<JobProgram>,
    /// How many job files did not read.
    pub unread: usize,
}

/// A file that a job of launchd starts, a folder it looks for programs in, or a link that leads to one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobProgram {
    /// The label of the job.
    pub job: String,
    /// The path that a locked command writes.
    pub file: PathBuf,
}

/// What a job file says of what it starts. Its other variables may hold a secret, so they are not kept.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Job {
    #[serde(default)]
    label: String,
    program: Option<String>,
    #[serde(default)]
    program_arguments: Vec<String>,
    working_directory: Option<PathBuf>,
    #[serde(default)]
    environment_variables: JobPath,
}

#[derive(Default, Deserialize)]
struct JobPath {
    #[serde(default, rename = "PATH")]
    path: String,
}

impl Job {
    /// The jobs of the job files in `folders`, and how many of these files did not read.
    fn all(
        folders: &[PathBuf],
        runner: &impl CommandRunner,
    ) -> io::Result<(Vec<Job>, usize)> {
        let mut files = Vec::new();
        for folder in folders {
            for entry in fs::read_dir(folder)
                .if_there()
                .of(folder)?
                .into_iter()
                .flatten()
            {
                let file = entry.of(folder)?.path();
                if file.extension().is_some_and(|end| end == "plist") {
                    files.push(file.to_string_lossy().into_owned());
                }
            }
        }
        if files.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let spell = ["/usr/bin/plutil", "-convert", "json", "-o", "-", "--"];
        let count = files.len();
        let argv = spell.map(str::to_owned).into_iter().chain(files);
        let spelled = runner
            .run(&Command::new(argv, SPELLS))
            .map_err(io::Error::other)?;
        // It writes one after the other and passes over a file it can't read or spell.
        let jobs: Vec<Job> = serde_json::Deserializer::from_slice(&spelled.stdout)
            .into_iter()
            .map_while(Result::ok)
            .collect();
        let unread = count.saturating_sub(jobs.len());
        Ok((jobs, unread))
    }

    /// The files it starts: its program, each file among the arguments and in a shell's line among them, and what a `#!`
    /// line of one names.
    fn files(&self) -> Vec<PathBuf> {
        let folder = self.working_directory.as_deref().unwrap_or(Path::new("/"));
        let mut files = Vec::new();
        for word in self.program.iter().chain(&self.program_arguments) {
            files.push(folder.join(word));
            let inner = Lexer::punctuated(word, ";&|()<>", " \t\r\n");
            files.extend(
                inner
                    .map_while(Result::ok)
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute()),
            );
        }
        files.retain(|file| file.is_file());
        let starters: Vec<PathBuf> = files
            .iter()
            .flat_map(|file| self.starters(file).unwrap_or_default())
            .collect();
        files.extend(starters);
        files
    }

    /// The folders it looks for programs in.
    fn folders(&self) -> impl Iterator<Item = &Path> {
        let folders = self.environment_variables.path.split(':').map(Path::new);
        folders.filter(|folder| folder.is_absolute())
    }

    /// The programs that the `#!` line of `file` names: the one it starts with, and the one that `env` finds.
    fn starters(&self, file: &Path) -> io::Result<Vec<PathBuf>> {
        let mut start = Vec::new();
        File::open(file)?.take(FIRST_LINE).read_to_end(&mut start)?;
        let start = String::from_utf8_lossy(&start);
        let Some(line) = start
            .strip_prefix("#!")
            .and_then(|rest| rest.lines().next())
        else {
            return Ok(Vec::new());
        };
        let mut words = line.split_whitespace().map(PathBuf::from);
        let mut starters: Vec<PathBuf> = words.next().into_iter().collect();
        if starters.iter().any(|starter| starter.ends_with("env")) {
            let name = words.find(|word| {
                !word.to_string_lossy().starts_with('-')
                    && !word.to_string_lossy().contains('=')
            });
            let found = name.and_then(|name| {
                let mut paths = self.folders().map(|folder| folder.join(&name));
                paths.find(|path| path.is_file())
            });
            starters.extend(found);
        }
        Ok(starters)
    }
}

/// A path followed to its end.
pub(crate) struct Followed {
    /// Each link on the way.
    pub(crate) links: Vec<PathBuf>,
    /// What it leads to, there or not.
    pub(crate) end: PathBuf,
}

impl Followed {
    pub(crate) fn of(path: &Path) -> Followed {
        let names = |path: &Path| -> Vec<OsString> {
            let names = path.components().filter(|name| *name != Component::CurDir);
            names
                .rev()
                .map(|name| name.as_os_str().to_owned())
                .collect()
        };
        let (mut left, mut links) = (names(path), Vec::new());
        let mut end = PathBuf::new();
        while let Some(name) = left.pop() {
            if name == ".." {
                end.pop();
                continue;
            }
            end.push(name);
            if links.len() < LINKS
                && let Ok(leads) = fs::read_link(&end)
            {
                links.push(end.clone());
                end.pop();
                left.extend(names(&leads));
            }
        }
        Followed { links, end }
    }
}

/// Whether this user can put something else in the place of `path`: in its folder, or in one above it.
fn replaceable(path: &Path) -> bool {
    path.ancestors()
        .zip(path.ancestors().skip(1))
        .any(|(entry, folder)| {
            let own = || {
                fs::symlink_metadata(entry)
                    .is_ok_and(|entry| entry.uid() == Uid::current().as_raw())
            };
            let shared = || {
                fs::metadata(folder)
                    .is_ok_and(|folder| folder.permissions().mode() & STICKY == 0)
            };
            access(folder, AccessFlags::W_OK).is_ok() && (shared() || own())
        })
}

impl Lock {
    /// What of its kept places in `home`, and of the programs of the job files in `jobs`, a locked command of this user can
    /// write, but for what the table calls harmless. It opens the job files and the first line of each program alone.
    pub fn writable(
        &self,
        home: &Path,
        jobs: &[PathBuf],
        runner: &impl CommandRunner,
    ) -> io::Result<Writable> {
        let harmless: Vec<Regex> = self
            .harmless
            .iter()
            .filter_map(|OnePath(one)| one.reach(home))
            .collect();
        let harmless = |path: &Path| {
            let spelled = path.to_string_lossy();
            harmless.iter().any(|reach| reach.is_match(&spelled))
        };
        let mut second = self.second_names(home)?;
        second.retain(|file| !harmless(file));

        let (standing, _) = self.clone().standing(home)?;
        let held: Vec<Regex> = standing
            .places
            .iter()
            .chain(&standing.kept)
            .filter_map(|place| place.reach(home))
            .collect();
        let open = |path: &Path| {
            let spelled = path.to_string_lossy();
            !held.iter().any(|reach| reach.is_match(&spelled)) && !harmless(path)
        };
        let writes = |path: &Path| -> Vec<PathBuf> {
            let Followed { links, end } = Followed::of(path);
            let links = links.into_iter().filter(|link| replaceable(link));
            let writes = access(&end, AccessFlags::W_OK).is_ok() || replaceable(&end);
            links
                .chain(writes.then_some(end))
                .filter(|path| open(path))
                .collect()
        };
        let (jobs, unread) = Job::all(jobs, runner)?;
        let (mut started, mut folders) = (BTreeMap::new(), BTreeMap::new());
        for job in &jobs {
            started.extend(job.files().into_iter().map(|file| (file, &job.label)));
            folders.extend(job.folders().map(|folder| (folder, &job.label)));
        }
        let mut programs = BTreeMap::new();
        for (folder, job) in folders {
            let written = writes(folder);
            // Who writes the folder writes each program in it.
            if written.is_empty() {
                let entries = fs::read_dir(folder).if_there().of(folder)?;
                for entry in entries.into_iter().flatten() {
                    started.insert(entry.of(folder)?.path(), job);
                }
            }
            programs.extend(written.into_iter().map(|path| (path, job.clone())));
        }
        for (file, job) in started {
            let written = writes(&file).into_iter();
            programs.extend(written.map(|path| (path, job.clone())));
        }
        let programs = programs.into_iter();
        Ok(Writable {
            second,
            programs: programs
                .map(|(file, job)| JobProgram { job, file })
                .collect(),
            unread,
        })
    }

    /// Each kept file with more names than the kept places hold of it.
    fn second_names(&self, home: &Path) -> io::Result<Vec<PathBuf>> {
        let mut roots = Vec::new();
        for place in &self.kept {
            roots.extend(place.stands(home)?.into_iter().map(|(_, real)| real));
        }
        // A place in another one is walked with it.
        roots.sort();
        roots.dedup_by(|below, root| below.starts_with(root));
        let mut found: BTreeMap<(u64, u64), (u64, Vec<PathBuf>)> = BTreeMap::new();
        each_below(&roots, |path, meta| {
            if meta.is_file() && meta.nlink() > 1 {
                let one = found.entry((meta.dev(), meta.ino())).or_default();
                one.0 = meta.nlink();
                one.1.push(path);
            }
            Ok(())
        })?;
        let mut second: Vec<PathBuf> = found
            .into_values()
            .filter(|(names, here)| *names > here.len() as u64)
            .filter_map(|(_, here)| here.into_iter().min())
            .collect();
        second.sort();
        Ok(second)
    }
}
