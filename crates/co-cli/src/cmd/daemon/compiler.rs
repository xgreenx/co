//! Makes an index of who calls whom on this machine: by this program itself, started at a low priority in a session of its
//! own, that has cargo compile the code in a sandbox. It goes on where the daemon ends, and the next one takes what came
//! of it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        File,
        OpenOptions,
    },
    io,
    os::unix::{
        fs::{
            OpenOptionsExt as _,
            symlink,
        },
        process::ExitStatusExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Child,
        Command as Process,
        ExitStatus,
        Stdio,
    },
    sync::Mutex,
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use super::lacking::Lacking;
use crate::cmd::{
    compiles::{
        Given,
        Machine,
    },
    hook::shelltoml::ShellToml,
    toolchain::{
        OwnToolchain,
        OwnToolchains,
    },
};
use co_callers::{
    CLIPPY,
    Compiler,
    Index,
    LeftIn,
    Limits,
    MAKER,
    ReadBy,
    STOP,
};
use co_core::{
    Build,
    Command,
    CommandRunner as _,
    Env,
    Exited,
    Home,
    IfThere as _,
    Refusal,
    Replace as _,
    Repo,
    Sha,
    StartsAlone as _,
    System,
    Whole as _,
};
use co_github::{
    Hooks,
    Work,
};
use co_ledger::Projects;
use co_run::{
    Lanes,
    PastBuilds as _,
    Runs,
};
use co_sys::{
    Behind,
    Bytes,
    FreeSpace as _,
    NewSession as _,
    Size,
};
use co_watch::{
    callersindex::{
        Compiles,
        Left,
        Ours,
        Pace,
        Place,
        Unmade,
    },
    openchanges::Here,
    pushed::BranchFolder,
};
use flate2::read::GzDecoder;
use jiff::SignedDuration;

pub mod beside;

use beside::{
    Asked,
    Beside,
};

/// The clippy of ours that a program carries. Two builds of one source differ in their bytes and say the same, so what it is
/// built from names it.
#[derive(Clone, Copy, Debug)]
pub struct Carried {
    /// It, packed by gzip; empty where the program's build was given none.
    pub packed: &'static [u8],
    /// The [`co_facts::CODE`] that it is built from: its own source, the packages that its lock file pins, the version of its
    /// compiler and the form of what it writes.
    pub code: &'static str,
    /// The system that it runs on, as the compiler names it.
    pub target: &'static str,
    /// How cargo built it.
    pub profile: &'static str,
}
/// The variable that names the program for cargo to start in the compiler's place, where `co callers make` is not that itself.
pub const BEFORE: &str = "CO_BEFORE_COMPILER";
/// How much longer than a build may take the daemon waits for it: it ends by itself before.
const SPARE: Duration = Duration::from_secs(5 * 60);
/// This many GB beyond what a run of the queue needs are free where one starts: a build of 24 crates keeps 1.2 GB.
const BEYOND_GB: u64 = 2;
/// What copies a folder with the times of its files, each file's blocks shared with the first until one of them is
/// written.
const COPY: &[&str] = if cfg!(target_os = "macos") {
    &["/bin/cp", "-Rcp"]
} else {
    &["cp", "-Rp", "--reflink=auto"]
};
/// How long that may take.
const COPYING: Duration = Duration::from_secs(5 * 60);
/// The ending of the file beside the folder of a branch that is written as a build begins there without an open request, and
/// goes once that is seen open.
const USED: &str = "used";
/// How long the folder of a branch that had no open request yet stays while nothing is built in it.
const RESTS: Duration = Duration::from_secs(2 * 60 * 60);
/// The folder of the main branch's build, beside those that bear a request's number.
const MAIN: &str = "main";
/// The folder of the builds that commands point at, beside it.
const POINTED: &str = "pointed";
/// The name that each folder of a repository bears while it builds.
const SITE: &str = "building";
/// How the name of a folder ends until it is copied whole.
const HALF: &str = ".half";
/// How the name of a folder begins that is to be deleted once nobody waits for the turn. No build has such a one.
const ASIDE: &str = "gone-";
/// The ending of the file beside the folder of the main branch's builds that stands as long as that may hold what a build
/// there read of a folder of `[reads]`.
const HAD_READS: &str = "had-reads";

/// Compiles in a folder for the main branch of each repository and for each open request, which holds the build for the
/// next commit there. A request's begins as a copy of main's, so that its first build compiles what it changes alone; a
/// stranger's does so for each commit, and nothing of it stays. Each builds at the [`Site`] of its repository.
#[derive(Debug)]
pub struct OwnCompiler {
    /// The folder of those.
    pub folder: PathBuf,
    /// This program.
    pub program: PathBuf,
    /// The clippy that it carries, packed by gzip; empty where it has none, and then the one beside it serves.
    pub clippy: Carried,
    /// Where the compiler lies that it starts; without it the machine's own reads the code.
    pub toolchains: Option<OwnToolchains>,
    /// Whose queue goes first.
    pub home: Home,
    /// The settings, which say what stays free on the disk.
    pub build: Build,
    /// The accounts that the App is installed on: the code there is ours.
    pub hooks: Hooks,
    /// The repositories of this computer, whose code is ours too.
    pub here: Here,
    /// The environment of this program.
    pub env: Env,
    /// The program that was laid beside the clippy, held while either is laid down: two builds go on at a time.
    pub laying: Mutex<Option<PathBuf>>,
    /// How long the daemon waits for one build, where not as long as its limits and [`SPARE`] say.
    pub longest: Option<Duration>,
    /// What the folder of one build may hold: the bound of its sandbox, unless a test says less.
    pub most: Bytes,
    /// The open requests of each repository at the last look; none before the first.
    pub open: Mutex<OpenPlaces>,
}

/// Where the open requests of each repository build; none for one whose requests are not known.
pub type OpenPlaces = BTreeMap<Repo, Option<BTreeSet<Place>>>;

