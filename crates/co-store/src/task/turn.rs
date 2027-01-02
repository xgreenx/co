//! A PR's thread on its task, the ballots that count at a head, and whose turn it is.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    iter,
    ptr,
    rc::Rc,
    time::Duration,
};

use co_core::{
    At,
    Body,
    ChangeName,
    ChangeOpened,
    DEVELOPER,
    Decision,
    Designs,
    Event,
    Group,
    Groups as _,
    Leftover,
    MANAGER,
    Mend,
    Message,
    NamesChange,
    PullRequestRef,
    PushRef,
    Raised,
    Refusal,
    RoleKey,
    Scope,
    Severity,
    Sha,
    ShortSha,
    Stored,
    Subject,
    TEAM_LEAD,
    Tags,
    Verdict,
    VerdictAct,
};
use co_github::Step;
use co_sys::Used;
use indexmap::{
    IndexMap,
    IndexSet,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Carries,
    Needed,
    Needs,
    NoCarry,
    Of,
    Task,
    Voice,
};
use crate::{
    called::called,
    plan::{
        Does,
        Mover,
    },
    roster::Seating,
};

/// How many since-reads in a row from a reviewer's last read of the whole change it may give before it reads the whole
/// change again.
pub const SINCE_LINKS: usize = 3;
/// The share of a PR's whole patch that run of since-reads may reach before the reviewer reads the whole change again.
pub const SINCE_SHARE: f64 = 0.3;

/// An entry of a PR's thread: a message or a verdict on it, with the event that wrote it.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'t> {
    /// The event.
    pub event: &'t Event,
    said: Said<'t>,
    /// Whether the PR's recorded author of the time wrote it; false outside [`Task::thread`], which alone knows.
    own: bool,
    /// The act that speaks in it. A line that names none is the word on the work where its writer wrote the PR or a part of
    /// it; a review outside [`Task::thread`].
    act: VerdictAct,
    /// Whether its writer wrote a part of the PR; false outside [`Task::thread`].
    part: bool,
    /// Whether its change went from another commit then, so its writer was shown another difference; false outside
    /// [`Task::thread`].
    rebased: bool,
    /// Where in the thread the review stands that took this one's place; none outside [`Task::thread`].
    successor: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
enum Said<'t> {
    Message(&'t Message),
    Verdict(&'t Verdict),
}

impl<'t> Entry<'t> {
    pub(crate) fn of(event: &'t Event) -> Option<Entry<'t>> {
        let said = match &event.body {
            Body::Message(message) => Said::Message(message),
            Body::Verdict(verdict) => Said::Verdict(verdict),
            _ => return None,
        };
        Some(Entry {
            event,
            said,
            own: false,
            act: VerdictAct::Review,
            part: false,
            rebased: false,
            successor: None,
        })
    }

    /// The subject whose thread `event` stands in, a PR's link among its messages and verdicts.
    pub(crate) fn threaded(event: &'t Event, task: &Task) -> Option<Subject> {
        match &event.body {
            Body::ChangeOpened(opened) => Some(Subject::Change(opened.change)),
            Body::PrLinked(linked) => Some(linked.url.of(task).first().subject()),
            _ => Entry::of(event)
                .map(|entry| entry.subject().of(task).first().into_owned()),
        }
    }

    /// Whether it is the entry that recorded `verdict`, and not one that says the same.
    pub fn records(&self, verdict: &Verdict) -> bool {
        self.verdict().is_some_and(|own| ptr::eq(own, verdict))
    }

    /// The PR or other subject it is on.
    pub fn subject(&self) -> &'t Stored<Subject> {
        match self.said {
            Said::Message(message) => &message.subject,
            Said::Verdict(verdict) => &verdict.subject,
        }
    }

    /// The commit it names.
    pub fn sha(&self) -> Option<&'t Sha> {
        match self.said {
            Said::Message(message) => Some(&message.sha),
            Said::Verdict(verdict) => verdict.sha.as_ref(),
        }
    }

    /// The review groups it recorded the PR requires.
    pub fn required(&self) -> &'t [Group] {
        match self.said {
            Said::Message(message) => &message.required,
            Said::Verdict(verdict) => &verdict.required,
        }
    }

    /// The position its writer wrote in.
    pub fn role(&self) -> &'t RoleKey {
        match self.said {
            Said::Message(message) => &message.role,
            Said::Verdict(verdict) => &verdict.role,
        }
    }

    /// The name its writer signed with; empty for none.
    pub fn name(&self) -> &'t str {
        match self.said {
            Said::Message(message) => &message.name,
            Said::Verdict(verdict) => &verdict.name,
        }
    }

    /// Whether the author that the PR had when it was written wrote it, but for a review apart from the work; false outside
    /// [`Task::thread`].
    pub fn is_own(&self) -> bool {
        self.own
    }

    /// The verdict it is, if it is one.
    pub fn verdict(&self) -> Option<&'t Verdict> {
        match self.said {
            Said::Message(_) => None,
            Said::Verdict(verdict) => Some(verdict),
        }
    }

    /// The verdict it is, where that counts: one given beside the seats, or by a member who wrote a part of the change,
    /// fills no place and holds no merge.
    pub fn counted(&self) -> Option<&'t Verdict> {
        self.verdict()
            .filter(|verdict| verdict.beside.is_none() && !self.part)
    }

    /// The review it is: a verdict that counts, given by another than the change's author of the time.
    pub fn review(&self) -> Option<&'t Verdict> {
        self.counted().filter(|_| !self.own)
    }

    /// Where in the thread the first review stands that another member of its role gave after it: that one speaks for the
    /// role since. None for the role's last reader, for the author's own verdict and for a manager's.
    pub fn successor(&self) -> Option<usize> {
        self.successor
    }

    /// Whether no other member of its role took its place among the thread's first `until` entries.
    pub(crate) fn stands(&self, until: usize) -> bool {
        self.successor.is_none_or(|at| at >= until)
    }
}

/// Verdicts read together: the review groups they leave unapproved.
#[derive(Clone, Debug, Default)]
pub struct Cast<'v>(pub Vec<&'v Verdict>);

impl<'v> Cast<'v> {
    /// The groups no verdict approves with every one of `checks` among its checks.
    pub fn unmet(&self, groups: &[Group], checks: &[String]) -> Vec<Group> {
        let counts = |v: &Verdict, group: &Group| {
            v.role.meets(group)
                && v.decision == Decision::Approve
                && checks.iter().all(|c| v.checks.contains(c))
        };
        groups
            .iter()
            .filter(|group| !self.0.iter().any(|v| counts(v, group)))
            .cloned()
            .collect()
    }

    /// The required groups below the team lead with no verdict here.
    pub fn silent(&self, required: &[Group]) -> Vec<Group> {
        required
            .iter()
            .filter(|g| !g.iter().any(|r| r == TEAM_LEAD || r == MANAGER))
            .filter(|g| !self.0.iter().any(|v| v.role.meets(g)))
            .cloned()
            .collect()
    }
}

/// A reviewer's read of a PR since the head of its own last typed verdict, as co measured it.
#[derive(Clone, Copy, Debug)]
pub struct SinceSize<'r> {
    /// The PR.
    pub pr: &'r ChangeName,
    /// Who reads it.
    pub voice: Voice<'r>,
    /// The role it reads in.
    pub role: &'r RoleKey,
    /// The size of the tree diff it reads.
    pub diff_bytes: u64,
    /// The size of the PR's whole patch.
    pub patch_bytes: u64,
}

/// How long the first `changes` at a commit wait for the seats that are still open.
pub const ROUND: Duration = Duration::from_secs(15 * 60);

/// How long the newest `changes` at a commit rest before the author hears of them: their reviewer reads the thread once they
/// are recorded, and may take a finding back.
pub const TAKE_BACK: Duration = Duration::from_secs(2 * 60);

/// What whoever goes on with a request that its reviewers sent back begins with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handover {
    /// What is still to do.
    pub left: String,
    /// Where its author's work stands: the commit, the clone and what is not committed there; empty where none was found.
    pub done: String,
    /// The branch of origin with that commit.
    pub branch: Option<PushRef>,
}

/// What came of a request that its reviewers sent back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandedOver {
    /// Its author mends it.
    Stays,
    /// Its rows are free now, and whoever takes one goes on with it.
    Now,
    /// They were let go before, and nobody took them yet.
    Before,
}

/// What the review of a PR waits for at its head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asks {
    /// The approve of these groups, and nothing beside it.
    Missing(Vec<Group>),
    /// Its author's own review.
    Own,
    /// The team lead's word on `changes` given after its approve.
    Lead,
    /// The verdict of these positions, whose `changes` the team lead approved over or its author answered without a push.
    Again(Vec<Group>),
    /// Its author's answer to `changes`.
    Changes {
        /// When the first were given.
        first: At,
        /// The seats without a verdict, which may ask for more.
        silent: Vec<Group>,
    },
}

impl Asks {
    /// Whose move that is at `now`. `changes` are the author's once the round is over, so that one push answers them all.
    pub fn mover(&self, now: At) -> Mover {
        match self {
            Asks::Missing(groups) | Asks::Again(groups) => {
                Mover::Reviewers(groups.clone())
            }
            Asks::Own => Mover::Author(Does::Review),
            Asks::Lead => Mover::Lead,
            Asks::Changes { first, silent } => {
                let over = Timestamp::from(*first) + ROUND <= Timestamp::from(now);
                match over || silent.is_empty() {
                    true => Mover::Author(Does::Answer),
                    false => Mover::Reviewers(silent.clone()),
                }
            }
        }
    }
}

