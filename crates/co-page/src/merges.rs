//! The topic `merges` of `page.stream`: whether complete requests merge by themselves, and the requests a member keeps
//! from merging; and `page.merge_titles`: what those requests are called.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    slice,
    sync::Arc,
};

use co_core::{
    At,
    Clock,
    MemberName,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    WATCHER,
    company::OWNER_WORD,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::Seen;
use co_messages::{
    members::KeptStaff,
    messages::{
        record::PrHold,
        room::Room,
        self_merges::StartedMerge,
        stops::SelfMergeSwitched,
    },
    queue::{
        SelfMergeSwitch,
        SelfMergesRoute,
    },
};
use co_shown::{
    Line,
    Screens,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::{
        PrLink,
        SizedPr,
        Sizes,
    },
    reader::Reader,
};

/// What the topic `merges` of `page.stream` is made of: how merging by itself stands, and every hold.
pub struct MergesRoute;

impl Route for MergesRoute {
    const NAME: &'static str = "page.merges";
    type Ask = ();
    type Answer = Merges;
    const WRITES: bool = false;
}

/// How requests merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merges {
    /// The last switch of merging by itself, which is off before the first.
    pub switched: Option<Switched>,
    /// The repositories in which a complete request merges by itself while that is on; none where the settings do not
    /// read.
    pub repos: Option<Vec<Line>>,
    /// The open requests on hold, a line for each member who holds one, the oldest hold first.
    pub holds: Vec<HeldRequest>,
    /// How many more there are, whose requests the page never shows.
    pub hidden: usize,
    /// What the daemon merged by itself in the last `merged_days`, the newest first: the last ones, and each whose merge
    /// did not end so.
    pub merged: Vec<MergedRequest>,
    /// How many days back that goes.
    pub merged_days: i64,
    /// How many older ones merged that `merged` leaves out.
    pub merged_more: usize,
    /// How many more there are, whose requests the page never shows.
    pub merged_hidden: usize,
}

/// A switch of merging by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switched {
    /// Which way.
    pub to: SelfMergeSwitch,
    /// By whom.
    pub by: By,
    /// When.
    pub at: At,
}

/// Who switched it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The owner.
    Owner,
    /// co itself, as the merge of this request ended otherwise than co started it; none where the page never shows it.
    Co(Option<PrLink>),
    /// A member, by its name; none for one the staff has no name for.
    Member(Option<MemberName>),
}

/// A request that a member keeps from merging.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldRequest {
    /// It.
    pub pr: SizedPr,
    /// The member; none for one the staff has no name for.
    pub by: Option<MemberName>,
    /// Since when.
    pub since: At,
    /// Why; none where the page may not show it.
    pub reason: Option<Line>,
}

/// A request whose merge the daemon started by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedRequest {
    /// It.
    pub pr: SizedPr,
    /// When the merge ended, or started where its end is not known.
    pub at: At,
    /// How it ended.
    pub end: Ended,
    /// The commit it made on its base; none until its merge is read.
    pub commit: Option<Sha>,
    /// Whose approves counted, by name.
    pub approved: Vec<Line>,
}

/// How a merge that the daemon started ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// It merged, on the account of this login; none where GitHub names none.
    Merged(Option<Line>),
    /// It did not merge, for this reason; none where the page may not show it.
    NotMerged(Option<Line>),
    /// Nobody can tell, for this reason; none where the page may not show it.
    Untold(Option<Line>),
    /// Its end is not known yet.
    Started,
}

impl MergedRequest {
    /// How many that merged are listed: one that did not would get lost among more.
    const LISTED: usize = 20;
}

/// Which repositories merge complete requests by themselves.
pub trait MergesAlone: Send + Sync {
    /// They, as the settings that decide a merge name them now.
    fn repos(&self) -> Result<Vec<Repo>, Refusal>;
}

/// The daemon's answer to [`MergesRoute`].
pub struct RequestMerges {
    /// The log that holds the switch and the holds.
    pub room: Arc<Room>,
    /// The members, and which requests have settled.
    pub staff: Arc<KeptStaff>,
    /// The settings' word on the repositories.
    pub alone: Arc<dyn MergesAlone>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
    /// The clock that says which merges are of the last days.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// How much the requests change.
    pub sizes: Arc<dyn Sizes>,
}

impl Serves for RequestMerges {
    type Route = MergesRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Merges, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let since = SelfMergesRoute::first_day(self.clock.now());
        let (switched, holds, started) = self.room.read(|mailroom| {
            let holds: Vec<PrHold> =
                mailroom.holds_by_age().into_iter().cloned().collect();
            let started: Vec<StartedMerge> =
                mailroom.self_merges_since(since).rev().cloned().collect();
            (mailroom.last_self_merge().cloned(), holds, started)
        });
        // A hold outlives the merge or the close of its request in the log.
        let settled: HashSet<PullRequestRef> = self.staff.read(|index, _| {
            let settled = index.tasks().flat_map(|task| &task.settled);
            settled
                .filter(|(_, settled)| settled.body.state != PrState::Open)
                .filter_map(|(name, _)| name.pull_request().cloned())
                .collect()
        })?;
        let open: Vec<PrHold> = holds
            .into_iter()
            .filter(|hold| !settled.contains(&hold.pr))
            .collect();
        let all = open.len();
        let holds: Vec<HeldRequest> = open
            .into_iter()
            .filter_map(|hold| reader.held(hold, &*self.sizes))
            .collect();
        let tried = started.len();
        let mut merged: Vec<MergedRequest> = started
            .iter()
            .filter_map(|merge| reader.merged(merge, &*self.sizes))
            .collect();
        let merged_hidden = tried - merged.len();
        let mut done = 0;
        merged.retain(|merge| {
            let is_done = matches!(merge.end, Ended::Merged(_));
            done += usize::from(is_done);
            !is_done || done <= MergedRequest::LISTED
        });
        let repos = self.alone.repos().inspect_err(|error| {
            tracing::warn!(%error, "page.stream: which repositories merge by themselves does not read");
        });
        let named = |repo: Repo| reader.line(repo.name(), slice::from_ref(&repo));
        Ok(Merges {
            switched: switched.map(|switched| reader.switched(switched)),
            repos: repos
                .ok()
                .map(|repos| repos.into_iter().filter_map(named).collect()),
            hidden: all - holds.len(),
            holds,
            merged_hidden,
            merged_more: done.saturating_sub(MergedRequest::LISTED),
            merged,
            merged_days: SelfMergesRoute::DAYS,
        })
    }
}

