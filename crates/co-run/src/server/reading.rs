//! A commit that is read for the lints: its answer, which each later ask gets, and the build that makes it. The build has a
//! cleared environment and lies at one path for all branches, and the program at one for each clippy: cargo compiles a crate
//! again where the build or the program before the compiler has another path.

use std::{
    env::consts::{
        ARCH,
        OS,
    },
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::Duration,
};

use co_core::{
    IfThere as _,
    Repo,
    Sha,
};
use co_sys::{
    OwnFolder as _,
    PlainFile as _,
};
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::NamedTempFile;

use super::{
    Server,
    ServerError,
    fence::{
        ANSWERS,
        Fence,
    },
    place::{
        Place,
        READINGS,
    },
};
use crate::away::{
    CODE,
    CodeName,
    Fate,
    NOT_THERE,
    Packing,
    Reading,
};

/// How many commits are read at a time, of all repositories. A push needs two, its own commit and the one of main that it
/// changes, and 125 GB hold four from nothing beside the tests.
const AT_ONCE: u8 = 4;
/// Where the program and its build stand inside the fence, below the home folder.
const FIXED: &str = "reading";
/// What the build makes, in the notes of its folder.
const ANSWER: &str = "answer";
/// The folder of the build, there too.
const BUILD: &str = "lints";
/// How long the files beside an answer stay. Whoever had the commit read takes them at once, and those of a workspace with a
/// hundred crates have 130 MB for each commit: kept as long as the answers, they fill the disk.
const TAKEN_WITHIN: Duration = Duration::from_secs(60 * 60);
/// The file beside a program that has the digest of its clippys.
const CLIPPY: &str = "clippy";

/// What was read of a commit.
pub(crate) struct Answer(PathBuf);

impl Answer {
    /// Whether the commit was read.
    pub(crate) fn is_there(&self) -> bool {
        self.0.is_file()
    }

    /// Writes its bytes to `caller`, and nothing else.
    pub(crate) fn goes_to(&self, caller: &mut File) -> Result<Fate, ServerError> {
        let answer = self.0.open_plain().if_there();
        let Some(mut answer) = answer.map_err(ServerError::at(&self.0))?.flatten() else {
            return Ok(Fate::Ended(NOT_THERE));
        };
        io::copy(&mut answer, caller).map_err(ServerError::Caller)?;
        Ok(Fate::Ended(0))
    }

    /// The folder of the files that its build laid beside it.
    fn code(&self) -> PathBuf {
        self.0.with_added_extension(CODE)
    }

    /// Writes those of the files `names` beside it that are there to `caller`, and nothing else.
    pub(crate) fn code_goes_to(
        &self,
        names: &[CodeName],
        caller: &mut File,
    ) -> Result<Fate, ServerError> {
        let mut packing = Packing::to(caller);
        for name in names {
            let path = self.code().join(name.as_str());
            // A link in its place is none.
            let Some(file) = path.open_plain().ok().flatten() else {
                continue;
            };
            packing.add(name, &file).map_err(ServerError::Caller)?;
        }
        packing.ends().map_err(ServerError::Caller)?;
        Ok(Fate::Ended(0))
    }

