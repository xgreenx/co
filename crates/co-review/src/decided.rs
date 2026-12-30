//! The owner's decisions where a member meets them: the counts in its brief, the task's page, and the board's count.

use std::{
    collections::BTreeMap,
    fmt,
    slice,
};

use co_core::{
    At,
    ChangeName,
    Changed,
    Critical,
    DecisionId,
    HeldBy,
    PullRequestRef,
    PushRef,
    Refusal,
    Repo,
    Ruling,
    Sha,
    ShortSha as _,
    Subject,
    TaskId,
    Verdict,
    company::OWNER,
};
use co_ledger::{
    Projects,
    decisions::{
        Decision,
        Held,
        Hold,
        Holding,
        Ledger,
        Level,
        Line,
        Moment,
        Over,
        PAGE,
        Reach,
        RowName,
    },
};
use co_store::{
    log::LogRow as _,
    stamp::UtcDay as _,
    store::{
        ReadStore,
        Write,
    },
    task::{
        LinkedRequest,
        Of,
        Task,
        Tasks,
        Uncovered,
        WordAsked,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

/// The owner's recorded yes to a merge that is theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yes {
    /// The decision that records it.
    pub decision: DecisionId,
    /// When it was recorded.
    pub(crate) at: At,
    /// What it settles.
    pub settles: String,
    /// The request whose merge it says yes to.
    pub(crate) pr: PullRequestRef,
    /// Whether its words or what it settles link the request.
    pub(crate) links: bool,
}

impl Yes {
    /// What its merger reads before it counts: a decision that does not link the request may be about something else.
    /// None for one that links it, and for `read`, the decision its merger has read.
    pub(crate) fn to_read(&self, read: Option<DecisionId>) -> Option<String> {
        let seen = self.links || read == Some(self.decision);
        (!seen).then(|| {
            format!(
                "{} does not link {}. It settles: {}",
                self.decision, self.pr, self.settles
            )
        })
    }
}

impl fmt::Display for Yes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "by {OWNER}'s word, {}: {}", self.decision, self.settles)
    }
}

/// The owner's recorded yes to a push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PushYes {
    /// What it settles.
    pub(crate) settles: String,
    /// Whether its words or what it settles name the push or its commit.
    pub(crate) names: bool,
}

/// What the owner's decision that a merge goes by says of it at a commit.
pub(crate) enum Word {
    /// It carries the merge: it links the request, or an architect and a security auditor say that its words cover the
    /// change.
    Covers(Yes),
    /// These have yet to say whether it covers the change.
    Unsaid(Vec<Uncovered>),
    /// One of these says that it does not cover the change.
    Denied(Vec<Uncovered>),
    /// It holds no longer, or for something else.
    Void(Refusal),
}

/// What a decision of the owner is asked to let through.
enum Act<'a> {
    /// The merge of a request, with the task that is about to link it.
    Merge {
        pr: &'a PullRequestRef,
        linking: Option<&'a str>,
    },
    /// A push of a task.
    Push { push: &'a PushRef, task: &'a str },
    /// A change with a finding that is left as it is.
    Leave {
        change: &'a ChangeName,
        repo: Repo,
        task: &'a Task,
    },
}

impl Act<'_> {
    /// The repository it is done in.
    fn repo(&self) -> &Repo {
        match self {
            Act::Merge { pr, .. } => &pr.repo,
            Act::Push { push, .. } => &push.repo,
            Act::Leave { repo, .. } => repo,
        }
    }

    /// That `id` does not let it through, and `why`.
    fn refused(&self, id: DecisionId, why: impl fmt::Display) -> Refusal {
        Refusal::new(match self {
            Act::Merge { pr, .. } => format!("{pr} is not merged by {id}: {why}."),
            Act::Push { push, .. } => format!("{push} is not pushed by {id}: {why}."),
            Act::Leave { change, .. } => {
                format!("{id} leaves no finding on {change} as it is: {why}.")
            }
        })
    }

    /// The decision `id` of `ledger`; refused where nobody recorded it.
    fn recorded<'l>(
        &self,
        ledger: &'l Ledger,
        id: DecisionId,
    ) -> Result<&'l Decision, Refusal> {
        ledger
            .recorded(id)
            .ok_or_else(|| self.refused(id, "nobody recorded it"))
    }
}

