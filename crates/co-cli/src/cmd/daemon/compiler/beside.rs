//! What stands beside the folder of a build, where no build may write: what it was asked for and what came of it, by which a
//! daemon that starts knows the build that another one began.

use std::{
    ffi::OsStr,
    fmt::Display,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
    process,
};

use co_callers::{
    Index,
    Limits,
};
use co_core::{
    IfThere as _,
    Refusal,
    Replace as _,
    Sha,
};
use co_sys::OwnFolder as _;
use co_watch::callersindex::Unmade;
use serde::{
    Deserialize,
    Serialize,
};

use super::Refused as _;

/// The endings of the files, after the folder's own name.
const ASKED: &str = "asked";
const CAME: &str = "came";
pub(crate) const INDEX: &str = "index";
const LOG: &str = "log";
/// The ending of a folder of the files that hold the code of an index's crates.
const CODE: &str = "flows";
/// How the name of such a folder begins that an index has taken, with the pid of its daemon behind it.
const TAKEN: &str = "taken-";

/// What a build was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The commit.
    pub commit: Sha,
    /// Whether other people wrote it.
    pub others: bool,
    /// Whether tests are picked by the list that it makes: a build of ours, or of others in a folder where no other commit left
    /// anything.
    pub lists: bool,
    /// Whether it ends for one of ours that wants the place where it builds.
    pub gives_way: bool,
    /// The clippy that compiles it.
    pub clippy: PathBuf,
    /// The code that reads the index from what the clippy says, by [`co_callers::MAKER`].
    pub maker: String,
    /// The folders of this machine that it gets and the features that are on, as `co callers make` takes them.
    pub lent: Vec<String>,
    /// How much it may take.
    #[serde(default)]
    pub limits: Limits,
    /// The pid of the daemon that began it.
    pub daemon: u32,
}

impl Asked {
    /// Whether what came of it answers `other` too: a build that may take more could give more.
    fn gives(&self, other: &Asked) -> bool {
        (
            &self.commit,
            self.others,
            self.lists,
            &self.clippy,
            &self.maker,
            &self.lent,
        ) == (
            &other.commit,
            other.others,
            other.lists,
            &other.clippy,
            &other.maker,
            &other.lent,
        ) && !other.limits.allow_more_than(self.limits)
    }
}

/// What came of a build that ended by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Came {
    /// The index, which stands in a file of its own.
    Index,
    /// The commit gives none, and why.
    Never(String),
    /// Something else stood in the way, which may pass.
    NotNow(String),
    /// The build failed, and why. Another try of a stranger's code may end this program the same way.
    Failed(String),
}

/// The files of the build in one folder, by the name that the folder bears while it does not build.
#[derive(Clone, Debug)]
pub struct Beside {
    folder: PathBuf,
}

impl Beside {
    /// Those of `folder`.
    pub fn of(folder: &Path) -> Beside {
        Beside {
            folder: folder.to_owned(),
        }
    }

    /// The file that its build writes at its end.
    pub fn came(&self) -> PathBuf {
        self.folder.with_extension(CAME)
    }

