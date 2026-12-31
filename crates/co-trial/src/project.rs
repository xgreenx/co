//! A project whose change is tried.

use std::{
    fs,
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use serde::Deserialize;
use thiserror::Error;
use toml::de::Error as TomlError;

use crate::{
    github::GitHub,
    setting::{
        Moved,
        SETTING,
        Setting,
    },
};

/// A setting that does not read, or no answer of GitHub's.
#[derive(Debug, Error)]
pub enum Refused {
    /// The setting of the change, or of a version.
    #[error("{SETTING}{of} does not read: {source}")]
    Setting {
        /// Nothing for the change's own, else ` of <version>`.
        of: String,
        /// What is wrong with it.
        source: Box<TomlError>,
    },
    /// A command without a word, or with an empty one.
    #[error("{SETTING}: `command` is a list of words, one at least")]
    NoCommand,
    /// GitHub gave no answer.
    #[error(
        "GitHub did not answer \"gh {command}\" in {tries} tries. That is no fault of this change: run the job again."
    )]
    Silent {
        /// Its first words.
        command: String,
        /// How often it was asked.
        tries: usize,
    },
    /// The program that asks GitHub.
    #[error("gh: {0}")]
    Gh(#[source] io::Error),
    /// GitHub's list of versions in another shape.
    #[error("the list of versions does not read: {0}")]
    Releases(#[source] serde_json::Error),
    /// A file or folder.
    #[error("{}: {source}", .path.display())]
    File {
        /// Which one.
        path: PathBuf,
        /// What the system says.
        source: io::Error,
    },
    /// Nothing was fetched before.
    #[error("no folder {}: the step `versions` comes first", .0.display())]
    NoVersions(PathBuf),
    /// The project's command.
    #[error("{SETTING}: `command` does not start: {0}")]
    Unstarted(#[source] io::Error),
}

impl Refused {
    fn at(path: &Path) -> impl FnOnce(io::Error) -> Refused {
        let path = path.to_owned();
        move |source| Refused::File { path, source }
    }
}

/// What came of a try.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tried {
    /// No version that may serve brings a file.
    Nothing,
    /// Each version takes the change.
    Taken,
    /// One refuses it, and what to do then.
    Refused(String),
}

/// A project with a `trial.toml`.
#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    setting: Setting,
}

impl Project {
    /// The project in the folder `root`; none where it has no setting.
    pub fn at(root: &Path) -> Result<Option<Project>, Refused> {
        let path = root.join(SETTING);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(Refused::at(&path)(error)),
        };
        let setting: Setting = read(&text, String::new())?;
        if setting.command.is_empty() || setting.command.iter().any(String::is_empty) {
            return Err(Refused::NoCommand);
        }
        Ok(Some(Project {
            root: root.to_owned(),
            setting,
        }))
    }

    /// Fetches into the new `folder` what each version that may serve brings: the newest one's below `00`, by its tag, and so
    /// on. The tag of the one that went live last goes to `<folder>.live`. It answers the tags of those that have no such file,
    /// and `tells` why a call failed.
    pub fn versions(
        &self,
        github: &GitHub,
        folder: &Path,
        tells: &mut dyn Write,
    ) -> Result<Vec<String>, Refused> {
        fs::create_dir(folder).map_err(Refused::at(folder))?;
        let mut without = Vec::new();
        for (at, release) in github.releases(tells)?.into_iter().enumerate() {
            let tag = release.tag_name;
            match self.brought(github, &tag, tells)? {
                Some(text) => {
                    let file = folder.join(format!("{at:02}")).join(&tag);
                    let below = file.parent().unwrap_or(folder);
                    fs::create_dir_all(below).map_err(Refused::at(below))?;
                    fs::write(&file, text).map_err(Refused::at(&file))?;
                }
                None => without.push(tag.clone()),
            }
            if !release.is_prerelease {
                let mut live = folder.as_os_str().to_owned();
                live.push(".live");
                fs::write(&live, tag).map_err(Refused::at(live.as_ref()))?;
                break;
            }
        }
        Ok(without)
    }

    /// The file that the version `tag` brings: where its own setting names it, else where this change's does.
    fn brought(
        &self,
        github: &GitHub,
        tag: &str,
        tells: &mut dyn Write,
    ) -> Result<Option<String>, Refused> {
        if let Some(own) = github.file(tag, SETTING, tells)? {
            let own: Moved = read(&own, format!(" of {tag}"))?;
            if let Some(text) = github.file(tag, &own.brings.to_string(), tells)? {
                return Ok(Some(text));
            }
        }
        github.file(tag, &self.setting.brings.to_string(), tells)
    }

    /// Runs the project's command on the files in `folder`.
    pub fn tries(&self, folder: &Path) -> Result<Tried, Refused> {
        let folder = match fs::canonicalize(folder) {
            Ok(folder) if folder.is_dir() => folder,
            _ => return Err(Refused::NoVersions(folder.to_owned())),
        };
        let mut files = Vec::new();
        let mut folders = vec![folder];
        while let Some(folder) = folders.pop() {
            let entries =
                fs::read_dir(&folder).and_then(Iterator::collect::<Result<Vec<_>, _>>);
            for entry in entries.map_err(Refused::at(&folder))? {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path)
                } else {
                    files.push(path)
                }
            }
        }
        files.sort();
        let Some((program, words)) = self.setting.command.split_first() else {
            return Err(Refused::NoCommand);
        };
        if files.is_empty() {
            return Ok(Tried::Nothing);
        }
        let ended = Command::new(program)
            .args(words)
            .args(files)
            .current_dir(&self.root)
            .status();
        match ended.map_err(Refused::Unstarted)?.success() {
            true => Ok(Tried::Taken),
            false => Ok(Tried::Refused(self.setting.refused.clone())),
        }
    }

    /// The file that this change says a version brings.
    pub fn brings(&self) -> String {
        self.setting.brings.to_string()
    }
}

/// The setting in `text`, which is that `of` a version or of the change.
fn read<T: for<'de> Deserialize<'de>>(text: &str, of: String) -> Result<T, Refused> {
    toml::from_str(text).map_err(|source| Refused::Setting {
        of,
        source: Box::new(source),
    })
}
