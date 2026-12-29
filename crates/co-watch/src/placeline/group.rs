//! The finished changes that go together into one request while they wait for a place: those that [`Piece::together`] lets, that
//! share no file and none of which waits for another. One of them opens the request, the others put their commits
//! into it, and the place goes to that request. A change stays by itself only by a team lead's word, and a version always.

use std::collections::HashMap;

use co_core::{
    PullRequestRef,
    Repo,
};
use co_github::crowd::JoinLimits;
use co_messages::messages::record::Wake;
use serde::{
    Deserialize,
    Serialize,
};

use super::Finished;
use crate::{
    duty::Tell,
    together::{
        Counted,
        Piece,
    },
};

/// What the plans say of the finished changes in line.
pub(crate) trait Plans {
    /// Whether one of the two waits for the other.
    fn in_order(&self, one: &Finished, other: &Finished) -> bool;

    /// The rows that it is for, with their points as the plans have them now.
    fn rows(&self, one: &Finished) -> Vec<Counted>;
}

/// The request that a finished change goes in with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Together {
    /// The branch whose request takes the others in; its own for the one that opens it.
    pub into: String,
    /// What its author heard of it: the branches that go together, and the request's link.
    pub heard: Vec<String>,
}

impl Together {
    fn into(branch: &str) -> Together {
        Together {
            into: branch.to_owned(),
            heard: Vec::new(),
        }
    }
}

/// Why a finished change goes in by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    /// The team lead whose word it is, by name.
    pub by: String,
    /// Their reason.
    pub because: String,
}

/// A finished change whose author heard that it goes into another's request, which takes it in no more.
pub(crate) struct Parted {
    branch: String,
    /// The branch of that request.
    into: String,
}

impl Finished {
    /// Whether its commits go into the request of another one in line.
    pub(crate) fn follows(&self) -> bool {
        self.together
            .as_ref()
            .is_some_and(|together| together.into != self.tip.branch)
    }

    /// Whether its request takes others of the line in.
    pub(crate) fn leads(&self) -> bool {
        self.together
            .as_ref()
            .is_some_and(|together| together.into == self.tip.branch)
    }

    /// The place in `line` of the one whose request takes in the one at `at`; none where it goes into none.
    pub(crate) fn opener(line: &[Finished], at: usize) -> Option<usize> {
        let one = line.get(at).filter(|one| one.follows())?;
        let into = &one.together.as_ref()?.into;
        line.iter().position(|other| other.is(&one.repo, into))
    }

    fn goes_into(&self, branch: &str) -> bool {
        let together = self.together.as_ref();
        together.is_some_and(|together| together.into == branch)
    }

    /// It as a part of one request, with those that its request took in.
    pub(crate) fn piece(&self) -> Piece {
        Piece {
            changes: 1 + self.took,
            rows: self.rows.clone(),
            lines: self.lines,
            workflow: Piece::has_workflow(&self.files),
            alone: self.is_by_itself(),
        }
    }

    /// Whether it goes in by itself: by a team lead's word, as a version, or as what mends the red main branch.
    fn is_by_itself(&self) -> bool {
        self.version || self.mends.is_some() || self.apart.is_some()
    }

    /// Whether it can take others in: a request, or a branch whose author opens one next. One whose place ran out holds no
    /// others up.
    fn can_open(&self) -> bool {
        let opens = self.works.is_none() || self.own.is_some() && !self.ran_out;
        opens && !self.is_by_itself()
    }

    /// Whether it may go in with another: nothing else than its turn holds it, and what it changes is known.
    fn may_group(&self) -> bool {
        self.waits() && !self.unbuilt && !self.files.is_empty()
    }

    /// Whether both are of one repository, share no file, and `plans` says that neither waits for the other.
    fn is_beside(&self, other: &Finished, plans: &impl Plans) -> bool {
        self.repo == other.repo
            && !self.files.iter().any(|file| other.files.contains(file))
            && !plans.in_order(self, other)
    }

