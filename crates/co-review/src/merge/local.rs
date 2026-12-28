//! `co change merge`: a reviewed change goes into the main branch of a repository that stands on this computer.

use std::{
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
    /// The newest run of a command that holds `words`, over exactly the files of `tree`, among those that passed or failed.
    /// None on these files is older than `since`.
    fn last_run(
        &self,
        tree: &str,
        words: &str,
        since: At,
    ) -> Result<Option<EndedRun>, Refusal>;

    /// What the check of the company's settings finds once `change` of the company's own repository is in at `head`.
    fn settings(&self, change: &ChangeName, head: &Sha) -> Result<Files, Refusal>;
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
    merge: LocalMerge,
}

/// Where a change stands beside the main branch of its repository.
struct Stand {
    /// The commit that the main branch names.
    main: String,
    /// Whether that holds the change.
    held: bool,
    /// Every path that it changes, one a line.
    files: String,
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
    /// `change`, once nothing keeps it from the main branch of its repository. Refused for a session that is no owner of the
    /// merge gate, while the owner's stop or hold covers it, for a repository of no row of `local`, before every review that
    /// its files and tags ask for approved the commit it stands at, for a file that the merge table leaves to the owner,
    /// without a passed run of each test that the table asks for, for a fault of the company's settings, and where the main
    /// branch moved on.
    pub fn clears(
        &self,
        local: &Local<'_>,
        change: ChangeId,
    ) -> Result<Cleared, CompanyError> {
        let name = &ChangeName::from(change);
        let stays = |why: String| Refusal::new(format!("{name} is not merged: {why}"));
        let staff = self.staff()?;
        let listing = self.store.as_ref().tasks()?;
        let subject = name.subject();
        let Some(task) = listing.task_of(&subject) else {
            return Err(Refusal::new(format!("no task holds a change {name}.")).into());
        };
        let approvals = &self.config.approvals;
        let owners = approvals.gate(GateName::Merge);
        let owners: Vec<&str> = owners
            .map(|gate| gate.owners.iter().map(String::as_str).collect())
            .unwrap_or_default();
        self.member_in(task, &staff, &owners)?;
        if let Some(settled) = task.settled.get(name) {
            return Err(Refusal::new(format!("{name} is {}.", settled.body.state)).into());
        }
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
        let hold = staff
            .full_hold()
            .or_else(|| staff.hold_of_merge(listing.iter(), name));
        if let Some(hold) = hold {
            return Err(stays(format!("all work is {hold}.")).into());
        }
        let clone = Checkout::at(place.folder(local.home));
        let main_ref = place.main_ref();
        let stand = Stand::of(&clone, opened, &main_ref)?;
        let paths: Vec<&str> = stand.files.lines().collect();
        if let Some(why) = self.unreviewed(task, opened, &paths)? {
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
        let mut runs = Vec::new();
        for words in table.unnamed_runs(&place.repo, &paths, "") {
            let again = format!(
                "`co run add --task {} -- {words}` in a checkout of {} runs it.",
                task.id,
                opened.head.short_sha()
            );
            match local.asks.last_run(&tree, &words, since)? {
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
        let settings = match own.then(|| local.asks.settings(name, &opened.head)) {
            Some(found) => match found? {
                Files::Clean(_) | Files::Elsewhere => None,
                Files::Pass(told) => Some(told),
                Files::Faulty(why) => return Err(stays(why).into()),
            },
            None => None,
        };
        let follows = clone.ancestor(&stand.main, opened.head.as_str());
        if !stand.held && !follows.map_err(Refusal::from)? {
            return Err(stays(format!(
                "{main} moved on. In its branch, `git merge {main}`, then open it again for its reviewers: co change open.",
                main = place.main
            ))
            .into());
        }
        let tip = clone.resolve(&format!("refs/heads/{}", opened.branch)).ok();
        let ahead = tip.filter(|tip| tip != opened.head.as_str());
        Ok(Cleared {
            task: task.id.clone(),
            main_ref,
            main: stand.main,
            held: stand.held,
            clone,
            merge: LocalMerge {
                change,
                repo: place.repo.clone(),
                main: place.main.clone(),
                head: opened.head.clone(),
                runs,
                settings,
                ahead: ahead.map(|_| opened.branch.clone()),
            },
        })
    }

    /// What the reviews of `opened`, which changes `paths`, still owe at its head, in words: whose turn it is, or a group
    /// that the gate asks for whatever the record of the change says it needs.
    fn unreviewed(
        &self,
        task: &Task,
        opened: &ChangeOpened,
        paths: &[&str],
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
        let ready = turn.as_ref().is_some_and(|turn| {
            turn.who == Who::Merge && turn.sha.as_ref() == Some(head)
        });
        match turn {
            Some(turn) if !turn.missing.is_empty() => {
                return Ok(Some(needs(&turn.missing)));
            }
            Some(turn) if !ready => {
                return Ok(Some(format!("it waits for its {} at {at}.", turn.who)));
            }
            None => return Ok(Some(format!("nobody has read it at {at}."))),
            Some(_) => {}
        }
        let files: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        let tags: Vec<Group> = task.tagged_groups(name).into_iter().cloned().collect();
        let mut asked =
            self.config
                .required(&opened.repo, &files, GateName::Merge, &tags);
        asked.retain(|group| *group != [MANAGER]);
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

impl Cleared {
    /// Moves the main branch to the commit that was reviewed, with the files of the checkout that stands on it; nothing where
    /// it holds that commit. git refuses it over a file that somebody changed there and did not commit.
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
            return Cleared::git(self.clone.path(), &args)
                .map(drop)
                .map_err(refused);
        };
        let args = [
            "merge",
            "--quiet",
            "--ff-only",
            "--no-autostash",
            "--no-verify-signatures",
            head,
        ];
        Cleared::git(&folder, &args).map(drop).map_err(|why| {
            refused(format!(
                "git does not bring it into {}, which stands on {}: {why}",
                folder.display(),
                self.merge.main
            ))
        })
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

    /// What git prints to `args` in `folder`, or why it failed.
    fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
        let command = Command::steady_git(args, MOVE)
            .cwd(folder)
            .env(Env::current().real().for_repo());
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