    /// What its last build was asked for; none where that does not read.
    pub fn asked(&self) -> Option<Asked> {
        let text = fs::read(self.folder.with_extension(ASKED)).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Notes that a build of `asked` begins, and lets go what came of the one before. Answers the file it writes its log to.
    pub fn begins(&self, asked: &Asked) -> Result<File, Refusal> {
        self.let_go().map_err(self.folder.refused())?;
        let file = self.folder.with_extension(ASKED);
        let text = serde_json::to_vec(asked).map_err(|error| {
            Refusal::new(format!("what a build is asked for: {error}"))
        })?;
        file.replace_with(&text).map_err(file.refused())?;
        let log = self.folder.with_extension(LOG);
        File::create(&log).map_err(log.refused())
    }

    /// What the build wrote to its log.
    pub fn log(&self) -> String {
        let log = fs::read(self.folder.with_extension(LOG)).unwrap_or_default();
        String::from_utf8_lossy(&log).into_owned()
    }

    /// What came of the build of `asked`, which nobody takes a second time; none where another was built, or it did not
    /// end by itself.
    pub fn take(&self, asked: &Asked) -> Result<Option<Result<Index, Unmade>>, Refusal> {
        let Some(begun) = self.asked().filter(|begun| begun.gives(asked)) else {
            return Ok(None);
        };
        let file = self.came();
        let Some(came) = fs::read(&file).if_there().map_err(file.refused())? else {
            return Ok(None);
        };
        let unread =
            |error: &dyn Display| Refusal::new(format!("{}: {error}", file.display()));
        let came = serde_json::from_slice(&came).map_err(|error| unread(&error));
        let made = came.and_then(|came| {
            Ok(match came {
                Came::Index => {
                    let file = file.with_extension(INDEX);
                    let index = File::open(&file).map_err(file.refused())?;
                    let index = Index::read(BufReader::new(index));
                    let index = index.map_err(|error| unread(&error))?;
                    let index = match index.has_code() {
                        true => self.with_code(index).map_err(file.refused())?,
                        false => index,
                    };
                    Ok(match asked.lists {
                        true => index,
                        false => index.without_tests(),
                    })
                }
                Came::Never(why) => Err(Unmade::ByCommit(why)),
                Came::NotNow(why) => Err(Unmade::ForNow(why)),
                // The end of the daemon that began it may have been the cause.
                Came::Failed(why) if asked.others && begun.daemon == asked.daemon => {
                    Err(Unmade::ByCommit(why))
                }
                Came::Failed(why) => Err(Unmade::ForNow(why)),
            })
        });
        // One that does not read is built again.
        self.let_go().map_err(self.folder.refused())?;
        made.map(Some)
    }

    /// The folder to which its build moves the files of its crates' code, out of the folder that the next one empties.
    pub fn code(&self) -> PathBuf {
        self.came().with_extension(CODE)
    }

    /// `index` with the files of its crates' code, which are its own from here on: the next build here waits for nobody that
    /// keeps them.
    fn with_code(&self, index: Index) -> io::Result<Index> {
        let code = self.code();
        if !code.try_exists()? {
            return Ok(index);
        }
        let own = tempfile::Builder::new()
            .prefix(&format!("{TAKEN}{}-", process::id()))
            .suffix(&format!(".{CODE}"))
            .tempdir_in(code.parent().unwrap_or(&code))?;
        fs::rename(&code, own.path())?;
        Ok(index.laid_in(own.keep()))
    }

    /// Removes them.
    pub fn let_go(&self) -> io::Result<()> {
        self.code().remove_own()?;
        for ending in [ASKED, CAME, INDEX, LOG] {
            fs::remove_file(self.folder.with_extension(ending)).if_there()?;
        }
        Ok(())
    }
}

/// A folder of files that hold the code of an index's crates.
pub(crate) trait HoldsCode {
    /// Whether it is one: whoever lets the folders of builds go leaves it.
    fn holds_code(&self) -> bool;

    /// Whether an index of a daemon that ended had it.
    fn is_left(&self) -> bool;
}

impl HoldsCode for Path {
    fn holds_code(&self) -> bool {
        self.extension().is_some_and(|ending| ending == CODE)
    }

    fn is_left(&self) -> bool {
        let name = self.file_name().and_then(OsStr::to_str);
        let pid = name
            .and_then(|name| name.strip_prefix(TAKEN)?.split_once('-'))
            .and_then(|(pid, _)| pid.parse::<u32>().ok());
        self.holds_code() && pid.is_some_and(|pid| pid != process::id())
    }
}

impl Came {
    /// Writes it to `file` as the last thing that a build does, and before it the `index`, where there is one.
    pub fn write(&self, file: &Path, index: Option<&[u8]>) -> io::Result<()> {
        if let Some(index) = index {
            file.with_extension(INDEX).replace_with(index)?;
        }
        let text = serde_json::to_vec(self).map_err(io::Error::other)?;
        file.replace_with(&text)
    }
}