/// What the thread of an open PR waits for, since when, at which commit, whom to wake, and the review groups still missing
/// an approval at that commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// What its review waits for; none once every review it needs is in.
    pub asks: Option<Asks>,
    /// When the turn began: the thread's last entry, else the link.
    pub since: At,
    /// The PR's head in its thread.
    pub sha: Option<Sha>,
    /// The members to wake.
    pub notify: Vec<String>,
    /// The review groups missing an approval at the head.
    pub missing: Vec<Group>,
    /// The positions whose `changes` came after the team lead's approve at this head: the lead decides the round on
    /// them.
    pub decide: Vec<String>,
}

impl Turn {
    fn new(asks: Option<Asks>, since: At, sha: Option<&Sha>, notify: &[&str]) -> Turn {
        Turn {
            asks,
            since,
            sha: sha.cloned(),
            notify: notify.iter().map(|m| (*m).to_owned()).collect(),
            missing: Vec::new(),
            decide: Vec::new(),
        }
    }

    fn missing(self, missing: &[Group]) -> Turn {
        Turn {
            missing: missing.to_vec(),
            ..self
        }
    }

    /// Whether every review it needs is in, so that nothing but its merge is left to do.
    pub fn is_complete(&self) -> bool {
        self.asks.is_none()
    }

    /// Whose move the thread tells at `now`; none once every review is in, since who merges it, or whether it merges by
    /// itself, stands in no thread.
    pub fn mover(&self, now: At) -> Option<Mover> {
        self.asks.as_ref().map(|asks| asks.mover(now))
    }

    /// Review groups as people read them, by what the company calls each role: `a/b, c`.
    pub fn positions(groups: &[Group]) -> String {
        let named: Vec<String> = groups
            .iter()
            .map(|group| {
                let called: Vec<String> =
                    group.iter().map(|role| called(role).to_string()).collect();
                called.join("/")
            })
            .collect();
        named.join(", ")
    }
}

/// How a required review group stands at a PR's head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Seated {
    /// A member's latest verdict there approves, and none asks for changes.
    Approved,
    /// A member's latest verdict there asks for changes.
    Changes,
    /// No verdict there yet.
    Waiting,
}

co_core::named!(Seated);

/// A review group a PR requires at its latest head, approved there, sent back or waiting, and who holds it: the
/// members whose verdict there counts for it, else the members it falls to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    /// The group.
    pub group: Group,
    /// How it stands.
    pub state: Seated,
    /// Who holds it.
    pub holders: Vec<String>,
    /// When its wait began: the first thread entry at the head, or at the earliest earlier head the head carries
    /// so a merge of the base keeps it and a new head the carry does not reach starts it again.
    pub since: At,
}

/// A verdict that still holds an open finding.
#[derive(Clone, Debug)]
pub struct Earlier<'t> {
    /// When it was given.
    pub at: At,
    /// The verdict.
    pub verdict: &'t Verdict,
    /// The numbers of its findings that are open.
    pub open: Vec<usize>,
}

impl Earlier<'_> {
    /// Which findings of the verdict that `member` gave at the time are among `open`; all of one whose findings say no
    /// severity, where it `stands`.
    fn numbers(
        open: &[OpenFinding<'_>],
        member: &str,
        (at, verdict): (At, &Verdict),
        stands: bool,
    ) -> Vec<usize> {
        let is_open = |number: usize| {
            open.iter().any(|one| {
                let Raised {
                    by,
                    at: given,
                    finding,
                } = &one.raised;
                by == member && *given == at && *finding == number
            })
        };
        let numbered = (1..).zip(&verdict.findings);
        numbered
            .filter(|(number, tags)| match tags.severity {
                Some(_) => is_open(*number),
                None => stands,
            })
            .map(|(number, _)| number)
            .collect()
    }
}

/// A finding that is still open on a PR.
#[derive(Clone, Debug)]
pub struct OpenFinding<'t> {
    /// Which one it is.
    pub raised: Raised,
    /// How severe its reviewer calls it.
    pub severity: Severity,
    /// What becomes of it: [`Mend::Now`] or [`Mend::Later`].
    pub mend: Mend,
    /// The verdict that raised it.
    pub verdict: &'t Verdict,
    /// The act that speaks in that verdict.
    pub act: VerdictAct,
    /// Where it is and what is wrong there.
    pub tags: &'t Tags,
}

/// A reviewer's `changes` that stands on a PR.
#[derive(Clone, Copy, Debug)]
pub struct Asking<'t> {
    /// Who gave it.
    pub member: &'t str,
    /// When.
    pub at: At,
    /// What it says.
    pub verdict: &'t Verdict,
}

/// A PR head that reviewers sent back: when the last change request there was recorded, and by which positions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    /// The head.
    pub sha: Option<Sha>,
    /// When the last change request there was recorded.
    pub at: At,
    /// The positions that sent it back, in the order they first did.
    pub by: Vec<String>,
}

