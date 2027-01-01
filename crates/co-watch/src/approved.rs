//! Approved PRs still open: a PR whose last verdict at its head approves, with no `changes` standing, is told a day
//! later with what it waits for, and once a week after that: to the managers where the owner merges, else to its task's
//! lead. A member's hold on it stands there with who holds it, since when and why. A PR that an open block of its task
//! links waits on that block's word, and is not told until the block is resolved.

use std::{
    collections::BTreeMap,
    fmt,
    ptr,
    slice,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Decision,
    DecisionId,
    Group,
    MANAGER,
    MergeTable,
    PrState,
    PullRequestRef,
    Refusal,
    Ruling,
    Sha,
    company::OWNER,
};
use co_github::{
    Answers,
    Blocked,
    ByPr,
    Carry,
    GitHub,
    GitHubError,
    Head,
    Known,
    Login,
    MergeState,
    Unread,
};
use co_messages::{
    members::{
        KeptStaff,
        Staff as _,
    },
    messages::{
        record::Wake,
        room::Room,
    },
    queue::HeldPr,
};
use co_store::{
    called::called,
    index::Index,
    raised::TaskQuestions,
    roster::Absent,
    settings::Settings,
    task::{
        ChangedPaths,
        Judge,
        LinkedRequest,
        MissingError,
        NoReviews,
        OwnChecks,
        Said,
        Task,
        Turn,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        PassError,
        RETRY,
        Tell,
    },
    unsaid::{
        KnowsYes,
        Unsaid,
        Words,
    },
};

/// How often the open PRs are read.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long after its approve an open PR is told.
const DAY: SignedDuration = SignedDuration::from_hours(24);
/// How long after it was told it is told again.
const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The duty: one pass an hour over the open PRs every task links, a closed task's too.
pub struct Approved<G> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The log, which holds the members' holds.
    pub room: Arc<Room>,
    /// Who merges each repo's PRs, and which reviews each needs.
    pub settings: Settings,
    /// GitHub, which tells each PR's head, state and conflicts.
    pub github: Arc<G>,
    /// What the owner's decisions say of the PRs that name them.
    pub yes: Arc<dyn KnowsYes>,
    /// The commits' parents, by which a merge of the base carries a verdict.
    pub known: Known,
    /// Whether the last pass left a request unread, as its account's limit was used up.
    pub unread: bool,
}

/// What the duty keeps of each PR it follows, by link.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ApprovedTold(BTreeMap<String, Seen>);

/// A followed PR's record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Seen {
    /// When a pass last read it as a draft: its day counts from its approve or from here, whichever is later.
    #[serde(default)]
    draft: Option<Timestamp>,
    /// When it was last told.
    #[serde(default)]
    told: Option<Timestamp>,
}

impl Seen {
    /// Whether a PR approved at `approved` is told at `now`.
    fn due(&self, approved: Timestamp, now: Timestamp) -> bool {
        let since = self.draft.map_or(approved, |draft| draft.max(approved));
        match self.told.filter(|told| *told >= since) {
            Some(told) => now.duration_since(told) >= WEEK,
            None => now.duration_since(since) >= DAY,
        }
    }
}

/// An open PR whose thread ends in an approve, as its task tells it.
struct Followed {
    pr: PullRequestRef,
    task: Task,
    /// Its task's lead still on the staff, else the managers.
    lead: String,
    /// Whether its author may stand for the reviews every PR needs.
    own: bool,
    /// The tasks that link it and ask the owner about each merge.
    asking: Vec<Task>,
}

impl Followed {
    /// The PRs of `index` whose thread's last verdict approves, each once, by the task it belongs to; none that a word
    /// holds.
    fn all(
        index: &Index,
        gone: &Absent,
        table: &MergeTable,
        questions: &TaskQuestions,
    ) -> Vec<Followed> {
        let mut followed = Vec::new();
        for one in index.unsettled() {
            let Some(pr) = one.pr() else { continue };
            let thread = one.task.thread(&pr.into());
            let last = thread.iter().rev().find_map(|entry| entry.counted());
            if last.is_none_or(|last| last.decision != Decision::Approve)
                || one.is_blocked(questions)
            {
                continue;
            }
            let links = index.tasks().filter(|task| task.prs.contains_key(pr));
            followed.push(Followed {
                own: OwnChecks::<()>::allowed(table, pr, links),
                asking: index
                    .tasks()
                    .filter(|task| task.asks_owner(pr))
                    .cloned()
                    .collect(),
                pr: pr.clone(),
                task: Task::clone(one.task),
                lead: one.task.lead(gone).unwrap_or(MANAGER).to_owned(),
            });
        }
        followed
    }