    /// Puts those of `line` that wait in `repo` together, within the `limits` of one request, and says who hears of it, those
    /// too of the groups that `parted`.
    pub(crate) fn group(
        line: &mut [Finished],
        (repo, limits): (&Repo, JoinLimits),
        parted: Vec<Parted>,
        plans: &impl Plans,
    ) -> Vec<Tell> {
        let pieces = line.iter().filter(|one| one.repo == *repo);
        let pieces: HashMap<String, Piece> = pieces
            .map(|one| (one.tip.branch.clone(), one.piece()))
            .collect();
        let fits = |all: &[&Finished]| {
            let pieces = all.iter().filter_map(|one| pieces.get(&one.tip.branch));
            Piece::together(pieces, limits).is_ok()
        };
        for at in 0..line.len() {
            let one = &line[at];
            let is_free = one.repo == *repo && one.may_group() && one.together.is_none();
            if !is_free || !fits(&[one]) {
                continue;
            }
            let takes = |opener: &&Finished| {
                let members = line.iter().filter(|other| {
                    other.repo == *repo && other.goes_into(&opener.tip.branch)
                });
                let mut all: Vec<&Finished> = members.collect();
                let apart = all.iter().all(|member| member.is_beside(one, plans));
                all.push(one);
                opener.leads() && opener.may_group() && apart && fits(&all)
            };
            let group = line.iter().find(takes);
            if let Some(into) = group.map(|opener| opener.tip.branch.clone()) {
                line[at].together = Some(Together::into(&into));
                continue;
            }
            let free = |other: &(usize, &Finished)| {
                let (place, other) = other;
                *place != at
                    && other.may_group()
                    && other.together.is_none()
                    && other.is_beside(one, plans)
                    && fits(&[other, one])
            };
            let Some((with, _)) = line.iter().enumerate().find(free) else {
                continue;
            };
            let first = at.min(with);
            // One that takes others in already as a draft needs nothing opened, and one that says it mends the main branch takes none.
            let opens = [first, at.max(with)]
                .into_iter()
                .min_by_key(|&place| (line[place].alone, line[place].own.is_none()))
                .unwrap_or(first);
            let into = line[opens].tip.branch.clone();
            for place in [at, with] {
                line[place].together = Some(Together::into(&into));
            }
            // The request stands where the first of them stood.
            line[first..=opens].rotate_right(1);
        }
        let mut tells = Finished::hear_together(line, repo);
        tells.extend(parted.into_iter().filter_map(|Parted { branch, into }| {
            let one = line.iter().find(|one| one.is(repo, &branch))?;
            one.together.is_none().then(|| {
                let text = format!(
                    "**Your branch `{branch}` waits by itself again in {repo}:** `{into}` takes it in no more. It keeps its \
                     place in line, and you hear of a place or of others to go with.",
                );
                Tell::notice(one.member.clone(), text, Wake::Ride)
            })
        }));
        tells
    }

    /// Ends the groups of `repo` that lack their opener, and those that nobody goes into: each that goes into none any more and
    /// whose author had heard of one.
    pub(crate) fn part(line: &mut [Finished], repo: &Repo) -> Vec<Parted> {
        let openers: Vec<String> = line
            .iter()
            .filter(|one| one.repo == *repo && one.leads() && one.can_open())
            .map(|one| one.tip.branch.clone())
            .collect();
        let mut left = Vec::new();
        for one in line.iter_mut().filter(|one| one.follows()) {
            if one.repo != *repo {
                continue;
            }
            let stays = !one.is_by_itself();
            if let Some(together) = one
                .together
                .take_if(|together| !stays || !openers.contains(&together.into))
                && !together.heard.is_empty()
            {
                left.push(Parted {
                    branch: one.tip.branch.clone(),
                    into: together.into,
                });
            }
        }
        let followers: Vec<(String, String)> = line
            .iter()
            .filter(|one| one.repo == *repo && one.follows())
            .filter_map(|one| {
                Some((one.together.as_ref()?.into.clone(), one.tip.branch.clone()))
            })
            .collect();
        for one in line
            .iter_mut()
            .filter(|one| one.repo == *repo && one.leads())
        {
            let Some(together) = one.together.as_mut() else {
                continue;
            };
            let comes = |branch: &String| {
                followers.contains(&(one.tip.branch.clone(), branch.clone()))
            };
            // Whoever comes back hears of it again.
            together.heard.retain(comes);
            let followed = followers.iter().any(|(into, _)| *into == one.tip.branch);
            // One that took others in keeps its place through the pushes that follow.
            if one.apart.is_some() || !followed && one.took == 0 {
                one.together = None;
            }
        }
        left
    }

