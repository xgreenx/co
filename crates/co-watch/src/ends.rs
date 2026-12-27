//! The end of the builds of indexes that go on, which a restart of the daemon waits for: they are the daemon's children, and
//! end with it. A build and the restart know of each other by locks on files, which go with the process that holds them.

use std::{
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Repo,
    Sha,
};
use co_sys::FileLock;

/// The folder of the locks in that of the daemon.
const FOLDER: &str = "builds";
/// What a restart holds from the start of its wait, and each build shares as long as it begins.
const RESTART: &str = "restart";
/// What is held while no restart may wait.
const AT_ONCE: &str = "at-once";
/// How often a restart that waits looks whether it may no longer: nothing tells it.
const LOOKS: Duration = Duration::from_secs(1);

/// Whose code a build compiles: of either kind one goes on at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// Ours.
    Ours,
    /// A stranger's.
    Strangers,
}

impl Whose {
    /// Every kind.
    const ALL: [Whose; 2] = [Whose::Ours, Whose::Strangers];

    /// The file that a build of this kind holds locked, and that names what it compiles.
    fn file(self) -> &'static str {
        match self {
            Whose::Ours => "ours",
            Whose::Strangers => "strangers",
        }
    }
}

/// The builds of a daemon.
#[derive(Clone, Debug)]
pub struct Builds {
    folder: PathBuf,
}

/// A build that goes on until this is dropped.
#[derive(Debug)]
pub struct Begun {
    _lock: FileLock,
}

/// As long as this is held, no restart waits.
#[derive(Debug)]
pub struct AtOnce {
    _lock: FileLock,
}

/// How the wait for the builds ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// None goes on.
    Ended,
    /// The longest wait passed.
    TooLong,
    /// A restart may not wait now.
    AtOnce,
}

/// A restart that waits: until this is dropped no build begins.
#[derive(Debug)]
pub struct Halted {
    _restart: FileLock,
    folder: PathBuf,
}

impl Builds {
    /// The longest that one may take, and so the longest that a restart waits for it.
    pub const LONGEST: Duration = Duration::from_secs(90 * 60);

    /// Those of the daemon that keeps its files in `state`.
    pub fn of(state: &Path) -> Builds {
        Builds {
            folder: state.join(FOLDER),
        }
    }

    /// Begins the build of `commit` of `repo`; none while a restart waits.
    pub fn begin(
        &self,
        whose: Whose,
        (repo, commit): (&Repo, &Sha),
    ) -> io::Result<Option<Begun>> {
        fs::create_dir_all(&self.folder)?;
        let Some(restart) = FileLock::try_share(&self.folder.join(RESTART))? else {
            return Ok(None);
        };
        let lock = FileLock::open(&self.folder.join(whose.file()))?;
        lock.file().set_len(0)?;
        write!(lock.file(), "{repo} at {commit}")?;
        // From here on a restart finds this build.
        drop(restart);
        Ok(Some(Begun { _lock: lock }))
    }

    /// Has no restart wait, nor go on waiting, until what this gives is dropped.
    pub fn at_once(&self) -> io::Result<AtOnce> {
        fs::create_dir_all(&self.folder)?;
        let lock = FileLock::open(&self.folder.join(AT_ONCE))?;
        Ok(AtOnce { _lock: lock })
    }

    /// Lets no build begin any more.
    pub fn halt(&self) -> io::Result<Halted> {
        fs::create_dir_all(&self.folder)?;
        Ok(Halted {
            _restart: FileLock::open(&self.folder.join(RESTART))?,
            folder: self.folder.clone(),
        })
    }
}

impl Halted {
    /// What each build that goes on compiles, as `<owner>/<name> at <commit>`.
    pub fn under_way(&self) -> io::Result<Vec<String>> {
        let mut named = Vec::new();
        for whose in Whose::ALL {
            let file = self.folder.join(whose.file());
            if FileLock::try_open(&file)?.is_none() {
                named.push(fs::read_to_string(&file)?);
            }
        }
        Ok(named)
    }

    /// Waits until none goes on, for `longest` at most.
    pub fn ended_within(&self, longest: Duration) -> io::Result<Waited> {
        let began = Instant::now();
        let at_once = self.folder.join(AT_ONCE);
        let (ended, told) = mpsc::channel();
        let files = Whose::ALL.map(|whose| self.folder.join(whose.file()));
        // The system tells of a lock that comes free, but to a thread alone that waits for it as long as it takes.
        thread::Builder::new()
            .name("co builds' end".to_owned())
            .spawn(move || {
                let free: io::Result<Vec<FileLock>> =
                    files.iter().map(|file| FileLock::open(file)).collect();
                drop(ended.send(free.map(drop)));
            })?;
        loop {
            if FileLock::try_share(&at_once)?.is_none() {
                return Ok(Waited::AtOnce);
            }
            let left = longest.saturating_sub(began.elapsed());
            match told.recv_timeout(left.min(LOOKS)) {
                Ok(free) => return free.map(|()| Waited::Ended),
                Err(_) if left <= LOOKS => return Ok(Waited::TooLong),
                Err(_) => {}
            }
        }
    }
}
