//! The duty that calls the reviewers whom a change needs for what it holds.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    TEAM_LEAD,
    one_line,
};
use co_messages::messages::record::Wake;
use co_review::answers::ByContent;
use co_watch::{
    duty::{
        Duty,
        RETRY,
        Tell,
        To,
    },
    standings::OpenRequests,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::pressing::LiveLooks;

/// How often the heads of the open requests are compared with those that were read: that asks nobody anything.
const EVERY: Duration = Duration::from_secs(60);

/// Gives a request the importances its change calls for.
pub trait TagsByContent: Send + 'static {
    /// Those of the change of `pr` at `head`.
    fn tag_by_content(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<ByContent, Refusal>;
}

impl TagsByContent for LiveLooks {
    fn tag_by_content(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<ByContent, Refusal> {
        let set = self.settings();
        Ok(self.company(&set).tag_by_content(self.github(), pr, head)?)
    }
}

/// Tells the heads of the open requests that a task links.
pub trait LinkedHeads: Send + Sync {
    /// Each with its head.
    fn linked_heads(&self) -> BTreeMap<PullRequestRef, Sha>;
}

impl LinkedHeads for OpenRequests {
    fn linked_heads(&self) -> BTreeMap<PullRequestRef, Sha> {
        self.told().linked_heads()
    }
}

/// The duty: each head of a linked request is read once for what it holds.
pub struct ContentSeats<T> {
    tags: T,
    requests: Arc<dyn LinkedHeads>,
    /// Whether a head stayed unread at the last pass.
    unread: bool,
}

impl<T> ContentSeats<T> {
    /// That of `requests`, whose changes `tags` reads.
    pub fn of(tags: T, requests: Arc<dyn LinkedHeads>) -> ContentSeats<T> {
        ContentSeats {
            tags,
            requests,
            unread: false,
        }
    }
}

/// The head at which each open request was read last, by its link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadsRead(BTreeMap<String, Sha>);

impl<T: TagsByContent> Duty for ContentSeats<T> {
    const NAME: &'static str = "content-seats";
    const EVERY: Duration = EVERY;
    type Told = HeadsRead;
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.unread.then(|| now + RETRY)
    }

    /// A head that can't be read keeps none of the others back, and is read at a later pass.
    fn pass(&mut self, told: &mut HeadsRead, _: Timestamp) -> Result<Vec<Tell>, Refusal> {
        self.unread = false;
        let heads = self.requests.linked_heads();
        // None is known before the first look at GitHub, which forgets nothing.
        if heads.is_empty() {
            return Ok(Vec::new());
        }
        let links: BTreeMap<String, (PullRequestRef, Sha)> = heads
            .into_iter()
            .map(|(pr, head)| (pr.to_string(), (pr, head)))
            .collect();
        told.0.retain(|link, _| links.contains_key(link));
        let mut tells = Vec::new();
        for (link, (pr, head)) in links {
            if told.0.get(&link) == Some(&head) {
                continue;
            }
            match self.tags.tag_by_content(&pr, &head) {
                Ok(found) => {
                    tells.extend(Self::tells(&pr, &found));
                    // Without a rule nothing was read: the first one asks of this head too.
                    if found.asked {
                        told.0.insert(link, head);
                    }
                }
                Err(error) => {
                    tracing::warn!(%pr, %error, "content-seats: the head was not read");
                    self.unread = true;
                }
            }
        }
        Ok(tells)
    }
}

impl<T> ContentSeats<T> {
    /// What the author hears of the tags that `found` gave `pr`, and a team lead of what nobody could read and of a tag
    /// that nobody could answer.
    fn tells(pr: &PullRequestRef, found: &ByContent) -> Vec<Tell> {
        let author = found.author.iter().flat_map(|author| {
            found.tagged.iter().map(move |(importance, places)| {
                let text = format!(
                    "**{pr} is tagged `{importance}` for what it changes:** {places}. The reviewers of that importance read \
                     it too. Where it needs none, one of them or a team lead takes the tag back: `co pr tag {pr} \
                     {importance} --off --reason \"<why>\"`."
                );
                Tell::notice(To::piece(author, [pr.clone()]), text, Wake::Ride)
            })
        });
        let unread = (!found.unread.is_empty()).then(|| {
            let files: Vec<String> =
                found.unread.iter().map(|file| one_line(file)).collect();
            format!(
                "**Part of {pr} was not read for the reviewers it needs:** {}. Where an importance fits what stands \
                 there, `co pr tag {pr} <importance>` sets it.",
                files.join(", ")
            )
        });
        let unmet = found.unmet.iter().map(|why| {
            format!("**A review that {pr} needs for what it changes was not asked for:** {why}")
        });
        let lead = unread.into_iter().chain(unmet);
        author
            .chain(lead.map(|text| Tell::notice(TEAM_LEAD, text, Wake::Ride)))
            .collect()
    }
}