    /// What the authors of the groups of `repo` hear, each thing once.
    fn hear_together(line: &mut [Finished], repo: &Repo) -> Vec<Tell> {
        let mut tells = Vec::new();
        for at in 0..line.len() {
            let one = &line[at];
            let Some(together) = one.together.as_ref().filter(|_| one.repo == *repo)
            else {
                continue;
            };
            let named = |others: &[&Finished]| {
                let others = others
                    .iter()
                    .map(|other| format!("`{}`, {}'s", other.tip.branch, other.name));
                others.collect::<Vec<_>>().join(", and ")
            };
            let (facts, text, waits) = if one.leads() {
                let others = line.iter().filter(|other| {
                    other.repo == *repo
                        && other.follows()
                        && other.goes_into(&together.into)
                });
                let others: Vec<&Finished> = others.collect();
                let facts = others
                    .iter()
                    .map(|other| other.tip.branch.clone())
                    .collect();
                (facts, one.opens(&named(&others)), false)
            } else {
                let Some(opener) =
                    line.iter().find(|other| other.is(repo, &together.into))
                else {
                    continue;
                };
                let link = opener.own.as_ref().map(PullRequestRef::to_string);
                let facts: Vec<String> = [Some(opener.tip.branch.clone()), link]
                    .into_iter()
                    .flatten()
                    .collect();
                (
                    facts,
                    one.joins(opener, &named(&[opener])),
                    opener.own.is_none(),
                )
            };
            let new = facts.iter().any(|fact| !together.heard.contains(fact));
            let to = one.member.clone();
            if let Some(together) = line[at].together.as_mut().filter(|_| new) {
                let unheard = facts
                    .into_iter()
                    .filter(|fact| !together.heard.contains(fact));
                let unheard: Vec<String> = unheard.collect();
                together.heard.extend(unheard);
                // Without a link there is nothing to do yet.
                tells.push(match waits {
                    true => Tell::notice(to, text, Wake::Ride),
                    false => Tell::act(to, text, Wake::Now),
                });
            }
        }
        tells
    }

    /// What the author of the one whose request takes `others` in hears.
    fn opens(&self, others: &str) -> String {
        let (branch, repo) = (&self.tip.branch, &self.repo);
        let open = match &self.own {
            Some(own) => format!("They put their commits into {own}."),
            None => "**Open its request as a draft now,** from the folder of the branch: a draft takes no place. They hear its \
                     link by themselves."
                .to_owned(),
        };
        let alone = match self.alone {
            true => {
                "\n- Take the line `Mends:` out of its text, since it mends no red run now: a request that has one takes \
                 nothing in."
            }
            false => "",
        };
        format!(
            "**Your branch `{branch}` takes in {others}, for one request of {repo}:** they wait for a place too, and share no \
             file with yours.\n- {open}{alone}\n- **Once their commits are in,** record your own review at the new commit and \
             run `gh pr ready <link>`. The place goes to this request, where the first of you stood.\n- {}",
            self.stays_apart()
        )
    }

    /// What the author of one that goes into the request of `opener`, whose branch and author are `named`, hears.
    fn joins(&self, opener: &Finished, named: &str) -> String {
        let (branch, repo) = (&self.tip.branch, &self.repo);
        let how = match &opener.own {
            Some(own) => format!(
                "**Do it now:** `co pr join {own}`, from the folder of your branch. With that you are done waiting"
            ),
            None => format!(
                "{} opens it as a draft, and you hear its link with the command",
                opener.name
            ),
        };
        format!(
            "**Your branch `{branch}` goes into one request of {repo} with {named}:** both wait for a place and share no \
             file.\n- {how}.\n- {}",
            self.stays_apart()
        )
    }

    /// Who can say that it goes in by itself.
    fn stays_apart(&self) -> String {
        format!(
            "Would a finding on yours hold the others for long, as on how the store is written? Then a team lead says so: `co \
             pr apart {} --because \"<why>\"`. Nobody else can.",
            self.tip.branch
        )
    }
}
