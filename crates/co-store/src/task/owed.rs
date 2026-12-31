//! What a coworker is owed whose request is reviewed: to read each finding, and an answer to each of their words. Each item has
//! one end.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    At,
    Became,
    Body,
    ClosedPaths,
    Decision,
    DecisionId,
    GoesOut,
    Mend,
    OwedEnd,
    OwedItem,
    PullRequestRef,
    Raised,
    ReplyBegun,
    Repo,
    RoleKey,
    Sha,
    Tags,
};
use co_github::{
    Login,
    Spoken,
};

use super::{
    Recorded,
    Task,
};

/// An item without an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owed {
    /// The item.
    pub item: OwedItem,
    /// The role that answers for it: whose finding it is, or whose finding the words are about. None for a word that the team
    /// lead answers alone.
    pub role: Option<RoleKey>,
    /// What it is about.
    pub about: About,
}

/// What an item is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// A finding.
    Finding(Tags),
    /// One that they were told of and that is no longer asked for, and why.
    TakenBack(Tags, String, Told),
    /// One that they were told of and that a later verdict found not mended.
    StillOpen(Tags, Told),
    /// Their words.
    Word(Spoken),
}

/// How the author of a request was told of a finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// They read it on the request.
    There,
    /// It stayed off the request, and its team lead said how they heard of it, or why not.
    Apart,
}

/// Why an item stays with us.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Its reviewer says so.
    Marked(GoesOut),
    /// A decision of the owner closes its file.
    Closed(DecisionId),
    /// It stayed off the request before.
    Apart,
    /// Its reviewer was not asked whether it goes out.
    Unsaid,
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kept::Marked(why) => write!(f, "`{why}`"),
            Kept::Closed(decision) => write!(f, "{decision}"),
            Kept::Apart => f.write_str("it stayed off the request before"),
            Kept::Unsaid => f.write_str("nobody said whether it goes out"),
        }
    }
}

impl Owed {
    /// Why it stays with us in the review of a request of `repo`, where `closed` lists what decisions close; none for one that
    /// goes out.
    pub fn kept(&self, repo: &Repo, closed: &[ClosedPaths]) -> Option<Kept> {
        let (About::Finding(tags)
        | About::StillOpen(tags, _)
        | About::TakenBack(tags, ..)) = &self.about
        else {
            return None;
        };
        let of = |one: &&ClosedPaths| {
            one.repo == *repo && tags.files().any(|file| one.paths.holds(file))
        };
        if let Some(closed) = closed.iter().find(of) {
            return Some(Kept::Closed(closed.decision));
        }
        match (tags.goes_out, &self.about) {
            (Some(why), _) if why != GoesOut::Yes => Some(Kept::Marked(why)),
            (
                _,
                About::StillOpen(_, Told::Apart) | About::TakenBack(_, _, Told::Apart),
            ) => Some(Kept::Apart),
            // Its place alone was read there before.
            (None, About::TakenBack(..)) | (Some(_), _) => None,
            (None, _) => Some(Kept::Unsaid),
        }
    }

    /// Whether the merge waits for it.
    pub fn is_for_the_merge(&self) -> bool {
        match &self.about {
            About::Finding(tags) => tags.mends().is_none_or(|mend| mend == Mend::Now),
            About::StillOpen(..) => true,
            About::TakenBack(..) | About::Word(_) => false,
        }
    }
}

/// A finding with what a later verdict says that it became.
struct Found<'t> {
    raised: Raised,
    role: &'t RoleKey,
    tags: &'t Tags,
    became: Option<&'t Became>,
    /// The commit that it was found at.
    at: Option<&'t Sha>,
    /// When the last `changes` of its role was given that judged a later commit and leaves it open.
    left_open: Option<At>,
}

impl Task {
    /// The end of `item` of `pr`; none while it is owed.
    pub fn owed_end(&self, pr: &PullRequestRef, item: &OwedItem) -> Option<&OwedEnd> {
        self.owed_ended.get(pr)?.get(item)
    }

    /// The comment for the author of `pr` that was begun and of which it is not known yet whether it is on GitHub.
    pub fn reply_begun(&self, pr: &PullRequestRef) -> Option<&Recorded<ReplyBegun>> {
        self.replies.get(pr)
    }

    /// Whether the log alone says that the author of `pr` is owed something: a finding or a reviewer's answer without an end, or a
    /// comment that is on its way.
    pub fn owes(&self, pr: &PullRequestRef) -> bool {
        let answers = self.word_answers.get(pr);
        let mut answers = answers.into_iter().flat_map(BTreeMap::keys);
        self.reply_begun(pr).is_some()
            || !self.owed(pr, &[]).is_empty()
            || answers.any(|word| self.owed_end(pr, word).is_none())
    }