impl Carried {
    /// The one of this program.
    pub const OURS: Carried = Carried {
        packed: include_bytes!(concat!(env!("OUT_DIR"), "/co-clippy.gz")),
        code: co_facts::CODE,
        target: env!("CO_TARGET"),
        profile: env!("CO_PROFILE"),
    };

    /// The clippy for a build by `program`: the one that `CO_CLIPPY` names in `env`, else this one, laid in `folder`, else
    /// the one beside `program`.
    pub fn serves(
        self,
        env: &Env,
        program: &Path,
        folder: &Path,
    ) -> Result<PathBuf, Refusal> {
        if let Some(named) = env.0.get(OsStr::new(CLIPPY)) {
            return Ok(named.into());
        }
        let laid = self.lay(folder)?;
        Ok(laid.unwrap_or_else(|| Compiler::SERVES.clippy_beside(program)))
    }

    /// It in `folder`, where no build may write; none where it is empty. It stays for each later build, and those of other
    /// versions go, but for one that a build still compiles with. One at a time lays it in the same folder. One that stands
    /// there under its name is whole, and stays where this program carries another build of it.
    fn lay(self, folder: &Path) -> Result<Option<PathBuf>, Refusal> {
        if self.packed.is_empty() {
            return Ok(None);
        }
        let named = "co-clippy-";
        let Carried {
            code,
            target,
            profile,
            ..
        } = self;
        let laid = folder.join(format!("{named}{code}-{target}-{profile}"));
        if laid.exists() {
            return Ok(Some(laid));
        }
        let builds = Site::in_use(folder).map_err(folder.refused())?;
        let builds: Vec<Asked> = builds.iter().filter_map(Site::asked).collect();
        for entry in fs::read_dir(folder).map_err(folder.refused())? {
            let entry = entry.map_err(folder.refused())?;
            let clippy = entry.path().with_extension("");
            let serves = builds.iter().any(|asked| asked.clippy == clippy);
            if !serves && entry.file_name().to_string_lossy().starts_with(named) {
                fs::remove_file(entry.path()).map_err(folder.refused())?;
            }
        }
        // Under another name until it is whole.
        let half = laid.with_extension("half");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(&half)
            .map_err(half.refused())?;
        io::copy(&mut GzDecoder::new(self.packed), &mut file).map_err(half.refused())?;
        // A power cut after the new name leaves no part of it there either.
        file.sync_all().map_err(half.refused())?;
        fs::rename(&half, &laid).map_err(laid.refused())?;
        Ok(Some(laid))
    }
}

impl OwnCompiler {
    /// The repositories whose code is ours, as the settings name them now.
    fn ours(&self) -> Result<Ours, Refusal> {
        let projects = Projects::if_there(&self.build).map_err(Refusal::of)?;
        Ok(Ours {
            hooks: self.hooks.clone(),
            here: self.here.clone(),
            projects: projects.unwrap_or_default(),
        })
    }
}

impl Compiles for OwnCompiler {
    fn is_busy(&self) -> bool {
        let seen = Runs::home(&self.home).and_then(|runs| runs.unsettled());
        match seen {
            Ok(seen) => seen
                .iter()
                .any(|run| run.entry.what.lane.is_here() && run.state.open()),
            Err(error) => {
                tracing::warn!(%error, "the queue of runs does not read, so no build waits for it");
                false
            }
        }
    }

    fn index(
        &self,
        repo: &Repo,
        (place, pace): (Place, Pace),
        copy: &Path,
        read: (&Sha, &ReadBy),
    ) -> Result<Index, Unmade> {
        let for_now = |error: Refusal| Unmade::ForNow(error.to_string());
        let site = Site::of(self.folder.join(repo.to_string()));
        let turn = site.wait(place).map_err(for_now)?;
        site.leave().map_err(for_now)?;
        let made = self.index_at((&site, &turn), repo, (place, pace), (copy, read));
        // Another build may wait for the turn, and the look finds none that is free where one follows the other.
        if let Some(open) = self.open_in(repo)
            && let Err(error) = site.let_branches_go_but(&open)
        {
            tracing::warn!(%repo, %error, "what the builds of merged branches left stays");
        }
        drop(turn);
        // Neither the next build nor whoever waits for this index waits for it.
        thread::spawn(move || {
            if let Err(error) = site.delete_aside() {
                tracing::warn!(folder = %site.of_repo.display(), %error, "what was put aside stays");
            }
        });
        made
    }

    fn settings(&self, repos: &BTreeSet<Repo>) -> BTreeMap<Repo, ReadBy> {
        match Machine::of(&self.build) {
            Ok(table) => repos
                .iter()
                .map(|repo| (repo.clone(), table.read_by(repo)))
                .collect(),
            Err(error) => {
                tracing::warn!(%error, "the indexes are read as the settings said last");
                BTreeMap::new()
            }
        }
    }

    fn yields(&self, repo: &Repo) {
        let site = Site::of(self.folder.join(repo.to_string()));
        if let Err(error) = site.yields() {
            tracing::warn!(%repo, %error, "a push waits for the end of a build that goes on");
        }
    }

    fn builds_for_one_before(&self) -> bool {
        let is_of_one_before = |site: &Site| {
            site.asked()
                .is_none_or(|asked| asked.daemon != process::id())
        };
        match Site::in_use(&self.folder) {
            Ok(sites) => sites.iter().any(is_of_one_before),
            Err(error) => {
                tracing::warn!(%error, "whether a build of a daemon before goes on is not known");
                true
            }
        }
    }

    fn let_pointed_go(&self, repo: &Repo) {
        let site = Site::of(self.folder.join(repo.to_string()));
        let place = Place::Pointed {
            left: Left::ByItsStart,
        };
        match site.wait(place) {
            Ok(_turn) => site.of_repo.join(POINTED).let_go(),
            Err(error) => {
                tracing::warn!(%repo, %error, "what the builds of a change left that a command pointed at stays");
            }
        }
    }

    fn stop(&self, repo: &Repo, number: u64) {
        let folder = self.folder.join(repo.to_string()).join(number.to_string());
        if let Err(error) = File::create(folder.with_extension(STOP)) {
            tracing::warn!(%repo, number, %error, "the build of a stranger's head goes on beside one of ours");
        }
    }

