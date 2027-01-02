//! `co change merge`: a reviewed change goes into the main branch of a repository that stands on this computer.

use std::{
    collections::BTreeSet,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    At,
    ChangeId,
    ChangeName,
    ChangeOpened,
    Changed,
    Command,
    CommandRunner as _,
    Env,
    GateName,
    GitDir,
    Group,
    Home,
    MANAGER,
    NamesChange as _,
    PrState,
    Refusal,
    Repo,
    Ruling,
    Sha,
    ShortSha as _,
    System,
    company::{
        OWNER,
        Place,
        REPOSITORY,
    },
    daemon::Route,
};
use co_store::{
    called::called,
    task::{
        ByThread,
        Cast,
        Listing,
        NoCarry,
        Task,
        Tasks as _,
        Turn,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use super::Files;
use crate::{
    answers::PointsWait,
    change::Checkout,
    company::{
        Company,
        CompanyError,
    },
    step::Seen,
    tested::{
        TestRuns,
        Tested,
        Untested,
    },
};

/// How long the move of a main branch may take, which lays the files of its checkout.
const MOVE: Duration = Duration::from_secs(120);

/// The refs under which the checkout of a project holds each commit that was opened as a change, by the commit itself. Who
/// reads an old change finds its commits by them, so none is removed.
const OPENED: &str = "refs/co/changes/";

impl Checkout {
    /// Fetches `commit` from the checkout at `from`, a clone or a work tree of this one, and holds it. No branch moves here,
    /// and a second time changes nothing.
    pub fn hold_opened(&self, from: &Path, commit: &Sha) -> Result<(), Refusal> {
        let args = [
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--",
            &from.to_string_lossy(),
            &format!("{commit}:{OPENED}{commit}"),
        ];
        Cleared::git(self.path(), &args).map(drop).map_err(|why| {
            Refusal::new(format!(
                "the project's checkout {} does not get {}: {why}",
                self.path().display(),
                commit.short_sha()
            ))
        })
    }
}

/// `change.merge`: the daemon merges a change that nobody else merges.
pub struct LocalMergeRoute;

impl Route for LocalMergeRoute {
    const NAME: &'static str = "change.merge";
    type Ask = ChangeId;
    type Answer = LocalMerge;
}

/// A change that is in the main branch of its repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMerge {
    /// The change.
    pub change: ChangeId,
    /// Its repository.
    pub repo: Repo,
    /// The main branch it is in.
    pub main: String,
    /// The commit that its reviewers approved, and that the main branch holds.
    pub head: Sha,
    /// The numbers of the test runs that its files ask for; none where they ask for none.
    pub runs: Vec<u64>,
    /// Why they ask for none, or which tests of the project nobody asked for.
    #[serde(default)]
    pub unasked: Option<String>,
    /// What the check of the company's settings found, where it found something that stops no merge.
    pub settings: Option<String>,
    /// Its branch, where that has commits which no reviewer read and which stay out.
    pub ahead: Option<String>,
    /// Its checkout, where that has an `origin`: this merge pushes nothing there.
    #[serde(default)]
    pub unpushed: Option<PathBuf>,
}

/// What a merge asks beside the store and git.
pub trait AsksBeforeMerge {
    /// What the check of the company's settings finds once `change` of the company's own repository is in at `head`.
    fn settings(&self, change: &ChangeName, head: &Sha) -> Result<Files, Refusal>;
}

/// The repositories that `co` merges in, and what it asks there.
pub struct Local<'a> {
    /// The repositories.
    pub places: &'a [Place],
    /// The home that their checkouts are below.
    pub home: &'a Home,
    /// The test runs there.
    pub runs: &'a dyn TestRuns,
    /// What it asks.
    pub asks: &'a dyn AsksBeforeMerge,
}

/// A change that may go into its main branch now: every check is behind it.
#[derive(Debug)]
pub struct Cleared {
    task: String,
    clone: Checkout,
    /// The full name of the main branch.
    main_ref: String,
    /// The commit it names.
    main: String,
    /// Whether that holds the change.
    held: bool,
    /// Every path that the change changes.
    files: Vec<String>,
    merge: LocalMerge,
}