    /// Each finding on `pr`, in the order given.
    fn found_on(&self, pr: &PullRequestRef) -> Vec<Found<'_>> {
        let mut found: Vec<Found<'_>> = Vec::new();
        for entry in self.thread(&pr.into()) {
            let Some(verdict) = entry.verdict() else {
                continue;
            };
            // What it judges was raised before it: a member's next verdict may come in the same second.
            for judged in &verdict.judged {
                let mut same = found.iter_mut().filter(|one| one.raised == judged.raised);
                if let Some(one) = same.next() {
                    one.became = Some(&judged.became);
                }
            }
            let by = self.member_id(&entry.event.session);
            // A verdict judges what its reviewer raised, and what another did whose word it takes over.
            let judges = |one: &Found<'_>| {
                one.raised.by == by || verdict.lifts.contains_key(&one.raised.by)
            };
            if verdict.decision == Decision::Changes {
                for one in found.iter_mut().filter(|one| {
                    *one.role == verdict.role
                        && judges(one)
                        && one.at != verdict.sha.as_ref()
                }) {
                    one.left_open = Some(entry.event.at);
                }
            }
            for (finding, tags) in (1..).zip(&verdict.findings) {
                found.push(Found {
                    raised: Raised {
                        by: self.member_id(&entry.event.session).to_owned(),
                        at: entry.event.at,
                        finding,
                    },
                    role: &verdict.role,
                    tags,
                    became: None,
                    at: verdict.sha.as_ref(),
                    left_open: None,
                });
            }
        }
        found
    }

    /// When and how the author of `pr` was told of each item.
    fn told_on(&self, pr: &PullRequestRef) -> BTreeMap<&OwedItem, (At, Told)> {
        let told = self.events.iter().filter_map(|event| {
            let Body::OwedEnded(ended) = &event.body else {
                return None;
            };
            let how = match ended.end {
                OwedEnd::Sent(_) => Told::There,
                OwedEnd::Kept(_) => Told::Apart,
                OwedEnd::NeedsNone(_) => return None,
            };
            (ended.url == *pr).then_some((&ended.item, (event.at, how)))
        });
        told.collect()
    }

    /// What the coworker who opened `pr` is still owed, where people `spoke` there: the findings, those they were told of and that are
    /// not mended or no longer asked for, then the answers. Nothing for any other request.
    pub fn owed(&self, pr: &PullRequestRef, spoken: &[Spoken]) -> Vec<Owed> {
        if !self.is_coworkers(pr) {
            return Vec::new();
        }
        let found = self.found_on(pr);
        let told = self.told_on(pr);
        let is_open = |item: &OwedItem| self.owed_end(pr, item).is_none();
        let mut owed: Vec<Owed> = Vec::new();
        for one in &found {
            let item = OwedItem::Finding(one.raised.clone());
            let why = match one.became {
                None if is_open(&item) => {
                    owed.push(Owed {
                        item,
                        role: Some(one.role.clone()),
                        about: About::Finding(one.tags.clone()),
                    });
                    continue;
                }
                None => {
                    let is_for_now =
                        one.tags.mends().is_none_or(|mend| mend == Mend::Now);
                    let (Some(judged), Some((at, how))) =
                        (one.left_open.filter(|_| is_for_now), told.get(&item))
                    else {
                        continue;
                    };
                    // One that was told after that verdict told the author all of it.
                    if *at > judged {
                        continue;
                    }
                    let item = OwedItem::StillOpen {
                        raised: one.raised.clone(),
                        judged,
                    };
                    if is_open(&item) {
                        owed.push(Owed {
                            item,
                            role: Some(one.role.clone()),
                            about: About::StillOpen(one.tags.clone(), *how),
                        });
                    }
                    continue;
                }
                Some(Became::Fixed) => continue,
                Some(Became::Withdrawn(why)) => why.clone(),
                // Its words name a message or a decision of ours, which say nothing to them.
                Some(Became::Wrong(_) | Became::Decided(_)) => String::new(),
            };
            let Some((_, how)) = told.get(&item) else {
                continue;
            };
            let item = OwedItem::TakenBack(one.raised.clone());
            if is_open(&item) {
                owed.push(Owed {
                    item,
                    role: Some(one.role.clone()),
                    about: About::TakenBack(one.tags.clone(), why, *how),
                });
            }
        }
        // What the owner writes there is no word of a coworker, but where they opened it.
        let of_owner = self
            .outside
            .get(pr)
            .is_some_and(|by| Login::from(by.as_str()).is_owner());
        let words = spoken
            .iter()
            .filter(|one| one.note.asks() && (of_owner || !one.note.author.is_owner()));
        for word in words {
            let item = OwedItem::Word {
                page: word.note.url.clone(),
                since: word.note.since(),
            };
            if !is_open(&item) {
                continue;
            }
            let speaks_to = word.at_line.as_ref().and_then(|line| {
                let mut newest = found.iter().rev();
                newest.find(|one| one.tags.files().any(|file| file == line.path))
            });
            owed.push(Owed {
                item,
                role: speaks_to.map(|one| one.role.clone()),
                about: About::Word(word.clone()),
            });
        }
        owed
    }

    /// What stays with us on `pr`, where `closed` lists what decisions close: the findings, whether they have an end or not, and
    /// what is owed of one that was told before.
    pub fn withheld(&self, pr: &PullRequestRef, closed: &[ClosedPaths]) -> Vec<Owed> {
        let found = self.found_on(pr).into_iter().map(|one| Owed {
            item: OwedItem::Finding(one.raised),
            role: Some(one.role.clone()),
            about: About::Finding(one.tags.clone()),
        });
        let owed = self.owed(pr, &[]).into_iter();
        let later = owed.filter(|one| !matches!(one.about, About::Finding(_)));
        let stays = |one: &Owed| match one.kept(&pr.repo, closed) {
            // A lead let it out.
            Some(Kept::Unsaid) => {
                !matches!(self.owed_end(pr, &one.item), Some(OwedEnd::Sent(_)))
            }
            // One that was sent all the same was told in other words.
            Some(Kept::Marked(_) | Kept::Closed(_) | Kept::Apart) => true,
            None => false,
        };
        found.chain(later).filter(stays).collect()
    }

    /// The newest answer that a reviewer wrote to `item` of `pr`, a word of a coworker.
    pub fn word_answer(&self, pr: &PullRequestRef, item: &OwedItem) -> Option<&str> {
        self.word_answers.get(pr)?.get(item).map(String::as_str)
    }
}