/// `page.merge_titles`: the titles of the requests that the topic `merges` lists. The ask names none, so nobody who
/// opens the page has GitHub asked about another.
pub struct MergeTitlesRoute;

impl Route for MergeTitlesRoute {
    const NAME: &'static str = "page.merge_titles";
    type Ask = ();
    type Answer = MergeTitles;
    const WRITES: bool = false;
}

/// What the listed requests are called.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeTitles {
    /// Each request whose title is known and may be shown.
    pub titles: Vec<RequestTitle>,
}

/// What a request is called.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestTitle {
    /// It.
    pub pr: PrLink,
    /// Its title.
    pub title: Line,
}

/// What requests are called on GitHub.
pub trait Titles: Send + Sync {
    /// The title of each of `prs` that the page may show; one that a stranger opened has none.
    fn titles(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<BTreeMap<PullRequestRef, Line>, Refusal>;
}

/// The daemon's answer to `page.merge_titles`.
pub struct ListedTitles {
    /// What lists the requests.
    pub merges: Arc<RequestMerges>,
    /// Their titles.
    pub titles: Arc<dyn Titles>,
}

impl Serves for ListedTitles {
    type Route = MergeTitlesRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<MergeTitles, Refusal> {
        let Merges { holds, merged, .. } = self.merges.serve(())?;
        let held = holds.iter().map(|hold| &hold.pr);
        let listed = held
            .chain(merged.iter().map(|merge| &merge.pr))
            .map(|sized| &sized.pr);
        let prs: BTreeSet<PullRequestRef> =
            listed.map(PrLink::request).collect::<Result<_, _>>()?;
        let titles = self.titles.titles(&Vec::from_iter(prs))?;
        let titled = |(pr, title): (PullRequestRef, Line)| RequestTitle {
            pr: pr.into(),
            title,
        };
        Ok(MergeTitles {
            titles: titles.into_iter().map(titled).collect(),
        })
    }
}

impl Reader {
    /// Whether the page may show `pr`.
    pub(crate) fn may_link(&self, pr: &PullRequestRef) -> bool {
        !self
            .screen
            .names([pr.to_string().as_str()], slice::from_ref(&pr.repo))
    }

    /// `hold` as the page shows it, its request with what `sizes` knows of it; none where it never shows the request.
    fn held(
        &self,
        PrHold {
            pr, by, at, reason, ..
        }: PrHold,
        sizes: &dyn Sizes,
    ) -> Option<HeldRequest> {
        if !self.may_link(&pr) {
            return None;
        }
        let repos = slice::from_ref(&pr.repo);
        Some(HeldRequest {
            by: self.member(&by),
            since: at,
            reason: self.line(&reason, repos),
            pr: SizedPr::of(pr, sizes),
        })
    }

    /// `merge` as the page shows it, its request with what `sizes` knows of it; none where it never shows the request.
    fn merged(&self, merge: &StartedMerge, sizes: &dyn Sizes) -> Option<MergedRequest> {
        let StartedMerge {
            start,
            ended,
            commit,
        } = merge;
        let pr = start.pr().filter(|pr| self.may_link(pr))?.clone();
        let repos = slice::from_ref(&pr.repo);
        let at = ended.as_ref().map_or(start.at, |ended| ended.at);
        let end = match ended.as_ref().map(|ended| &ended.seen) {
            _ if merge.is_merged() => {
                Ended::Merged(merge.by().and_then(|by| self.line(by, repos)))
            }
            Some(Seen::NotDone { why }) => Ended::NotMerged(self.line(why, repos)),
            Some(Seen::Unknown { why, .. }) => Ended::Untold(self.line(why, repos)),
            Some(Seen::Done { .. } | Seen::Runs { .. } | Seen::Waits { .. }) | None => {
                Ended::Started
            }
        };
        Some(MergedRequest {
            at,
            end,
            commit: commit.as_ref().and_then(|commit| commit.parse().ok()),
            approved: start
                .approved
                .iter()
                .filter_map(|by| self.line(by, repos))
                .collect(),
            pr: SizedPr::of(pr, sizes),
        })
    }

    /// `switched` with its member's name.
    fn switched(
        &self,
        SelfMergeSwitched { to, switch, pr }: SelfMergeSwitched,
    ) -> Switched {
        let by = match switch.by.as_str() {
            OWNER_WORD => By::Owner,
            WATCHER => By::Co(pr.filter(|pr| self.may_link(pr)).map(PrLink::from)),
            session => By::Member(self.member(session)),
        };
        Switched {
            to,
            by,
            at: switch.at,
        }
    }
}
