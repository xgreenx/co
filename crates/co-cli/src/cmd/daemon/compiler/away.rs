//! Has another machine read the commits of our repositories, by the same `co callers make` as this one, and takes no more of
//! its answer than [`Question::read`] lets pass.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::Instant,
};

use co_callers::{
    Answered,
    Files,
    Index,
    MAKER,
    MOST_PACKED,
    NOT_KNOWN,
    NotRead,
    Question,
    ReadBy,
    Shelf,
    WithCode,
};
use co_command::names::Names;
use co_core::{
    Refusal,
    Repo,
    Sha,
    System,
    Whole as _,
    attached::Sum,
    company::PROGRAM_REPOSITORY,
};
use co_github::Mirrors;
use co_lints::Lint;
use co_run::{
    Away,
    Calls,
    Held,
    Install,
    Lanes,
    Leaves,
    Reads,
    Runners,
    Stays,
    Wanted,
};
use co_watch::callersindex::{
    Compiles,
    Place,
    ToRead,
    Unmade,
};
use jiff::SignedDuration;

use super::{
    OpenPlaces,
    OwnCompiler,
};
use crate::cmd::{
    compiles::Machine,
    daemon::lacking::Lacking,
    run::names::NameSearch,
};

/// The system of the machine that `[leaves]` names, as the compiler names it.
pub const TARGET: &str = "x86_64-unknown-linux-gnu";

/// Has the machine that `[leaves]` names read each commit of ours, but for the repositories that `here` keeps. What it does not
/// read stays unread until the next try: this machine takes none of that over. It builds what others wrote, and what no other
/// machine may have.
pub struct AwayCompiler {
    /// Builds the rest.
    pub own: OwnCompiler,
    /// The commit that this program is built from, by which the other machine builds its own; none for a build that has none,
    /// and then this machine reads all.
    pub co: Option<Sha>,
    /// Where the files of that commit come from.
    pub source: Mirrors,
    /// How the machine is called that a folder describes, for the program of a commit: [`Calls::of`].
    pub calls: fn(&Path, &Sha) -> Result<Calls, Stays>,
    /// Where strangers read the repositories.
    pub github: String,
    /// The folder that keeps which commits the search passed.
    pub searched: PathBuf,
    /// The folder below which the daemon keeps the indexes.
    pub state: PathBuf,
    /// Held while the other machine builds the `co` of this version, so that whoever waits for it asks once it stands.
    pub building: Mutex<()>,
    /// The commits that are read now: whoever wants one of them too waits, and finds its answer.
    pub under_way: Mutex<UnderWay>,
}

/// Each commit that is read now, with what is held as long.
pub type UnderWay = BTreeMap<(Repo, Sha), Arc<Mutex<()>>>;

impl AwayCompiler {
    /// Whether the other machine reads the commits of `repo`.
    fn goes(&self, repo: &Repo) -> Result<bool, Refusal> {
        let lanes = Lanes::if_there(&self.own.build)?;
        // Of a repository that stands on this computer alone GitHub tells nobody whether strangers read it.
        Ok(self.co.is_some()
            && lanes.is_some_and(|lanes| lanes.reads(repo).is_some())
            && self.own.here.place(repo).is_none()
            && self.own.ours()?.holds(repo))
    }