/// Where a change stands beside the main branch of its repository.
struct Stand {
    /// The commit that the main branch names.
    main: String,
    /// Whether that holds the change.
    held: bool,
    /// Every path that it changes.
    files: Vec<String>,
}

impl Stand {
    /// `opened` beside `main_ref` in `clone`. Refused where the main branch lacks the commit that its reviewers read it
    /// from, since what comes before that was shown to none of them.
    fn of(
        clone: &Checkout,
        opened: &ChangeOpened,
        main_ref: &str,
    ) -> Result<Stand, Refusal> {
        let (base, head) = (opened.base.as_str(), opened.head.as_str());
        let main = clone.resolve(main_ref)?;
        clone.resolve(head)?;
        if !clone.ancestor(base, &main)? {
            return Err(Refusal::new(format!(
                "{} is not merged: its reviewers read it from {} on, which the main branch does not hold. Open it again: \
                 co change open.",
                opened.change,
                opened.base.short_sha()
            )));
        }
        Ok(Stand {
            held: clone.ancestor(head, &main)?,
            files: clone.files(base, head)?,
            main,
        })
    }
}

impl Company<'_> {
    /// Whose merge `opened` of `task`, one of `listing`, is where it changes `files`: the company's once the owner said yes to its
    /// head.
    pub fn whose_here(
        &self,
        (task, listing): (&Task, &Listing),
        opened: &ChangeOpened,
        files: &[String],
    ) -> Result<Ruling, CompanyError> {
        let said = task
            .turns(&mut NoCarry)
            .said(
                &ChangeName::from(opened.change),
                Some(&opened.head),
                listing.iter(),
            )
            .map_err(Refusal::of)?;
        if said.is_by_the_owner() {
            return Ok(Ruling::Company);
        }
        let changed: Vec<Changed<'_>> =
            files.iter().map(|path| Changed::at(path)).collect();
        let table = &self.config.approvals.merge;
        let holds = |role: &str, check: &str| said.holds(role, check);
        Ok(said.over(table.ruling(&opened.repo, &changed, holds)))
    }

    /// `change`, once nothing keeps it from the main branch of its repository. Refused for a session that is no owner of the
    /// merge gate, while the owner's stop or hold covers it, for a repository of no row of `local`, before every review that
    /// its files and tags ask for approved the commit it stands at, for a file that the merge table leaves to the owner who
    /// did not say yes to that commit,
    /// without a passed run of each test that the table asks for, for a fault of the company's settings, for a
    /// place that a lint refuses, before the lints looked at that commit, while the owner did not agree to what its rows
    /// do otherwise than he said, and where the main branch moved on.
    pub fn clears(
        &self,
        local: &Local<'_>,
        change: ChangeId,
    ) -> Result<Cleared, CompanyError> {
        let name = &ChangeName::from(change);
        let stays = |why: String| Refusal::new(format!("{name} is not merged: {why}"));
        let listing = self.store.as_ref().tasks()?;
        let subject = name.subject();
        let Some(task) = listing.task_of(&subject) else {
            return Err(Refusal::new(format!("no task holds a change {name}.")).into());
        };
        let approvals = &self.config.approvals;
        if let Some(settled) = task.settled.get(name) {
            return Err(Refusal::new(format!("{name} is {}.", settled.body.state)).into());
        }
        let role = self.merger(&listing, task, name)?;
        if let Some(link) = task.link_of(&subject) {
            return Err(stays(format!(
                "{link} shows it, and that merges: co pr merge {link} --at <head>."
            ))
            .into());
        }
        let Some(opened) = task.unshown(&subject) else {
            return Err(Refusal::new(format!("no task holds a change {name}.")).into());
        };
        if let Some(PointsWait { why, .. }) = self.differences_at(name)?.waits() {
            return Err(stays(why).into());
        }
        let place = local.places.iter().find(|place| place.repo == opened.repo);
        let Some(place) = place else {
            return Err(stays(format!(
                "co merges in the repositories of this computer alone, and {} is none. `co init --project <folder>`, in the \
                 company's folder, takes in a project that stands here.",
                opened.repo
            ))
            .into());
        };
        let clone = Checkout::at(place.folder(local.home));
        let main_ref = place.main_ref();
        let stand = Stand::of(&clone, opened, &main_ref)?;
        let main = &place.main;
        if !stand.held {
            let follows = clone.ancestor(&stand.main, opened.head.as_str());
            if !follows.map_err(Refusal::from)? {
                return Err(stays(format!(
                    "{main} moved on. In its branch, `git merge {main}`, then open it again for its reviewers: co change open."
                ))
                .into());
            }
            // A file that the main branch changed since, and the change changes back, is in no difference from there.
            if stand.main != opened.base.as_str() {
                return Err(stays(format!(
                    "its reviewers read it from {}, and {main} stands at {} now. Open it again for them: co change open.",
                    opened.base.short_sha(),
                    stand.main.parse::<Sha>().map_err(Refusal::of)?.short_sha()
                ))
                .into());
            }
        }
        let paths: Vec<&str> = stand.files.iter().map(String::as_str).collect();
        let table = &approvals.merge;
        let untested = Untested {
            repo: &place.repo,
            base: opened.base.as_str(),
            head: &opened.head,
            paths: &paths,
            clone: &clone,
            task: Some(&task.id),
            fork: false,
        };
        let (runs, unasked) = match untested.stands(table, local.runs)? {
            Tested::Passed { runs, left } => (runs, left),
            Tested::Owed(why) => return Err(stays(why).into()),
            Tested::NotAsked(why) => (Vec::new(), Some(why)),
        };
        let own = REPOSITORY.eq_ignore_ascii_case(place.repo.as_str());
        let settings = match own.then(|| local.asks.settings(name, &opened.head)) {
            Some(found) => match found? {
                Files::Clean(_) | Files::Elsewhere => None,
                Files::Pass(told) => Some(told),
                Files::Faulty(why) => return Err(stays(why).into()),
                Files::Conflicts(why) => return Err(Refusal::new(why).into()),
            },
            None => None,
        };
        if let Some(stop) = self.stop_of_lints(name, &opened.head)? {
            return Err(Refusal::new(stop.why).into());
        }
        if let Some(why) = self.unreviewed(task, opened, &stand.files, role)? {
            let unread = match stand.held {
                true => format!(" {} holds it already, unread.", place.main),
                false => String::new(),
            };
            return Err(stays(format!("{why}{unread}")).into());
        }
        match self.whose_here((task, &listing), opened, &stand.files)? {
            Ruling::Owner(why) => {
                let yes = self.asks_a_yes(name, &opened.head)?;
                return Err(stays(format!(
                    "{OWNER} decides on it (build/approvals.toml): {why}.{yes}"
                ))
                .into());
            }
            Ruling::Manager(judged) if role != MANAGER => {
                return Err(stays(format!(
                    "a {} merges it (build/approvals.toml): {judged}",
                    called(MANAGER)
                ))
                .into());
            }
            Ruling::Company | Ruling::Manager(_) => {}
        }
        let tip = clone.resolve(&format!("refs/heads/{}", opened.branch)).ok();
        // A branch of the same name may be another's: a clone's own is not here.
        let ahead = match tip.filter(|tip| tip != opened.head.as_str()) {
            Some(tip) => clone
                .ancestor(opened.head.as_str(), &tip)
                .map_err(Refusal::from)?,
            None => false,
        };
        Ok(Cleared {
            task: task.id.clone(),
            main_ref,
            main: stand.main,
            held: stand.held,
            files: stand.files,
            clone,
            merge: LocalMerge {
                change,
                repo: place.repo.clone(),
                main: place.main.clone(),
                head: opened.head.clone(),
                runs,
                unasked,
                settings,
                ahead: ahead.then(|| opened.branch.clone()),
                unpushed: GitDir::of(&place.folder(local.home))
                    .filter(|git| git.origin_at().is_some())
                    .map(|git| git.checkout().to_owned()),
            },
        })
    }

    /// What the reviews of `opened`, which changes `paths`, still owe at its head, in words: whose turn it is, or a group
    /// that the gate asks for whatever the record of the change says it needs. A manager's own is given with the merge that
    /// it asks for, in the position `role`.
    fn unreviewed(
        &self,
        task: &Task,
        opened: &ChangeOpened,
        paths: &[String],
        role: &str,
    ) -> Result<Option<String>, CompanyError> {
        let (name, head) = (&ChangeName::from(opened.change), &opened.head);
        let at = head.short_sha();
        let yes = self.asks_a_yes(name, head)?;
        let needs = |groups: &[Group]| {
            format!(
                "it needs the approve of {} at {at}.{yes}",
                Turn::positions(groups)
            )
        };
        let mut nothing = NoCarry;
        let mut turns = task.turns(&mut nothing).by(&ByThread);
        let turn = turns.turn(name).map_err(Refusal::of)?;
        // The turn is at `head`: no pull request shows the change, so it stands where its author opened it last.
        match turn {
            Some(turn) if !turn.missing.is_empty() => {
                return Ok(Some(needs(&turn.missing)));
            }
            Some(turn) => {
                let now = At::from(self.store.as_ref().now());
                if let Some(mover) = turn.mover(now) {
                    return Ok(Some(format!("at {at} it waits for {}.", mover.step())));
                }
            }
            None => {
                return Ok(Some(match task.settled.get(name) {
                    Some(settled) => format!("it is {} already.", settled.body.state),
                    None => format!("nobody has read it at {at}."),
                }));
            }
        }
        let tags: Vec<Group> = task.tagged_groups(name).into_iter().cloned().collect();
        let mut asked = self
            .config
            .required(&opened.repo, paths, GateName::Merge, &tags);
        asked.retain(|group| role != MANAGER || *group != [MANAGER]);
        let reviews = turns.reviews(name, Some(head)).map_err(Refusal::of)?;
        let missing = Cast(reviews.into_values().collect()).unmet(&asked, &[]);
        Ok((!missing.is_empty()).then(|| needs(&missing)))
    }

    /// Records that `cleared` is in its main branch, with the steps of its task that this decides.
    pub fn merged_here(&self, cleared: &Cleared) -> Result<(), CompanyError> {
        let task = self.store.as_ref().load(&cleared.task)?;
        let end = (cleared.merge.change.into(), PrState::Merged);
        self.advance(&cleared.task, &Seen::named(&task, end))?;
        Ok(())
    }
}