    /// Takes the files that its build left in `laid`, which may lie on another disk. Those of another build of the commit stay:
    /// its answer may stand already.
    fn keeps_code(&self, laid: &Path) -> io::Result<()> {
        // A link in the place of the folder is none.
        if !laid.symlink_metadata().is_ok_and(|about| about.is_dir()) {
            return Ok(());
        }
        let code = self.code();
        fs::create_dir_all(&code)?;
        for one in fs::read_dir(laid)? {
            let one = one?;
            let name = one.file_name().into_string().ok();
            let Some(name) = name.and_then(|name| CodeName::try_from(name).ok()) else {
                continue;
            };
            let path = one.path();
            // A link in the place of a file is none.
            let Some(mut made) = path.open_plain().ok().flatten() else {
                continue;
            };
            let mut new = NamedTempFile::new_in(&code)?;
            io::copy(&mut made, &mut new)?;
            new.persist(code.join(name.as_str()))?;
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Lets the files go that lie beside the repository's answers for longer than [`TAKEN_WITHIN`]. Where they are asked for
    /// after all, the commit is read anew.
    fn lets_old_code_go(&self) -> io::Result<()> {
        let Some(commits) = self.0.parent().and_then(Path::parent) else {
            return Ok(());
        };
        for commit in fs::read_dir(commits)? {
            // Another reading, or the daily cleaning, may take the same away.
            for one in fs::read_dir(commit?.path())
                .if_there()?
                .into_iter()
                .flatten()
            {
                let path = one?.path();
                let about = path.symlink_metadata().if_there()?;
                let is_old = about.is_some_and(|about| {
                    let age = about.modified().ok().and_then(|at| at.elapsed().ok());
                    about.is_dir() && age.is_some_and(|age| age > TAKEN_WITHIN)
                });
                if is_old && path.extension().is_some_and(|ending| ending == CODE) {
                    path.remove_own()?;
                }
            }
        }
        Ok(())
    }

    /// Lets it go, with the files beside it.
    pub(crate) fn is_let_go(&self) -> Result<Fate, ServerError> {
        let gone = fs::remove_file(&self.0).if_there();
        gone.map_err(ServerError::at(&self.0))?;
        let code = self.code();
        code.remove_own().map_err(ServerError::at(&code))?;
        Ok(Fate::Ended(0))
    }

    /// Takes what the build in `place` made, under its own name only once it is whole and the files that go with it stand
    /// beside it. A build that left none, or a link in its place, has no answer.
    pub(crate) fn keeps(&self, place: &Place) -> Result<(), ServerError> {
        let made = place.made.join(ANSWER);
        let Some(mut answer) = made.open_plain().ok().flatten() else {
            return Ok(());
        };
        let folder = self.0.parent().unwrap_or(&self.0);
        let mut kept = || {
            fs::create_dir_all(folder)?;
            if let Err(error) = self.lets_old_code_go() {
                tracing::warn!(answer = %self.0.display(), %error, "old files beside the answers stay");
            }
            let mut new = NamedTempFile::new_in(folder)?;
            io::copy(&mut answer, &mut new)?;
            self.keeps_code(&made.with_extension(CODE))?;
            new.persist(&self.0)?;
            Ok(())
        };
        kept().map_err(ServerError::at(&self.0))
    }
}

impl Server {
    /// The commit that this program is built from, by which its folder is named.
    fn commit(&self) -> Result<Sha, ServerError> {
        let name = self.program.file_name().and_then(|name| name.to_str());
        name.and_then(|name| name.parse().ok()).ok_or_else(|| {
            let at = self.program.display();
            ServerError::Refused(format!("{at} is named by no commit"))
        })
    }

    /// The answer of `reading` in `repo` by this program and this system.
    pub(crate) fn answer(
        &self,
        repo: &Repo,
        reading: &Reading,
    ) -> Result<Answer, ServerError> {
        let mut asked = Sha256::new();
        for word in &reading.words {
            asked.update(word);
            asked.update([0]);
        }
        let asked = asked.finalize();
        let asked = asked.iter().take(8).map(|byte| format!("{byte:02x}"));
        let asked = asked.collect::<String>();
        let name = format!("{}-{OS}-{ARCH}-{asked}", self.commit()?);
        let answers = self.home.join(ANSWERS).join(repo.as_str());
        Ok(Answer(answers.join(reading.commit.as_str()).join(name)))
    }

    /// The locks of the readings, of which each holds one.
    pub(crate) fn readings(&self) -> Vec<PathBuf> {
        let folder = self.home.join("work").join(READINGS);
        let locks = (1..=AT_ONCE).map(|one| folder.join(format!("lock.{one}")));
        locks.collect()
    }

    /// The programs of the newest forge, which some projects' build scripts start.
    fn forge(&self) -> Result<Option<PathBuf>, ServerError> {
        let foundry = self.tools.join("foundry");
        let versions = fs::read_dir(&foundry).if_there();
        let versions = versions.map_err(ServerError::at(&foundry))?;
        let forges = versions.into_iter().flatten().filter_map(|version| {
            let version = version.ok()?;
            let name = version.file_name().into_string().ok()?;
            let programs = version.path().join("bin");
            let numbers = name.split(|c: char| !c.is_ascii_digit());
            let numbers: Vec<u64> =
                numbers.filter_map(|part| part.parse().ok()).collect();
            let has_forge = programs.join("forge").is_file();
            has_forge.then_some((numbers, programs))
        });
        Ok(forges.max().map(|(_, programs)| programs))
    }
}

impl Fence<'_> {
    /// The build that reads `reading` of `repo`, whose files are those of `laid` here.
    pub(crate) fn reads(
        &self,
        repo: &Repo,
        reading: &Reading,
        laid: &Sha,
    ) -> Result<Command, ServerError> {
        let Server { home, program, .. } = self.server;
        let digest = program.join(CLIPPY);
        let clippy = fs::read_to_string(&digest).map_err(ServerError::at(&digest))?;
        let fixed = home.join(FIXED);
        let build = self.place.made.join(BUILD);
        for folder in [&fixed, &build] {
            fs::create_dir_all(folder).map_err(ServerError::at(folder))?;
        }
        let made = self.place.made.join(ANSWER);
        let gone = fs::remove_file(&made).if_there();
        gone.map_err(ServerError::at(&made))?;
        let code = made.with_extension(CODE);
        code.remove_own().map_err(ServerError::at(&code))?;
        let (inside, at) = (fixed.join("build"), fixed.join(clippy.trim()));
        let path = [home.join(".cargo/bin")]
            .into_iter()
            .chain(["/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
        let path = std::env::join_paths(path).map_err(|error| {
            ServerError::Refused(format!("the path of the build: {error}"))
        })?;
        let mut more: Vec<OsString> = vec!["--tmpfs".into(), fixed.into()];
        more.extend(["--bind".into(), build.into(), inside.clone().into()]);
        more.extend(["--ro-bind".into(), program.into(), at.clone().into()]);
        more.push("--clearenv".into());
        for (name, value) in [
            ("HOME", home.into()),
            ("LANG", "C.UTF-8".into()),
            ("RUST_LOG", "warn,co_callers=info".into()),
            ("PATH", path),
        ] {
            more.extend(["--setenv".into(), name.into(), value]);
        }
        let own = [
            at.join("co").display().to_string(),
            "callers".to_owned(),
            "make".to_owned(),
            inside.display().to_string(),
            laid.to_string(),
            made.display().to_string(),
            "--in-a-fence".to_owned(),
            "--answers".to_owned(),
            format!("{repo}@{}", reading.commit),
        ];
        let forge = self.server.forge()?;
        let forge = forge.map(|forge| format!("--starts={}", forge.display()));
        let words = own.into_iter().chain(reading.words.iter().cloned());
        let words: Vec<String> = words.chain(forge).collect();
        Ok(self.around(&more, &words))
    }
}