    /// The names of the lints whose finds an index may hold.
    fn lints() -> BTreeSet<&'static str> {
        let all = Lint::ALL.iter().map(|lint| lint.name);
        all.chain([NOT_KNOWN]).collect()
    }

    /// The index of the commit `read` of `repo`, compiled for `target` by the other machine. One at a time asks for a commit:
    /// the next one finds the answer there.
    fn read_there(
        &self,
        (repo, place): (&Repo, Place),
        files: &Files<'_>,
        read: ToRead<'_>,
        target: &str,
    ) -> Result<Index, Unmade> {
        let of = (repo.clone(), read.commit.clone());
        let turn =
            Arc::clone(self.under_way.lock().whole().entry(of.clone()).or_default());
        let held = turn.lock().whole();
        let made = self.asked((repo, place), files, read, target);
        drop(held);
        let mut under_way = self.under_way.lock().whole();
        // This one's and the map's own: nobody waits for it.
        if Arc::strong_count(&turn) == 2 {
            under_way.remove(&of);
        }
        drop(under_way);
        made
    }

    /// The same, asked at once.
    fn asked(
        &self,
        (repo, place): (&Repo, Place),
        files: &Files<'_>,
        read: ToRead<'_>,
        target: &str,
    ) -> Result<Index, Unmade> {
        let tree = files.root();
        let question = Question {
            repo: repo.clone(),
            commit: read.commit.clone(),
            tree: tree.map_err(|error| Unmade::ForNow(error.to_string()))?,
            maker: MAKER.to_owned(),
            features: read.by.features.clone(),
            functions: read.by.functions,
            lent: BTreeSet::new(),
            target: target.to_owned(),
        };
        let lints = AwayCompiler::lints();
        let reads = |packed: &[u8]| question.read(packed, files, &lints);
        let answered = self.answered((repo, place), files.clone, read, &reads);
        match answered? {
            Answered::Index(index) => Ok(index),
            Answered::Never(why) => Err(self.lacking(repo).told(Unmade::ByCommit(why))),
            Answered::NotNow(why) => Err(Unmade::ForNow(why)),
        }
    }

    /// What a build of `repo` there goes without, and gets on this machine.
    fn lacking(&self, repo: &Repo) -> Lacking {
        let mut lacking = Lacking::default();
        let lends = Machine::of(&self.own.build).map(|table| table.lends());
        let ours = self.own.ours();
        match (lends.map_err(Refusal::of), ours) {
            (Ok(false), _) => {}
            (Ok(true), Ok(ours)) => {
                if ours.projects.of_repo(repo).next().is_some() {
                    lacking.withheld(
                        "the folders of `[reads]`, which stand on this machine alone: a repository whose build needs one \
                         belongs in `here` under `[leaves]` of lanes.toml",
                    );
                }
            }
            (Err(error), _) | (_, Err(error)) => lacking.lacks(error.to_string()),
        }
        lacking
    }

    /// What `reads_as` finds in the bytes that came, with the code of the functions. It refuses some that were kept there: the
    /// commit is read anew then, once.
    fn answered(
        &self,
        (repo, place): (&Repo, Place),
        copy: &Path,
        read: ToRead<'_>,
        reads_as: &dyn Fn(&[u8]) -> Result<Answered, NotRead>,
    ) -> Result<Answered, Unmade> {
        let own = &self.own;
        // What the settings lack, they lack for each commit.
        let nowhere =
            || Unmade::Lost("the settings name no machine that reads it now".to_owned());
        let lanes = Lanes::if_there(&own.build)
            .map_err(|error| Unmade::Lost(error.to_string()))?;
        let lanes = lanes.ok_or_else(nowhere)?;
        let (leaves, folder) = lanes.reads(repo).ok_or_else(nowhere)?;
        let co = self.co.as_ref().ok_or_else(nowhere)?;
        let names = Names::of(&own.build, &own.home, own.env.clone());
        let search = NameSearch(names.map_err(|error| Unmade::Lost(error.to_string()))?);
        let git = System::default();
        let runners = Runners::readable(&own.build);
        let folder = own.home.path().join(folder);
        let reads = Reads {
            away: self.away((leaves, &runners), &search, &git),
            program: (self.calls)(&folder, co)?.program,
        };
        let line = OwnCompiler::name(place);
        let words = OwnCompiler::words(read.by);
        let wanted = Wanted {
            of: Held {
                repo,
                git_dir: copy,
                commit: read.commit,
                base: read.base,
            },
            co,
            line: &line,
            words: &words,
        };
        if let Some(packed) = reads.given(&wanted, MOST_PACKED)? {
            let why = match reads_as(&packed) {
                Ok(answered) => match self.with_code(answered, (&reads, &wanted))? {
                    (answered, false) => return Ok(answered),
                    (_, true) => "the code of a crate is not there as it says".to_owned(),
                },
                // The answer may be good.
                Err(why @ NotRead::Git(_)) => return Err(Refusal::of(why).into()),
                Err(why) => why.to_string(),
            };
            tracing::warn!(%repo, commit = %read.commit, %why, "the other machine reads a commit anew: its answer is refused");
            reads.forgets(&wanted)?;
        }
        let mut has_program = true;
        let brings = || self.brings(co).inspect_err(|_| has_program = false);
        let read = reads.read(&wanted, brings);
        read.map_err(|why| match has_program {
            true => why.into(),
            // No commit that is to be read has a part in it.
            false => Unmade::Lost(why.to_string()),
        })?;
        let packed = reads.given(&wanted, MOST_PACKED)?;
        let packed = packed.ok_or_else(|| {
            Refusal::new("the other machine read it, and has no answer of it")
        })?;
        // Another build would leave the same.
        let (answered, _) =
            self.with_code(reads_as(&packed).map_err(Refusal::of)?, (&reads, &wanted))?;
        Ok(answered)
    }

    /// `answered` with the files of its functions' code, of which those alone come over that this machine has not, and whether
    /// one of them was not there as the answer says.
    fn with_code(
        &self,
        answered: Answered,
        (reads, wanted): (&Reads<'_>, &Wanted<'_>),
    ) -> Result<(Answered, bool), Refusal> {
        let Answered::Index(index) = answered else {
            return Ok((answered, false));
        };
        let shelf = Shelf::of(&self.state, wanted.of.repo);
        let mut is_lost = false;
        let asks = |names: &[String], most| {
            let code = reads.code(wanted, names, most).map_err(Unmade::from);
            code.inspect_err(|why| is_lost = matches!(why, Unmade::Lost(_)))
        };
        let WithCode { index, is_astray } = index.bringing(&shelf, asks)?;
        let index = match is_lost {
            true => index.after_loss(),
            false => index,
        };
        Ok((Answered::Index(index), is_astray))
    }

    /// Has the other machine build the program of this version, unless it stands there. No other commit's is built for a caller
    /// that names one.
    pub fn brings(&self, co: &Sha) -> Result<(), Stays> {
        if self.co.as_ref() != Some(co) {
            return Err(Stays::Shut(
                "the daemon is of another version than this program".to_owned(),
            ));
        }
        let own = &self.own;
        let unread = |error: String| Stays::Here(error);
        let nowhere = || Stays::Here("the settings name no other machine".to_owned());
        let lanes = Lanes::if_there(&own.build);
        let lanes = lanes.map_err(|error| unread(error.to_string()))?;
        let lanes = lanes.ok_or_else(nowhere)?;
        let (leaves, folder) =
            lanes.leaving().zip(lanes.machine()).ok_or_else(nowhere)?;
        let calls = (self.calls)(&own.home.path().join(folder), co)?;
        let names = Names::of(&own.build, &own.home, own.env.clone());
        let search = NameSearch(names.map_err(|error| unread(error.to_string()))?);
        let git = System::default();
        let runners = Runners::readable(&own.build);
        let building = self.building.lock().whole();
        let began = Instant::now();
        let (repo, git_dir) = self.program(co)?;
        let install = Install {
            away: self.away((leaves, &runners), &search, &git),
            of: Held {
                repo: &repo,
                git_dir: &git_dir,
                commit: co,
                base: None,
            },
        };
        install.goes(&calls.installs)?;
        drop(building);
        tracing::info!(%co, took = ?began.elapsed(), "the other machine has the program of this version");
        Ok(())
    }

    /// Has it brought there at once, beside all else, where the settings name another machine.
    pub fn begins(self: Arc<Self>) -> io::Result<()> {
        let Some(co) = self.co.clone() else {
            return Ok(());
        };
        if let Ok(lanes) = Lanes::if_there(&self.own.build)
            && lanes.as_ref().and_then(Lanes::machine).is_none()
        {
            return Ok(());
        }
        let brings = move || {
            if let Err(why) = self.brings(&co) {
                tracing::warn!(%why, "the first run brings this version to the other machine");
            }
        };
        let thread = thread::Builder::new().name("co install".to_owned());
        thread.spawn(brings).map(drop)
    }

    /// What may leave for it.
    fn away<'a>(
        &'a self,
        (leaves, runners): (&'a Leaves, &'a Runners),
        search: &'a NameSearch,
        runner: &'a System,
    ) -> Away<'a> {
        Away {
            leaves,
            runners,
            github: &self.github,
            search,
            runner,
            searched: &self.searched,
        }
    }

    /// The repository of this program, and the folder of git's that holds the commit `co` of it.
    fn program(&self, co: &Sha) -> Result<(Repo, PathBuf), Stays> {
        let shut = |why: String| {
            Stays::Shut(format!("the source of this program did not come: {why}"))
        };
        let repo: Repo = PROGRAM_REPOSITORY
            .parse()
            .map_err(|_| shut("its repository has no name".to_owned()))?;
        let copy = self.source.of(&repo);
        copy.hold(&[co]).map_err(|error| shut(error.to_string()))?;
        let git_dir = copy.git_dir().to_owned();
        Ok((repo, git_dir))
    }
}

