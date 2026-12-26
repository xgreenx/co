//! An open PR or issue on the board, as `gh search` gives it, with the task that owns it, the comment that waits on
//! our answer and what keeps it from merging.

use co_core::{
    At,
    PullRequestRef,
    blank,
};
use co_github::{
    MergeState,
    MergeStatus,
    Note,
    ReviewDecision,
    SearchHit,
};
use serde::{
    Serialize,
    Serializer,
};
use std::fmt;

/// The label a person puts on a PR of ours to keep it off the board until they take it up again.
const PARKED: &str = "parked";

/// A priority label: P0 must be done now, P1 should, P2 can wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Must be done now.
    P0,
    /// Should be done now.
    P1,
    /// Can wait.
    P2,
}

impl Priority {
    /// Every priority, in the board's order.
    const ALL: [Priority; 3] = [Priority::P0, Priority::P1, Priority::P2];

    /// The first priority in the board's order that `labels` carry.
    fn of(labels: &[String]) -> Option<Priority> {
        Priority::ALL
            .into_iter()
            .find(|priority| labels.iter().any(|label| *label == priority.to_string()))
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Priority::P0 => "P0",
            Priority::P1 => "P1",
            Priority::P2 => "P2",
        })
    }
}

/// The company task that links a PR, an open task before a done one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    /// Its id.
    pub task: String,
    /// Its title.
    pub title: String,
}

/// The oldest comment or review on our PR that waits on our answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// When it was written.
    pub at: At,
    /// Who wrote it.
    pub by: String,
    /// Its page.
    pub url: String,
}

impl From<&Note> for Asked {
    fn from(note: &Note) -> Self {
        Asked {
            at: note.at,
            by: note.author.to_string(),
            url: note.url.clone(),
        }
    }
}

/// What keeps a PR GitHub reports from merging now, by its [`MergeStatus`], a blocked one by its [`ReviewDecision`]
/// first; or, for a PR stacked on another, that it merges after that one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// A check failing or running.
    CiRed,
    /// It conflicts with its base.
    Conflicts,
    /// Its base has to be merged in first.
    Behind,
    /// A rule other than a review.
    RequiredCheck,
    /// It is a draft.
    Draft,
    /// An approval is missing.
    NeedsApproval,
    /// A reviewer asks for changes.
    ChangesRequested,
    /// Stacked on the PR it names, which waits on the owner.
    After(PullRequestRef),
}

impl Blocked {
    /// What `state` says blocks the button; none where it merges and while GitHub works it out.
    pub fn of(state: Option<&MergeState>) -> Option<Blocked> {
        let state = state?;
        match (state.status, state.decision) {
            (MergeStatus::Clean | MergeStatus::Unknown, _) => None,
            (MergeStatus::Unstable, _) => Some(Blocked::CiRed),
            (MergeStatus::Dirty, _) => Some(Blocked::Conflicts),
            (MergeStatus::Behind, _) => Some(Blocked::Behind),
            (MergeStatus::Draft, _) => Some(Blocked::Draft),
            (MergeStatus::Blocked, Some(ReviewDecision::ReviewRequired)) => {
                Some(Blocked::NeedsApproval)
            }
            (MergeStatus::Blocked, Some(ReviewDecision::ChangesRequested)) => {
                Some(Blocked::ChangesRequested)
            }
            (MergeStatus::Blocked, Some(ReviewDecision::Approved) | None) => {
                Some(Blocked::RequiredCheck)
            }
        }
    }
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Blocked::CiRed => f.write_str("CI red"),
            Blocked::Conflicts => f.write_str("conflicts"),
            Blocked::Behind => f.write_str("behind its base"),
            Blocked::RequiredCheck => f.write_str("a required check"),
            Blocked::Draft => f.write_str("a draft: its author marks it ready"),
            Blocked::NeedsApproval => f.write_str("needs an approval"),
            Blocked::ChangesRequested => f.write_str("changes requested"),
            Blocked::After(base) => write!(f, "after {base}"),
        }
    }
}