impl Task {
    /// The messages and verdicts on a PR, in the order written. The verdicts of the push it was opened from stand among
    /// them where they count ([`Task::pushed`]), but for those of a member who wrote a part of the PR,
    /// by a row of any task that was read with this one.
    pub fn thread(&self, on: &Subject) -> Vec<Entry<'_>> {
        let named = self.first_name(on);
        let on = named.as_ref();
        let change = on.change();
        // Its author's own verdict is the self-review, which counts as that.
        let by = change
            .as_ref()
            .and_then(|change| self.self_reviewer(change));
        let part = |member: &str| {
            by != Some(member)
                && change
                    .as_ref()
                    .is_some_and(|change| self.knows_writer(change, member))
        };
        let mut author = None;
        let mut base = None;
        let mut thread: Vec<Entry<'_>> = Vec::new();
        let on_it = self.threads.get(on).into_iter().flatten();
        for event in on_it.filter_map(|&index| self.events.get(index)) {
            let member = self.member_id(&event.session);
            if let Body::ChangeOpened(opened) = &event.body
                && base.replace(&opened.base) != Some(&opened.base)
            {
                thread.iter_mut().for_each(|entry| entry.rebased = true);
            }
            match Entry::of(event) {
                Some(entry) if *entry.subject().of(self).first() == *on => {
                    let named = entry.verdict().and_then(|verdict| verdict.act);
                    let reviews = named == Some(VerdictAct::Review);
                    let own = !reviews && author == Some(member);
                    let part = !reviews && part(member);
                    let act = named.unwrap_or(match part || by == Some(member) {
                        true => VerdictAct::Work,
                        false => VerdictAct::Review,
                    });
                    thread.push(Entry {
                        own,
                        act,
                        part,
                        ..entry
                    })
                }
                Some(entry) => {
                    let wrote = |change: &ChangeName| self.knows_writer(change, member);
                    if !change.as_ref().is_some_and(wrote) {
                        thread.push(entry);
                    }
                }
                None => author = Some(member),
            }
        }
        if let Some(change) = &change {
            self.succeed(change, &mut thread);
        }
        thread
    }

    /// Tells each review of `change` in `thread` which one took its place: one member of a role reads a change at a time,
    /// and the last one speaks for the role.
    fn succeed(&self, change: &ChangeName, thread: &mut [Entry<'_>]) {
        let author = self.self_reviewer(change);
        // By role, the member whose reviews in a row were seen last from the end, where these begin, and what follows them.
        let mut rows: HashMap<&str, (&str, usize, Option<usize>)> = HashMap::new();
        for (at, entry) in thread.iter_mut().enumerate().rev() {
            let Some((member, role)) = self.reads(author, entry) else {
                continue;
            };
            let next = match rows.get(role) {
                Some(&(same, _, next)) if same == member => next,
                Some(&(_, first, _)) => Some(first),
                None => None,
            };
            entry.successor = next;
            rows.insert(role, (member, at, next));
        }
    }

    /// The member and role whose review of a change by `author` the entry is; none for the author's own verdict, one given
    /// beside the seats, and a manager's, which holds the merge until its giver ends it.
    fn reads<'t>(
        &'t self,
        author: Option<&str>,
        entry: &Entry<'t>,
    ) -> Option<(&'t str, &'t str)> {
        let verdict = entry.counted()?;
        let voice = self.voice(entry);
        let own = author.is_some() && (entry.own || voice.is_authors(author));
        let reads = !own && verdict.role != *MANAGER;
        reads.then_some((voice.member, verdict.role.as_str()))
    }

    /// The member that speaks for `role` on `change`, with its last verdict there: at `sha`, or at any commit where none is
    /// given.
    pub fn reader_at(
        &self,
        change: &impl NamesChange,
        role: &RoleKey,
        sha: Option<&Sha>,
    ) -> Option<(&str, &Verdict)> {
        let author = self.self_reviewer(change);
        let mut thread = self.thread(&change.subject()).into_iter().rev();
        thread.find_map(|entry| {
            let (member, as_role) = self.reads(author, &entry)?;
            let verdict = entry.verdict()?;
            let there = as_role == role.as_str()
                && sha.is_none_or(|sha| verdict.sha.as_ref() == Some(sha));
            (there && entry.successor.is_none()).then_some((member, verdict))
        })
    }

    /// Whether `entry` was written by its PR's recorded author, whom another member has replaced since.
    fn replaced(&self, entry: &Entry<'_>) -> bool {
        let writer = self.member_id(&entry.event.session);
        entry.own
            && entry
                .subject()
                .of(self)
                .first()
                .change()
                .is_some_and(|change| {
                    self.self_reviewer(&change)
                        .is_some_and(|author| author != writer)
                })
    }

    /// Whether `member` reviews a PR: its author's peer, or the member of a verdict there given while another was the
    /// PR's recorded author.
    pub fn is_reviewer(&self, pr: &impl NamesChange, member: &str) -> bool {
        let peer = self
            .binds
            .get(member)
            .is_some_and(|author| self.prs.get(pr) == Some(author));
        peer || self.thread(&pr.subject()).iter().any(|entry| {
            entry.verdict().is_some()
                && !entry.own
                && !entry.part
                && self.member_id(&entry.event.session) == member
        })
    }

    /// Whether a PR's recorded author gave its self-review: a verdict there of its own. Typed fields in a position whose
    /// review the PR needs are a seat's review, by a member who linked a PR that is not its own. A developer's are not: each
    /// PR asks one of its author's peers.
    pub fn self_reviewed(&self, pr: &impl NamesChange) -> bool {
        let thread = self.thread(&pr.subject());
        let is_seat = |role: &RoleKey| {
            let mut needed = thread.iter().flat_map(Entry::required).flatten();
            role != DEVELOPER && needed.any(|held| role == held.as_str())
        };
        thread.iter().any(|entry| {
            let own = entry
                .verdict()
                .is_some_and(|verdict| verdict.read.is_none() || !is_seat(&verdict.role));
            own && entry.own && !self.replaced(entry)
        })
    }

    /// Whose word `entry` of [`Task::thread`] is.
    pub fn voice<'t>(&'t self, entry: &Entry<'t>) -> Voice<'t> {
        Voice {
            member: self.member_id(&entry.event.session),
            act: entry.act,
        }
    }

    /// Who gave the verdicts in `thread`, which is that of `change`, for its seat of `group`, the newest first, each with when: none
    /// of its author's as that.
    pub fn gave<'t>(
        &'t self,
        (change, group): (&'t impl NamesChange, &'t Group),
        thread: &'t [Entry<'t>],
    ) -> impl Iterator<Item = (&'t str, At)> {
        let author = self.self_reviewer(change);
        let given = thread.iter().rev().filter(move |entry| {
            let voice = self.voice(entry);
            let own = voice.act == VerdictAct::Work && author == Some(voice.member);
            let counted = entry.counted();
            counted.is_some_and(|verdict| verdict.role.is_in(group)) && !own
        });
        given.map(|entry| (self.member_id(&entry.event.session), entry.event.at))
    }

    /// Who speaks in `entry`'s verdict, and its position; none for a message.
    fn seat<'t>(&'t self, entry: &Entry<'t>) -> Option<(Voice<'t>, &'t str)> {
        let verdict = entry.verdict()?;
        Some((self.voice(entry), verdict.role.as_str()))
    }

    /// The commit that entered the thread last as the PR's head. An entry names the groups only when its commit is
    /// the live head, so a word on an older commit moves nothing back. A thread that names none has its newest.
    pub fn head<'t>(thread: &[Entry<'t>]) -> Option<&'t Sha> {
        let named: IndexSet<Option<&Sha>> = thread
            .iter()
            .filter(|entry| !entry.required().is_empty())
            .map(Entry::sha)
            .collect();
        let named = if named.is_empty() {
            thread.iter().map(Entry::sha).collect()
        } else {
            named
        };
        named.last().copied().flatten()
    }

    /// The head of `on`, whose thread is `thread`: that of a change is the commit its author opened it at last, until a
    /// pull request shows it.
    pub fn head_of<'t>(&'t self, on: &Subject, thread: &[Entry<'t>]) -> Option<&'t Sha> {
        self.unshown(on)
            .map(|opened| &opened.head)
            .or_else(|| Task::head(thread))
    }

    /// The change that `on` names, as its author opened it last; none once a pull request shows it, and for any other
    /// subject.
    pub fn unshown(&self, on: &Subject) -> Option<&ChangeOpened> {
        let Subject::Change(number) = on else {
            return None;
        };
        let shown = self.shown.values().any(|one| one == number);
        self.changes.get(number).filter(|_| !shown)
    }

    /// Whether `pr` waits for its author's own verdict before its reviewers: not one of an outside author, nor a change
    /// that no pull request shows, which its author opens once it is ready.
    fn starts_with_its_author(&self, pr: &impl NamesChange) -> bool {
        !self.outside.contains_key(pr) && self.unshown(&pr.subject()).is_none()
    }

    /// The review groups of the tags standing on a PR.
    pub fn tagged_groups(&self, pr: &impl NamesChange) -> Vec<&Group> {
        let tagged = self.tagged.get(pr).into_iter();
        tagged.flat_map(|by| by.values().flatten()).collect()
    }

    /// Whether the member of `session` handed in the open design of `row`, by a verdict of its own, and no reader asked for
    /// changes since.
    pub fn has_handed_in(&self, row: &str, session: &str) -> bool {
        self.open_requests_of(row, Of::Design).any(|design| {
            let thread = self.thread(&design.subject());
            let mut given = thread
                .iter()
                .rev()
                .filter(|entry| entry.verdict().is_some());
            // From the newest one back: its own ends the search, and the last word of a reader that asks for `changes` gives it
            // work again.
            let mut readers = BTreeSet::new();
            let last = given.find(|entry| {
                let by = self.member_id(&entry.event.session);
                let asks = |one: &Verdict| one.decision == Decision::Changes;
                by == session || (readers.insert(by) && entry.verdict().is_some_and(asks))
            });
            last.is_some_and(|last| self.member_id(&last.event.session) == session)
        })
    }

    /// The sessions of those who are to have no part in `pr`, the design of a row, neither writing nor reading it.
    pub fn design_without(&self, pr: &PullRequestRef) -> BTreeSet<String> {
        let tags = self.events.iter().filter_map(|event| match &event.body {
            Body::PrTagged(tagged) if Designs::is_seat(&tagged.importance) => {
                Some(tagged)
            }
            _ => None,
        });
        let of_it =
            tags.filter(|tagged| self.is_one(pr, tagged.url.of(self).first().as_ref()));
        of_it.flat_map(|tagged| tagged.without.clone()).collect()
    }

    /// The roles that read `pr`, the design of a row, once it is ready; none for any other request.
    pub fn design_seats(&self, pr: &PullRequestRef) -> Vec<&Group> {
        let tagged = self.tagged.get(pr).into_iter().flatten();
        let seats = tagged.filter(|(tag, _)| Designs::is_seat(tag));
        seats.flat_map(|(_, groups)| groups).collect()
    }

    /// The review groups a PR requires at a commit: those the latest entry there that names any recorded, and the
    /// groups of the tags standing now; none while no entry there recorded any. A PR's merge takes no manager verdict
    /// so a manager group an entry recorded under the earlier rules is not required.
    pub fn required_at(
        &self,
        on: &Subject,
        thread: &[Entry<'_>],
        sha: Option<&Sha>,
    ) -> Vec<Group> {
        let Some(recorded) = thread
            .iter()
            .rev()
            .find(|entry| entry.sha() == sha && !entry.required().is_empty())
        else {
            return Vec::new();
        };
        let change = self.first_name(on).change();
        let tagged = change.iter().flat_map(|name| self.tagged_groups(name));
        let groups: Vec<Group> =
            recorded.required().iter().chain(tagged).cloned().collect();
        groups
            .narrowest()
            .into_iter()
            .filter(|group| !(change.is_some() && *group == [MANAGER]))
            .collect()
    }

    /// The role that decides a round of `pr`: the team lead, or the manager where the last verdict was given in a company
    /// without one.
    pub fn judge(&self, pr: &impl NamesChange) -> &'static str {
        let last = self
            .thread(&pr.subject())
            .iter()
            .rev()
            .find_map(Entry::verdict);
        if last.is_some_and(|verdict| verdict.unled) {
            MANAGER
        } else {
            TEAM_LEAD
        }
    }

    /// What `file`, the thread of `on` in the task's folder, holds of each entry, from its heading on. One is found by its time and
    /// its position: whoever wrote it may have another name since.
    pub fn thread_texts<'t, 'f>(
        &'t self,
        on: &Subject,
        file: &'f str,
    ) -> Vec<(Entry<'t>, &'f str)> {
        let mut found: Vec<(Entry<'t>, usize)> = Vec::new();
        for entry in self.thread(on) {
            let from = found.last().map_or(0, |(_, at)| at + 1);
            let heading = format!("\n## {} · {} (", entry.event.at, entry.role());
            let at = file.get(from..).and_then(|rest| rest.find(&heading));
            found.extend(at.map(|at| (entry, from + at + 1)));
        }
        let ends = found.iter().skip(1).map(|(_, at)| *at).chain([file.len()]);
        let ends: Vec<usize> = ends.collect();
        let texts = found.into_iter().zip(ends);
        texts
            .map(|((entry, at), end)| (entry, file[at..end].trim_end()))
            .collect()
    }

    /// The line an entry of a PR's thread starts with: when, who, at which commit, and a verdict's decision.
    pub fn heading(&self, entry: &Entry<'_>) -> String {
        let session = &entry.event.session;
        let who = match entry.name() {
            "" => self
                .names
                .get(self.member_id(session))
                .map_or(session.as_str(), String::as_str),
            name => name,
        };
        let sha = entry.sha().map_or("", ShortSha::short_sha);
        let verdict = entry
            .verdict()
            .map(|v| {
                format!(
                    " · {}{}{}{}{}",
                    v.decision,
                    Verdict::claims(&v.checks),
                    v.place(),
                    v.basis(),
                    v.given_on()
                )
            })
            .unwrap_or_default();
        format!(
            "## {} · {} ({who}) at {sha}{verdict}",
            entry.event.at,
            entry.role()
        )
    }

    /// The members who review a PR for these groups: a peer developer only when bound to the PR's author.
    pub fn reviewers(&self, pr: &impl NamesChange, groups: &[Group]) -> Vec<&str> {
        let author = self.prs.get(pr);
        self.members
            .iter()
            .filter(|(member, role)| {
                groups.iter().any(|g| g.contains(role))
                    && Some(*member) != author
                    && (*role != DEVELOPER || self.binds.get(*member) == author)
            })
            .map(|(member, _)| member.as_str())
            .collect()
    }

    /// Each head of a PR that a member other than its author at the time sent back, in the order first sent back. The
    /// member who linked an outside person's PR is not its author.
    pub fn rounds(&self, pr: &impl NamesChange) -> Vec<Round> {
        let authored = self.self_reviewer(pr).is_some();
        let mut heads: IndexMap<Option<&Sha>, Round> = IndexMap::new();
        for entry in self.thread(&pr.subject()) {
            let Some(verdict) = entry.counted() else {
                continue;
            };
            if verdict.decision != Decision::Changes || (authored && entry.own) {
                continue;
            }
            let sha = verdict.sha.as_ref();
            let mut by = heads
                .get(&sha)
                .map(|round| round.by.clone())
                .unwrap_or_default();
            if !verdict.role.is_in(&by) {
                by.push(verdict.role.to_string());
            }
            let round = Round {
                sha: verdict.sha.clone(),
                at: entry.event.at,
                by,
            };
            heads.insert(sha, round);
        }
        heads.into_values().collect()
    }

    /// The member whose verdict on the subject came first, which `Company.verdict` admits only as an author's
    /// self-review. A subject without a verdict has none.
    pub fn requester(&self, subject: &Subject) -> Option<&str> {
        let first = self
            .thread(subject)
            .into_iter()
            .find(|entry| entry.verdict().is_some())?;
        Some(self.member_id(&first.event.session))
    }

    /// The verdicts of `voice` in `role` on a PR, oldest first.
    pub fn verdicts_of(
        &self,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> Vec<&Verdict> {
        self.given(pr, voice, role)
            .map(|(_, verdict)| verdict)
            .collect()
    }

    /// When `voice` gave each verdict in `role` on a PR, in the order they were recorded.
    pub fn verdict_times(
        &self,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> Vec<At> {
        self.given(pr, voice, role).map(|(at, _)| at).collect()
    }

    /// Each verdict `voice` gave in `role` on a PR, with when, oldest first.
    fn given(
        &self,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> impl Iterator<Item = (At, &Verdict)> {
        let own = self.thread(&pr.subject()).into_iter();
        own.filter(move |entry| self.voice(entry) == voice)
            .filter_map(|entry| Some((entry.event.at, entry.verdict()?)))
            .filter(move |(_, verdict)| verdict.role == *role)
    }

    /// The verdicts of `voice` in `role` on a PR that still hold an open finding, oldest first: its next typed verdict judges
    /// each. The findings of a `changes` from before a finding said how severe it is are open while that is its last word.
    pub fn prior(
        &self,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> Vec<Earlier<'_>> {
        let open = self.open_findings(pr);
        let given: Vec<(At, &Verdict)> = self.given(pr, voice, role).collect();
        let thread = self.thread(&pr.subject());
        let lifted = |at: At| {
            let mut verdicts = thread.iter().filter_map(Entry::verdict);
            verdicts.any(|v| v.role == *role && v.lifts.get(voice.member) == Some(&at))
        };
        let newest = given.len();
        let earlier = (1..).zip(given).map(|(nth, (at, verdict))| {
            let stands =
                nth == newest && verdict.decision == Decision::Changes && !lifted(at);
            Earlier {
                at,
                verdict,
                open: Earlier::numbers(&open, voice.member, (at, verdict), stands),
            }
        });
        earlier.filter(|one| !one.open.is_empty()).collect()
    }

    /// What `one`, another member's verdict on a PR, still leaves open.
    pub fn left_by<'t>(&self, pr: &impl NamesChange, one: &Asking<'t>) -> Earlier<'t> {
        let Asking {
            member,
            at,
            verdict,
        } = *one;
        let stands = verdict.decision == Decision::Changes;
        let open = self.open_findings(pr);
        Earlier {
            at,
            verdict,
            open: Earlier::numbers(&open, member, (at, verdict), stands),
        }
    }

    /// The findings on a PR that say how severe they are and that no later verdict judged and no row of a plan holds, without
    /// those that their reviewer leaves as they are.
    pub fn open_findings(&self, pr: &impl NamesChange) -> Vec<OpenFinding<'_>> {
        let mut open: Vec<OpenFinding<'_>> = Vec::new();
        for entry in self.thread(&pr.subject()) {
            let Some(verdict) = entry.verdict() else {
                continue;
            };
            // What it judges was raised before it: a member's next verdict may come in the same second.
            open.retain(|one| {
                verdict
                    .judged
                    .iter()
                    .all(|judged| judged.raised != one.raised)
            });
            for (number, tags) in (1..).zip(&verdict.findings) {
                if let (Some(severity), Some(mend)) = (tags.severity, tags.mends())
                    && mend != Mend::Leave
                {
                    let raised = Raised {
                        by: self.member_id(&entry.event.session).to_owned(),
                        at: entry.event.at,
                        finding: number,
                    };
                    open.push(OpenFinding {
                        raised,
                        severity,
                        mend,
                        verdict,
                        act: entry.act,
                        tags,
                    });
                }
            }
        }
        if let Some(held) = self.left_over.get(pr) {
            open.retain(|one| !held.contains(&one.raised));
        }
        open
    }

    /// [`Task::open_findings`] of `pr`, and those of each change that went onto its branch: its merge is theirs.
    pub fn kept_findings(&self, pr: &impl NamesChange) -> Vec<OpenFinding<'_>> {
        let pr = pr.name();
        let mut one = vec![pr.clone()];
        let mut open = Vec::new();
        let mut at = 0;
        while let Some(change) = one.get(at).cloned() {
            open.extend(self.open_findings(&change));
            let went = self.went_into.iter();
            let went = went.filter(|(_, into)| self.is_one(*into, &change));
            let new: Vec<ChangeName> = went
                .map(|(own, _)| own.clone())
                .filter(|own| one.iter().all(|had| !self.is_one(own, had)))
                .collect();
            one.extend(new);
            at += 1;
        }
        if let Some(held) = self.left_over.get(&pr) {
            open.retain(|one| !held.contains(&one.raised));
        }
        open
    }

    /// The change whose merge brings `change`: the one it went into, and so on, else itself.
    pub(crate) fn merges_with(&self, change: ChangeName) -> ChangeName {
        let mut passed = vec![change];
        while let Some(into) = passed.last().and_then(|last| self.went_into.get(last)) {
            if passed.iter().any(|had| self.is_one(had, into)) {
                break;
            }
            passed.push(into.clone());
        }
        passed.swap_remove(passed.len() - 1)
    }

    /// The lines that say which findings a row of a plan holds, in order: a row that took more later has several.
    pub fn held_in_rows(&self) -> impl Iterator<Item = &Leftover> {
        let events = self.held.iter().filter_map(|&at| self.events.get(at));
        events.filter_map(|event| match &event.body {
            Body::Leftover(held) => Some(&**held),
            _ => None,
        })
    }

    /// The verdicts in `role` on a PR of other members than its author that leave a finding open and are no standing
    /// `changes`: whoever reads in that role may judge them.
    pub fn leaving(&self, pr: &impl NamesChange, role: &RoleKey) -> Vec<Asking<'_>> {
        let author = self.self_reviewer(pr);
        let asking = self.asking(pr, role);
        let open = self.open_findings(pr);
        let mut leaving: Vec<Asking<'_>> = Vec::new();
        for entry in self.thread(&pr.subject()) {
            let Some(verdict) = entry.verdict().filter(|one| one.role == *role) else {
                continue;
            };
            let member = self.member_id(&entry.event.session);
            let at = entry.event.at;
            let is_open = open
                .iter()
                .any(|one| one.raised.by == member && one.raised.at == at);
            let asks = asking
                .iter()
                .any(|one| one.member == member && one.at == at);
            if is_open && !asks && !self.voice(&entry).is_authors(author) {
                leaving.push(Asking {
                    member,
                    at,
                    verdict,
                });
            }
        }
        leaving
    }

    /// Each `changes` in `role` that stands on a PR: the last verdict there of the member that speaks for the role, or of
    /// each manager; never of its author.
    pub fn asking(&self, pr: &impl NamesChange, role: &RoleKey) -> Vec<Asking<'_>> {
        let author = self.self_reviewer(pr);
        let mut last: IndexMap<Voice<'_>, Asking<'_>> = IndexMap::new();
        for entry in self.thread(&pr.subject()) {
            let given = entry.counted().filter(|_| entry.successor.is_none());
            let Some(verdict) = given.filter(|verdict| verdict.role == *role) else {
                continue;
            };
            let voice = self.voice(&entry);
            let at = entry.event.at;
            last.insert(
                voice,
                Asking {
                    member: voice.member,
                    at,
                    verdict,
                },
            );
        }
        last.retain(|voice, one| {
            one.verdict.decision == Decision::Changes && !voice.is_authors(author)
        });
        last.into_values().collect()
    }

    /// Each `changes` that stands on a PR, in any role, and says of no finding how severe it is: its words alone tell what it
    /// asks for.
    pub fn asking_in_words(&self, pr: &impl NamesChange) -> Vec<Asking<'_>> {
        let thread = self.thread(&pr.subject());
        let roles: BTreeSet<&RoleKey> = thread
            .iter()
            .filter_map(|entry| Some(&entry.verdict()?.role))
            .collect();
        let asking = roles.into_iter().flat_map(|role| self.asking(pr, role));
        asking
            .filter(|one| {
                one.verdict
                    .findings
                    .iter()
                    .all(|tags| tags.severity.is_none())
            })
            .collect()
    }

    /// Whether the last verdict of `voice` in `role` on a PR approves what its one before asked to change.
    pub fn corrected(
        &self,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> bool {
        matches!(
            self.verdicts_of(pr, voice, role).as_slice(),
            [.., before, last] if before.decision == Decision::Changes && last.decision == Decision::Approve
        )
    }

    /// Why `read` cannot stand for a read of the whole change, or none. Past [`SINCE_LINKS`] since-reads
    /// in a row from the member's last typed read of the whole change, or past [`SINCE_SHARE`] of the whole patch over
    /// that run of reads, this one included, it reads the whole change again. A verdict that read nothing, as an
    /// approve agreeing with the team lead, neither breaks the run nor starts one. Counted from the verdict events
    /// alone.
    pub fn since_refusal(&self, read: &SinceSize<'_>) -> Option<Refusal> {
        let SinceSize {
            pr,
            voice,
            role,
            diff_bytes,
            patch_bytes,
        } = *read;
        let links: Vec<&Verdict> = self
            .verdicts_of(pr, voice, role)
            .into_iter()
            .rev()
            .filter(|v| v.read.is_some())
            .take_while(|v| v.read == Some(Scope::Since))
            .collect();
        if links.len() >= SINCE_LINKS {
            return Some(Refusal::new(format!(
                "{} since-reads since your last read of the whole change: read the whole change",
                links.len()
            )));
        }
        // A sum past u64 is past any share of a u64 patch.
        let read = links
            .iter()
            .fold(diff_bytes, |read, v| read.saturating_add(v.since_bytes));
        // An f64 holds every size below 2^53 bytes exactly.
        if read as f64 > SINCE_SHARE * patch_bytes as f64 {
            return Some(Refusal::new(format!(
                "the changes since your last read of the whole change pass {:.0}% of the PR's patch: read the whole \
                 change",
                SINCE_SHARE * 100.0
            )));
        }
        None
    }

    /// The agreements the task's route asks for that are not yet recorded. They are verdicts on no PR, so they ask no
    /// carry.
    pub fn route_pending(&self) -> Vec<Group> {
        let agree: Vec<Group> = self
            .route
            .iter()
            .flat_map(|route| route.agree.iter().map(|role| vec![role.clone()]))
            .collect();
        let mut carry = NoCarry;
        let Ok(ballots) = self.turns(&mut carry).ballots(&Subject::Route, None, None);
        let votes = ballots.reviews().map(|(_, verdict)| verdict);
        Cast(votes.collect()).unmet(&agree, &[])
    }

    /// Reads the task's PRs with the carries that decide which earlier verdicts count at a commit. Whose turn one is takes
    /// [`Turns::by`] too.
    pub fn turns<'c, C: Carries + ?Sized>(&self, carry: &'c mut C) -> Turns<'_, 'c, C> {
        Turns {
            task: self,
            carry,
            needs: (),
            tallies: HashMap::new(),
        }
    }
}