/// The owner's decisions as a store holds them.
pub trait Holdings {
    /// How many decisions of its own hold in each open task that has one.
    fn holding_counts(
        &self,
        projects: &Projects,
    ) -> Result<BTreeMap<String, usize>, CompanyError>;

    /// What holds for the whole of `task`.
    fn whole_task(
        &self,
        task: &Task,
        projects: &Projects,
    ) -> Result<WholeTask, CompanyError>;

    /// What holds for `row` of `task` by its name.
    fn of_row(
        &self,
        task: &Task,
        row: &RowName,
        projects: &Projects,
    ) -> Result<WholeTask, CompanyError>;

    /// What holds for `rows` of `task` and for the whole of it, a line each, and the command that prints them with what
    /// holds more widely.
    fn decided_for(
        &self,
        task: &Task,
        rows: &[RowName],
        projects: &Projects,
    ) -> Result<String, CompanyError>;
}

impl Holdings for ReadStore {
    fn holding_counts(
        &self,
        projects: &Projects,
    ) -> Result<BTreeMap<String, usize>, CompanyError> {
        let ledger = Ledger::of(self)?;
        let moment = Moment::at(self, self.now().utc_day());
        let listing = self.tasks()?;
        let mut counts = BTreeMap::new();
        for task in listing.iter().filter(|task| task.open()) {
            let held = ledger.holding(task, projects, &moment).own.len();
            if held > 0 {
                counts.insert(task.id.clone(), held);
            }
        }
        Ok(counts)
    }

    fn whole_task(
        &self,
        task: &Task,
        projects: &Projects,
    ) -> Result<WholeTask, CompanyError> {
        let ledger = Ledger::of(self)?;
        let moment = Moment::at(self, self.now().utc_day())
            .knowing([(task.id.clone(), task.open())]);
        Ok(WholeTask::of(
            task,
            &ledger.holding(task, projects, &moment),
        ))
    }

    fn of_row(
        &self,
        task: &Task,
        row: &RowName,
        projects: &Projects,
    ) -> Result<WholeTask, CompanyError> {
        let ledger = Ledger::of(self)?;
        let moment = Moment::at(self, self.now().utc_day())
            .knowing([(task.id.clone(), task.open())]);
        let holding = ledger.holding(task, projects, &moment);
        let named = holding.for_rows(slice::from_ref(row)).filter(|held| {
            matches!(held.reach.level(), Level::Task { rows, .. } if !rows.is_empty())
        });
        Ok(WholeTask {
            task: task.id.clone(),
            row: Some(row.clone()),
            decided: named
                .map(|held| (held.decision.id, held.decision.settles.clone()))
                .collect(),
        })
    }

