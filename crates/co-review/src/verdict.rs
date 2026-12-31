//! `co verdict`: a review of a PR or its author's self-review, a push's or a release's verdict, and a route agreement;
//! a seat's review is typed fields (`co verdict --findings`), with a read since its own last one measured and capped.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    At,
    ChangeId,
    ChangeName,
    CompanyRoles,
    CompanySession,
    DEVELOPER,
    Decision,
    DecisionId,
    Judged,
    MANAGER,
    NamesChange,
    PullRequestRef,
    PushRef,
    Refusal,
    Refuses,
    ReviewRound,
    RoleKey,
    SECURITY_AUDITOR,
    Scope,
    Sha,
    Subject,
    System,
    TEAM_LEAD,
    Tags,
    TaskId,
    Verdict,
    VerdictAct,
    WordAnswered,
    Work,
};
use co_store::{
    action::Action,
    called::{
        Called,
        called,
    },
    roster::{
        Roster,
        TellsConversation,
    },
    store::{
        ReadStore,
        StoreError,
        Write,
    },
    task::{
        ByThread,
        Listing,
        Named as _,
        SinceSize,
        Task,
        Tasks,
        Voice,
    },
};
use thiserror::Error;

use crate::{
    answered::Answering,
    answers::{
        AddAnswers,
        AnswerRow,
    },
    back::Approver,
    change::{
        Checkout,
        SinceError,
        SinceRead,
        Step,
    },
    company::{
        Company,
        CompanyError,
    },
    findings::Findings,
    lifts::Lifter,
    live::{
        Live,
        OnPr,
        Read,
        ReadFirst,
    },
    round::{
        HasSeat,
        Second,
    },
    step::Seen,
};

/// A verdict as a member asks to record it.
#[derive(Clone, Copy, Debug)]
pub struct Judgment<'a> {
    /// The task.
    pub task_id: &'a str,
    /// A change's number, a PR link, `release:<owner/repo>@<tag>`, `push:<owner/repo>@<branch>` or `route`.
    pub subject: &'a Subject,
    /// Approve or changes; none for a typed review, whose findings hold it.
    pub decision: Option<Decision>,
    /// The judged commit; none for the route.
    pub sha: Option<&'a Sha>,
    /// The checks that passed.
    pub checks: &'a [String],
    /// The verdict's note.
    pub note: &'a str,
    /// The manager's subagent's position, for a verdict it records for one.
    pub on_behalf: Option<&'a str>,
    /// That subagent's name, shown in the thread entry.
    pub name: &'a str,
    /// The thread message written with a PR verdict; the note is written without it.
    pub text: Option<&'a str>,
    /// The change as it stands: its PR as GitHub answered for it, none where it did not answer, or [`Live::opened`].
    pub live: Option<&'a Live>,
    /// A review as typed fields.
    pub typed: Option<&'a Findings>,
    /// The messages the typed review names as the team lead's word on a finding, with the member that sent each.
    pub words: &'a [Word],
    /// The judgements of the author's answers that go into the record with the verdict ([`Company::weigh`]).
    pub judged: &'a [AnswerRow],
    /// The clone a typed read since the reviewer's own last verdict is measured in.
    pub clone: Option<&'a Checkout>,
    /// Since when the session has the review.
    pub taken: Option<At>,
    /// The rounds of the review; empty for one that was not asked in rounds.
    pub rounds: &'a [ReviewRound],
    /// Who has a seat of the change now.
    pub reading: &'a [HasSeat],
    /// Every task, where the caller has read them; with none the write reads them.
    pub tasks: Option<&'a Listing>,
}

/// A message a typed review names, as the messages log holds it.
#[derive(Clone, Debug)]
pub struct Word {
    /// Its id, as the review writes it.
    pub id: String,
    /// The member that sent it.
    pub from: CompanySession,
    /// When it was sent.
    pub at: At,
    /// What it says.
    pub text: String,
}

/// A team lead's word beside the finding that it calls no fault: its id, when it was sent and its first line, then a warning for
/// each sign that it speaks of something else.
#[derive(Clone, Debug)]
pub struct Said<'w> {
    word: &'w Word,
    lead: &'w str,
    doubts: Vec<String>,
}

impl Judgment<'_> {
    /// Refuses `checks` where one says a word on a decision and names none.
    pub(crate) fn names_decisions(checks: &[String]) -> Result<(), Refusal> {
        let (covers, not_covered) = (Verdict::COVERS, Verdict::NOT_COVERED);
        let misnamed = |check: &&String| {
            let ids = [covers, not_covered].map(|word| check.strip_prefix(word));
            let mut ids = ids.into_iter().flatten();
            ids.any(|id| id.parse::<DecisionId>().is_err())
        };
        let bad: Vec<&str> = checks.iter().filter(misnamed).map(String::as_str).collect();
        match bad.is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "--checks {}: {covers} and {not_covered} name one decision id, as {covers}P-0001.",
                bad.join(", ")
            ))),
        }
    }

    /// The decision it gives; refused where it names none, or says beside its typed fields what those hold.
    fn decided(&self) -> Result<Decision, Refusal> {
        Judgment::names_decisions(self.checks)?;
        let covered = self.checks.iter();
        let mut covered = covered.filter_map(|check| {
            let id = check.strip_prefix(Verdict::COVERS)?;
            id.parse::<DecisionId>().ok()
        });
        if let Some(id) = covered.find(|id| Verdict::denies(self.checks, *id)) {
            return Err(Refusal::new(format!(
                "--checks says that {id} covers the change and that it does not: say one of the two."
            )));
        }
        if self.typed.is_some()
            && (self.decision.is_some() || self.text.is_some() || !self.note.is_empty())
        {
            return Err(Refusal::new(
                "--findings holds the decision and the findings: name no decision, --body-file or --note beside it.",
            ));
        }
        self.given_decision().ok_or_else(|| Refusal::new(
            "name the decision, approve or changes, or the review's typed fields with --findings <file>.",
        ))
    }

    /// The decision that its typed fields hold, else the one beside them; none where it names none.
    pub(crate) fn given_decision(&self) -> Option<Decision> {
        self.typed.map(|typed| typed.decision()).or(self.decision)
    }
}