/// The title of a PR or an issue, as the board shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    /// One of the repository's own people, the App or the owner opened it: its text.
    Inside(String),
    /// Anyone else did: the board says so in the text's place.
    Outside,
}

impl fmt::Display for Title {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Title::Inside(text) => text,
            Title::Outside => "from outside",
        })
    }
}

impl Serialize for Title {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

/// An open PR or issue as `gh search` gives it, with whom it is assigned to, the task that links it, the comment on
/// our PR that waits on our answer, and what keeps a PR to merge from merging now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its page.
    pub url: String,
    /// Its title.
    pub title: Title,
    /// Who opened it.
    pub author: String,
    /// When it was opened.
    pub created: At,
    /// When it last changed.
    pub updated: At,
    /// Its labels.
    pub labels: Vec<String>,
    /// Whether a PR is a draft.
    pub draft: bool,
    /// Its priority label.
    pub priority: Option<Priority>,
    /// Whom it is assigned to.
    pub assignees: Vec<String>,
    /// The task that links it.
    pub owner: Option<Owner>,
    /// The comment that waits on our answer.
    pub asked: Option<Asked>,
    /// What keeps it from merging now.
    pub blocked: Option<Blocked>,
}

impl Item {
    /// Its place on the board: P0 first, then P1, P2 and the unlabelled; oldest first within each.
    pub fn rank(&self) -> (usize, At) {
        let place = self
            .priority
            .map_or(Priority::ALL.len(), |priority| priority as usize);
        (place, self.created)
    }

    /// Whether a person parked it off the board.
    pub fn parked(&self) -> bool {
        self.labels.iter().any(|label| label == PARKED)
    }

    /// What keeps it from merging now, as the board prints it; empty when nothing does.
    pub fn blocker(&self) -> String {
        self.blocked
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default()
    }

    /// Its priority label, as its line prints it; empty when it has none.
    pub(crate) fn label(&self) -> String {
        self.priority
            .map(|priority| priority.to_string())
            .unwrap_or_default()
    }
}

impl From<SearchHit> for Item {
    fn from(hit: SearchHit) -> Self {
        let inside = hit.opened_inside();
        let labels: Vec<String> =
            hit.labels.into_iter().map(|label| label.name).collect();
        Item {
            url: hit.url,
            title: if inside {
                Title::Inside(hit.title)
            } else {
                Title::Outside
            },
            author: hit.author.login.to_string(),
            created: hit.created_at,
            updated: hit.updated_at,
            priority: Priority::of(&labels),
            labels,
            draft: hit.is_draft,
            assignees: hit
                .assignees
                .into_iter()
                .map(|account| account.login.to_string())
                .collect(),
            owner: None,
            asked: None,
            blocked: None,
        }
    }
}

/// An item as the pane reads it, its absent parts as `""`.
#[derive(Serialize)]
pub(crate) struct Row<'i> {
    url: &'i str,
    title: &'i Title,
    author: &'i str,
    created: At,
    updated: At,
    labels: &'i [String],
    draft: bool,
    priority: Option<String>,
    assignees: &'i [String],
    task: &'i str,
    task_title: &'i str,
    #[serde(serialize_with = "blank::serialize")]
    asked: Option<At>,
    asked_by: &'i str,
    asked_url: &'i str,
    blocked: String,
}

impl<'i> From<&'i Item> for Row<'i> {
    fn from(item: &'i Item) -> Self {
        let owner = item.owner.as_ref();
        let asked = item.asked.as_ref();
        Row {
            url: &item.url,
            title: &item.title,
            author: &item.author,
            created: item.created,
            updated: item.updated,
            labels: &item.labels,
            draft: item.draft,
            priority: item.priority.map(|priority| priority.to_string()),
            assignees: &item.assignees,
            task: owner.map_or("", |owner| &owner.task),
            task_title: owner.map_or("", |owner| &owner.title),
            asked: asked.map(|asked| asked.at),
            asked_by: asked.map_or("", |asked| &asked.by),
            asked_url: asked.map_or("", |asked| &asked.url),
            blocked: item.blocker(),
        }
    }
}
