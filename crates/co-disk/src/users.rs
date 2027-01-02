//! Who uses a folder now: a process with a file open in it, or a container that mounts it.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    process,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
};
use co_docker::Docker;
use co_sys::LSOF;
use serde::Deserialize;

use crate::look::PACKAGES;

/// How long each program has to answer.
const DEADLINE: Duration = Duration::from_secs(60);

/// A file a process has open, runs from or works in, or the packages it reads through a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The process.
    pub pid: u32,
    /// Its program's name.
    pub program: String,
    /// The file.
    pub path: PathBuf,
}

/// A container and what it uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    /// Its name, which says whose it is where `co docker` gave it.
    pub name: String,
    /// The id of the image it was made from.
    pub image: String,
    /// The folders it mounts, by their paths without links.
    pub mounts: Vec<PathBuf>,
}

/// Who uses what on the machine at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Users {
    /// The files that are open.
    pub open: Vec<Open>,
    /// The containers, stopped ones too.
    pub containers: Vec<Container>,
    /// The folders that a container can see once Docker's machine, off now, is on, by their paths without links.
    pub next: Vec<PathBuf>,
    /// Whether Docker's machine is off and no Docker answers: `next` alone says what containers can see.
    pub docker_off: bool,
}

/// Why nobody knows who uses what.
#[derive(Debug, thiserror::Error)]
pub enum UsersError {
    /// `lsof` did not answer.
    #[error(transparent)]
    Files(RunError),
    /// `lsof` ended before it had named all.
    #[error("lsof did not end its list of open files")]
    CutOff,
    /// Docker did not answer.
    #[error(transparent)]
    Docker(RunError),
    /// The list of open files was empty.
    #[error("lsof named no open file")]
    NoFiles,
    /// Docker's answer does not read.
    #[error("Docker's list of mounts: {0}")]
    Mounts(#[from] serde_json::Error),
    /// A container's line lacks its image or its name.
    #[error("Docker names no image or no name of a container")]
    Unnamed,
}

/// A mount of a container, as `docker inspect` prints it.
#[derive(Deserialize)]
struct Mount {
    #[serde(rename = "Source", default)]
    source: PathBuf,
}

impl Open {
    /// The packages that a process which works in this folder reads through a link in it or in a folder above it.
    fn packages(&self) -> impl Iterator<Item = Open> {
        let links = self.path.ancestors().map(|folder| folder.join(PACKAGES));
        links
            .filter(|packages| packages.is_symlink())
            .filter_map(|link| fs::canonicalize(link).ok())
            .map(|path| Open {
                path,
                ..self.clone()
            })
    }
}

impl Users {
    /// Who uses what now, as `lsof` and Docker say through `runner`. `next` are the folders that containers can see once
    /// Docker's machine, off now, starts again; none where nobody knows. With them no Docker has to be there, and one
    /// that answers is another.
    pub fn now(
        runner: &dyn CommandRunner,
        next: Option<Vec<PathBuf>>,
    ) -> Result<Users, UsersError> {
        let docker = Docker::of_account(runner);
        let lsof = [LSOF, "-nP", "-w", "-Fpcfn"].map(str::to_owned);
        // It exits with 1 where one process of many could not be read.
        let files = runner
            .run(&Command::new(lsof, DEADLINE).env(Env::current().real()))
            .map_err(UsersError::Files)?;
        if !matches!(files.code, Some(0 | 1)) {
            return Err(UsersError::CutOff);
        }
        let open = Users::files(&String::from_utf8_lossy(&files.stdout));
        if open.is_empty() {
            return Err(UsersError::NoFiles);
        }
        let off = next.is_some();
        let mut users = Users {
            open,
            next: next.into_iter().flatten().map(Users::real).collect(),
            ..Users::default()
        };
        let ids = match docker.call(["ps", "--all", "--quiet", "--no-trunc"], DEADLINE) {
            Ok(ids) => ids,
            // One that runs into its deadline is there, and its containers are not known.
            Err(RunError::Failed { .. } | RunError::Spawn { .. }) if off => {
                users.docker_off = true;
                return Ok(users);
            }
            Err(error) => return Err(UsersError::Docker(error)),
        };
        let ids = String::from_utf8_lossy(&ids.stdout).into_owned();
        let ids: Vec<&str> = ids.split_whitespace().collect();
        if !ids.is_empty() {
            let asked = [
                "inspect",
                "--format",
                "{{.Image}} {{.Name}} {{json .Mounts}}",
            ]
            .into_iter()
            .chain(ids);
            let printed = docker.call(asked, DEADLINE).map_err(UsersError::Docker)?;
            users.containers(&String::from_utf8_lossy(&printed.stdout))?;
        }
        Ok(users)
    }

    /// The open files of `lsof -Fpcfn`: a line per field, its first letter naming it; and the packages that each process
    /// finds from the folder it works in, which it opens only while it loads one.
    fn files(printed: &str) -> Vec<Open> {
        let (mut pid, mut program, mut works) = (None, "", false);
        let mut open = Vec::new();
        for line in printed.lines() {
            if let Some(id) = line.strip_prefix('p') {
                pid = id.parse().ok();
            } else if let Some(name) = line.strip_prefix('c') {
                program = name;
            } else if let Some(file) = line.strip_prefix('f') {
                works = file == "cwd";
            } else if let (Some(path), Some(pid)) = (line.strip_prefix('n'), pid)
                && path.starts_with('/')
            {
                let file = Open {
                    pid,
                    program: program.to_owned(),
                    path: PathBuf::from(path),
                };
                if works {
                    open.extend(file.packages());
                }
                open.push(file);
            }
        }
        open
    }

    /// Adds the containers: a line for each, its image's id, its name and then its mounts.
    fn containers(&mut self, printed: &str) -> Result<(), UsersError> {
        for line in printed.lines().filter(|line| !line.is_empty()) {
            let (image, rest) = line.split_once(' ').ok_or(UsersError::Unnamed)?;
            let (name, mounts) = rest.split_once(' ').ok_or(UsersError::Unnamed)?;
            let mounts: Vec<Mount> = serde_json::from_str(mounts)?;
            self.containers.push(Container {
                name: name.trim_start_matches('/').to_owned(),
                image: image.to_owned(),
                mounts: mounts
                    .into_iter()
                    .map(|mount| mount.source)
                    .filter(|path| path.is_absolute())
                    .map(Users::real)
                    .collect(),
            });
        }
        Ok(())
    }

    /// `path` without links; itself where nothing is there.
    fn real(path: PathBuf) -> PathBuf {
        fs::canonicalize(&path).unwrap_or(path)
    }

    /// Whether the process `pid` runs: each has its program open.
    pub(crate) fn runs(&self, pid: u32) -> bool {
        self.open.iter().any(|open| open.pid == pid)
    }

    /// The first process that uses something in `folder`, this one aside, which holds its locks.
    pub(crate) fn process_in(&self, folder: &Path) -> Option<&Open> {
        self.open
            .iter()
            .find(|open| open.pid != process::id() && open.path.starts_with(folder))
    }

    /// What containers have to do with `folder`, something in it, or a folder above it.
    pub(crate) fn container_near(&self, folder: &Path) -> Option<String> {
        let near =
            |mount: &PathBuf| mount.starts_with(folder) || folder.starts_with(mount);
        if let Some(container) = self
            .containers
            .iter()
            .find(|one| one.mounts.iter().any(near))
        {
            return Some(format!("the container {} mounts it", container.name));
        }
        self.next
            .iter()
            .any(near)
            .then(|| "a container can see it once Docker is on".to_owned())
    }
}