    fn keep_only(&self, open: &OpenPlaces) {
        self.open.lock().whole().clone_from(open);
        if let Err(error) = self.let_go_but(open) {
            tracing::warn!(%error, "what the builds of repositories out of work left stays");
        }
    }
}

/// Whose build begins in a folder, by what it may find there.
#[derive(Clone, Copy)]
enum Begins {
    /// Code of others that finds nothing of a build before.
    Empty,
    /// Code of others, which finds nothing that came from a folder of `[reads]`.
    Others,
    /// Ours, which gets no such folder now.
    Ours,
    /// Ours, which gets one.
    Reading,
}

/// Where the folders of one repository build, one at a time: each stands there under one name while it does, since cargo
/// compiles a package again whose source lies at another path. A link beside it, in the place of the file that stops the
/// build there, leads to the one of the folder's own name, and so tells whose it is where a daemon ended meanwhile.
///
/// Whoever builds there holds its [`Site::turn`]: the daemon, and the build that it hands a share to, which so keeps it
/// where the daemon ends.
struct Site {
    of_repo: PathBuf,
    at: PathBuf,
    link: PathBuf,
}

impl Site {
    fn of(of_repo: PathBuf) -> Site {
        let at = of_repo.join(SITE);
        Site {
            link: at.with_extension(STOP),
            at,
            of_repo,
        }
    }

    /// The file that whoever builds there holds locked.
    fn turn(&self) -> Result<File, Refusal> {
        let mut beside = self.of_repo.clone().into_os_string();
        beside.push(".turn");
        let beside = PathBuf::from(beside);
        let owner = beside.parent().unwrap_or(&beside);
        fs::create_dir_all(owner).map_err(owner.refused())?;
        File::create(&beside).map_err(beside.refused())
    }

    /// The same once it is this daemon's, for a build at `place`. One of ours has a build that gives way stop which a daemon
    /// before began: no thread of this one knows of it. What a command points at waits for that of its own folder, which it
    /// may take.
    fn wait(&self, place: Place) -> Result<File, Refusal> {
        let turn = self.turn()?;
        if turn.try_lock().is_ok() {
            return Ok(turn);
        }
        let own = self.whose().map_err(self.link.refused())?;
        let is_same = own.is_some_and(|own| own.ends_with(OwnCompiler::name(place)));
        let begun = self.asked().filter(|asked| asked.daemon != process::id());
        let ours = !matches!(place, Place::Stranger(_) | Place::StrangersBase(_));
        if ours && !is_same && begun.is_some_and(|asked| asked.gives_way) {
            File::create(&self.link).map_err(self.link.refused())?;
        }
        turn.lock().map_err(self.of_repo.refused())?;
        Ok(turn)
    }

    /// Has the build that goes on there stop where it is main's or one that gives way, whichever daemon began it.
    fn yields(&self) -> Result<(), Refusal> {
        if self.free()?.is_some() {
            return Ok(());
        }
        let own = self.whose().map_err(self.link.refused())?;
        let is_main = own.is_some_and(|own| own.ends_with(MAIN));
        if is_main || self.asked().is_some_and(|asked| asked.gives_way) {
            // By the link it stands beside the folder's own name.
            File::create(&self.link).map_err(self.link.refused())?;
        }
        Ok(())
    }

    /// Whether nobody builds there; it stays so as long as what this gives is held.
    fn free(&self) -> Result<Option<File>, Refusal> {
        let turn = self.turn()?;
        Ok(turn.try_lock().is_ok().then_some(turn))
    }

    /// What the folder that stands there was asked for.
    fn asked(&self) -> Option<Asked> {
        let own = self.whose().ok().flatten()?;
        Beside::of(&own).asked()
    }

    /// Each below `folder` where a build goes on, or where that is not known.
    fn in_use(folder: &Path) -> io::Result<Vec<Site>> {
        let mut in_use = Vec::new();
        for owner in Folders::of(folder)? {
            for of_repo in Folders::of(&owner)? {
                let site = Site::of(of_repo);
                if !matches!(site.free(), Ok(Some(_))) {
                    in_use.push(site);
                }
            }
        }
        Ok(in_use)
    }

    /// What `build` makes in `folder` while that stands there.
    fn build<T>(
        &self,
        folder: &Path,
        build: impl FnOnce(&Path) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        self.clear()?;
        let stop = folder.with_extension(STOP);
        let stop = Path::new(stop.file_name().unwrap_or_default());
        symlink(stop, &self.link).map_err(self.link.refused())?;
        fs::rename(folder, &self.at).map_err(folder.refused())?;
        let made = build(&self.at);
        self.leave()?;
        made
    }

    /// Gives the folder that stands there its own name again, once nothing runs in it any more.
    fn leave(&self) -> Result<(), Refusal> {
        if self.at.exists() {
            self.clear()?;
            match self.whose().map_err(self.link.refused())? {
                Some(own) if !own.exists() => fs::rename(&self.at, own),
                _ => fs::remove_dir_all(&self.at),
            }
            .map_err(self.at.refused())?;
        }
        let gone = fs::remove_file(&self.link).if_there();
        gone.map(drop).map_err(self.link.refused())
    }

    /// Ends what still runs of an earlier build there, a stranger's too: its sandbox lets it write to whatever folder comes
    /// next.
    fn clear(&self) -> Result<(), Refusal> {
        let of_repo = self.of_repo.canonicalize();
        let at = of_repo.map_err(self.of_repo.refused())?.join(SITE);
        Ok(LeftIn(&at).end()?)
    }

    /// Has the folder of each branch in `open` rest no more, whoever builds.
    fn rest_no_more(&self, open: &BTreeSet<Place>) {
        for place in open {
            let folder = self.of_repo.join(OwnCompiler::name(*place));
            if folder.is_of_branch() {
                folder.rests_no_more();
            }
        }
    }