    fn decided_for(
        &self,
        task: &Task,
        rows: &[RowName],
        projects: &Projects,
    ) -> Result<String, CompanyError> {
        let ledger = Ledger::of(self)?;
        let moment = Moment::at(self, self.now().utc_day())
            .knowing([(task.id.clone(), task.open())]);
        let holding = ledger.holding(task, projects, &moment);
        let lines = holding
            .for_rows(rows)
            .map(|held| format!("- {}: {}\n", held.decision.id, held.decision.settles));
        let lines: String = lines.collect();
        Ok(format!(
            "**What {OWNER} decided for it** (`co decision list {}` prints these and the wider ones):\n{}",
            task.id,
            match lines.is_empty() {
                true => "- nothing for it alone\n".to_owned(),
                false => lines,
            }
        ))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Prints the page of `task_id`'s decisions as `write` leaves its plan, its log and the ledger, in that write. A
    /// task no decision touches gets none, and a decision log that does not read leaves
    /// the page as it stands: the write
    /// matters more.
    pub fn print_decisions(
        &self,
        write: &mut Write<'_>,
        task_id: &str,
    ) -> Result<(), CompanyError> {
        let ledger: Ledger = match Line::log_text(write)?.parse() {
            Ok(ledger) => ledger,
            Err(error) => {
                tracing::warn!(%task_id, %error, "co-review: the decision log does not read; the task's page stays as it was");
                return Ok(());
            }
        };
        let task = write.load(task_id)?;
        let page = {
            let holding = ledger.holding(
                &task,
                &Projects::of(self.build)?,
                &Moment::at(&*write, write.now().utc_day()),
            );
            if holding == Holding::default() {
                return Ok(());
            }
            holding.page(&task)
        };
        write.replace(task_id, PAGE, |_| Ok::<_, CompanyError>(page), PAGE.name())?;
        Ok(())
    }

    /// What a member of `task` hears of the owner's decisions in its brief: that those for its rows come with its next
    /// turn, and how many hold more widely, with the commands that print them. A log that does not read is said in
    /// their place.
    pub(crate) fn wider_decisions(&self, task: &Task) -> Result<String, CompanyError> {
        let Some(ledger) = self.ledger() else {
            return Ok(format!(
                "{OWNER}'s decisions are not counted here: their log does not read now.\n"
            ));
        };
        let projects = Projects::of(self.build)?;
        let holding = ledger.holding(
            task,
            &projects,
            &Moment::at(self.store.as_ref(), self.store.as_ref().now().utc_day()),
        );
        Ok(Wider(&holding).to_string())
    }

    /// The owner's decisions that hold for `rows` of `task` in `repo`: a line for each that names one of the rows, and one
    /// that counts those of the whole task, of the repository, its projects and the company, with the commands that print
    /// them. None where their log does not read.
    pub(crate) fn decided_in(
        &self,
        task: &Task,
        rows: &[RowName],
        repo: &Repo,
    ) -> Result<Option<String>, CompanyError> {
        let Some(ledger) = self.ledger() else {
            return Ok(None);
        };
        let store = self.store.as_ref();
        let projects = Projects::of(self.build)?;
        let holding =
            ledger.holding(task, &projects, &Moment::at(store, store.now().utc_day()));
        let line = |held: &Held<'_>| {
            format!("- {}: {}\n", held.decision.id, held.decision.settles)
        };
        let (whole, own): (Vec<&Held<'_>>, Vec<&Held<'_>>) =
            holding.for_rows(rows).partition(
                |held| matches!(held.reach.level(), Level::Task { rows, .. } if rows.is_empty()),
            );
        let mut lines: String = own.into_iter().map(line).collect();
        let mut beside = Vec::new();
        if !whole.is_empty() {
            let (count, id) = (whole.len(), &task.id);
            beside.push(format!("{count} for all of {id} (`co decision list {id}`)"));
        }
        let wider = holding.wider_counts().into_iter();
        let here = wider.filter(|(level, _)| match level {
            Level::Repository(of) => of == repo,
            Level::Project(name) => projects.of_repo(repo).any(|of| of == name),
            Level::Company => true,
            Level::Task { .. } => false,
        });
        beside.extend(here.map(|(level, count)| Counted { level, count }.to_string()));
        if !beside.is_empty() {
            lines += &format!("- not only for this: {}\n", beside.join(", "));
        }
        Ok(Some(lines))
    }

    /// What the owner decided for the whole of `task`, as a member that begins one of its subtasks reads it; none, with a
    /// warning, where that does not read: the work goes on.
    pub fn decided_for_all(&self, task: &Task) -> WholeTask {
        let whole = Projects::of(self.build)
            .map_err(CompanyError::from)
            .and_then(|projects| self.store.as_ref().whole_task(task, &projects));
        whole.unwrap_or_else(|error| {
            tracing::warn!(task = task.id, %error, "co-review: what the owner decided for the task was not read");
            WholeTask::default()
        })
    }

    /// What the owner decided for `row` of `task` by its name, as whoever goes on with it reads it; none, with a warning, where
    /// that does not read: the work goes on.
    pub fn decided_for_row(&self, task: &Task, row: &str) -> WholeTask {
        let of_row = || -> Result<WholeTask, CompanyError> {
            let row: RowName = row.parse().map_err(Refusal::of)?;
            let projects = Projects::of(self.build)?;
            self.store.as_ref().of_row(task, &row, &projects)
        };
        of_row().unwrap_or_else(|error| {
            tracing::warn!(task = task.id, row, %error, "co-review: what the owner decided for a row was not read");
            WholeTask::default()
        })
    }