impl Compiles for AwayCompiler {
    fn is_busy(&self) -> bool {
        self.own.is_busy()
    }

    fn goes_beside(&self, repo: &Repo) -> bool {
        self.goes(repo).unwrap_or_else(|error| {
            tracing::warn!(%repo, %error, "whether another machine reads a repository is not known");
            false
        })
    }

    fn index(
        &self,
        repo: &Repo,
        place: Place,
        copy: &Path,
        read: ToRead<'_>,
    ) -> Result<Index, Unmade> {
        let Some(target) = &read.by.target else {
            return self.own.index(repo, place, copy, read);
        };
        let files = Files {
            clone: copy,
            commit: read.commit,
            runner: &System::default(),
        };
        let for_now = |why: String| Unmade::ForNow(why);
        // The copy has no file of a submodule, and the fence here fetches them.
        if files
            .has_submodule()
            .map_err(|error| for_now(error.to_string()))?
        {
            return self.own.index(repo, place, copy, read);
        }
        self.read_there((repo, place), &files, read, target)
    }

    fn settings(&self, repos: &BTreeSet<Repo>) -> BTreeMap<Repo, ReadBy> {
        let mut settings = self.own.settings(repos);
        settings.retain(|repo, by| match self.goes(repo) {
            Ok(goes) => {
                by.target = goes.then(|| TARGET.to_owned());
                true
            }
            Err(error) => {
                tracing::warn!(%repo, %error, "its indexes are read as the settings said last");
                false
            }
        });
        settings
    }

    fn settings_sum(&self) -> Option<Sum> {
        self.own.settings_sum()
    }

    fn builds_for_one_before(&self) -> bool {
        self.own.builds_for_one_before()
    }

    fn let_pointed_go(&self, repo: &Repo) {
        self.own.let_pointed_go(repo);
    }

    fn keeps_reviewed(&self) -> SignedDuration {
        self.own.keeps_reviewed()
    }

    fn yields(&self, repo: &Repo) {
        self.own.yields(repo);
    }

    fn keep_only(&self, open: &OpenPlaces) {
        self.own.keep_only(open);
    }

    fn keep_runs_of(&self, open: &BTreeMap<Repo, BTreeSet<u64>>) {
        self.own.keep_runs_of(open);
    }
}