    /// Puts the folder of each branch aside that `open` leaves out: at once where its request was open before, else after its
    /// rest. Whoever asks holds the turn, so nothing is built or copied in any of them, and has [`Site::delete_aside`] delete
    /// them after it.
    fn let_branches_go_but(&self, open: &BTreeSet<Place>) -> io::Result<()> {
        let names: BTreeSet<String> =
            open.iter().map(|place| OwnCompiler::name(*place)).collect();
        for folder in Folders::of(&self.of_repo)? {
            let Some(name) = folder.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            let rests = || !name.ends_with(HALF) && folder.is_used_lately();
            if folder.is_of_branch() && !names.contains(name) && !rests() {
                folder.put_aside();
            }
        }
        Ok(())
    }

    /// Deletes each folder that was put aside, one that a daemon left at its end too. It needs no turn.
    fn delete_aside(&self) -> io::Result<()> {
        let folders = Folders::of(&self.of_repo)?.into_iter();
        for folder in folders.filter(|folder| folder.is_aside()) {
            folder.let_go();
        }
        Ok(())
    }

    /// The folder, by its own name, that stands there.
    fn whose(&self) -> io::Result<Option<PathBuf>> {
        let stop = fs::read_link(&self.link).if_there()?;
        Ok(stop.map(|stop| self.of_repo.join(stop).with_extension("")))
    }
}

/// The folder of the builds of a stranger's request. What is known of it stands beside it, where no build may write.
struct StrangerFolder<'f> {
    folder: &'f Path,
    /// Whether the build of the head follows this one, so that a stop which comes at the end of this one is for that.
    head_follows: bool,
}

impl StrangerFolder<'_> {
    /// The file that names the commit whose build was stopped there.
    const STOPPED: &'static str = "stopped";

    /// What `build` makes of `commit` there. It goes on from a build of this very commit that was stopped, and begins with no
    /// folder else; one that was not stopped leaves none.
    fn build(
        &self,
        commit: &Sha,
        build: impl FnOnce() -> Result<Result<Index, Unmade>, Refusal>,
    ) -> Result<Index, Unmade> {
        let for_now =
            |error: io::Error| Unmade::ForNow(self.folder.refused()(error).to_string());
        let (stop, stopped) = (
            self.folder.with_extension(STOP),
            self.folder.with_extension(StrangerFolder::STOPPED),
        );
        if !stop.exists() {
            let last = fs::read_to_string(&stopped).if_there().map_err(for_now)?;
            if last.is_none_or(|last| last != commit.as_str()) {
                self.folder
                    .vacate()
                    .map_err(|error| Unmade::ForNow(error.to_string()))?;
            }
            fs::remove_file(&stopped).if_there().map_err(for_now)?;
            let made =
                build().unwrap_or_else(|error| Err(Unmade::ForNow(error.to_string())));
            if made.is_ok() || !stop.exists() {
                self.leave();
                return made;
            }
            fs::write(&stopped, commit.as_str()).map_err(for_now)?;
        }
        fs::remove_file(&stop).if_there().map_err(for_now)?;
        Err(Unmade::Stopped)
    }

    /// Removes it, with what is known of it but a stop for the head that follows.
    fn leave(&self) {
        let gone = self.folder.vacate().map_err(|error| error.to_string());
        let stop = (!self.head_follows).then_some(STOP);
        let known = stop
            .into_iter()
            .chain([StrangerFolder::STOPPED])
            .map(|ending| {
                let file = self.folder.with_extension(ending);
                fs::remove_file(&file)
                    .if_there()
                    .map_err(|error| error.to_string())
            });
        for error in known.map(|one| one.map(drop)).chain([gone.map(drop)]) {
            if let Err(error) = error {
                let folder = self.folder.display();
                tracing::warn!(%folder, %error, "what the build of a stranger's head left stays until the next one");
            }
        }
    }
}

impl OwnCompiler {
    /// What the folder of `place` is called.
    fn name(place: Place) -> String {
        match place {
            Place::Main => MAIN.to_owned(),
            Place::Request(number)
            | Place::Stranger(number)
            | Place::StrangersBase(number) => number.to_string(),
            Place::Branch(branch) => branch.to_string(),
            Place::Pointed { .. } => POINTED.to_owned(),
        }
    }

    /// Where the open requests of `repo` build, as the last look found them; none where they are not known.
    fn open_in(&self, repo: &Repo) -> Option<BTreeSet<Place>> {
        self.open.lock().whole().get(repo).cloned().flatten()
    }