/// What a project's git settings say of its files.
struct OwnSettings {
    /// Its `core.autocrlf`.
    line_ends: String,
    /// The filters that it names, each a program.
    filters: BTreeSet<String>,
}

impl OwnSettings {
    /// Those of the checkout at `folder`, or why git does not tell them.
    fn of(folder: &Path) -> Result<OwnSettings, String> {
        let list = Command::git(["config", "--list", "--null"], MOVE);
        let told = Cleared::said(list, folder, Cleared::env())?;
        let mut own = OwnSettings {
            line_ends: "false".to_owned(),
            filters: BTreeSet::new(),
        };
        for setting in told.split_terminator('\0') {
            // A key without a value is a yes.
            let (key, value) = setting.split_once('\n').unwrap_or((setting, "true"));
            if key == "core.autocrlf" {
                own.line_ends = value.to_owned();
            }
            let filter = key
                .strip_prefix("filter.")
                .and_then(|key| key.rsplit_once('.'));
            if let Some((name, _)) = filter {
                own.filters.insert(name.to_owned());
            }
        }
        Ok(own)
    }

    /// The environment for a git that starts none of the filters: it looks at each file with a new time, also at one that
    /// the change leaves alone.
    fn unfiltered(&self) -> Env {
        let off = [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ];
        let settings = self.filters.iter().flat_map(|name| {
            off.map(|(key, value)| (format!("filter.{name}.{key}"), value))
        });
        let mut env = Cleared::env();
        let mut count = 0;
        for (key, value) in settings {
            env.0
                .insert(format!("GIT_CONFIG_KEY_{count}").into(), key.into());
            env.0
                .insert(format!("GIT_CONFIG_VALUE_{count}").into(), value.into());
            count += 1;
        }
        env.0
            .insert("GIT_CONFIG_COUNT".into(), count.to_string().into());
        env
    }
}