impl Said<'_> {
    /// The most characters of the first line that are shown.
    const SHOWN: usize = 200;

    /// The message's id, as the review writes it.
    pub(crate) fn id(&self) -> &str {
        &self.word.id
    }

    /// What the role that wrote it is called.
    pub(crate) fn title(&self) -> Called<'_> {
        called(self.lead)
    }
}

impl fmt::Display for Said<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Word { id, at, text, .. } = self.word;
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        let shown: String = line.chars().take(Said::SHOWN).collect();
        let more = if shown.len() < line.len() { "…" } else { "" };
        write!(f, "{id}, sent {at}: {shown:?}{more}")?;
        self.doubts
            .iter()
            .try_for_each(|doubt| write!(f, "\n  Warning: {doubt}"))
    }
}

impl Word {
    /// The word of `lead`, the role that has the team lead's part, as it stands beside a finding on `pr`, made at
    /// `found`.
    pub fn said<'w>(
        &'w self,
        task: &Task,
        lead: &'w str,
        pr: &impl NamesChange,
        found: At,
    ) -> Said<'w> {
        let named = PullRequestRef::linked(&self.text)
            .any(|one| task.is_one(pr, &one.into()))
            || ChangeId::named_in(&self.text).any(|one| task.is_one(pr, &one.into()))
            || TaskId::named_in(&self.text).any(|id| id.to_string() == task.id);
        let mut doubts = Vec::new();
        if self.at < found {
            doubts.push(format!("it is older than the finding, made at {found}"));
        }
        if !named {
            doubts.push(format!("it names neither {pr} nor {}", task.id));
        }
        Said {
            word: self,
            lead,
            doubts,
        }
    }

    /// Why the word is no decision of `lead`, the role that has the team lead's part in `task`, on a finding of `pr`, or
    /// none. A lead that wrote a part of the change, as `wrote` tells, decides none of its findings.
    fn refusal(
        &self,
        task: &Task,
        lead: &str,
        pr: &impl NamesChange,
        wrote: impl FnOnce(&str) -> Result<bool, StoreError>,
    ) -> Result<Option<Refusal>, StoreError> {
        let from = task.member_id(self.from.as_str());
        if task.members.get(from).map(String::as_str) != Some(lead) {
            return Ok(Some(Refusal::new(format!(
                "{} is no word of the {lead:#} of {}: only the {lead:#} says that a finding is no fault",
                self.id,
                task.id,
                lead = called(lead),
            ))));
        }
        Ok(wrote(from)?.then(|| {
            Refusal::new(format!(
                "{} is from the author of {pr}, or of a part of it, who decides no finding on it",
                self.id
            ))
        }))
    }
}

/// The task, position and name a record on one of a task's PRs or pushes is written as.
pub(crate) struct Writer {
    pub(crate) task: Task,
    pub(crate) role: RoleKey,
    pub(crate) name: String,
}

/// The task linking a PR, and the member and position a verdict on it is recorded as.
#[derive(Debug)]
pub struct Reviewer {
    /// The task.
    pub task: Task,
    /// The session's member id in it.
    pub member: String,
    /// The act that speaks in its verdict, which names it only where the member wrote a part of the change.
    pub act: Option<VerdictAct>,
    /// Its own position, or the manager's subagent's.
    pub role: RoleKey,
    /// The other open tasks that the PR is for rows of.
    pub others: Vec<Task>,
}

impl Reviewer {
    /// Whose word its verdict is.
    pub fn voice(&self) -> Voice<'_> {
        Voice {
            member: &self.member,
            act: self.act.unwrap_or(VerdictAct::Review),
        }
    }

    /// Whether it speaks as the author of `change`.
    pub fn is_author(&self, change: &impl NamesChange) -> bool {
        self.voice().is_authors(self.task.self_reviewer(change))
    }
}

/// A typed read of a PR since the head of its reviewer's own last typed verdict there.
#[derive(Clone, Copy, Debug)]
pub struct Since<'a> {
    /// The change.
    pub pr: &'a ChangeName,
    /// The reviewer.
    pub voice: Voice<'a>,
    /// Its position.
    pub role: &'a RoleKey,
    /// The PR's head now.
    pub head: &'a Sha,
    /// The commit of the base branch GitHub last compared the PR with, read with the head; it can lag behind the tip.
    pub base_sha: &'a Sha,
}