    /// The index of `commit`, whose files are in `copy`, by a build at `site`, whose `turn` is this one's.
    fn index_at(
        &self,
        (site, turn): (&Site, &File),
        repo: &Repo,
        (place, pace): (Place, Pace),
        (copy, (commit, read_by)): (&Path, (&Sha, &ReadBy)),
    ) -> Result<Index, Unmade> {
        let for_now = |error: Refusal| Unmade::ForNow(error.to_string());
        let theirs = matches!(place, Place::Stranger(_) | Place::StrangersBase(_));
        let main = site.of_repo.join(MAIN);
        let folder = site.of_repo.join(OwnCompiler::name(place));
        let starts = match pace {
            Pace::AtLeisure => Behind::All.words(),
            Pace::Awaited => &[],
        };
        let give_back = |had| {
            self.give_back(&folder, had).unwrap_or_else(|error| {
                tracing::warn!(%repo, %error, "what the build of an index left stays");
                Filled::HasRoom
            })
        };
        let mut lacking = Lacking::default();
        // Read again for each: what stood there at the last build may be another folder now.
        let given = Machine::of(&self.build)
            .and_then(|table| table.given(&self.build, &self.home));
        // Most projects need none of it, so their builds go on.
        let mut given = given.unwrap_or_else(|error| {
            lacking.lacks(error.to_string());
            Given::default()
        });
        for refused in &given.refused {
            lacking.lacks(refused.to_string());
        }
        let ours = self.ours().map_err(for_now)?;
        // A task may name a repository of strangers, and its main branch is theirs too.
        let is_main_ours = ours.holds(repo);
        let is_others =
            matches!(place, Place::Stranger(_) | Place::Pointed { .. }) || !is_main_ours;
        if !given.reads.is_empty() {
            // They may hold what is ours alone, and a stranger's build can carry it into its index.
            let withheld = match is_others {
                true => {
                    Some("a folder of `[reads]`, which the builds of others do not get")
                }
                false if ours.projects.of_repo(repo).next().is_none() => Some(
                    "a folder of `[reads]`, which a repository gets that `projects.toml` names",
                ),
                false => None,
            };
            if let Some(withheld) = withheld {
                given.reads.clear();
                lacking.withheld(withheld);
            }
        }
        let strangers = theirs.then_some(StrangerFolder {
            folder: &folder,
            head_follows: matches!(place, Place::StrangersBase(_)),
        });
        let laid = self.lays().map_err(for_now)?;
        let features = read_by.features.iter();
        let features = features.map(|feature| format!("--feature={feature}"));
        let asked = Asked {
            commit: commit.clone(),
            others: is_others,
            // What the build of another commit left there may change what is read of this one.
            lists: !is_others
                || matches!(
                    place,
                    Place::Pointed {
                        left: Left::ByOthers | Left::ByItself
                    }
                ),
            gives_way: theirs || matches!(place, Place::Pointed { .. }),
            clippy: laid.clippy,
            maker: MAKER.to_owned(),
            lent: given.words().into_iter().chain(features).collect(),
            daemon: process::id(),
        };
        let beside = Beside::of(&folder);
        let came = beside.take(&asked).unwrap_or_else(|error| {
            tracing::warn!(%repo, %commit, %error, "what came of a build does not read, so it is built again");
            None
        });
        // What stood in the way then may have passed.
        let came = came.filter(|made| !matches!(made, Err(Unmade::ForNow(_))));
        if let Some(made) = came {
            tracing::info!(%repo, ?place, %commit, "took what came of a build that a daemon before began");
            if let Some(strangers) = strangers {
                strangers.leave();
            }
            give_back(0);
            return made.map_err(|why| lacking.told(why));
        }
        let begins = match (is_others, given.reads.is_empty()) {
            // What a build of theirs left in the folder of their main can take a test out of the list.
            (true, _) if asked.lists && !is_main_ours => Begins::Empty,
            (true, _) => Begins::Others,
            (false, true) => Begins::Ours,
            (false, false) => Begins::Reading,
        };
        let build = |at: &Path| {
            let begun = Begun {
                asked: &asked,
                limits: read_by.limits,
                before: &laid.before,
                toolchain: laid.toolchain.as_ref(),
                beside: &beside,
                turn,
            };
            self.make((at, starts), copy, begun)
        };
        if let Some(strangers) = strangers {
            let made = strangers.build(commit, || {
                self.has_room()?;
                self.begin(&folder, &main, begins)?;
                site.build(&folder, build)
            });
            return made.map_err(|why| lacking.told(why));
        }
        // What the last build left may be what the disk lacks for this one.
        give_back(0);
        if let Place::Pointed {
            left: Left::ByOthers,
        } = place
        {
            // Another change may have left something of its own there.
            folder.vacate().map_err(for_now)?;
        }
        let stop = folder.with_extension(STOP);
        if folder.is_of_branch() {
            let open = self.open_in(repo).unwrap_or_default();
            if !open.contains(&place) {
                let mark = folder.with_extension(USED);
                mark.replace_with(b"")
                    .map_err(|error| for_now(mark.refused()(error)))?;
            }
            // Whoever wrote it meant the build that ended before this one.
            fs::remove_file(&stop)
                .if_there()
                .map_err(|error| for_now(stop.refused()(error)))?;
        }
        // What came of one build, and whether it lacked room for what was there before.
        let once = |begin: &dyn Fn() -> Result<(), Refusal>| {
            let begun = self
                .has_room()
                .and_then(|()| begin())
                .and_then(|()| folder.held().map_err(folder.refused()));
            let (made, had) = match begun {
                Ok(had) => (site.build(&folder, build), had),
                Err(error) => (Err(error), 0),
            };
            let made = made.unwrap_or_else(|error| Err(for_now(error)));
            let lacked_room = match give_back(had) {
                Filled::HasRoom => false,
                Filled::NextPasses => matches!(made, Err(Unmade::ForNow(_))),
                // An index that it gave all the same may lack a part.
                Filled::Passed => true,
            };
            (made, lacked_room && had > 0)
        };
        let (mut made, was_full) = once(&|| self.begin(&folder, &main, begins));
        if was_full && !stop.exists() {
            tracing::info!(%repo, ?place, %commit, "the folder of a build was full, so it is built once more from an empty one");
            // Main's may be as full.
            (made, _) = once(&|| match folder == main {
                true => self.begin(&folder, &main, begins),
                false => fs::create_dir(&folder).map_err(folder.refused()),
            });
        }
        let is_stopped = fs::remove_file(&stop).is_ok();
        match made {
            Err(_) if is_stopped => Err(Unmade::Stopped),
            made => made.map_err(|why| lacking.told(why)),
        }
    }