    /// The owner's yes to the merge of `pr` that `id` records. Refused unless it is recorded and holds for `pr`: for a
    /// task that links it, its repository, a project that has it, or the company. One for a single act counts where it
    /// links `pr`: the act is that merge, and no other request merges by it. For a revert it has to link `pr` or the
    /// request `undone`, and its merger reads the latter first.
    pub(crate) fn yes_to(
        &self,
        id: DecisionId,
        pr: &PullRequestRef,
        undone: Option<&PullRequestRef>,
    ) -> Result<Yes, CompanyError> {
        self.yes_linking(id, (pr, None), undone)
    }

    /// The same, where the task `linking` counts as one that links `pr`.
    fn yes_linking(
        &self,
        id: DecisionId,
        (pr, linking): (&PullRequestRef, Option<&str>),
        undone: Option<&PullRequestRef>,
    ) -> Result<Yes, CompanyError> {
        let act = Act::Merge { pr, linking };
        let ledger = Ledger::of(self.store.as_ref())?;
        let decision = act.recorded(&ledger, id)?;
        let links = decision.links(pr);
        let reverts = undone.is_some_and(|undone| decision.links(undone));
        if let Some(undone) = undone.filter(|_| !links && !reverts) {
            let why = format!("it links neither this request nor {undone}");
            return Err(act.refused(id, why).into());
        }
        let used = match links || reverts {
            true => Ok(()),
            false => Err(format!(
                "it is for one act and does not link this request. It settles: {}",
                decision.settles
            )),
        };
        self.lets(&act, &ledger, decision, used)?;
        Ok(Yes {
            decision: id,
            at: decision.at,
            settles: decision.settles.clone(),
            pr: pr.clone(),
            links,
        })
    }

    /// Refused unless the owner's decision `id` holds now and speaks of `change` of `task`, so that a finding on it may stay
    /// as it is: it links the request, for a single act too, or it is for the task or a row of the request. One for a whole
    /// repository, a project or the company says nothing of a finding.
    pub(crate) fn leaves(
        &self,
        task: &Task,
        change: &ChangeName,
        id: DecisionId,
    ) -> Result<(), CompanyError> {
        let repo = task.repo_of(change).ok_or_else(|| {
            Refusal::new(format!("{change} has no repository in {}.", task.id))
        })?;
        let act = Act::Leave { change, repo, task };
        let ledger = Ledger::of(self.store.as_ref())?;
        let decision = act.recorded(&ledger, id)?;
        let links = task.shown_by(change).is_some_and(|pr| decision.links(pr));
        let level = decision.reach.as_ref().map(Reach::level);
        if !links && !matches!(level, Some(Level::Task { .. })) {
            let why = "it links no such request and is not for its task";
            return Err(act.refused(id, why).into());
        }
        let used = match links {
            true => Ok(()),
            false => Err("it is for one act and does not link this request".to_owned()),
        };
        self.lets(&act, &ledger, decision, used)
    }

    /// What `member`, the author of `pr` of `task`, has to say before anybody is called for a merge that is the owner's
    /// whatever the reviewers of its `files` say: the decision that it goes by. None once it is named, and where the merge
    /// hangs on the lines it changes, unless the task asks the owner about each of its merges.
    pub fn decision_to_name(
        &self,
        task: &Task,
        (pr, member): (&PullRequestRef, &str),
        files: &[String],
    ) -> Option<String> {
        let named = task.request(pr).and_then(LinkedRequest::decision);
        if named.is_some()
            || task.outside.contains_key(pr)
            || task.self_reviewer(pr) != Some(member)
        {
            return None;
        }
        let changed: Vec<Changed<'_>> =
            files.iter().map(|path| Changed::at(path)).collect();
        let merge = &self.config.approvals.merge;
        let ruling = match task.owner_asked_for(pr) {
            Some(why) => Ruling::Owner(why),
            None => merge.ruling(&pr.repo, &changed, |_, _| true),
        };
        match ruling {
            Ruling::Company
            | Ruling::Manager(_)
            | Ruling::Owner(
                Critical::Unlisted
                | Critical::Path {
                    why: HeldBy::Lines | HeldBy::Marked,
                    ..
                },
            ) => None,
            Ruling::Owner(why) => Some(format!(
                "{OWNER} merges {pr}: {why}. Name the decision that it goes by, and an architect and a security auditor are \
                 called by themselves: `co pr link {} {pr} --decision P-…`. Where none says it, the merge line puts it onto {OWNER}'s \
                 list once the reviews are in.",
                task.id
            )),
        }
    }