/// A task read with the carries that decide which earlier verdicts count at a PR's commit: the ballots on its
/// PRs, each PR's turn, and whose move the task waits on. Each read fails with the carry's error, so no answer rests on
/// verdicts it could not tell.
pub struct Turns<'t, 'c, C: Carries + ?Sized, N = ()> {
    pub(crate) task: &'t Task,
    carry: &'c mut C,
    /// What tells which reviews its PRs need now; nothing for who asks of verdicts alone.
    needs: N,
    /// What was counted already: neither the task nor what the carry read changes meanwhile.
    tallies: HashMap<Asked, Rc<Tally<'t>>>,
}

/// What a tally is of: a subject at a commit, with its thread up to an entry.
type Asked = (Subject, Option<Sha>, Option<usize>);

/// A verdict that counts, by its member and position.
type Ballot<'t> = ((Voice<'t>, &'t str), &'t Verdict);

/// The verdicts that count on a subject at a commit, the last one given last. The author's word on its own change is no
/// review, so whoever reads them names whose it takes.
#[derive(Clone, Debug, Default)]
pub struct Ballots<'t> {
    cast: IndexMap<(Voice<'t>, &'t str), &'t Verdict>,
    /// Whose word on the subject is its author's.
    author: Option<&'t str>,
}

impl<'t> Ballots<'t> {
    /// The reviews alone.
    pub fn reviews(&self) -> impl DoubleEndedIterator<Item = Ballot<'t>> {
        self.everyones()
            .filter(|((voice, _), _)| !voice.is_authors(self.author))
    }

    /// The author's word alone.
    pub fn authors(&self) -> impl DoubleEndedIterator<Item = Ballot<'t>> {
        self.everyones()
            .filter(|((voice, _), _)| voice.is_authors(self.author))
    }

    /// The reviews and the author's word.
    pub fn everyones(&self) -> impl DoubleEndedIterator<Item = Ballot<'t>> {
        self.cast.iter().map(|(seat, verdict)| (*seat, *verdict))
    }

    /// The verdict of one voice in one position.
    pub fn of(&self, seat: &(Voice<'_>, &str)) -> Option<&'t Verdict> {
        self.cast.get(seat).copied()
    }
}

/// What a request's verdicts come to at a commit.
#[derive(Default)]
pub(crate) struct Tally<'t> {
    /// Those that count there by what was read.
    pub(crate) whole: Ballots<'t>,
    /// The approves given at another commit, each with what the request changes otherwise since.
    pub(crate) stepped: IndexMap<(Voice<'t>, &'t str), (&'t Verdict, Step)>,
}

/// Members' seats, each a member in a position.
type Seats<'t> = IndexSet<(Voice<'t>, &'t str)>;

/// The members a contested PR waits on, and the positions whose `changes` the team lead decides.
type Contest<'t> = (Vec<&'t str>, Vec<String>);