impl Cleared {
    /// Moves the main branch to the commit that was reviewed, with the files of the checkout that stands on it, their line
    /// ends as the project sets them; nothing where it holds that commit. git refuses it over a file that somebody changed
    /// there and did not commit, and co one that a filter such as Git LFS makes, since it starts no program of a project.
    pub fn moves(&self) -> Result<(), Refusal> {
        if self.held {
            return Ok(());
        }
        let head = self.merge.head.as_str();
        let refused = |why: String| {
            Refusal::new(format!("{} is not merged: {why}", self.merge.change))
        };
        let list = Cleared::git(
            self.clone.path(),
            &["worktree", "list", "--porcelain", "-z"],
        )
        .map_err(refused)?;
        let Some(folder) = self.stands_on_main(&list) else {
            let reason = format!("co change merge {}", self.merge.change);
            let args = [
                "update-ref",
                "-m",
                &reason,
                &self.main_ref,
                head,
                &self.main,
            ];
            Cleared::git(self.clone.path(), &args).map_err(refused)?;
            return self.arrived();
        };
        if let Some((path, filter)) = self.filtered(&folder).map_err(refused)? {
            return Err(refused(format!(
                "{path} goes through the filter `{filter}`, a program that co does not start. In {}, `git merge --ff-only {head}`, \
                 then `co change merge {}` again records it.",
                folder.display(),
                self.merge.change
            )));
        }
        let own = OwnSettings::of(&folder).map_err(refused)?;
        let args = [
            "merge",
            "--quiet",
            "--ff-only",
            "--no-squash",
            "--no-autostash",
            "--no-verify-signatures",
            head,
        ];
        let merge = Command::laying_git(head, &own.line_ends, &args, MOVE);
        Cleared::said(merge, &folder, own.unfiltered()).map_err(|why| {
            refused(format!(
                "git does not bring it into {}, which stands on {}: {why}",
                folder.display(),
                self.merge.main
            ))
        })?;
        self.arrived()
    }