    /// What `role` is asked of the decision that `pr` of `task` names; none where it names none, or nobody is asked.
    pub fn word_asked(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        role: &str,
    ) -> Result<Option<WordAsked>, CompanyError> {
        let named = task.request(pr).and_then(LinkedRequest::decision);
        match named.filter(|_| WordAsked::of(role)) {
            Some(id) => Ok(self.asks_covers(pr, id)?.then_some(WordAsked(id))),
            None => Ok(None),
        }
    }

    /// What `verdict`, given on `pr` of `task`, leaves out of what its role is asked of the decision that `pr` names; none
    /// where it says that the decision covers the change, or that it does not, and where nobody waits for the word: whoever
    /// opened a request from outside merges it, and a change of `files` may be the company's to merge by what the approves at
    /// the verdict's commit say, or by its lines.
    pub fn word_unsaid(
        &mut self,
        task: &Task,
        (pr, files): (&PullRequestRef, &[String]),
        verdict: &Verdict,
    ) -> Result<Option<WordAsked>, CompanyError> {
        let checks = &verdict.checks;
        if task.outside.contains_key(pr) {
            return Ok(None);
        }
        let word = self.word_asked(task, pr, verdict.role.as_str())?;
        let Some(WordAsked(id)) = word.filter(|WordAsked(id)| {
            !Verdict::covers(checks, *id) && !Verdict::denies(checks, *id)
        }) else {
            return Ok(None);
        };
        let said =
            task.turns(self.carry.as_mut())
                .said(pr, verdict.sha.as_ref(), [task])?;
        let changed: Vec<Changed<'_>> =
            files.iter().map(|path| Changed::at(path)).collect();
        // The paths alone do not tell it where it hangs on the lines: the calls read those, and whoever is asked hears it
        // from them.
        Ok(
            match said.at_best(&self.config.approvals.merge, &pr.repo, &changed) {
                Ruling::Company
                | Ruling::Manager(_)
                | Ruling::Owner(Critical::Path {
                    why: HeldBy::Lines | HeldBy::Marked,
                    ..
                }) => None,
                Ruling::Owner(_) => Some(WordAsked(id)),
            },
        )
    }

    /// Refused where `pr` cannot merge by the owner's decision `id` once `task` links it, whoever names it.
    pub fn may_decide(
        &self,
        task: &TaskId,
        pr: &PullRequestRef,
        id: DecisionId,
    ) -> Result<(), CompanyError> {
        self.yes_linking(id, (pr, Some(task.as_str())), None)
            .map(drop)
    }

    /// Whether the merge of `pr` by the owner's decision `id` waits for those who say that its words cover the change:
    /// where it holds for `pr` and does not link it.
    pub fn asks_covers(
        &self,
        pr: &PullRequestRef,
        id: DecisionId,
    ) -> Result<bool, CompanyError> {
        Ok(self.asks_word(pr, id)?.unwrap_or_default())
    }

