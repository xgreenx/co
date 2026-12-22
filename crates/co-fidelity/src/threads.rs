//! A PR's review thread as posts, and the counters fidelity reads from them: rounds past the third, change requests
//! that block on a crafted finding with a costly fix, and how often a post cites one of the owner's rules.

use std::sync::LazyLock;

use co_core::{At, Decision, VerdictText};
use co_store::store::{Store, StoreError};
use co_store::task::Task;
use regex::Regex;
use serde::Serialize;

/// A rule id from the cards or the decision log (`AB-01`, `TH§1.1`, `TH:A1`, `D-001`), in group 1, with the
/// start or the character before it and the end or the character after it, neither a word character nor a hyphen.
static RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^\w-])([A-Z]{2}-\d{2,3}|D-\d{3}|TH(?:§\d+(?:\.\d+)?|:[A-Z]\d+))(?:[^\w-]|$)")
        .expect("a valid pattern")
});
/// A finding's trigger, as the review brief asks for it: `Trigger: crafted`.
static CRAFTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^\W*Trigger\W*:\W*crafted\b").expect("a valid pattern"));
/// The cost of a finding's fix, as the review brief asks for it: `Fix: costly`.
static COSTLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^\W*Fix\W*:\W*costly\b").expect("a valid pattern"));
/// The rounds a PR may take.
const ROUNDS: usize = 3;

/// One entry of a PR's thread: when, by whom in which position, its verdict if any, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Post {
    /// When it was written.
    pub at: At,
    /// The position it was written in.
    pub role: String,
    /// Its writer's name, as its heading shows it.
    pub who: String,
    /// Whether its writer is the PR's self-reviewer, the member that linked it.
    pub own: bool,
    /// Its verdict's decision; none for a message.
    pub decision: Option<Decision>,
    /// Its text, without its heading.
    pub text: String,
}

impl Post {
    /// The posts of a PR's thread, in the order written; none without its thread file.
    pub fn of_thread(store: &Store, task: &Task, url: &str) -> Result<Vec<Post>, StoreError> {
        let author = task.self_reviewer(url);
        let entries = store.entries(task, url)?;
        Ok(task
            .thread(url)
            .into_iter()
            .zip(entries)
            .map(|(entry, written)| {
                let heading = task.heading(&entry);
                let member = task.member_id(&entry.event.session);
                let who = match entry.name() {
                    "" => task.names.get(member).unwrap_or(&entry.event.session),
                    name => name,
                };
                Post {
                    at: entry.event.at,
                    role: entry.role().to_owned(),
                    who: who.to_owned(),
                    own: author == Some(member),
                    decision: entry.verdict().map(|verdict| verdict.decision),
                    text: written.strip_prefix(&heading).unwrap_or(&written).trim().to_owned(),
                }
            })
            .collect())
    }

    /// The rule ids it cites, each once, in the order first cited.
    pub fn rules(&self) -> Vec<&str> {
        let mut found: Vec<&str> = Vec::new();
        let mut at = 0;
        while let Some(id) = RULE.captures_at(&self.text, at).and_then(|caps| caps.get(1)) {
            if !found.contains(&id.as_str()) {
                found.push(id.as_str());
            }
            at = id.end();
        }
        found
    }

    /// A change request with a finding marked both `Trigger: crafted` and `Fix: costly`, which blocks nothing: a
    /// numbered finding, or a typed one in the text before the first or under a section heading.
    pub fn crafted(&self) -> bool {
        self.decision == Some(Decision::Changes)
            && VerdictText::new(&self.text)
                .parts()
                .iter()
                .any(|part| CRAFTED.is_match(part) && COSTLY.is_match(part))
    }
}

/// The counters of one PR within a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrCount {
    /// The PR.
    pub url: String,
    /// The task that links it.
    pub task: String,
    /// Every head reviewers sent back, before the window too, since the bound is per PR.
    pub rounds: usize,
    /// The review posts in the window: posts with text by others than the PR's self-reviewer.
    pub posts: usize,
    /// The review posts that cite a rule id.
    pub citing: usize,
    /// The change requests blocked on a crafted, costly finding.
    pub crafted: usize,
}

impl PrCount {
    /// The PR's counters over `posts` from `since`, or none when nothing was posted then. A self-review cites nothing
    /// new and is left out of the citation rate.
    pub fn of(task: &Task, url: &str, posts: &[Post], since: At) -> Option<PrCount> {
        let mine: Vec<&Post> = posts.iter().filter(|post| post.at >= since).collect();
        if mine.is_empty() {
            return None;
        }
        let reviews: Vec<&Post> = mine
            .into_iter()
            .filter(|post| !post.text.is_empty() && !post.own)
            .collect();
        Some(PrCount {
            url: url.to_owned(),
            task: task.id.clone(),
            rounds: task.rounds(url).len(),
            posts: reviews.len(),
            citing: reviews.iter().filter(|post| !post.rules().is_empty()).count(),
            crafted: reviews.iter().filter(|post| post.crafted()).count(),
        })
    }

    /// More rounds than [`ROUNDS`].
    pub fn past_bound(&self) -> bool {
        self.rounds > ROUNDS
    }
}