impl<'t, 'c, C: Carries + ?Sized> Turns<'t, 'c, C> {
    /// The same for who asks whose turn a PR is: the reviews that it needs are those that `needs` tells of now.
    pub fn by(self, needs: &dyn Needs) -> Turns<'t, 'c, C, &dyn Needs> {
        let Turns {
            task,
            carry,
            needs: (),
            tallies,
        } = self;
        Turns {
            task,
            carry,
            needs,
            tallies,
        }
    }
}

impl<'t, C: Carries + ?Sized, N> Turns<'t, '_, C, N> {
    /// The latest verdict on one subject that counts at one commit, per member and position, so the manager's verdicts
    /// for two subagents' positions both count; the last one given comes last. `until`: only the thread's entries
    /// before that index, the ballots as they stood then.
    ///
    /// A verdict counts at its commit, and on a PR at each later commit that carries it; an approve there only where the
    /// PR's base branch now holds the base it was given on ([`Carries::on_base`]). A `changes` on a PR
    /// counts too at each commit the thread held when it was given, so one at an older commit takes back its member's
    /// approve. A since-read counts only while its `since_base` is the head of the member's typed verdict
    /// in that position just before it, and as an approve only where each step from the whole read on stayed on the base
    /// ([`Carries::reads_on`]). One counts nowhere once another member reviewed in that position after it: whoever read the
    /// PR last speaks for the role. One given as the PR's author by a member another has replaced counts nowhere:
    /// it was no review then, and is no self-review now.
    ///
    /// An approve of a change that no pull request shows counts while the change goes from the commit that it went from then.
    ///
    /// An approve whose reviewer need not read what changed since counts too ([`Turns::looks`]).
    pub fn ballots(
        &mut self,
        subject: &Subject,
        sha: Option<&Sha>,
        until: Option<usize>,
    ) -> Result<Ballots<'t>, C::Error> {
        let tally = self.tally(subject, sha, until)?;
        if tally.stepped.is_empty() {
            return Ok(tally.whole.clone());
        }
        let looks = self.recalls(&tally, (subject, sha), until).looks();
        let stand = looks.into_iter().filter(|look| look.recall.is_none());
        let stand: Vec<_> = stand
            .map(|look| ((look.voice, look.verdict.role.as_str()), look.verdict))
            .collect();
        // Given before those at the head.
        Ok(Ballots {
            cast: stand.into_iter().chain(tally.whole.everyones()).collect(),
            author: tally.whole.author,
        })
    }

    /// The verdicts that count by what was read, and the approves of members whose last verdict was given at another
    /// commit; counted once, however many of the reads here rest on them.
    pub(crate) fn tally(
        &mut self,
        subject: &Subject,
        sha: Option<&Sha>,
        until: Option<usize>,
    ) -> Result<Rc<Tally<'t>>, C::Error> {
        let asked = (subject.clone(), sha.cloned(), until);
        if let Some(tally) = self.tallies.get(&asked) {
            return Ok(Rc::clone(tally));
        }
        let tally = Rc::new(self.count(subject, sha, until)?);
        self.tallies.insert(asked, Rc::clone(&tally));
        Ok(tally)
    }

    fn count(
        &mut self,
        subject: &Subject,
        sha: Option<&Sha>,
        until: Option<usize>,
    ) -> Result<Tally<'t>, C::Error> {
        Used::tally();
        let task = self.task;
        let first = task.first_name(subject);
        let subject = first.as_ref();
        let is_change = task.is_held_change(subject);
        let shown_by = task.link_of(subject);
        let linked = shown_by.as_ref();
        let named = linked.zip(sha);
        let carried = self.carried(subject, sha)?;
        let at: BTreeSet<Option<&Sha>> =
            iter::once(sha).chain(carried.iter().map(Some)).collect();
        let kept = match named {
            Some((pr, sha)) => self.kept(pr, sha, &at)?,
            None => Vec::new(),
        };
        let thread = task.thread(subject);
        let thread =
            &thread[..until.map_or(thread.len(), |until| until.min(thread.len()))];
        let measured = match named {
            Some((pr, sha)) => self.steps(pr, sha, thread, (&at, &kept))?,
            None => Vec::new(),
        };
        let mut latest = IndexMap::new();
        let mut stepped = IndexMap::new();
        let mut held = BTreeSet::new();
        let mut last: HashMap<(Voice<'_>, &str), &Verdict> = HashMap::new();
        let mut steps: HashMap<(Voice<'_>, &str), Vec<(&Verdict, &Verdict)>> =
            HashMap::new();
        for entry in thread {
            held.insert(entry.sha());
            let Some(verdict) = entry.verdict() else {
                continue;
            };
            let key = (task.voice(entry), verdict.role.as_str());
            let steps = steps.entry(key).or_default();
            match verdict.read {
                Some(Scope::Since) => {
                    let follows = |before: &&Verdict| {
                        verdict.since_base.is_some() && before.sha == verdict.since_base
                    };
                    let Some(before) = last.get(&key).copied().filter(follows) else {
                        continue;
                    };
                    steps.push((before, verdict));
                    last.insert(key, verdict);
                }
                Some(Scope::Whole) => {
                    steps.clear();
                    last.insert(key, verdict);
                }
                None => {}
            }
            let gone = !entry.stands(thread.len()) || task.replaced(entry);
            if gone || entry.counted().is_none() {
                continue;
            }
            // On GitHub `on_base` below tells it.
            if linked.is_none() && entry.rebased && verdict.decision == Decision::Approve
            {
                continue;
            }
            let late = verdict.decision == Decision::Changes
                && is_change
                && !held.is_disjoint(&at);
            let asks = linked.filter(|_| verdict.decision == Decision::Approve);
            // One given on a push counts at its commit alone, on the base that its change was shown from.
            let pushed = linked
                .filter(|_| *entry.subject().of(task).first() != *subject)
                .and_then(|pr| task.pushed.get(pr));
            let shown = pushed.map(|pushed| Verdict {
                base_sha: Some(pushed.base.clone()),
                ..verdict.clone()
            });
            let there = match pushed {
                Some(pushed) => {
                    sha == Some(&pushed.sha) && verdict.sha.as_ref() == Some(&pushed.sha)
                }
                None => at.contains(&verdict.sha.as_ref()),
            };
            let stands = there
                && match asks {
                    Some(pr) => {
                        self.carry.on_base(pr, shown.as_ref().unwrap_or(verdict))?
                    }
                    None => true,
                };
            let step = measured.iter().find(|(given, _)| ptr::eq(*given, verdict));
            if !(stands
                || late
                || kept.iter().any(|one| ptr::eq(*one, verdict))
                || step.is_some())
            {
                continue;
            }
            let mut whole = true;
            if let Some(pr) = asks.filter(|_| verdict.read == Some(Scope::Since)) {
                for (before, after) in &*steps {
                    whole = whole && self.carry.reads_on(pr, before, after)?;
                }
            }
            if whole {
                latest.shift_remove(&key);
                stepped.shift_remove(&key);
                match step {
                    Some((_, step)) => drop(stepped.insert(key, (verdict, step.clone()))),
                    None => drop(latest.insert(key, verdict)),
                }
            }
        }
        let change = subject.change();
        Ok(Tally {
            whole: Ballots {
                cast: latest,
                author: change.and_then(|change| task.self_reviewer(&change)),
            },
            stepped,
        })
    }

    /// Each member's last verdict in `thread`, per position, where it is an approve that neither one of `at` nor `kept`
    /// makes count, with what the request changes otherwise since; the author's own is none.
    fn steps(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        thread: &[Entry<'t>],
        (at, kept): (&BTreeSet<Option<&Sha>>, &[&'t Verdict]),
    ) -> Result<Vec<(&'t Verdict, Step)>, C::Error> {
        let task = self.task;
        let author = task.self_reviewer(pr);
        let mut last: IndexMap<(Voice<'_>, &str), &'t Verdict> = IndexMap::new();
        for entry in thread.iter().filter(|entry| entry.stands(thread.len())) {
            if let Some(verdict) = entry.counted() {
                last.insert((task.voice(entry), verdict.role.as_str()), verdict);
            }
        }
        let mut steps = Vec::new();
        for ((voice, _), verdict) in last {
            let counts = at.contains(&verdict.sha.as_ref())
                || kept.iter().any(|one| ptr::eq(*one, verdict));
            if verdict.decision != Decision::Approve || counts || voice.is_authors(author)
            {
                continue;
            }
            if let Some(step) = self.carry.step(pr, sha, verdict)? {
                steps.push((verdict, step));
            }
        }
        Ok(steps)
    }

    /// The earlier heads whose verdicts count at `sha` of a linked PR, nearest first; none for another subject.
    fn carried(
        &mut self,
        subject: &Subject,
        sha: Option<&Sha>,
    ) -> Result<Vec<Sha>, C::Error> {
        match self.task.link_of(subject).zip(sha) {
            Some((pr, sha)) => self.carry.heads(&pr, sha),
            None => Ok(Vec::new()),
        }
    }

    /// Each member's last verdict on a PR, per position, given at a commit outside `at` while the PR's own lines were
    /// what they are at `sha`.
    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        at: &BTreeSet<Option<&Sha>>,
    ) -> Result<Vec<&'t Verdict>, C::Error> {
        let task = self.task;
        let mut last: IndexMap<(Voice<'_>, &str), &'t Verdict> = IndexMap::new();
        for entry in task.thread(&pr.into()) {
            if let Some(verdict) = entry.counted() {
                last.insert((task.voice(&entry), verdict.role.as_str()), verdict);
            }
        }
        let mut kept = Vec::new();
        for verdict in last.into_values().filter(|v| !at.contains(&v.sha.as_ref())) {
            if self.carry.kept(pr, sha, verdict)? {
                kept.push(verdict);
            }
        }
        Ok(kept)
    }

    /// Each position's latest review verdict on a PR at one commit; the author's self-review is not a review.
    pub fn reviews(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
    ) -> Result<IndexMap<&'t str, &'t Verdict>, C::Error> {
        let ballots = self.ballots(&pr.subject(), sha, None)?;
        let reviews = ballots.reviews();
        Ok(reviews
            .map(|((_, role), verdict)| (role, verdict))
            .collect())
    }

    /// Each reviewing member and position whose latest verdict at one commit asks for changes: a member in two
    /// positions objects in each on its own. A later review by another member of the position ends it. `until` as in
    /// [`Turns::ballots`].
    pub fn objectors(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        until: Option<usize>,
    ) -> Result<Seats<'t>, C::Error> {
        let ballots = self.ballots(&pr.subject(), sha, until)?;
        let objecting = ballots
            .reviews()
            .filter(|(_, verdict)| verdict.decision == Decision::Changes);
        Ok(objecting.map(|(seat, _)| seat).collect())
    }

    /// The objectors at one commit, each a member in a position, whose `changes` the team lead, by its review `lead`
    /// there, has not decided: none stood in that position when the lead gave it, or the lead had not heard of them
    /// ([`Turns::unheard`]), or the member approved in it since, or the one that stood named an older commit and the
    /// member answered this one in it since. One that still stands is an escalation.
    pub fn fresh(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        lead: &Verdict,
        objectors: &Seats<'t>,
    ) -> Result<Seats<'t>, C::Error> {
        if lead.read_since() {
            // It read only the change since its own last verdict, so it decided no other member's changes.
            return Ok(objectors.clone());
        }
        let task = self.task;
        let thread = task.thread(&pr.subject());
        let Some(at) = thread.iter().rposition(|entry| entry.records(lead)) else {
            // A review from another thread decided none of these.
            return Ok(objectors.clone());
        };
        let approved = |entry: &&Entry<'t>| {
            entry
                .counted()
                .is_some_and(|v| v.decision == Decision::Approve)
        };
        let dropped: BTreeSet<(Voice<'_>, &str)> = thread[at..]
            .iter()
            .filter(approved)
            .filter_map(|entry| task.seat(entry))
            .collect();
        // A seat handed back to re-review this commit brings the lead a new call with its answer here.
        let recast: BTreeSet<(Voice<'_>, &str)> = thread[at + 1..]
            .iter()
            .filter(|entry| entry.counted().is_some_and(|v| v.sha.as_ref() == sha))
            .filter_map(|entry| task.seat(entry))
            .collect();
        let older: BTreeSet<(Voice<'_>, &str)> = self
            .ballots(&pr.subject(), sha, Some(at))?
            .reviews()
            .filter(|(_, v)| v.decision == Decision::Changes && v.sha.as_ref() != sha)
            .map(|(seat, _)| seat)
            .collect();
        let unheard = self.unheard(pr, sha, lead)?;
        let unheard: Seats<'_> = unheard.into_iter().map(|(seat, _)| seat).collect();
        let stood: BTreeSet<(Voice<'_>, &str)> = self
            .objectors(pr, sha, Some(at))?
            .into_iter()
            .filter(|seat| {
                !unheard.contains(seat)
                    && !dropped.contains(seat)
                    && !(older.contains(seat) && recast.contains(seat))
            })
            .collect();
        Ok(objectors
            .iter()
            .filter(|seat| !stood.contains(*seat))
            .copied()
            .collect())
    }

    /// The `changes` that stood at one commit as the team lead gave its review `lead` there, and that it had not been told
    /// of: a reviewer who is called to a seat reads what the others ask only behind a verdict of its own. None for a review
    /// whose start nobody recorded.
    fn unheard(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        lead: &Verdict,
    ) -> Result<Vec<Ballot<'t>>, C::Error> {
        let task = self.task;
        let thread = task.thread(&pr.subject());
        let at = thread.iter().rposition(|entry| entry.records(lead));
        let Some(at) = at.filter(|_| lead.taken.is_some()) else {
            return Ok(Vec::new());
        };
        let judge = task.seat(&thread[at]);
        let told = thread[..at]
            .iter()
            .rposition(|entry| task.seat(entry) == judge);
        let ballots = self.ballots(&pr.subject(), sha, Some(at))?;
        let heard = |given: &Verdict| {
            let given = thread.iter().position(|entry| entry.records(given));
            given < told
        };
        let unheard = ballots
            .reviews()
            .filter(|(_, given)| given.decision == Decision::Changes && !heard(given));
        Ok(unheard.collect())
    }

    /// The members and positions whose `changes` the team lead's review `lead` leaves undecided at one commit, as it had not
    /// been told of them: they are their author's to make until the lead approves again. A later verdict of the same member
    /// there is no longer one of them.
    pub fn undecided(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        lead: &Verdict,
    ) -> Result<Seats<'t>, C::Error> {
        let unheard = self.unheard(pr, sha, lead)?;
        let now = self.ballots(&pr.subject(), sha, None)?;
        let stands = unheard.into_iter().filter(|(seat, given)| {
            now.of(seat).is_some_and(|last| ptr::eq(last, *given))
        });
        Ok(stands.map(|(seat, _)| seat).collect())
    }

    /// Whom a PR waits on while a member objects at its head, where `lead` is the team lead's approve, and the
    /// positions whose `changes` the lead decides; none while nobody objects. The lead is asked for each `changes`
    /// given after its approve, and each member it approved over for its own.
    fn contested(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        lead: &Verdict,
    ) -> Result<Option<Contest<'t>>, C::Error> {
        let objectors = self.objectors(pr, sha, None)?;
        if objectors.is_empty() {
            return Ok(None);
        }
        let undecided = self.undecided(pr, sha, lead)?;
        let mut fresh = self.fresh(pr, sha, lead, &objectors)?;
        fresh.retain(|seat| !undecided.contains(seat));
        let leads = if fresh.is_empty() {
            Vec::new()
        } else {
            self.led_by(pr, sha)?
        };
        let stood = objectors
            .iter()
            .filter(|seat| !fresh.contains(*seat))
            .map(|(voice, _)| voice.member);
        let notify: IndexSet<&str> = leads.into_iter().chain(stood).collect();
        let decide: IndexSet<&str> = fresh.iter().map(|(_, role)| *role).collect();
        Ok(Some((
            notify.into_iter().collect(),
            decide.into_iter().map(str::to_owned).collect(),
        )))
    }

    /// The team leads of a PR: those the task lists, else the standing members whose team-lead verdict counts at `sha`;
    /// the task's managers in a company without a team lead.
    pub(crate) fn led_by(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
    ) -> Result<Vec<&'t str>, C::Error> {
        let task = self.task;
        if task.judge(pr) == MANAGER {
            return Ok(task.managers().collect());
        }
        let listed = task.reviewers(pr, &[vec![TEAM_LEAD.to_owned()]]);
        if listed.is_empty() {
            self.judged_by(pr, sha)
        } else {
            Ok(listed)
        }
    }

    /// The members whose team-lead review of a PR counts at `sha`.
    fn judged_by(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
    ) -> Result<Vec<&'t str>, C::Error> {
        let ballots = self.ballots(&pr.subject(), sha, None)?;
        Ok(ballots
            .reviews()
            .filter(|((_, role), _)| *role == TEAM_LEAD)
            .map(|((voice, _), _)| voice.member)
            .collect())
    }

    /// The PR author's latest verdict at one commit: its self-review.
    pub fn own(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
    ) -> Result<Option<&'t Verdict>, C::Error> {
        let ballots = self.ballots(&pr.subject(), sha, None)?;
        // What its author said before it was theirs is a peer's review.
        let thread = self.task.thread(&pr.subject());
        let own: Vec<&Verdict> = thread
            .iter()
            .filter(|entry| entry.own)
            .filter_map(Entry::verdict)
            .collect();
        let is_own = |given: &Verdict| own.iter().any(|one| ptr::eq(*one, given));
        let mut given = ballots.authors().rev().map(|(_, given)| given);
        Ok(given.find(|given| is_own(given)))
    }
}