/// Why a reviewer reads no change since its own last verdict.
#[derive(Debug, Error)]
pub enum Unmeasured {
    /// It has no typed verdict on the PR to read on from.
    #[error("you have no typed {} verdict on {url}: read the whole change", called(.role.as_str()))]
    NoVerdict {
        /// Its position.
        role: RoleKey,
        /// The PR.
        url: String,
    },
    /// The clone gives no change from that verdict's head.
    #[error(transparent)]
    Since(#[from] SinceError),
    /// The read passes the cap [`Task::since_refusal`] counts.
    #[error("{0}")]
    Capped(Refusal),
}

impl Unmeasured {
    /// Whether the whole change can still be read in its place: all but a git that failed.
    pub fn leaves_the_whole(&self) -> bool {
        !matches!(self, Unmeasured::Since(SinceError::Change(_)))
    }
}

impl Refuses for Unmeasured {}

/// Where a since-read starts and the change it reads from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinceBase {
    /// The head of the reviewer's own last typed verdict.
    pub sha: Sha,
    /// The change since, without what the PR only merged from its base.
    pub step: Step,
}

impl Since<'_> {
    /// The head of the reviewer's own last typed verdict and the change from it to `head`, as `clone`'s
    /// git objects give them; refused where the clone lacks a commit, that head is no ancestor of `head`,
    /// the base does not hold the one that verdict was given on or took in what that head holds, or the read passes the cap
    /// [`Task::since_refusal`] counts.
    pub fn measure(
        &self,
        task: &Task,
        clone: &Checkout,
    ) -> Result<SinceBase, Unmeasured> {
        let mine = task.verdicts_of(self.pr, self.voice, self.role);
        let last = mine.into_iter().rev().find(|v| v.read.is_some());
        let Some((last, since)) = last.and_then(|last| Some((last, last.sha.clone()?)))
        else {
            return Err(Unmeasured::NoVerdict {
                role: self.role.clone(),
                url: self.pr.to_string(),
            });
        };
        let read = SinceRead {
            role: self.role,
            since: &since,
            head: self.head,
            base_sha: self.base_sha,
            read_on: last.base_sha.as_ref(),
        };
        let measured = clone.measure(&read)?;
        let size = SinceSize {
            pr: self.pr,
            voice: self.voice,
            role: self.role,
            diff_bytes: measured.step.diff.len() as u64,
            patch_bytes: measured.whole as u64,
        };
        if let Some(why) = task.since_refusal(&size) {
            return Err(Unmeasured::Capped(why));
        }
        Ok(SinceBase {
            sha: since,
            step: measured.shown.unwrap_or(measured.step),
        })
    }
}

/// A company whose carry answers from what it read before, for as long as this stands.
struct Held<'h, 'c>(&'h mut Company<'c>);

impl<'h, 'c> Held<'h, 'c> {
    fn by(company: &'h mut Company<'c>) -> Held<'h, 'c> {
        company.carry.hold(true);
        Held(company)
    }
}

impl Drop for Held<'_, '_> {
    fn drop(&mut self) {
        self.0.carry.hold(false);
    }
}