    /// Refuses where the main branch does not hold the commit after the move: git may end well and leave it, as in a folder
    /// that stands on another branch by then.
    fn arrived(&self) -> Result<(), Refusal> {
        let main = self.clone.resolve(&self.main_ref)?;
        match self.clone.ancestor(self.merge.head.as_str(), &main)? {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{} is not merged: git ended well, and {} does not hold it.",
                self.merge.change, self.merge.main
            ))),
        }
    }

    /// The folder of `list`, git's worktrees, that stands on the main branch.
    fn stands_on_main(&self, list: &str) -> Option<PathBuf> {
        let branch = format!("branch {}", self.main_ref);
        let mut folder = None;
        for line in list.split('\0') {
            if let Some(path) = line.strip_prefix("worktree ") {
                folder = Some(path);
            } else if line == branch {
                return folder.map(PathBuf::from);
            }
        }
        None
    }

    /// A file of the change that a filter makes, and the filter's name, as the attributes of the reviewed commit have it.
    fn filtered(&self, folder: &Path) -> Result<Option<(String, String)>, String> {
        let source = format!("--source={}", self.merge.head);
        let files: String = self.files.iter().map(|path| format!("{path}\0")).collect();
        let asks = Command::steady_git(
            &["check-attr", &source, "-z", "--stdin", "filter"],
            MOVE,
        )
        .input(files);
        let told = Cleared::said(asks, folder, Cleared::env())?;
        let words: Vec<&str> = told.split_terminator('\0').collect();
        // Each file is three words: its path, the attribute and its value.
        let mut files = words.as_chunks::<3>().0.iter();
        let one = files.find(|[_, _, value]| !["unspecified", "unset"].contains(value));
        Ok(one.map(|[path, _, filter]| ((*path).to_owned(), (*filter).to_owned())))
    }

    /// What git prints to `args` in `folder`, or why it failed.
    fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
        Cleared::said(Command::steady_git(args, MOVE), folder, Cleared::env())
    }

    /// The environment of each git here: a commit is laid as it is, whatever `git replace` names in its place.
    fn env() -> Env {
        let mut env = Env::current().real().for_repo();
        env.0.insert("GIT_NO_REPLACE_OBJECTS".into(), "1".into());
        env
    }

    /// What `command` prints in `folder` with `env`, or why it failed.
    fn said(command: Command<'_>, folder: &Path, env: Env) -> Result<String, String> {
        let command = command.cwd(folder).env(env);
        let done = System::default().run(&command).map_err(|e| e.to_string())?;
        if !done.succeeded() {
            return Err(done.said());
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// What became of the change.
    pub fn told(self) -> LocalMerge {
        self.merge
    }
}
