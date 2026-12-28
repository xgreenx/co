//! The finished changes that go together into one request while they wait for a place: at most [`MOST`] that share no file,
//! that are small together and none of which waits for another. One of them opens the request, the others put their commits
//! into it, and the place goes to that request. A change stays by itself only by a team lead's word.

use std::collections::HashMap;

use co_core::{
    PullRequestRef,
    Repo,
};
use co_messages::messages::record::Wake;
use serde::{
    Deserialize,
    Serialize,
};

use super::Finished;
use crate::duty::Tell;

/// How many changes go into one request at most: more of them, and a finding on one holds too many others.
const MOST: usize = 3;

/// The folder of the workflows, whose files no join pushes.
const WORKFLOWS: &str = ".github/workflows/";

/// How many lines a change without points has at most to go in with others.
const SMALL: u64 = 1500;

/// How large a change is, by which others go in with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Size {
    /// The points of its rows together.
    Points(u32),
    /// The lines it changes, where no row of it has points; none where they are not known.
    Lines(Option<u64>),
}

impl Size {
    /// How many of the `most` points of one request it takes; none where it goes in by itself.
    pub(crate) fn takes(self, most: u32) -> Option<u32> {
        match self {
            Size::Points(points) => (points <= most).then_some(points),
            Size::Lines(lines) => lines.is_none_or(|lines| lines <= SMALL).then_some(0),
        }
    }

    /// Whether it and `other` stay within the `most` points of one request.
    pub(crate) fn goes_with(self, other: Size, most: u32) -> bool {
        let both = self.takes(most).zip(other.takes(most));
        both.is_some_and(|(one, other)| one + other <= most)
    }
}

/// What the plans say of the finished changes in line.
pub(crate) trait Plans {
    /// Whether one of the two waits for the other.
    fn in_order(&self, one: &Finished, other: &Finished) -> bool;

    /// How large it is.
    fn size(&self, one: &Finished) -> Size;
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

    /// How many changes it is: itself, and those that its request took in.
    fn brings(&self) -> usize {
        1 + self.took
    }

    /// Whether it can take others in: a request, or a branch whose author opens one next. One whose place ran out holds no
    /// others up.
    fn can_open(&self) -> bool {
        let opens = self.works.is_none() || self.own.is_some() && !self.ran_out;
        opens && self.apart.is_none() && self.mends.is_none()
    }

    /// Whether it may go in with another: nothing else than its turn holds it, and what it changes is known. A join pushes
    /// no file of a workflow, so whoever changes one opens a request of their own.
    fn may_group(&self) -> bool {
        self.waits()
            && !self.unbuilt
            && !self.files.iter().any(|file| file.starts_with(WORKFLOWS))
            && self.mends.is_none()
            && self.apart.is_none()
            && !self.files.is_empty()
    }

    /// Whether both can stand in one request: they are of one repository, share no file, and `plans` says that neither
    /// waits for the other.
    fn fits(&self, other: &Finished, plans: &impl Plans) -> bool {
        self.repo == other.repo
            && !self.files.iter().any(|file| other.files.contains(file))
            && !plans.in_order(self, other)
    }

    /// Puts those of `line` that wait in `repo` together, for `most` points in one request, and says who hears of it, those
    /// too of the groups that `parted`.
    pub(crate) fn group(
        line: &mut [Finished],
        (repo, most): (&Repo, u32),
        parted: Vec<Parted>,
        plans: &impl Plans,
    ) -> Vec<Tell> {
        let may_group = |one: &&Finished| one.repo == *repo && one.may_group();
        let takes: HashMap<String, Option<u32>> = line
            .iter()
            .filter(may_group)
            .map(|one| (one.tip.branch.clone(), plans.size(one).takes(most)))
            .collect();
        let points = |one: &Finished| takes.get(&one.tip.branch).copied().flatten();
        for at in 0..line.len() {
            let one = &line[at];
            if one.repo != *repo || !one.may_group() || one.together.is_some() {
                continue;
            }
            let Some(own) = points(one) else { continue };
            let fits_all = |opener: &Finished| {
                let mut members = line.iter().filter(|other| {
                    other.repo == *repo && other.goes_into(&opener.tip.branch)
                });
                members.all(|member| member.fits(one, plans))
            };
            let has_room = |opener: &&Finished| {
                let members = line.iter().filter(|other| {
                    other.repo == *repo && other.goes_into(&opener.tip.branch)
                });
                let (brought, theirs) = members.fold((0, 0), |(brought, sum), member| {
                    (brought + member.brings(), sum + points(member).unwrap_or(0))
                });
                opener.leads()
                    && opener.may_group()
                    && brought + one.brings() <= MOST
                    && theirs + own <= most
            };
            let group = line.iter().filter(has_room).find(|opener| fits_all(opener));
            if let Some(into) = group.map(|opener| opener.tip.branch.clone()) {
                line[at].together = Some(Together::into(&into));
                continue;
            }
            let free = |other: &(usize, &Finished)| {
                let (place, other) = other;
                *place != at
                    && other.may_group()
                    && other.together.is_none()
                    && other.brings() + one.brings() <= MOST
                    && points(other).is_some_and(|theirs| theirs + own <= most)
                    && other.fits(one, plans)
            };
            let Some((with, _)) = line.iter().enumerate().find(free) else {
                continue;
            };
            let first = at.min(with);
            // One that takes others in already as a draft needs nothing opened, and one that says it stands alone takes none.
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
            let stays = one.apart.is_none() && one.mends.is_none();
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
                    false => Tell::ask(to, text, Wake::Now),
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
                "\n- Take the line `Alone:` out of its text: a request that has one takes nothing in."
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