impl Company<'_> {
    /// Records a review of a PR, its author's self-review, a route agreement or a release or push verdict.
    ///
    /// On a PR, the member that linked it records its self-review and every other member a review. A standing
    /// member reviews a PR or a push of any task in its role's position, under its staff name. The text is
    /// the verdict's thread message, written in the same commit; without it the note is. An approve of a PR names its
    /// live head and, plain or typed, leaves no finding of its role open that is mended now. A typed review
    /// (`co verdict --findings`), at the live head, gives the decision and the message: a
    /// review in a role `reviews.toml` lists as a seat, by a member in Claude Code, is one, but for an approve that
    /// agrees with the team lead's decision over its `changes`. A typed read of the change since its reviewer's own
    /// last verdict is measured from the git objects of the clone and capped
    /// ([`Since::measure`]). A route agreement takes,
    /// in the same write, the steps it decided ([`Company::advance`]). A verdict on a
    /// PR GitHub reports merged or closed
    /// records, in the same write, the settle the task lacks ([`Live::unrecorded_settle`]), so the PR is no one's turn. Any on a PR whose files
    /// GitHub gives records what they hold, where the task took it for the other ([`Company::reads_kind`]).
    pub fn verdict(&mut self, asked: &Judgment<'_>) -> Result<Task, CompanyError> {
        let decision = asked.decided()?;
        let subject = asked.subject;
        if let Some(change) = subject.change() {
            self.warm(asked.task_id, &change, asked.sha);
        }
        let store = self.store;
        self.carried(|company| {
            store.write(|write| {
                let mut task = company.judge(write, asked, subject, decision)?;
                write.add_answers(asked.task_id, asked.judged, "judged")?;
                let of_link = task.link_of(subject).zip(asked.live);
                if let Some((pr, live)) = &of_link
                    && let Read::Head(head) = &live.read
                {
                    task = company.reads_kind(write, task, pr, &head.files)?;
                }
                let settled =
                    of_link.and_then(|(pr, live)| live.unrecorded_settle(&task, &pr));
                match (subject, settled) {
                    (Subject::Route, _) => {
                        company.advanced(write, asked.task_id, &Seen::default())
                    }
                    (_, Some(settled)) => {
                        company.append(write, asked.task_id, settled.into(), None)
                    }
                    _ => Ok(task),
                }
            })
        })
    }

    /// Why [`Company::verdict`] would not record `asked`, whatever else keeps it from the record;
    /// none where nothing would. Nothing is written.
    pub fn unrecordable(&mut self, asked: &Judgment<'_>) -> Option<CompanyError> {
        let decision = match asked.decided() {
            Ok(decision) => decision,
            Err(why) => return Some(why.into()),
        };
        let store = self.store;
        let mut passes = false;
        let tried: Result<(), CompanyError> = self.carried(|company| {
            store.write(|write| {
                company.judge(write, asked, asked.subject, decision)?;
                passes = true;
                // Only an error keeps a write from the store.
                Err(Refusal::new("tried, not recorded").into())
            })
        });
        tried.err().filter(|_| !passes)
    }

    /// Writes down what this session answers coworkers with: a team lead reads each before it goes out.
    pub fn answers_words(
        &mut self,
        answers: Vec<WordAnswered>,
    ) -> Result<(), CompanyError> {
        for one in &answers {
            self.clean(&one.text)?;
        }
        let store = self.store;
        store.write(|write| {
            for one in &answers {
                let listing = write.tasks()?;
                let Some(task) = listing.task_of(&(&one.url).into()) else {
                    return Err(Refusal::new(format!("no task links {}", one.url)).into());
                };
                let task = task.id.clone();
                self.append(write, &task, one.clone().into(), None)?;
            }
            Ok(())
        })
    }

    /// `write`'s result, the carry answering it from what it read before ([`Carries::hold`]) and from GitHub again
    /// after it.
    fn carried<T>(&mut self, write: impl FnOnce(&mut Self) -> T) -> T {
        let held = Held::by(self);
        write(&mut *held.0)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Asks the carry, before the store lock, what a verdict on `pr` at `sha` asks it under the lock: the
    /// PR's turn, which `status.md` shows, and its ballots at `sha`. The carry reads GitHub here, and the write reuses
    /// its answers, a failure among them (`Carries::hold`), so no other co command waits on GitHub. A failure stops no
    /// verdict: only one that rests on an earlier verdict is refused. A task that does not read asks nothing: the write
    /// refuses it.
    fn warm(&mut self, task_id: &str, pr: &ChangeName, sha: Option<&Sha>) {
        let Ok(task) = self.store.as_ref().load(task_id) else {
            return;
        };
        let mut turns = task.turns(self.carry.as_mut()).by(&ByThread);
        // Each is asked though the other failed, or the write would ask it under the lock.
        let read = [
            turns.turn(pr).map(drop),
            turns.ballots(&pr.subject(), sha, None).map(drop),
        ];
        for error in read.into_iter().filter_map(Result::err) {
            tracing::warn!(%error, "co_review::Company::warm: the verdict is written without the PR's turn");
        }
    }

    /// [`Company::verdict`] under the store lock, once the asked fields read: `decision` is the asked one or the typed
    /// review's.
    fn judge(
        &mut self,
        write: &mut Write<'_>,
        asked: &Judgment<'_>,
        subject: &Subject,
        decision: Decision,
    ) -> Result<Task, CompanyError> {
        let task_id = asked.task_id;
        let Writer { task, role, name } = match subject {
            Subject::Change(_) | Subject::PullRequest(_) | Subject::Push(_) => {
                self.pr_writer(&*write, task_id, asked.on_behalf, asked.name)?
            }
            Subject::Release(_) | Subject::Route => {
                let task = write.load(task_id)?;
                let role = self.member(&task, &[])?;
                let role =
                    RoleKey::from(self.position(role, asked.on_behalf, asked.name)?);
                Writer {
                    task,
                    role,
                    name: asked.name.to_owned(),
                }
            }
        };
        let first = task.first_name(subject).into_owned();
        let subject = &first;
        self.clean(asked.note)?;
        if let Some(text) = asked.text {
            if !matches!(subject, Subject::Change(_) | Subject::PullRequest(_)) {
                return Err(Refusal::new(
                    "a thread message goes with a verdict on a change; a route, release or push verdict has no thread.",
                )
                .into());
            }
            if text.trim().is_empty() {
                return Err(Refusal::new("the message is empty.").into());
            }
            self.clean(text)?;
        }
        match subject {
            Subject::PullRequest(pr) if !task.prs.contains_key(pr) => {
                return Err(Refusal::new(format!(
                    "{subject} is not linked to {task_id}: its author links it, from the checkout of its branch: co pr \
                         link {task_id} {subject}"
                ))
                .into());
            }
            Subject::Change(number)
                if !task.prs.contains_key(&ChangeName::from(*number)) =>
            {
                return Err(
                    Refusal::new(format!("{task_id} has no change {number}.")).into()
                );
            }
            Subject::Release(_) | Subject::Push(_)
                if subject
                    .repo()
                    .is_some_and(|repo| !task.repos.contains(repo)) =>
            {
                let repo = subject.repo().map(ToString::to_string).unwrap_or_default();
                return Err(
                    Refusal::new(format!("{repo} is not a repo of {task_id}.")).into()
                );
            }
            Subject::Push(push) => {
                push.refusal(&System::default())?;
                if task.requester(subject).is_none()
                    && (asked.decision != Some(Decision::Approve)
                        || !self.authors(&*write, &task, push, role.as_str())?)
                {
                    return Err(Refusal::new(format!(
                        "The first verdict on {subject} is its author's self-review, before any review: an approve by the \
                         developer of {task_id} who made the commit, or by the owner of its open plan row for {} \
                         (with none, the first owner of a row naming only paths). Rows naming several first owners \
                         admit no owner until {} is named in its author's own row of plan.md alone.",
                        push.repo, push.branch
                    ))
                    .into());
                }
            }
            Subject::Route
                if task
                    .route
                    .as_ref()
                    .is_none_or(|route| !role.is_in(&route.agree)) =>
            {
                return Err(Refusal::new(format!(
                    "the route of {task_id} asks no agreement from {}.",
                    called(role.as_str())
                ))
                .into());
            }
            _ => {}
        }
        let sha = match (subject, asked.sha) {
            (Subject::Route, _) => None,
            (_, Some(sha)) => Some(sha),
            (_, None) => {
                return Err(Refusal::new(
                    "name the judged commit as a full 40-character sha: --sha <sha>",
                )
                .into());
            }
        };
        let change = subject.change();
        let pr = change.as_ref().map(|change| OnPr {
            change,
            live: asked.live,
        });
        let task = match pr {
            Some(on_pr) => self.inherited(write, task, on_pr.change)?,
            None => task,
        };
        let member = task.member_id(&self.session.id).to_owned();
        let staff = self.store.as_ref().roster()?;
        let writer = self.member_of(&task, &staff).unwrap_or(&self.session.id);
        let wrote = match (pr, asked.tasks) {
            (Some(on_pr), _) if task.has_written(on_pr.change, writer) => true,
            (Some(on_pr), Some(tasks)) => tasks.has_written(on_pr.change, writer),
            (Some(on_pr), None) => write.tasks()?.has_written(on_pr.change, writer),
            (None, _) => false,
        };
        let apart = pr.is_some_and(|on_pr| {
            let review = (on_pr.change, role.as_str());
            wrote
                && asked.on_behalf.is_none()
                && staff.reviews_apart(self.caller(), &task, review)
        });
        let wrote = wrote && !apart;
        let voice = match wrote {
            true => Voice::work(&member),
            false => Voice::review(&member),
        };
        let beside = match pr {
            Some(on_pr) => self.beside(&task, on_pr.change, (voice, writer, wrote))?,
            None => None,
        };
        let second = pr.zip(sha).filter(|_| beside.is_none());
        let second = second.map(|(on_pr, sha)| Second {
            task: &task,
            pr: on_pr.change,
            voice,
            role: &role,
            sha,
            newest: on_pr.live.is_some_and(|live| live.head == *sha),
            staff: &staff,
            reading: asked.reading,
        });
        if let Some(why) = second.as_ref().and_then(Second::refusal) {
            return Err(why.into());
        }
        // Whoever wrote a part of it gives typed fields as a seat does, so a fault that they know is a finding too. What the
        // manager records for its subagent is not the writer's own.
        let is_typed = pr.is_some()
            && !(wrote && asked.on_behalf.is_some())
            && self.is_typed_in(role.as_str(), &staff)?;
        let mut text = asked.text.map(str::to_owned);
        let mut back = Vec::new();
        let mut lifts = BTreeMap::new();
        let mut judged = Vec::new();
        let mut answered = Vec::new();
        let (mut tags, mut read, mut since): (
            Vec<Tags>,
            Option<Scope>,
            Option<SinceBase>,
        ) = (Vec::new(), None, None);
        if asked.typed.is_some() || is_typed {
            let Some((on_pr, sha)) = pr.zip(sha) else {
                return Err(Refusal::new("--findings names a review of a change.").into());
            };
            let Some(typed) = asked.typed else {
                return Err(Refusal::new(format!(
                    "the {role} review is typed fields: write them to a file and record `co verdict {task_id} {subject} \
                     --sha {sha} --findings <file.json>` (`co pr diff {subject}` prints the change)",
                    role = called(role.as_str())
                ))
                .into());
            };
            let head = on_pr.at_head(sha, typed.decision())?;
            let prior = task.prior(on_pr.change, voice, &role);
            if let Some(why) = typed.refusal(&head.files, &prior) {
                return Err(why.into());
            }
            if task.is_coworkers(on_pr.change) {
                typed.may_go_out()?;
            }
            let found = prior.last().map(|one| one.at);
            let times = task.verdict_times(on_pr.change, voice, &role);
            let lead = self.config.roles.holder(TEAM_LEAD);
            let plan = write.plan(task_id)?;
            let own_name = staff.by_session(&member).map(|own| own.name.as_str());
            let own_name =
                own_name.or_else(|| task.names.get(&member).map(String::as_str));
            let lifter = Lifter {
                task: &task,
                plan: &plan,
                pr: on_pr.change,
                voice,
                name: own_name.unwrap_or_default(),
                role: &role,
                last: times.last().copied(),
                beside: beside.is_some(),
            };
            let ended = lifter.lifts(typed)?;
            if let Some(why) = lifter.unread(typed, &ended, sha) {
                return Err(why.into());
            }
            let theirs = ended
                .iter()
                .flat_map(|(lift, one)| lift.wrong().map(|id| (id, Some(one.at))));
            let mut said = Vec::new();
            for (id, found) in typed.wrong().map(|id| (id, found)).chain(theirs) {
                if role == SECURITY_AUDITOR {
                    return Err(Refusal::new(format!(
                        "{id} is no word on a finding of the {}: it is fixed, withdrawn by who raised it, or \
                         left as it is by the owner's decision",
                        called(role.as_str())
                    ))
                    .into());
                }
                let Some(word) = asked.words.iter().find(|word| word.id == id) else {
                    return Err(Refusal::new(format!(
                        "{id} was not read: name a message you sent or received"
                    ))
                    .into());
                };
                let wrote =
                    |from: &str| Self::has_part_in(&*write, &task, on_pr.change, from);
                if let Some(why) = word.refusal(&task, lead, on_pr.change, wrote)? {
                    return Err(why.into());
                }
                said.extend(
                    found.map(|found| word.said(&task, lead, on_pr.change, found)),
                );
            }
            for id in typed.decisions() {
                self.leaves(&task, on_pr.change, id)?;
            }
            if typed.read() == Scope::Since {
                let Some(clone) = asked.clone else {
                    return Err(Refusal::new(
                        "a read of the change since your last verdict is measured in a clone holding both heads: \
                         --clone <path>",
                    )
                    .into());
                };
                let Some(base_sha) = &head.base_sha else {
                    return Err(Refusal::new(format!(
                        "GitHub did not answer with the base of {subject}: record the verdict again"
                    ))
                    .into());
                };
                let at = Since {
                    pr: on_pr.change,
                    voice,
                    role: &role,
                    head: sha,
                    base_sha,
                };
                let measured = at.measure(&task, clone);
                since = Some(measured.map_err(|unmeasured| {
                    match unmeasured.leaves_the_whole() {
                        true => ReadFirst {
                            why: unmeasured.into(),
                            since: None,
                        }
                        .into(),
                        false => CompanyError::from(Refusal::from(unmeasured)),
                    }
                })?);
            }
            let repo = task.repo_of(on_pr.change).ok_or_else(|| {
                Refusal::new(format!("{} has no repository in {task_id}.", on_pr.change))
            })?;
            let approver = Approver {
                config: self.config,
                task: &task,
                pr: on_pr.change,
                repo: &repo,
                voice,
                role: &role,
                files: &head.files,
                now: write.now(),
            };
            if is_typed
                && !wrote
                && decision == Decision::Approve
                && typed.back().is_none()
                && approver.asked()
            {
                let offer = approver.offer();
                if offer.any() {
                    return Err(
                        Refusal::new(format!("no verdict is recorded. {offer}")).into()
                    );
                }
            }
            let own = found.into_iter().flat_map(|at| typed.kept(&member, at));
            let of_others = ended.iter().flat_map(|(lift, one)| lift.kept(one.member));
            judged = own.chain(of_others).collect();
            lifts = ended
                .iter()
                .filter(|(_, one)| one.verdict.decision == Decision::Changes)
                .map(|(_, one)| (one.member.to_owned(), one.at))
                .collect();
            back = typed.back().unwrap_or_default().to_vec();
            tags = typed.tags();
            read = Some(typed.read());
            let rendered = typed.text(since.as_ref().map(|base| &base.sha), &said);
            self.clean(&rendered)?;
            text = Some(rendered);
        }
        if let Some(on_pr) = pr
            && decision == Decision::Changes
            && asked.typed.is_none()
            && task.is_coworkers(on_pr.change)
        {
            return Err(Refusal::new(format!(
                "a coworker opened {subject}, and a team lead sends them each finding: write yours as typed fields and record `co \
                 verdict {task_id} {subject} --sha <head> --findings <file.json>`"
            ))
            .into());
        }
        if let Some(on_pr) = pr
            && decision == Decision::Approve
            && let Some(why) =
                Self::still_open(&task, (on_pr.change, voice, &role), &judged)
        {
            return Err(why.into());
        }
        let judges = |by: &str| lifts.contains_key(by);
        if let Some(why) = second.and_then(|second| second.unjudged(judges)) {
            return Err(why.into());
        }
        let own = pr.zip(sha).filter(|(on_pr, _)| {
            asked.on_behalf.is_none()
                && voice.is_authors(task.self_reviewer(on_pr.change))
        });
        let given = asked.typed.map(Findings::answered).unwrap_or_default();
        match own {
            Some((on_pr, head)) => {
                let answering = Answering {
                    task: &task,
                    change: on_pr.change,
                    head,
                    clone: asked.clone,
                };
                answered = answering.kept(given)?;
                if decision == Decision::Approve {
                    answering.whole(&answered)?;
                }
            }
            None if !given.is_empty() => {
                return Err(Refusal::new(
                    "`answered` is the word of the change's author on the findings of the others, and you review it: judge a \
                     finding under `prior`, or under `lifts` for another's",
                )
                .into());
            }
            None => {}
        }
        let (mut required, mut base_sha) = (Vec::new(), None);
        if let (Some(on_pr), Some(sha)) = (pr, sha) {
            if decision == Decision::Approve {
                on_pr.at_head(sha, decision)?;
            }
            let in_thread = task
                .thread(subject)
                .iter()
                .any(|entry| entry.sha() == Some(sha));
            required = on_pr.groups(sha, in_thread)?;
            // The base a verdict at the live head was given on; GitHub's answer for another commit does not say.
            base_sha = on_pr.base_at(sha).cloned();
        }
        let (since_base, since_bytes) = since.map_or((None, 0), |base| {
            (Some(base.sha), base.step.diff.len() as u64)
        });
        let body = Verdict {
            subject: subject.clone().into(),
            sha: sha.cloned(),
            role,
            decision,
            checks: asked.checks.to_vec(),
            note: asked.note.to_owned(),
            required: required.into(),
            name,
            base_sha,
            findings: tags,
            read,
            since_base,
            since: None,
            since_bytes,
            unled: !self.config.roles.has(TEAM_LEAD),
            beside,
            lifts,
            judged,
            answered,
            back,
            act: match (apart, wrote) {
                (true, _) => Some(VerdictAct::Review),
                (false, true) => Some(VerdictAct::Work),
                (false, false) => None,
            },
            taken: asked.taken,
            rounds: asked.rounds.to_vec(),
        };
        let text = text.unwrap_or_else(|| asked.note.to_owned());
        self.append(write, task_id, body.into(), Some(&text))
    }

    /// The task that holds a change, and this session's member id and the position its verdict there is recorded in: its own,
    /// or with `on_behalf` the manager's subagent's, as `co verdict --for` records it.
    pub fn reviewer(
        &self,
        change: &impl NamesChange,
        on_behalf: Option<&str>,
    ) -> Result<Reviewer, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let subject = change.subject();
        let holders: Vec<&Task> =
            listing.iter().filter(|task| task.holds(&subject)).collect();
        // An open task before a closed one, since a change only closed tasks hold may link to a new task.
        let Some(task) = holders.iter().find(|task| task.open()).or(holders.first())
        else {
            return Err(Refusal::new(format!("{change} belongs to no task.")).into());
        };
        let others = listing.iter().rows_for(change).map(|(other, _)| other);
        let others = others
            .filter(|other| other.id != task.id)
            .cloned()
            .collect();
        let Writer { task, role, .. } =
            self.pr_writer(self.store.as_ref(), &task.id, on_behalf, "")?;
        let member = task.member_id(&self.session.id).to_owned();
        let staff = self.store.as_ref().roster()?;
        let writer = self.member_of(&task, &staff).unwrap_or(&self.session.id);
        let apart = on_behalf.is_none()
            && staff.reviews_apart(self.caller(), &task, (change, role.as_str()));
        let wrote =
            task.has_written(change, writer) || listing.has_written(change, writer);
        let act = wrote.then_some(match apart {
            true => VerdictAct::Review,
            false => VerdictAct::Work,
        });
        Ok(Reviewer {
            task,
            member,
            act,
            role,
            others,
        })
    }

    /// The session, with who tells which conversation it acts from.
    pub(crate) fn caller(&self) -> (&str, &dyn TellsConversation) {
        (&self.session.id, &*self.conversation)
    }

    /// The request of which this session's member wrote a part and whose review its conversation was begun for, with the
    /// role; none for any other review, which has no work of the same member beside it.
    pub fn review_apart(
        &self,
    ) -> Result<Option<(PullRequestRef, RoleKey)>, CompanyError> {
        let store = self.store.as_ref();
        let staff = store.roster()?;
        let begun = staff.runs_for(self.caller()).and_then(Action::reviewed);
        let Some((change, role)) = begun else {
            return Ok(None);
        };
        let listing = store.tasks()?;
        let task = listing.task_of(&change.into());
        let Some((task, pr)) = task.and_then(|task| Some((task, task.shown_by(change)?)))
        else {
            return Ok(None);
        };
        let writer = self.member_of(task, &staff).unwrap_or(&self.session.id);
        let wrote = listing.has_written(pr, writer);
        Ok(wrote.then(|| (pr.clone(), role.clone())))
    }

    /// Refused where this conversation was begun for the review of `pr`, which its member wrote a part of: what is handed in
    /// there would count as that review.
    pub fn works_on(&self, pr: &PullRequestRef) -> Result<(), CompanyError> {
        match self.review_apart()? {
            Some((of, _)) if of == *pr => Err(Refusal::new(format!(
                "this conversation was begun for the review of {pr}, so its author hands nothing in here: take its row \
                 again, `co take <task> <row>`, and hand it in as the work"
            ))
            .into()),
            _ => Ok(()),
        }
    }

    /// Whether `member` wrote a part of `pr`, which `task` links: a row of another task that went into it counts too.
    pub(crate) fn has_part_in(
        tasks: &impl Tasks,
        task: &Task,
        pr: &impl NamesChange,
        member: &str,
    ) -> Result<bool, StoreError> {
        if task.has_written(pr, member) {
            return Ok(true);
        }
        Ok(tasks.tasks()?.has_written(pr, member))
    }

    /// Whether this review of a PR is a seat's, recorded as typed fields: a role `reviews.toml` lists, reviewed in
    /// Claude Code, and not the word of one who wrote a part of it on that work. A standing session that is no member of the task
    /// writes as itself, as the author of a PR it took from a member that left.
    pub(crate) fn seated(
        &self,
        tasks: &impl Tasks,
        task: &Task,
        pr: &impl NamesChange,
        role: &str,
    ) -> Result<bool, CompanyError> {
        let staff = self.store.as_ref().roster()?;
        let writer = self.member_of(task, &staff).unwrap_or(&self.session.id);
        if !staff.reviews_apart(self.caller(), task, (pr, role))
            && Self::has_part_in(tasks, task, pr, writer)?
        {
            return Ok(false);
        }
        self.is_typed_in(role, &staff)
    }

    /// Whether this session's reviews in `role` are typed fields: a role `reviews.toml` lists, in Claude Code.
    fn is_typed_in(&self, role: &str, staff: &Roster) -> Result<bool, CompanyError> {
        let listed = self.build.seats()?.iter().any(|seat| seat == role);
        Ok(listed && staff.is_claude(&self.session.id))
    }

    /// Why `member` does not approve the change in `role`: a finding that is mended now is open there that `judged`
    /// does not end. Of the change's author only its own count, and nobody else answers for those.
    fn still_open(
        task: &Task,
        (change, voice, role): (&ChangeName, Voice<'_>, &RoleKey),
        judged: &[Judged],
    ) -> Option<Refusal> {
        let author = task.self_reviewer(change);
        let mut open = task.open_faults(change);
        open.retain(|one| {
            let is_authors = one.voice().is_authors(author);
            is_authors == voice.is_authors(author)
                && one.verdict.role == *role
                && judged.iter().all(|ended| ended.raised != one.raised)
        });
        if open.is_empty() {
            return None;
        }
        let open: Vec<String> = open
            .iter()
            .map(|one| {
                format!(
                    "{} {} of {} ({}) at {}",
                    one.severity,
                    one.raised.finding,
                    task.reviewer(&one.raised.by, one.verdict),
                    one.raised.at,
                    one.tags.place
                )
            })
            .collect();
        Some(Refusal::new(format!(
            "approve with open finding(s) to be mended now: {}. They are mended in this request, so the \
             decision is changes, unless your review in `--findings <file.json>` says for each what ended it, under `prior`, or \
             under `lifts` for another's",
            open.join("; ")
        )))
    }

    /// Why this session's review of `pr`, a draft, is not recorded; none for whoever wrote a part of it, whose word on that
    /// work comes before it is ready. A review `on_behalf` of another position is never the author's.
    pub fn too_early(
        &self,
        task_id: &str,
        pr: &PullRequestRef,
        on_behalf: Option<&str>,
    ) -> Result<Option<Refusal>, CompanyError> {
        let task = self.store.as_ref().load(task_id)?;
        let staff = self.store.as_ref().roster()?;
        let writer = self.member_of(&task, &staff).unwrap_or(&self.session.id);
        if on_behalf.is_none()
            && self.review_apart()?.is_none_or(|(of, _)| of != *pr)
            && Self::has_part_in(self.store.as_ref(), &task, pr, writer)?
        {
            return Ok(None);
        }
        Ok(Some(Refusal::new(format!(
            "{pr} is a draft: nobody reviews it before its author marks it ready, and `co` calls its reviewers then."
        ))))
    }

    /// What keeps this session from a review seat on a PR, in words: a part of it that it wrote, or a limit. None for a
    /// member without either and for the author, whose self-review takes no seat.
    pub(crate) fn beside(
        &self,
        task: &Task,
        pr: &impl NamesChange,
        (voice, writer, wrote): (Voice<'_>, &str, bool),
    ) -> Result<Option<String>, CompanyError> {
        if voice.is_authors(task.self_reviewer(pr)) {
            return Ok(None);
        }
        if wrote {
            return Ok(Some("wrote a part of it".to_owned()));
        }
        let staff = self.store.as_ref().roster()?;
        let Some(member) = staff.by_session(writer) else {
            return Ok(None);
        };
        let limits = self.build.limits_by(&self.config.routing)?;
        let over = task
            .repo_of(pr)
            .and_then(|repo| limits.over(&member.name, Work::Seat(&repo)));
        Ok(over.map(|over| over.limit))
    }

    /// Whether this session may record a push's self-review: a member of the task that reviews no author, as its
    /// developer or, whatever its role, as an owner the gate may take as the author: of an open row working in the
    /// repo, or, with none, the first owner of a row naming only paths (`Task::author_rows`).
    fn authors(
        &self,
        tasks: &impl Tasks,
        task: &Task,
        push: &PushRef,
        role: &str,
    ) -> Result<bool, CompanyError> {
        let Some(member) = self.member_of(task, &*self.store.as_ref().roster()?) else {
            return Ok(false);
        };
        if task.binds.contains_key(member) {
            return Ok(false);
        }
        if role == DEVELOPER {
            return Ok(true);
        }
        let name = task.names.get(member).map_or("", String::as_str);
        let rows = tasks.plan(&task.id)?.open_rows();
        let (rows, paths_only) = task.author_rows(&rows, &push.repo, &push.branch);
        // Rows of several first owners leave the push's author open, which the gate refuses until a row names its
        // branch.
        let names: Vec<&str> = task.names.values().map(String::as_str).collect();
        let firsts: BTreeSet<Option<&str>> = rows
            .iter()
            .map(|row| row.first_owner(names.iter().copied()))
            .collect();
        let owns = match paths_only {
            true => firsts.contains(&Some(name)),
            false => rows.iter().any(|row| row.owned_by(name)),
        };
        Ok(!name.is_empty() && firsts.len() == 1 && owns)
    }

    /// The task, position and name a record on one of its PRs or pushes is written as: a member's own or a
    /// subagent's, else a standing member's role position under its staff name.
    pub(crate) fn pr_writer(
        &self,
        tasks: &impl Tasks,
        task_id: &str,
        on_behalf: Option<&str>,
        name: &str,
    ) -> Result<Writer, CompanyError> {
        let task = tasks.load(task_id)?;
        let roster = self.staff()?;
        let standing = match self.role(&task, &roster) {
            Some(_) => None,
            None => roster.by_session(&self.session.id),
        };
        if let Some(staff) = standing {
            if self.build.briefed(&staff.role)? {
                return Err(Refusal::new(format!(
                    "{} is the {}: it proposes to the {} and records nothing on a PR",
                    staff.name,
                    called(&staff.role),
                    called(MANAGER)
                ))
                .into());
            }
            if on_behalf.is_none() {
                if !name.is_empty() && name != staff.name {
                    return Err(Refusal::new(format!(
                        "a standing member records under its own name, {}, not {name}",
                        staff.name
                    ))
                    .into());
                }
                return Ok(Writer {
                    role: RoleKey::from(CompanyRoles::position_of(&staff.role)),
                    name: staff.name.clone(),
                    task,
                });
            }
        }
        let role = self.member_in(&task, &roster, &[])?;
        let role = RoleKey::from(self.position(role, on_behalf, name)?);
        Ok(Writer {
            task,
            role,
            name: name.to_owned(),
        })
    }
}