    /// How the approves stand at `sha`; none where the last verdict that counts there does not approve or a `changes`
    /// stands.
    fn approved(
        &self,
        sha: &Sha,
        carry: &mut Carry<'_>,
        own: &OwnChecks<'_, impl ChangedPaths>,
    ) -> Result<Option<Standing>, MissingError> {
        let subject = (&self.pr).into();
        let mut turns = self.task.turns(carry);
        let ballots = turns.ballots(&subject, Some(sha), None)?;
        let Some((_, last)) = ballots.everyones().next_back() else {
            return Ok(None);
        };
        if ballots
            .everyones()
            .any(|(_, verdict)| verdict.decision != Decision::Approve)
        {
            return Ok(None);
        }
        let thread = self.task.thread(&subject);
        let Some(entry) = thread.iter().find(|entry| {
            entry
                .verdict()
                .is_some_and(|verdict| ptr::eq(verdict, last))
        }) else {
            return Ok(None);
        };
        Ok(Some(Standing {
            at: entry.event.at.into(),
            missing: turns.missing(&self.pr, sha, own)?.unwrap_or_default(),
            said: turns.said(&self.pr, Some(sha), &self.asking)?,
        }))
    }
}

/// The paths that several PRs change, asked for in one call.
struct Listed<'g, G> {
    github: &'g G,
    paths: ByPr<Option<Vec<String>>>,
}

impl<G: GitHub> ChangedPaths for Listed<'_, G> {
    /// By a question of its own for one that the call did not list.
    fn paths(&self, pr: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        match self.paths.get(pr) {
            Some(Some(paths)) => Ok(Some(paths.clone())),
            Some(None) | None => self.github.paths(pr),
        }
    }
}

/// How a PR's approves stand at its head.
struct Standing {
    /// When the last one was given.
    at: Timestamp,
    /// The review groups with none.
    missing: Vec<Group>,
    /// The checks they say.
    said: Said,
}

/// What an approved PR waits for.
enum Waits<'p> {
    /// Verdicts of these review groups.
    Verdicts(Vec<Group>),
    /// The word of others on the decision by which it is to merge.
    Word(Unsaid),
    /// A merge of its base, which it conflicts with.
    Conflict(&'p str),
    /// A merge of its base, which a rule asks for.
    Behind(&'p str),
    /// The open PR whose branch is its base.
    After(PullRequestRef),
    /// The repo's default branch as its base.
    Retarget,
    /// The changes a review on GitHub asks for.
    Changes,
    /// Its author, who marks it ready.
    Ready,
    /// The owner, whose merge the table makes it.
    Owner,
    /// A manager, who judges whether it needs the owner.
    Judged,
    /// A manager, who merges it by this decision of the owner.
    Decided(DecisionId),
    /// Its author, a person outside the company.
    Author(&'p Login),
    /// The end of a member's hold.
    Lift(HeldPr),
    /// Its merge line to the manager.
    Line,
}

/// Whose merge an approved PR is.
#[derive(Clone, Copy)]
enum Whose {
    /// The company's.
    Company,
    /// A manager's, who judges whether it needs the owner.
    Manager,
    /// The owner's.
    Owner,
}

/// An approved PR that is not merged.
struct Unmerged<'p> {
    /// Its head.
    head: &'p Head,
    /// The review groups whose verdicts it lacks.
    missing: Vec<Group>,
    /// The decision by which it is to merge, and whose word on it is still to come.
    unsaid: Option<Unsaid>,
    /// What keeps it from merging on GitHub.
    blocks: Vec<Blocked>,
    /// Whether somebody asks for changes on GitHub.
    asks_changes: bool,
    /// The members' holds on it.
    holds: Vec<HeldPr>,
    /// Whose merge the table makes it.
    whose: Whose,
    /// The decision of the owner that it names, where that holds for it.
    decided: Option<DecisionId>,
}

impl<'p> Unmerged<'p> {
    /// Each thing it waits for: its missing verdicts, what blocks it on GitHub and the holds on it, else who merges it.
    fn waits(self) -> Vec<Waits<'p>> {
        let mut waits = Vec::new();
        if !self.missing.is_empty() {
            waits.push(Waits::Verdicts(self.missing));
        }
        waits.extend(self.unsaid.map(Waits::Word));
        let base = self.head.base.as_str();
        waits.extend(self.blocks.into_iter().filter_map(|blocked| {
            Some(match blocked {
                Blocked::Conflicts => Waits::Conflict(base),
                Blocked::Behind => Waits::Behind(base),
                Blocked::After(base) => Waits::After(base),
                Blocked::OtherBase => Waits::Retarget,
                Blocked::Draft => Waits::Ready,
                // Told below, also where no rule counts the review.
                Blocked::ChangesRequested => return None,
                // Whoever merges it gives the approval and reads the checks.
                Blocked::NeedsApproval | Blocked::CiRed | Blocked::RequiredCheck => {
                    return None;
                }
            })
        }));
        if self.asks_changes {
            waits.push(Waits::Changes);
        }
        waits.extend(self.holds.into_iter().map(Waits::Lift));
        if waits.is_empty() {
            waits.push(match self.whose {
                Whose::Owner => self.decided.map_or(Waits::Owner, Waits::Decided),
                Whose::Manager => Waits::Judged,
                Whose::Company if self.head.outside() => Waits::Author(&self.head.author),
                Whose::Company => Waits::Line,
            });
        }
        waits
    }
}

