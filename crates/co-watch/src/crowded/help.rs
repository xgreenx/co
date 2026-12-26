//! What an open request needs to come to its merge, and the command by which another member helps it there.

use std::{
    collections::BTreeMap,
    fmt,
    slice,
};

use co_core::{
    Decision,
    PullRequestRef,
    Subject,
};
use co_github::{
    OpenPull,
    github::{
        pull_request::Checks,
        state::MergeStatus,
    },
};
use co_store::task::Turn;

use super::Look;
use crate::standings::Standing;

/// The files that a request changes and the change beside it too.
pub(crate) struct Shared<'f>(pub(crate) Vec<&'f str>);

impl fmt::Display for Shared<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.as_slice() {
            [] => f.write_str("changes no file of yours"),
            [one] => write!(f, "changes {one} too"),
            [one, rest @ ..] => {
                write!(f, "changes {one} and {} more of your files", rest.len())
            }
        }
    }
}

/// An open request as one reads of it who found no place beside it.
pub(crate) struct Help<'l> {
    pr: &'l PullRequestRef,
    /// Who goes on with it, by name.
    author: Option<&'l str>,
    /// Whether that is who reads this.
    own: bool,
    need: Need<'l>,
    /// The files both change, where it takes the change in.
    takes: Option<Shared<'l>>,
}

/// What a request needs right now, the first of these that it lacks.
enum Need<'l> {
    /// It conflicts with this branch.
    Base(&'l str),
    /// What these reviewers ask to change at its head.
    Changes(Vec<&'l str>),
    /// The end of a failed check.
    Mend,
    /// The word of its author, who finished it as a draft.
    Ready,
    /// A review that the reader may give, by its positions.
    Yours(String),
    /// Reviews that nobody has taken, by their positions, which the reader does not hold.
    Reviews(String),
    /// The end of the reviews of those who read it, by name.
    Readers(Vec<String>),
    /// The end of its checks.
    Tests,
    /// Its merge alone.
    Merge,
}

impl<'l> Help<'l> {
    /// What `one`, which stands so by what GitHub last told, needs from `member`; `takes` is what it shares with their
    /// change where it takes that in.
    pub(crate) fn of(
        look: &Look<'l>,
        one: &'l OpenPull,
        standing: Option<&Standing>,
        member: &str,
        takes: Option<Vec<&'l str>>,
    ) -> Help<'l> {
        let author = look.author(&one.pr);
        Help {
            pr: &one.pr,
            author: author.map(|(_, name)| name),
            own: author.is_some_and(|(session, _)| session == member),
            need: Need::of(look, one, standing, member),
            takes: takes.map(Shared),
        }
    }
}

impl<'l> Need<'l> {
    fn of(
        look: &Look<'l>,
        one: &'l OpenPull,
        standing: Option<&Standing>,
        member: &str,
    ) -> Need<'l> {
        let merge = standing.and_then(|standing| Some(standing.merges()?.status));
        if merge == Some(MergeStatus::Dirty) {
            return Need::Base(&one.base);
        }
        let changes = Need::asked(look, one);
        if !changes.is_empty() {
            return Need::Changes(changes);
        }
        // Checks of an earlier head say nothing of this one.
        let ci = standing.and_then(|standing| standing.ci.as_ref());
        let ci = ci.filter(|ci| one.commits.last().is_none_or(|head| *head == ci.head));
        let checks = ci.map(Checks::from);
        if checks == Some(Checks::Failing) {
            return Need::Mend;
        }
        if one.draft {
            return Need::Ready;
        }
        let seats = look.board.seats(&one.pr).unwrap_or_default().seats;
        if let Some(seat) = seats.iter().find(|seat| seat.free_for(member)) {
            return Need::Yours(Turn::positions(slice::from_ref(&seat.group)));
        }
        let (read, open): (Vec<_>, Vec<_>) =
            seats.into_iter().partition(|seat| seat.to.is_some());
        if !open.is_empty() {
            let groups: Vec<_> = open.into_iter().map(|seat| seat.group).collect();
            return Need::Reviews(Turn::positions(&groups));
        }
        let read: Vec<String> = read.into_iter().filter_map(|seat| seat.name).collect();
        match checks {
            _ if !read.is_empty() => Need::Readers(read),
            Some(Checks::Passing) => Need::Merge,
            _ => Need::Tests,
        }
    }

    /// Who asks for changes at the newest commit of `one`, by name: each by their last verdict in a position.
    fn asked(look: &Look<'l>, one: &OpenPull) -> Vec<&'l str> {
        let Some(head) = one.commits.last() else {
            return Vec::new();
        };
        let mut last = BTreeMap::new();
        for task in look.index.open() {
            let given = task.verdicts().filter(|given| {
                given.body.subject == Subject::PullRequest(one.pr.clone())
                    && given.body.sha.as_ref() == Some(head)
            });
            for given in given {
                let member = task.member_id(given.session);
                let name = task.names.get(member).map_or(member, String::as_str);
                last.insert((name, &given.body.role), given.body.decision);
            }
        }
        let mut asked: Vec<&str> = last
            .into_iter()
            .filter(|(_, decision)| *decision == Decision::Changes)
            .map(|((name, _), _)| name)
            .collect();
        asked.dedup();
        asked
    }
}

impl fmt::Display for Help<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Help {
            pr,
            author,
            own,
            need,
            takes,
        } = self;
        write!(f, "{pr}")?;
        match author {
            Some(_) if *own => f.write_str(", yours,")?,
            Some(author) => write!(f, ", {author}'s,")?,
            None => {}
        }
        let offer = |f: &mut fmt::Formatter<'_>, what: &str| match author {
            Some(author) if !own => write!(
                f,
                " Offer to {what}: `co msg send {author} --body-file -`, and push it on the yes."
            ),
            _ => Ok(()),
        };
        match need {
            Need::Base(base) => {
                write!(f, " conflicts with `{base}`.")?;
                offer(f, &format!("take `{base}` in"))?;
            }
            Need::Changes(names) => {
                write!(
                    f,
                    " needs the changes that {} asked for: `co pr state {pr}`.",
                    names.join(", ")
                )?;
                offer(f, "make one of them")?;
            }
            Need::Mend => {
                write!(f, " has a failed check: `co pr state {pr}`.")?;
                offer(f, "mend it")?;
            }
            Need::Ready => {
                f.write_str(" is a finished draft and needs its author's `gh pr ready`.")?
            }
            Need::Yours(positions) => write!(
                f,
                " needs a review by {positions}, which you can give: `co pr take {pr}`."
            )?,
            Need::Reviews(positions) => write!(
                f,
                " needs a review by {positions}, whom you can't stand in for."
            )?,
            Need::Readers(names) => write!(f, " is read by {}.", names.join(", "))?,
            Need::Tests => {
                write!(f, " waits for its checks: `co pr state {pr}`.")?;
            }
            Need::Merge => f.write_str(" has all it needs and merges next.")?,
        }
        match takes {
            Some(shared) => write!(f, " It takes your change in, and {shared}."),
            None => Ok(()),
        }
    }
}