    /// The same as [`Company::asks_covers`]; none where `id` does not let `pr` merge, whoever says what of it.
    pub fn asks_word(
        &self,
        pr: &PullRequestRef,
        id: DecisionId,
    ) -> Result<Option<bool>, CompanyError> {
        match self.yes_to(id, pr, None) {
            Ok(yes) => Ok(Some(!yes.links)),
            Err(CompanyError::Refused(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Refused unless `decision` of `ledger` holds now and reaches `act`: for a task that links the request or is the
    /// push's own, the repository, a project that has it, or the company. `used` is what one that was used
    /// says to it.
    fn lets(
        &self,
        act: &Act<'_>,
        ledger: &Ledger,
        decision: &Decision,
        used: Result<(), String>,
    ) -> Result<(), CompanyError> {
        let store = self.store.as_ref();
        match ledger.hold(decision, &Moment::at(store, store.now().utc_day())) {
            Hold::Holds => Ok(()),
            Hold::Over(Over::Used) => used,
            Hold::Over(over) => Err(format!("it is over, {over}")),
            Hold::Unsorted => Err("nobody has said for whom it holds".to_owned()),
        }
        .map_err(|why| act.refused(decision.id, why))?;
        let reached = match (decision.reach.as_ref().map(Reach::level), act) {
            (Some(Level::Task { task, .. }), Act::Merge { pr, linking }) => {
                *linking == Some(task.as_str())
                    || store.load(task.as_str())?.prs.contains_key(*pr)
            }
            (Some(Level::Task { task: of, .. }), Act::Push { task, .. }) => {
                of.as_str() == *task
            }
            (
                Some(Level::Task { task, rows }),
                Act::Leave {
                    change, task: of, ..
                },
            ) => {
                let own = of.rows_of(*change, Of::Any);
                task.as_str() == of.id
                    && (rows.is_empty()
                        || rows
                            .iter()
                            .any(|row| own.iter().any(|id| row.to_string() == *id)))
            }
            (Some(Level::Repository(repo)), _) => repo == act.repo(),
            (Some(Level::Project(name)), _) => Projects::of(self.build)?
                .of_repo(act.repo())
                .any(|of| of == name),
            (Some(Level::Company), _) => true,
            (None, _) => false,
        };
        match reached {
            true => Ok(()),
            false => Err(act
                .refused(decision.id, "it holds for something else")
                .into()),
        }
    }

    /// What `on` of `task` lacks before the owner's decision `id`, which does not name it, lets `sha` of it through, as
    /// [`Task::uncovered`] counts it, in words; none where nothing is lacking.
    pub(crate) fn uncovered(
        &self,
        task: &Task,
        on: &Subject,
        (sha, id): (&Sha, DecisionId),
        own: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let lacks = task.uncovered(on, (sha, id), &self.config.roles, own);
        (!lacks.is_empty()).then(|| Self::lacking((sha, id), &lacks))
    }

    /// That `lacks` say of `sha` that the owner's decision `id` covers it, in words.
    pub(crate) fn lacking((sha, id): (&Sha, DecisionId), lacks: &[Uncovered]) -> String {
        let lacks: Vec<String> = lacks.iter().map(Uncovered::to_string).collect();
        format!(
            "each of these approves {} with `--checks {}{id}`: {}",
            sha.short_sha(),
            Verdict::COVERS,
            lacks.join("; ")
        )
    }

    /// What the owner's decision `id` says of the merge of `part` as `on` of `task` merges at `sha`: `on` itself or one it
    /// joins, or a revert of `undone`. Where it does not link the request, an architect and a security auditor, neither its
    /// author, each say at `sha` that its words cover what the change does.
    pub(crate) fn word(
        &self,
        task: &Task,
        (on, sha): (&PullRequestRef, &Sha),
        (id, part): (DecisionId, &PullRequestRef),
        undone: Option<&PullRequestRef>,
    ) -> Result<Word, CompanyError> {
        let yes = match self.yes_to(id, part, undone) {
            Ok(yes) => yes,
            Err(CompanyError::Refused(why)) => return Ok(Word::Void(why)),
            Err(error) => return Err(error),
        };
        // A yes to a revert links the request or the one it takes back: `yes_to` refuses any other.
        if yes.links || undone.is_some() {
            return Ok(Word::Covers(yes));
        }
        let own = |member: &str| task.self_reviewer(on) == Some(member);
        let lacks = task.uncovered(&on.into(), (sha, id), &self.config.roles, own);
        Ok(match lacks.iter().any(Uncovered::is_denied) {
            true => Word::Denied(lacks),
            false if lacks.is_empty() => Word::Covers(yes),
            false => Word::Unsaid(lacks),
        })
    }

    /// The decision that `pr` of `task` names and [`Company::word`] of it at `sha`; none where it names none.
    pub(crate) fn named_word(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<Option<(DecisionId, Word)>, CompanyError> {
        let named = task.request(pr).and_then(LinkedRequest::decision);
        named
            .map(|id| Ok((id, self.word(task, (pr, sha), (id, pr), None)?)))
            .transpose()
    }

    /// Refused unless the owner's decision `id` is recorded, holds now and reaches `push` of `task`: that task, its
    /// repository, a project that has it, or the company. One for a single act counts where it names the push, or `sha`
    /// once it was used.
    pub(crate) fn yes_to_push(
        &self,
        id: DecisionId,
        task: &str,
        push: &PushRef,
        sha: &Sha,
    ) -> Result<PushYes, CompanyError> {
        let act = Act::Push { push, task };
        let ledger = Ledger::of(self.store.as_ref())?;
        let decision = act.recorded(&ledger, id)?;
        let (commit, subject) = (sha.to_string(), push.to_string());
        let texts = [&decision.words, &decision.settles];
        // A push is named whole: `fix` is not named by `fix-2`.
        let whole = |text: &str| {
            text.match_indices(&subject).any(|(at, _)| {
                let after = text[at + subject.len()..].chars().next();
                !after.is_some_and(|next| next.is_alphanumeric() || "-_./".contains(next))
            })
        };
        let names_commit = texts.iter().any(|text| text.contains(&commit));
        let names = names_commit || texts.iter().any(|text| whole(text));
        // Once used, it lets through the commit it names alone, never the next one on its branch.
        let used = match names_commit {
            true => Ok(()),
            false => Err(format!("it was used, and does not name {sha}")),
        };
        self.lets(&act, &ledger, decision, used)?;
        Ok(PushYes {
            settles: decision.settles.clone(),
            names,
        })
    }

    /// The decisions as the store holds them now, and none, with a warning, when their log does not read.
    fn ledger(&self) -> Option<Ledger> {
        Ledger::of(self.store.as_ref())
            .inspect_err(|error| tracing::warn!(%error, "co-review: the decision log does not read"))
            .ok()
    }
}

/// What the owner decided for the whole of a task, which holds for each of its subtasks, or for one of them by its name:
/// whoever takes that one reads both.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WholeTask {
    task: String,
    /// The subtask; none for the whole task.
    row: Option<RowName>,
    /// Each decision's id with what it settles, the oldest first.
    decided: Vec<(DecisionId, String)>,
}

impl WholeTask {
    /// How many decisions a text that gives somebody work lists; more are counted, with the command that prints them.
    const LISTED: usize = 8;

    fn of(task: &Task, holding: &Holding<'_>) -> WholeTask {
        let whole = holding.for_rows(&[]).map(|held| held.decision);
        WholeTask {
            task: task.id.clone(),
            row: None,
            decided: whole
                .map(|decision| (decision.id, decision.settles.clone()))
                .collect(),
        }
    }

    /// Every one of them, for the task's page; empty where there is none.
    pub fn page(&self) -> String {
        match self.decided.is_empty() {
            true => String::new(),
            false => format!("decisions for all of it\n{}", self.lines()),
        }
    }

    fn lines(&self) -> String {
        let lines = self
            .decided
            .iter()
            .map(|(id, settles)| format!("  {id}: {settles}\n"));
        lines.collect()
    }
}

/// What a member that begins one of the subtasks reads; empty where there is none.
impl fmt::Display for WholeTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let WholeTask { task, row, decided } = self;
        let (whom, list) = match row {
            Some(row) => (format!("{task}/{row}"), format!("{task} --row {row}")),
            None => (format!("all of {task}"), task.clone()),
        };
        match decided.len() {
            0 => Ok(()),
            1..=WholeTask::LISTED => {
                write!(f, "{OWNER} decided for {whom}:\n{}", self.lines())
            }
            many => writeln!(
                f,
                "{OWNER} decided {many} things for {whom}: `co decision list {list}` prints them."
            ),
        }
    }
}

/// How many decisions hold for a level, with the command that prints them.
struct Counted<'l> {
    level: &'l Level,
    count: usize,
}

impl fmt::Display for Counted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Counted { level, count } = self;
        let of = match level {
            Level::Project(name) => format!("project:{name}"),
            Level::Company => "company".to_owned(),
            level => level.to_string(),
        };
        write!(f, "{count} for {level} (`co decision list --for {of}`)")
    }
}

/// The decisions that hold more widely than for one task, counted, each part with the command that prints it.
struct Wider<'h, 'l>(&'h Holding<'l>);

impl fmt::Display for Wider<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        let wider = self.0.wider_counts().into_iter();
        parts.extend(wider.map(|(level, count)| Counted { level, count }.to_string()));
        if self.0.unsorted > 0 {
            parts.push(format!(
                "{} not sorted yet (`co recall` finds them)",
                self.0.unsorted
            ));
        }
        if parts.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "{OWNER}'s decisions for your open rows come with your next turn. Beside them: {}.",
            parts.join(", ")
        )
    }
}