    /// Removes the folder of each repository that `open` leaves out, and in the others each that it leaves out, but for those
    /// that it names with none. Those of branches go as [`Site::let_branches_go_but`] says, where nobody builds; else the end of
    /// the build has them go. One that does not go keeps none of the others.
    fn let_go_but(&self, open: &OpenPlaces) -> io::Result<()> {
        for (name, of_repo) in self.left()? {
            let mut open = open.iter();
            let open = open.find(|(repo, _)| repo.to_string() == name);
            let site = Site::of(of_repo);
            let free = site.free().and_then(|turn| {
                if turn.is_some() {
                    site.leave()?;
                }
                Ok(turn)
            });
            let Some((_, places)) = open else {
                // Where a build goes on, the look after its end takes it along.
                if matches!(&free, Ok(Some(_))) {
                    site.of_repo.let_go();
                    drop(free);
                }
                continue;
            };
            if let Err(error) = &free {
                tracing::warn!(%name, %error, "a folder does not leave the place where it was built");
            }
            let Some(places) = places else { continue };
            site.rest_no_more(places);
            let is_free = matches!(&free, Ok(Some(_)));
            if is_free {
                site.let_branches_go_but(places)?;
            }
            let mut names: BTreeSet<String> = places
                .iter()
                .map(|place| OwnCompiler::name(*place))
                .collect();
            // A build goes on there, whose end gives the folder its own name.
            names.extend([MAIN, SITE].map(str::to_owned));
            let folders = Folders::of(&site.of_repo)?;
            let others = folders
                .iter()
                .filter(|folder| !folder.is_of_branch() && !folder.is_aside());
            for folder in others {
                let place = folder.file_name().and_then(OsStr::to_str);
                // One is copied under another name while its build holds the turn.
                let copied = place.filter(|_| !is_free);
                let copied = copied.and_then(|place| place.strip_suffix(HALF));
                let stays =
                    place.is_some_and(|place| names.contains(copied.unwrap_or(place)));
                if !stays {
                    folder.let_go();
                }
            }
            drop(free);
            site.delete_aside()?;
        }
        Ok(())
    }

    /// That a build may begin.
    fn has_room(&self) -> Result<(), Refusal> {
        let folder = &self.folder;
        fs::create_dir_all(folder).map_err(folder.refused())?;
        let (free, least) = (
            folder.free_space().map_err(folder.refused())? / Bytes::GB,
            self.least()?,
        );
        if free < least {
            return Err(Refusal::new(format!(
                "{free} GB are free on the disk, and no build starts with fewer than {least}"
            )));
        }
        Ok(())
    }

    /// Makes `folder` where no build was yet: a copy of `main`, where there is one and it may hold nothing that `build` is not
    /// to read.
    fn begin(&self, folder: &Path, main: &Path, build: Begins) -> Result<(), Refusal> {
        let of_repo = folder.parent().unwrap_or(folder);
        fs::create_dir_all(of_repo).map_err(of_repo.refused())?;
        let had = main.with_extension(HAD_READS);
        if folder == main {
            if matches!(build, Begins::Others)
                && had.try_exists().map_err(had.refused())?
            {
                main.vacate()?;
            }
            if !main.exists() {
                fs::remove_file(&had).if_there().map_err(had.refused())?;
                fs::create_dir(main).map_err(main.refused())?;
            }
            if matches!(build, Begins::Reading) {
                File::create(&had).map_err(had.refused())?;
            }
            return Ok(());
        }
        if folder.exists() {
            return Ok(());
        }
        let is_closed = match build {
            Begins::Empty => true,
            Begins::Others => had.try_exists().map_err(had.refused())?,
            Begins::Ours | Begins::Reading => false,
        };
        if is_closed || !main.exists() {
            return fs::create_dir(folder).map_err(folder.refused());
        }
        // Under another name until it is whole.
        let mut half = folder.as_os_str().to_owned();
        half.push(HALF);
        let half = PathBuf::from(half);
        fs::remove_dir_all(&half)
            .if_there()
            .map_err(half.refused())?;
        let words = COPY.iter().map(|word| (*word).to_owned());
        let paths = [main, half.as_path()].map(|path| path.display().to_string());
        let copy = Command::new(words.chain(paths), COPYING);
        System::default().run(&copy)?.checked()?;
        fs::rename(&half, folder).map_err(folder.refused())
    }

    /// What came of the build that `begun` tells, made in `folder` by this program, which the words `starts` start; refused
    /// where it ended without a word of it. The program goes on where this one ends: it leads a session of its own, holds
    /// the turn and writes to files alone.
    fn make(
        &self,
        (folder, starts): (&Path, &[&str]),
        copy: &Path,
        begun: Begun<'_>,
    ) -> Result<Result<Index, Unmade>, Refusal> {
        let failed = |error: io::Error| folder.refused()(error);
        let Begun {
            asked,
            limits,
            before,
            toolchain,
            beside,
            turn,
        } = begun;
        let (commit, began) = (&asked.commit, Instant::now());
        let log = beside.begins(asked)?;
        let words = starts.iter().map(OsStr::new).chain([
            self.program.as_os_str(),
            OsStr::new("callers"),
            OsStr::new("make"),
            folder.as_os_str(),
        ]);
        let mut words = words.chain([OsStr::new(commit.as_str())]);
        let first = words.next().unwrap_or(self.program.as_os_str());
        let mut env = self.env(toolchain);
        env.0.insert(CLIPPY.into(), asked.clippy.clone().into());
        env.0.insert(BEFORE.into(), before.into());
        let mut child = Process::new(first)
            .args(words)
            .arg(beside.came())
            .args(asked.others.then_some("--others"))
            .args(&asked.lent)
            .arg(format!(
                "--part={:#}",
                SignedDuration::try_from(limits.part).unwrap_or(SignedDuration::MAX)
            ))
            .arg(format!("--facts-mb={}", limits.facts_mb))
            .args(
                toolchain
                    .iter()
                    .flat_map(|own| [OsStr::new("--toolchain"), own.root().as_os_str()]),
            )
            .current_dir(copy)
            .env_clear()
            .envs(env.0)
            .stdin(Stdio::from(turn.try_clone().map_err(failed)?))
            .stdout(Stdio::from(log.try_clone().map_err(failed)?))
            .stderr(Stdio::from(log))
            .new_session()
            .start_alone()
            .map_err(self.program.refused())?;
        let usual = || limits.whole().saturating_add(SPARE);
        let longest = self.longest.unwrap_or_else(usual);
        let ended = child.ends_within(longest).map_err(failed)?;
        let said = beside.log();
        for line in said.lines() {
            tracing::info!(copy = %copy.display(), %commit, line, "a build of an index says");
        }
        if let Some(made) = beside.take(asked)? {
            let left = folder.held().map_err(failed)?;
            tracing::info!(copy = %copy.display(), %commit, took = ?began.elapsed(), left_mb = left / 1_000_000, "an index of callers was built");
            return Ok(made);
        }
        beside.let_go().map_err(failed)?;
        let why = match ended.map(|ended| ended.signal()) {
            None => "the code takes longer to read than a build may".to_owned(),
            Some(Some(signal)) => format!("signal {signal} ended the build"),
            Some(None) => "the build ended without a word".to_owned(),
        };
        if asked.others {
            // Another try may end this program the same way.
            return Ok(Err(Unmade::ByCommit(why)));
        }
        Err(Refusal::new(why))
    }