impl fmt::Display for Waits<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Waits::Verdicts(groups) => {
                write!(f, "a verdict of {}", Turn::positions(groups))
            }
            Waits::Word(unsaid) => write!(f, "a yes to {unsaid}"),
            Waits::Conflict(base) => {
                write!(f, "a merge of {base}, which it conflicts with")
            }
            Waits::Behind(base) => write!(f, "a merge of {base}, which it is behind"),
            Waits::After(base) => write!(f, "the merge of {base}, its base"),
            Waits::Retarget => f.write_str("its base to be the repo's default branch"),
            Waits::Changes => f.write_str("the changes a review on GitHub asks for"),
            Waits::Ready => f.write_str("its author to mark it ready"),
            Waits::Owner => write!(f, "{OWNER}'s merge"),
            Waits::Judged => {
                write!(f, "a {MANAGER}, who judges whether its merge needs {OWNER}")
            }
            Waits::Decided(id) => {
                write!(f, "a {MANAGER}'s merge by {OWNER}'s decision {id}")
            }
            Waits::Lift(HeldPr {
                by,
                at,
                reason,
                finder,
                ..
            }) => {
                write!(f, "the end of {}'s hold", called(by))?;
                if let Some(finder) = finder.as_ref().filter(|finder| *finder != by) {
                    write!(f, " by the word of {}", called(finder))?;
                }
                write!(f, ", set {at}: {reason}")
            }
            Waits::Author(author) => write!(f, "{author}, its author, to merge it"),
            Waits::Line => f.write_str("its merge line"),
        }
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Approved<G> {
    const NAME: &'static str = "approved";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = ApprovedTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.unread.then(|| now + RETRY)
    }

    fn pass(
        &mut self,
        told: &mut ApprovedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.unread = false;
        let set = self.settings.now();
        let table = &set.config.approvals.merge;
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self.room.read(|mailroom| mailroom.questions().of(&ids));
        let followed = self.staff.read(|index, roster| {
            Followed::all(index, &roster.gone(&set.limits), table, &questions)
        })?;
        let prs: Vec<PullRequestRef> =
            followed.iter().map(|one| one.pr.clone()).collect();
        if prs.is_empty() {
            *told = ApprovedTold::default();
            return Ok(Vec::new());
        }
        let (heads, unread) = Answers::past_limit(self.github.heads(&prs), &prs)?.apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::approved: they stay untold");
            self.unread = true;
        }
        let mut carry = Carry::new(&*self.github, self.known.clone(), Carry::monotonic());
        carry.expect(&prs.iter().collect::<Vec<_>>());
        let mut listed = Listed {
            github: &*self.github,
            paths: ByPr::new(),
        };
        let open: Vec<PullRequestRef> = heads
            .iter()
            .filter(|(_, head)| head.state == PrState::Open && !head.draft)
            .map(|(pr, _)| pr.clone())
            .collect();
        if !open.is_empty() {
            // One that is not told is asked for by itself.
            (listed.paths, _) =
                Answers::of(self.github.changed_paths(&open), &open).apart();
        }
        let judge = Judge {
            table,
            github: &*self.github,
        };
        let words = Words {
            yes: &*self.yes,
            config: &set.config,
        };
        // Whose merge it is, whose word it lacks for that, the decision that holds for it, and the roles that may still leave
        // it to the company. Whoever opened one from
        // outside merges it, whatever the table says of the repository.
        let whose = |one: &Followed, head: &Head, said: &Said| {
            if head.outside() {
                return Ok((Whose::Company, None, None, Vec::new()));
            }
            let pr = &one.pr;
            let files = self.github.whole_files(pr).map_err(Refusal::of)?;
            let ruling = judge.over(pr, said, files.as_deref(), &NoReviews);
            let ruling = ruling.map_err(Refusal::of)?;
            match ruling {
                Ruling::Company => return Ok((Whose::Company, None, None, Vec::new())),
                Ruling::Manager(_) => {
                    return Ok((Whose::Manager, None, None, Vec::new()));
                }
                Ruling::Owner(_) => {}
            }
            let awaited = judge.awaited(pr, said, files.as_deref());
            let files = || Ok(files.as_deref());
            let unsaid = words.unsaid(&one.task, (pr, &head.sha), said, files)?;
            let named = one.task.request(pr).and_then(LinkedRequest::decision);
            let decided = match named {
                Some(id) if self.yes.holds(pr, id)? => Some(id),
                _ => None,
            };
            // A decision that covers it, or may, goes before the word of a role that would leave it to the company.
            Ok::<_, Refusal>(match (unsaid, decided) {
                (None, None) if !awaited.is_empty() => {
                    (Whose::Company, None, None, awaited)
                }
                (unsaid, decided) => (Whose::Owner, unsaid, decided, Vec::new()),
            })
        };
        let mut seen = BTreeMap::new();
        let mut due = Vec::new();
        for one in &followed {
            let url = one.pr.to_string();
            let mut kept = told.0.get(&url).cloned().unwrap_or_default();
            if let Some(head) = heads
                .get(&one.pr)
                .filter(|head| head.state == PrState::Open)
            {
                if head.draft {
                    kept.draft = Some(now);
                } else {
                    let own = OwnChecks {
                        config: &set.config,
                        files: &listed,
                        allowed: one.own,
                        is_merged: false,
                    };
                    match one.approved(&head.sha, &mut carry, &own) {
                        Ok(Some(standing)) if kept.due(standing.at, now) => {
                            match whose(one, head, &standing.said) {
                                Ok(whose) => {
                                    kept.told = Some(now);
                                    due.push((one, head, standing, whose));
                                }
                                // It stays untold, too: whose merge it is, or whose word it lacks, is not known.
                                Err(error) => {
                                    tracing::warn!(%error, pr = %one.pr, "co_watch::approved: its files or the decision it names were not read");
                                }
                            }
                        }
                        Ok(_) => {}
                        // It stays untold, so the next pass asks again; the other PRs are told of now.
                        Err(error) => {
                            tracing::warn!(%error, "co_watch::approved: whether the PR is approved is not known");
                        }
                    }
                }
            }
            if kept != Seen::default() {
                seen.insert(url, kept);
            }
        }
        let prs: Vec<PullRequestRef> =
            due.iter().map(|(one, ..)| one.pr.clone()).collect();
        let (states, unread) = if prs.is_empty() {
            (ByPr::new(), Unread::default())
        } else {
            Answers::past_limit(self.github.merge_states(&prs), &prs)?.apart()
        };
        self.unread |= !unread.is_empty();
        let directory = self.staff.reach()?.directory;
        let mut lines: BTreeMap<&str, String> = BTreeMap::new();
        for (one, head, standing, (whose, unsaid, decided, awaited)) in due {
            let Standing {
                at, mut missing, ..
            } = standing;
            for group in awaited {
                if !missing.contains(&group) {
                    missing.push(group);
                }
            }
            if unread.why(&one.pr).is_some() {
                // The next pass tells of it, with whether it conflicts.
                if let Some(kept) = seen.get_mut(&one.pr.to_string()) {
                    kept.told = told
                        .0
                        .get(&one.pr.to_string())
                        .and_then(|before| before.told);
                }
                continue;
            }
            let state = states.get(&one.pr);
            let unmerged = Unmerged {
                head,
                missing,
                unsaid,
                blocks: state.into_iter().flat_map(MergeState::blocks).collect(),
                asks_changes: state.is_some_and(MergeState::asks_changes),
                holds: self.room.held(&directory, slice::from_ref(&one.pr)),
                whose,
                decided,
            };
            let waits: Vec<String> =
                unmerged.waits().iter().map(Waits::to_string).collect();
            let to = match whose {
                Whose::Company => one.lead.as_str(),
                Whose::Manager | Whose::Owner => MANAGER,
            };
            *lines.entry(to).or_default() += &format!(
                "- {} ({}), approved {}, waits for {}\n",
                one.pr,
                one.task.id,
                at.strftime("%Y-%m-%d"),
                waits.join(" and ")
            );
        }
        told.0 = seen;
        Ok(lines
            .into_iter()
            .map(|(to, lines)| {
                let text = format!(
                    "Approved PRs open for a day or more. Move each on; an open `co block` on its task that links the PR \
                     stops its line:\n{lines}"
                );
                Tell::notice(to, text, Wake::Ride)
            })
            .collect())
    }
}