impl<'t, C: Carries + ?Sized> Turns<'t, '_, C, &dyn Needs> {
    /// What a PR waits for at its latest head in the thread; none for a PR the task does not link, or that is merged or
    /// closed and whose review does not go on.
    ///
    /// The author, until its self-review is recorded there; a PR someone outside the company opened has none, so its
    /// turn starts with the reviewers, and the member that linked it acts as its author. Then the members bound to each
    /// required group that has no verdict yet; once every position has one, the team lead. On `changes`, the author again, once no
    /// seat at the head is left to answer ([`Turns::unanswered`]) or their round is over ([`Asks::mover`]). Once every group approves
    /// and no member objects, the team lead to merge, with no manager verdict. While one objects: the team
    /// lead, to decide the round, for a `changes` given after its approve; that member, for one the lead approved
    /// over; the author, for one that the lead had not heard of as it approved ([`Turns::undecided`]). The team lead is the
    /// one the task lists, else the standing member whose team-lead verdict stands at the head; none is waited for where
    /// what is known of now asks for no review of one. The manager is woken only where the PR has neither. A PR GitHub reported merged or closed has no turn, whoever merged it.
    /// In a company without a team lead ([`Task::judge`]) the manager decides a round where it gave a verdict; where it
    /// gave none, a standing `changes` is the author's once every position has a verdict, and else the manager merges.
    pub fn turn(&mut self, pr: &impl NamesChange) -> Result<Option<Turn>, C::Error> {
        let task = self.task;
        if !task.is_reviewed_on(pr) {
            return Ok(None);
        }
        let Some(author) = task.prs.get(pr).map(String::as_str) else {
            return Ok(None);
        };
        let entries = task.thread(&pr.subject());
        let Some(last) = entries.last() else {
            let linked = task.events.iter().find(|e| task.brings(&e.body, pr));
            let asks = match task.starts_with_its_author(pr) {
                true => Asks::Own,
                false => Asks::Missing(Vec::new()),
            };
            return Ok(
                linked.map(|linked| Turn::new(Some(asks), linked.at, None, &[author]))
            );
        };
        let (at, sha) = (last.event.at, task.head_of(&pr.subject(), &entries));
        let needed = task.needed_now(pr, self.needs);
        if self.is_authors(pr, sha, &needed)? {
            return Ok(Some(Turn::new(Some(Asks::Own), at, sha, &[author])));
        }
        let ballots = self.reviews(pr, sha)?;
        let cast = Cast(ballots.values().copied().collect());
        let required = needed.of_others();
        let missing = cast.unmet(&required, &[]);
        let silent = cast.silent(&required);
        let judge = task.judge(pr);
        let lead = match ballots.get(judge).copied() {
            Some(lead) if silent.is_empty() => lead,
            None if silent.is_empty() && judge == MANAGER => {
                let notify: Vec<&str> = match self.objectors(pr, sha, None)?.is_empty() {
                    true => task.managers().collect(),
                    false => vec![author],
                };
                let asks = self.asks(pr, sha, Some(&missing))?;
                return Ok(Some(Turn::new(asks, at, sha, &notify).missing(&missing)));
            }
            // No review that it needs is the lead's.
            None if missing.is_empty() && needed.is_decided() => {
                let notify = match self.objectors(pr, sha, None)?.is_empty() {
                    true => self.led_by(pr, sha)?,
                    false => vec![author],
                };
                let asks = self.asks(pr, sha, Some(&missing))?;
                return Ok(Some(Turn::new(asks, at, sha, &notify)));
            }
            _ => {
                let team_lead = [vec![TEAM_LEAD.to_owned()]];
                let asked: &[Group] = if silent.is_empty() {
                    &team_lead
                } else {
                    &silent
                };
                let asks = self.asks(pr, sha, Some(asked))?;
                let answers = matches!(&asks, Some(Asks::Changes { silent, .. }) if silent.is_empty());
                // The author asks standing members by role; it is named only when no task member holds a group asked,
                // so its own entries never keep a member who sent the PR back asleep, or when every seat spoke and one
                // asked for changes.
                let notify = if answers {
                    Vec::new()
                } else {
                    task.reviewers(pr, asked)
                };
                let notify = if notify.is_empty() {
                    vec![author]
                } else {
                    notify
                };
                return Ok(Some(Turn::new(asks, at, sha, &notify).missing(&missing)));
            }
        };
        // Without a team lead a PR may need no review but its author's.
        let is_named = needed.is_known() || judge == MANAGER;
        let asks = self.asks(pr, sha, is_named.then_some(&missing))?;
        if lead.decision == Decision::Changes {
            let notify = if matches!(asks, Some(Asks::Again(_))) {
                self.led_by(pr, sha)?
            } else {
                vec![author]
            };
            return Ok(Some(Turn::new(asks, at, sha, &notify).missing(&missing)));
        }
        if matches!(asks, Some(Asks::Changes { .. })) {
            return Ok(Some(Turn::new(asks, at, sha, &[author]).missing(&missing)));
        }
        if let Some((notify, decide)) = self.contested(pr, sha, lead)? {
            let turn = Turn::new(asks, at, sha, &notify).missing(&missing);
            return Ok(Some(Turn { decide, ..turn }));
        }
        let leads = self.led_by(pr, sha)?;
        Ok(Some(Turn::new(asks, at, sha, &leads).missing(&missing)))
    }

    /// What the review of a PR waits for at `sha`; none once every review it needs is in, as in [`Turn::asks`]. The groups
    /// `missing` have not approved it there; where nobody named the groups that it needs, there are none, and any reviewer is
    /// due.
    pub fn asks(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        missing: Option<&[Group]>,
    ) -> Result<Option<Asks>, C::Error> {
        let task = self.task;
        let objectors = self.objectors(pr, sha, None)?;
        if objectors.is_empty() {
            let needed = task.needed_now(pr, self.needs);
            if self.is_authors(pr, sha, &needed)? {
                return Ok(Some(Asks::Own));
            }
            let is_complete = missing.is_some_and(<[Group]>::is_empty);
            let missing = missing.unwrap_or_default();
            return Ok((!is_complete).then(|| Asks::Missing(missing.to_vec())));
        }
        let again = |seats: &Seats<'_>| {
            let roles: IndexSet<&str> = seats.iter().map(|(_, role)| *role).collect();
            Asks::Again(
                roles
                    .into_iter()
                    .map(|role| vec![role.to_owned()])
                    .collect(),
            )
        };
        let lead = self.reviews(pr, sha)?.get(task.judge(pr)).copied();
        let decided = match lead.filter(|lead| lead.decision == Decision::Approve) {
            Some(lead) => {
                let undecided = self.undecided(pr, sha, lead)?;
                undecided.is_empty().then_some(lead)
            }
            None => None,
        };
        if let Some(lead) = decided {
            let fresh = self.fresh(pr, sha, lead, &objectors)?;
            return Ok(Some(match fresh.is_empty() {
                true => again(&objectors),
                false => Asks::Lead,
            }));
        }
        let ballots = self.ballots(&pr.subject(), sha, None)?;
        let answered = |seat: &(Voice<'_>, &str)| {
            let given = ballots.of(seat);
            given.is_some_and(|given| task.answered_here(pr, given))
        };
        if objectors.iter().all(answered) {
            return Ok(Some(again(&objectors)));
        }
        let entries = task.thread(&pr.subject());
        let asked = |entry: &&Entry<'_>| {
            entry
                .review()
                .is_some_and(|given| given.decision == Decision::Changes)
        };
        // `changes` that were carried here were given at an earlier commit.
        let first = entries
            .iter()
            .filter(asked)
            .find(|entry| entry.sha() == sha)
            .or_else(|| entries.iter().rfind(asked))
            .or(entries.last());
        let Some(first) = first.map(|entry| entry.event.at) else {
            return Ok(Some(again(&objectors)));
        };
        let silent = self.unanswered(pr)?;
        Ok(Some(Asks::Changes { first, silent }))
    }

    /// Whether a PR that is `needed` so waits for its author's own word at `sha`: none is there, or it does not approve where
    /// it may stand for reviews, which are then never a reviewer's to give.
    fn is_authors(
        &mut self,
        pr: &impl NamesChange,
        sha: Option<&Sha>,
        needed: &Needed,
    ) -> Result<bool, C::Error> {
        let own = self.own(pr, sha)?;
        let approves = own.is_some_and(|own| own.decision == Decision::Approve);
        Ok(self.task.starts_with_its_author(pr) && own.is_none()
            || needed.is_authors_too() && !approves)
    }

    /// Whether each review that `pr` needs at `sha` is in, the team lead's too. Not so while nobody knows which it needs.
    pub fn is_reviewed(
        &mut self,
        pr: &impl NamesChange,
        sha: &Sha,
    ) -> Result<bool, C::Error> {
        let (task, subject) = (self.task, pr.subject());
        let recorded = task.required_at(&subject, &task.thread(&subject), Some(sha));
        let facts = self.needs.facts(task, &pr.name(), sha);
        let needed = task.needed((pr, Some(sha)), recorded, facts);
        if !needed.is_known() {
            return Ok(false);
        }
        let ballots = self.reviews(pr, Some(sha))?;
        let is_in = |group: &Group| ballots.values().any(|one| one.role.meets(group));
        Ok(needed.of_others().iter().all(is_in))
    }

    /// The seats a PR's author waits on at its latest head before it pushes again: the silent ones, and the
    /// team lead's while it has no verdict there, since its call on the others' findings is part of the round.
    pub fn unanswered(&mut self, pr: &impl NamesChange) -> Result<Vec<Group>, C::Error> {
        let task = self.task;
        let entries = task.thread(&pr.subject());
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let sha = task.head_of(&pr.subject(), &entries);
        let ballots = self.reviews(pr, sha)?;
        let required = task.needed_now(pr, self.needs).of_others();
        let deciding = !ballots.contains_key(task.judge(pr));
        let mut groups = Cast(ballots.values().copied().collect()).silent(&required);
        if deciding {
            groups.extend(
                required
                    .into_iter()
                    .filter(|g| g.iter().any(|r| r == TEAM_LEAD)),
            );
        }
        Ok(groups)
    }

    /// The turn of a PR that waits for its judge alone ([`Task::judge`]): each review group that is silent at its latest
    /// head is the team lead's to fill, or a `changes` given after the lead's approve awaits the lead's call. None
    /// before the author's own approve there, since the author hasn't called it ready, nor while a reviewer asks for
    /// changes there: those are the author's to answer first.
    pub fn judges(&mut self, pr: &impl NamesChange) -> Result<Option<Turn>, C::Error> {
        let Some(turn) = self.turn(pr)?.filter(|turn| !turn.is_complete()) else {
            return Ok(None);
        };
        let sha = turn.sha.as_ref();
        let own = self.own(pr, sha)?;
        if self.task.starts_with_its_author(pr)
            && own.is_none_or(|own| own.decision != Decision::Approve)
        {
            return Ok(None);
        }
        if !turn.decide.is_empty() {
            return Ok(Some(turn));
        }
        if !self.objectors(pr, sha, None)?.is_empty() {
            return Ok(None);
        }
        let judged = self.reviews(pr, sha)?.contains_key(self.task.judge(pr));
        let alone = |group: &Group| group.iter().any(|role| role == TEAM_LEAD);
        Ok((!judged && self.unanswered(pr)?.iter().all(alone)).then_some(turn))
    }

    /// Whether the PR's turn is its merge: not while a position is missing or objects, while no write recorded the
    /// required groups, or once the PR is merged or closed.
    pub fn complete(&mut self, pr: &impl NamesChange) -> Result<bool, C::Error> {
        Ok(self.turn(pr)?.is_some_and(|turn| turn.is_complete()))
    }

    /// Who takes a complete PR on: the team lead that judged its latest commit; the task's managers in a company without
    /// a team lead.
    pub fn leads(&mut self, pr: &impl NamesChange) -> Result<Vec<&'t str>, C::Error> {
        if self.task.judge(pr) == MANAGER {
            return Ok(self.task.managers().collect());
        }
        let sha = self.turn(pr)?.and_then(|turn| turn.sha);
        self.judged_by(pr, sha.as_ref())
    }

    /// Each review group a PR needs at its latest head in the thread, by [`Task::needed`]. A group is sent back while a member's latest
    /// verdict there asks for changes, approved once one approves, else waiting on the task's members it falls to, or
    /// on the `standing` members whose position is in it and that take the seat. Its author holds none, so a
    /// group no other member is in has no holder. Each waits since the first entry at the head or at an earlier head
    /// it carries.
    pub fn seats(
        &mut self,
        pr: &impl NamesChange,
        standing: &Seating,
    ) -> Result<Vec<Seat>, C::Error> {
        let task = self.task;
        let entries = task.thread(&pr.subject());
        let sha = task.head_of(&pr.subject(), &entries);
        let carried = self.carried(&pr.subject(), sha)?;
        let at_head = |entry: &&Entry<'_>| {
            entry.sha() == sha
                || entry
                    .sha()
                    .is_some_and(|at| carried.iter().any(|head| head == at))
        };
        let Some(since) = entries.iter().find(at_head).map(|entry| entry.event.at) else {
            return Ok(Vec::new());
        };
        let author = task.self_reviewer(pr);
        let repo = task.repo_of(pr);
        let ballots: Vec<(Voice<'_>, &Verdict)> = self
            .ballots(&pr.subject(), sha, None)?
            .reviews()
            .map(|((voice, _), v)| (voice, v))
            .collect();
        let mut seats = Vec::new();
        let required = task.needed_now(pr, self.needs).of_others();
        for group in required {
            let mut cast: IndexMap<Voice<'_>, Decision> = IndexMap::new();
            for (member, verdict) in &ballots {
                if verdict.role.meets(&group) {
                    cast.insert(*member, verdict.decision);
                }
            }
            let state = match (
                cast.values().any(|d| *d == Decision::Changes),
                cast.is_empty(),
            ) {
                (true, _) => Seated::Changes,
                (false, false) => Seated::Approved,
                (false, true) => Seated::Waiting,
            };
            let mut holders: Vec<&str> = cast.keys().map(|voice| voice.member).collect();
            if holders.is_empty() {
                holders = task.reviewers(pr, std::slice::from_ref(&group));
            }
            if holders.is_empty() {
                holders = repo
                    .iter()
                    .flat_map(|repo| standing.takers(repo, &group))
                    .filter(|session| Some(*session) != author)
                    .collect();
            }
            let holders = holders.into_iter().map(str::to_owned).collect();
            seats.push(Seat {
                group,
                state,
                holders,
                since,
            });
        }
        Ok(seats)
    }
}