    /// What a build compiles with, laid down where this program carries the clippy.
    fn lays(&self) -> Result<Laid, Refusal> {
        let folder = &self.folder;
        fs::create_dir_all(folder).map_err(folder.refused())?;
        let mut laid = self.laying.lock().whole();
        let clippy = self.clippy.serves(&self.env, &self.program, folder)?;
        let before = match clippy.parent() == Some(folder) {
            true => self.lay_before(&clippy, &mut laid)?,
            // Another clippy may come to stand at the same path.
            false => self.program.clone(),
        };
        let own = self.toolchains.as_ref();
        let toolchain = own.map(|own| own.laid(&System::default()));
        Ok(Laid {
            clippy,
            before,
            toolchain: toolchain.transpose().map_err(Refusal::of)?,
        })
    }

    /// This program beside `clippy`, whose path tells it from each other clippy. Cargo compiles each crate of a workspace again
    /// where the program before the compiler has another path: so another version of this one compiles nothing again that
    /// the same clippy read, and another clippy reads all of it anew. `laid` is the one that it laid there before.
    fn lay_before(
        &self,
        clippy: &Path,
        laid: &mut Option<PathBuf>,
    ) -> Result<PathBuf, Refusal> {
        let at = clippy.with_extension("co");
        let own = self
            .program
            .canonicalize()
            .map_err(self.program.refused())?;
        if laid.as_ref() == Some(&own) && at.exists() {
            return Ok(at);
        }
        // A build that goes on may start it at any moment, so it is whole at each.
        let half = at.with_extension("half");
        fs::remove_file(&half).if_there().map_err(half.refused())?;
        // No second name of one file: macOS may tell the sandbox either, and it lets a program start by its path.
        fs::copy(&own, &half).map_err(half.refused())?;
        fs::rename(&half, &at).map_err(at.refused())?;
        *laid = Some(own);
        Ok(at)
    }

    /// This program's own with the cargo of `toolchain` on PATH, else the real one, which launchd leaves out. What the code
    /// starts gets one of the fence's own.
    fn env(&self, toolchain: Option<&OwnToolchain>) -> Env {
        let env = self.env.clone().without_builds();
        let folders = ShellToml::folders(&self.build);
        let mut env = match toolchain {
            Some(own) => own.env(env, &folders),
            None => env.with_programs(&folders),
        };
        env.0
            .insert("RUST_LOG".into(), "warn,co_callers=info".into());
        env
    }

    /// The GB that have to be free: what the setting keeps for the queue, and room for the build itself.
    pub fn least(&self) -> Result<u64, Refusal> {
        let lanes = Lanes::if_there(&self.build)?;
        Ok(lanes
            .and_then(|lanes| lanes.programs_need_gb())
            .unwrap_or_default()
            .saturating_add(BEYOND_GB))
    }

    /// The folder of each repository that was built, with its name.
    fn left(&self) -> io::Result<Vec<(String, PathBuf)>> {
        let mut left = Vec::new();
        for owner in Folders::of(&self.folder)? {
            for folder in Folders::of(&owner)? {
                let name = folder.strip_prefix(&self.folder).unwrap_or(&folder);
                left.push((name.display().to_string(), folder));
            }
        }
        Ok(left)
    }

    /// Removes what the build in `folder` left where the queue's runs need the room as much as they lack, and where the next
    /// build there would have too little: one more that adds as much would pass [`OwnCompiler::most`]. The folder held `had`
    /// bytes when the build began. One that began with none tells nothing of the next, which adds far less. Answers how
    /// far the folder was filled.
    fn give_back(&self, folder: &Path, had: u64) -> Result<Filled, Refusal> {
        if !self.folder.exists() {
            return Ok(Filled::HasRoom);
        }
        let failed = |error: io::Error| folder.refused()(error);
        let least = self.least()?;
        self.give_until(
            folder,
            || Ok(self.folder.free_space()? / Bytes::GB >= least),
        )
        .map_err(failed)?;
        let left = folder.held().map_err(failed)?;
        let added = match had {
            0 => 0,
            had => left.saturating_sub(had),
        };
        let filled = match self.most.0 {
            most if left > most => Filled::Passed,
            most if left.saturating_add(added) >= most => Filled::NextPasses,
            _ => return Ok(Filled::HasRoom),
        };
        fs::remove_dir_all(folder).if_there().map_err(failed)?;
        Ok(filled)
    }

    /// Removes one folder after the other until there is `enough` room: those of requests before those of main branches, from
    /// which the next request begins, and of each kind the one longest unused first. The one that builds `next` goes last, and
    /// one that builds now stays.
    pub fn give_until(
        &self,
        next: &Path,
        mut enough: impl FnMut() -> io::Result<bool>,
    ) -> io::Result<()> {
        if enough()? {
            return Ok(());
        }
        let mut folders = Vec::new();
        for (_, of_repo) in self.left()? {
            for folder in Folders::of(&of_repo)? {
                if folder.file_name() == Some(SITE.as_ref()) {
                    continue;
                }
                // One that was put aside may be deleted by now.
                let Some(there) = fs::metadata(&folder).if_there()? else {
                    continue;
                };
                // Each build begins with a new folder in it.
                let used = there.modified()?;
                let is_main = folder.file_name() == Some(MAIN.as_ref());
                folders.push((folder == next, is_main, used, folder));
            }
        }
        folders.sort();
        for (.., folder) in folders {
            tracing::warn!(folder = %folder.display(), "the disk lacks room, so what a build left goes");
            folder.let_go();
            if enough()? {
                break;
            }
        }
        Ok(())
    }
}

