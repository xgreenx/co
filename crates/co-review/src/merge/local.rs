//! `co change merge`: a reviewed change goes into the main branch of a repository that stands on this computer.

use std::{
    collections::BTreeSet,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::{
    Files as TextFiles,
    OwnTests,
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
    Group,
    Home,
    MANAGER,
    MergeTable,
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
use co_store::task::{
    Cast,
    NoCarry,
    Task,
    Tasks as _,
    Turn,
    Who,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::Files;
use crate::{
    change::Checkout,
    company::{
        Company,
        CompanyError,
    },
    step::Seen,
};

/// How long the move of a main branch may take, which lays the files of its checkout.
const MOVE: Duration = Duration::from_secs(120);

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
    /// What the check of the company's settings found, where it found something that stops no merge.
    pub settings: Option<String>,
    /// What the lints did not read of it for a fault of the tool.
    pub unread: Option<String>,
    /// Its branch, where that has commits which no reviewer read and which stay out.
    pub ahead: Option<String>,
}

/// The newest run of a test that came to an end of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndedRun {
    /// Its number.
    pub id: u64,
    /// Whether it passed.
    pub passed: bool,
}

/// What a merge asks beside the store and git.
pub trait AsksBeforeMerge {
    /// The newest run of the command `words` in `folder`, over exactly the files of `tree`, among those that passed or
    /// failed. A command for every test is also run by another that runs them all, and by none that keeps to some.
    /// None on these files is older than `since`.
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<EndedRun>, Refusal>;

    /// The arguments of `co run add` that make such a run of the whole command `words`.
    fn whole_run(&self, words: &str) -> String;

    /// What the check of the company's settings finds once `change` of the company's own repository is in at `head`.
    fn settings(&self, change: &ChangeName, head: &Sha) -> Result<Files, Refusal>;

    /// What the lints find in the change of the files `paths` in `clone`, from the first of `sides` to the second.
    fn lints(
        &self,
        clone: &Path,
        sides: (&Sha, &Sha),
        paths: &[&str],
    ) -> Result<Files, Refusal>;
}

/// The repositories that `co` merges in, and what it asks there.
pub struct Local<'a> {
    /// The repositories.
    pub places: &'a [Place],
    /// The home that their checkouts are below.
    pub home: &'a Home,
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
    /// The row of approvals.toml by which `repo` names the command of its tests, in words.
    fn row_of_tests(repo: &Repo) -> String {
        format!(
            "`[[gate.merge.tested]]` with `repo = \"{repo}\"`, `globs = [\"**\"]` and that command as `run`"
        )
    }

    /// How `repo` goes by another command than the one that `co` found, in words.
    fn by_another(repo: &Repo) -> String {
        format!(
            "Where the project needs another command, build/approvals.toml of the company takes a row {}.",
            Company::row_of_tests(repo)
        )
    }

    /// The test runs that a change of `paths` to `head` asks for in `place`, whose checkout is `clone`: those of the rows of
    /// `table` that name the repository, else every test of the project. Refused for a project whose tests nobody named and
    /// `co` does not know; the company's own files are tried by the check of its settings.
    fn asked_runs(
        place: &Place,
        table: &MergeTable,
        paths: &[&str],
        head: &Sha,
        clone: &Checkout,
    ) -> Result<Vec<OwnTests>, Refusal> {
        let repo = &place.repo;
        if !table.asks_every_test(repo) {
            let named = table.unnamed_runs(repo, paths, "").into_iter();
            return Ok(named
                .map(|command| OwnTests {
                    folder: String::new(),
                    command,
                })
                .collect());
        }
        let files = TextFiles {
            clone: clone.path(),
            commit: head,
            runner: &System::default(),
        };
        let own = OwnTests::of(&files).map_err(|why| {
            Refusal::new(format!("{why}. {}", Company::by_another(repo)))
        })?;
        if own.is_empty() && !REPOSITORY.eq_ignore_ascii_case(repo.as_str()) {
            return Err(Refusal::new(format!(
                "co knows no command that runs the tests of {repo}, so build/approvals.toml of the company needs a row {}.",
                Company::row_of_tests(repo)
            )));
        }
        Ok(own)
    }

    /// `change`, once nothing keeps it from the main branch of its repository. Refused for a session that is no owner of the
    /// merge gate, while the owner's stop or hold covers it, for a repository of no row of `local`, before every review that
    /// its files and tags ask for approved the commit it stands at, for a file that the merge table leaves to the owner,
    /// without a passed run of each test that the table asks for, for a fault of the company's settings, for a
    /// place that a lint refuses, and where the main branch moved on.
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
        if let Some(why) = self.unreviewed(task, opened, &stand.files, role)? {
            let unread = match stand.held {
                true => format!(" {} holds it already, unread.", place.main),
                false => String::new(),
            };
            return Err(stays(format!("{why}{unread}")).into());
        }
        let said = task
            .turns(&mut NoCarry)
            .said(name, Some(&opened.head), listing.iter())
            .map_err(Refusal::of)?;
        let changed: Vec<Changed<'_>> = paths
            .iter()
            .map(|path| Changed {
                path,
                previous: None,
                lines: None,
            })
            .collect();
        let table = &approvals.merge;
        let ruling =
            table.ruling(&place.repo, &changed, |role, check| said.holds(role, check));
        if let Ruling::Owner(why) = said.over(ruling) {
            return Err(stays(format!(
                "{OWNER} decides on it (build/approvals.toml): {why}."
            ))
            .into());
        }
        let tree = clone.tree(opened.head.as_str()).map_err(Refusal::from)?;
        // The files hold those of the commit that the change began at.
        let since = clone
            .committed(opened.base.as_str())
            .map_err(Refusal::from)?;
        let by_another = match table.asks_every_test(&place.repo) {
            true => format!(" {}", Company::by_another(&place.repo)),
            false => String::new(),
        };
        let mut runs = Vec::new();
        for OwnTests { folder, command } in
            Company::asked_runs(place, table, &paths, &opened.head, &clone)
                .map_err(|why| stays(why.to_string()))?
        {
            let words = &command;
            let at = match folder.is_empty() {
                true => "at the top".to_owned(),
                false => format!("in `{}`", folder.trim_end_matches('/')),
            };
            let again = format!(
                "`co run add --task {} {}` {at} of a checkout of {} runs it.{by_another}",
                task.id,
                local.asks.whole_run(words),
                opened.head.short_sha()
            );
            match local
                .asks
                .last_run(&tree, Path::new(&folder), words, since)?
            {
                Some(EndedRun { id, passed: true }) => runs.push(id),
                Some(EndedRun { id, passed: false }) => {
                    return Err(stays(format!(
                        "run {id} of `{words}` failed on its files. {again}"
                    ))
                    .into());
                }
                None => {
                    return Err(stays(format!(
                        "its files ask for a run of `{words}`, and none ended on them. {again}"
                    ))
                    .into());
                }
            }
        }
        let own = REPOSITORY.eq_ignore_ascii_case(place.repo.as_str());
        let told = |found: Files| match found {
            Files::Clean(_) | Files::Elsewhere => Ok(None),
            Files::Pass(told) => Ok(Some(told)),
            Files::Faulty(why) => Err(stays(why)),
        };
        let settings = match own.then(|| local.asks.settings(name, &opened.head)) {
            Some(found) => told(found?)?,
            None => None,
        };
        let sides = (&opened.base, &opened.head);
        let unread = told(local.asks.lints(&place.folder(local.home), sides, &paths)?)?;
        let tip = clone.resolve(&format!("refs/heads/{}", opened.branch)).ok();
        let ahead = tip.filter(|tip| tip != opened.head.as_str());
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
                settings,
                unread,
                ahead: ahead.map(|_| opened.branch.clone()),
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
        let needs = |groups: &[Group]| {
            format!(
                "it needs the approve of {} at {at}.",
                Turn::positions(groups)
            )
        };
        let mut nothing = NoCarry;
        let mut turns = task.turns(&mut nothing);
        let turn = turns.turn(name).map_err(Refusal::of)?;
        // The turn is at `head`: no pull request shows the change, so it stands where its author opened it last.
        match turn {
            Some(turn) if !turn.missing.is_empty() => {
                return Ok(Some(needs(&turn.missing)));
            }
            Some(turn) if turn.who != Who::Merge => {
                return Ok(Some(format!("it waits for its {} at {at}.", turn.who)));
            }
            None => return Ok(Some(format!("nobody has read it at {at}."))),
            Some(_) => {}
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