/// What a build compiles with.
struct Laid {
    clippy: PathBuf,
    /// The program that cargo starts in the compiler's place, which hands over to the clippy.
    before: PathBuf,
    /// The compiler that cargo is of; none where the machine's own serves.
    toolchain: Option<OwnToolchain>,
}

/// A build that begins.
struct Begun<'b> {
    asked: &'b Asked,
    limits: Limits,
    before: &'b Path,
    toolchain: Option<&'b OwnToolchain>,
    beside: &'b Beside,
    /// The turn at its repository, of which it gets a share.
    turn: &'b File,
}

/// A program that this one started and waits for.
trait Ends {
    /// How it ended, once it did; none for one that went on for `longest`, which is ended then.
    fn ends_within(&mut self, longest: Duration) -> io::Result<Option<ExitStatus>>;
}

impl Ends for Child {
    fn ends_within(&mut self, longest: Duration) -> io::Result<Option<ExitStatus>> {
        let is_late = Exited::watch(self).within(longest).is_err();
        if is_late {
            self.kill()?;
        }
        // Nobody waited for it yet, so its pid is still its own.
        Work::ended(self.id());
        let ended = self.wait()?;
        Ok((!is_late).then_some(ended))
    }
}

/// A path at which something may fail.
trait Refused {
    /// The refusal that names it.
    fn refused(&self) -> impl FnOnce(io::Error) -> Refusal;
}

impl Refused for Path {
    fn refused(&self) -> impl FnOnce(io::Error) -> Refusal {
        let path = self.display().to_string();
        move |error| Refusal::new(format!("{path}: {error}"))
    }
}

/// The folder of a build.
trait Vacates {
    /// Removes it once no build goes on in it: one that a daemon started before its end may.
    fn vacate(&self) -> Result<(), Refusal>;

    /// Removes it with what is known of it, or says in the log that it stays.
    fn let_go(&self);

    /// The same, but for its files, which stay beside it under a name that begins with [`ASIDE`].
    fn put_aside(&self);

    /// Has `takes` take it away, then removes what is known of it; or says in the log that it stays.
    fn goes_by(&self, takes: impl FnOnce(&Path) -> io::Result<()>);

    /// Whether it was put aside.
    fn is_aside(&self) -> bool;

    /// Has it go at the first look that finds no open request of its branch: it rests only for a request that is still to come.
    fn rests_no_more(&self);

    /// Whether the commits of a branch are built in it.
    fn is_of_branch(&self) -> bool;

    /// When the last build of the branch began there; none where none did since its request was seen open.
    fn used(&self) -> io::Result<Option<SystemTime>>;

    /// Whether that is not longer ago than such a folder [`RESTS`], as far as it is known.
    fn is_used_lately(&self) -> bool;

    /// The bytes in it; none where it is empty or not there.
    fn held(&self) -> io::Result<u64>;
}

impl Vacates for Path {
    fn vacate(&self) -> Result<(), Refusal> {
        if !self.exists() {
            return Ok(());
        }
        fs::remove_dir_all(self).map_err(self.refused())
    }

    fn let_go(&self) {
        self.goes_by(|folder| fs::remove_dir_all(folder));
    }

    fn put_aside(&self) {
        self.goes_by(|folder| {
            let mut aside = OsString::from(ASIDE);
            aside.push(folder.file_name().unwrap_or_default());
            fs::rename(folder, folder.with_file_name(aside))
        });
    }

    fn is_aside(&self) -> bool {
        let name = self.file_name().and_then(OsStr::to_str);
        name.is_some_and(|name| name.starts_with(ASIDE))
    }

    fn goes_by(&self, takes: impl FnOnce(&Path) -> io::Result<()>) {
        let gone = takes(self).if_there().and_then(|_| {
            for mark in [StrangerFolder::STOPPED, USED] {
                fs::remove_file(self.with_extension(mark)).if_there()?;
            }
            Beside::of(self).let_go()
        });
        if let Err(error) = gone {
            tracing::warn!(folder = %self.display(), %error, "what the builds of work that ended left stays");
        }
    }

    fn rests_no_more(&self) {
        let mark = self.with_extension(USED);
        if let Err(error) = fs::remove_file(&mark).if_there() {
            tracing::warn!(mark = %mark.display(), %error, "the folder of a branch rests after its request");
        }
    }

    fn is_of_branch(&self) -> bool {
        let name = self.file_name().and_then(OsStr::to_str);
        name.is_some_and(|name| name.starts_with(BranchFolder::BEGINS))
    }

    fn used(&self) -> io::Result<Option<SystemTime>> {
        let mark = fs::metadata(self.with_extension(USED)).if_there()?;
        mark.map(|mark| mark.modified()).transpose()
    }

    fn is_used_lately(&self) -> bool {
        match self.used() {
            Ok(used) => used.is_some_and(|used| {
                // A time ahead of the clock is no old one.
                used.elapsed().is_ok_and(|ago| ago < RESTS) || used.elapsed().is_err()
            }),
            Err(_) => true,
        }
    }

    fn held(&self) -> io::Result<u64> {
        let entries = fs::read_dir(self).if_there()?.into_iter().flatten();
        let paths = entries.map(|entry| Ok(entry?.path()));
        Size::of(&paths.collect::<io::Result<Vec<_>>>()?)
    }
}

/// How far a build filled its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filled {
    /// Another build that adds as much fits in.
    HasRoom,
    /// Another one would pass the bound.
    NextPasses,
    /// It passed the bound itself, so the fence ended a step of it.
    Passed,
}

/// The folders in a folder; none where that is not there.
struct Folders;

impl Folders {
    fn of(folder: &Path) -> io::Result<Vec<PathBuf>> {
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(Vec::new());
        };
        let entries = entries.collect::<io::Result<Vec<_>>>()?;
        let paths = entries.into_iter().map(|entry| entry.path());
        Ok(paths.filter(|path| path.is_dir()).collect())
    }
}
