//! Why a change gets no request of its own now, or stays a draft, and its place in line for one.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    PullRequestRef,
    Repo,
    ShortSha as _,
};
use co_github::{
    MainRow,
    OpenPull,
    crowd::{
        Change,
        Few,
        MENDS,
        WAITS,
    },
    github::GitHub,
};
use co_messages::answer::Asking;

use super::{
    AsPiece as _,
    Crowd,
    CrowdAsk,
    Look,
    NewDraft,
    RowPlans,
    help::Help,
    texts::{
        Nearest,
        NoPlace,
    },
};
use crate::{
    duty::PassError,
    placeline::{
        Finished,
        Tip,
    },
    together::Piece,
};

/// What the author of a draft in line reads: one ask is enough.
const BY_ITSELF: &str = "`co` marks it ready by itself once its last commit is built and it has a place, or tells you what \
                         else is missing: do not send the command again";

impl Tip {
    /// Which push takes the change on this branch out of the line: any one of a branch without a request, and of a draft, its
    /// `own`, one that does more than take the base in.
    fn leaves(&self, own: Option<&PullRequestRef>) -> String {
        let more = match own {
            Some(_) => " that does more than take the base in",
            None => "",
        };
        format!(
            "A push to `{}`{more} takes yours out of the line",
            self.branch
        )
    }
}

/// Why no draft is opened: its repository has as many as it may, whoever asks and whatever for.
struct NoDraft<'n> {
    repo: &'n Repo,
    /// Those it has.
    drafts: &'n [PullRequestRef],
    /// How many it may have.
    most: usize,
    /// Which one takes the change in, or that none does.
    into: String,
}

impl fmt::Display for NoDraft<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NoDraft {
            repo,
            drafts,
            most,
            into,
        } = self;
        let links: Vec<String> = drafts.iter().map(PullRequestRef::to_string).collect();
        write!(
            f,
            "Refused: {repo} has {} drafts, and at most {most} may be: {}. {into}. A place for one more comes free once two of \
             them are one: `co pr join <the link of the one>`, from the folder of the other's branch",
            drafts.len(),
            links.join(", ")
        )
    }
}

/// How a change without a place goes on.
enum Next {
    /// Its author's own review of its last commit comes first.
    Review,
    /// It goes into a draft, and waits for nothing.
    Draft,
    /// It helps or joins a ready one, or waits in line.
    Place,
}

impl<G: GitHub> Crowd<G> {
    /// `piece`, the change of `ask`, as its branch has it go in.
    fn as_said(&self, ask: &CrowdAsk, piece: Piece) -> Piece {
        match ask.branch() {
            Some(branch) => self.line.keeps(&ask.repo, branch, piece),
            None => piece,
        }
    }

    /// Whether the change of `ask` goes in by itself by a word that was said before it stood in line.
    fn stands_alone(&self, ask: &CrowdAsk) -> bool {
        let alone = |branch| self.line.stands_alone(&ask.repo, branch);
        ask.branch().is_some_and(alone)
    }

    /// The draft that the change of `sized`, which has no request yet and is that of `ask`, goes into.
    fn draft_for<'l>(
        &self,
        asking: &Asking,
        ask: &CrowdAsk,
        look: &Look<'l>,
        sized: (&Change<'_>, &[Piece]),
    ) -> Option<Nearest<'l>> {
        let key = ask.branch().unwrap_or(asking.name.as_str());
        let waits = |one: &OpenPull| self.line.holds(&ask.repo, &one.branch);
        look.any_draft(sized, key, waits)
    }

    /// Why the change of `ask`, which has no request yet, goes into one of the `open` ones, a draft too: one of them fits it by
    /// its files or serves the same feature. One that stands in line for a request of its own is sent into none, nor is one
    /// that nothing goes in with or that is kept apart, and one that says why it needs one is sent into no ready one. One draft
    /// more than `few` lets there be beside the `drafts` is opened for none of them.
    fn sent_into(
        &self,
        asking: &Asking,
        ask: &CrowdAsk,
        open: &[OpenPull],
        (few, drafts): (&Few, &[PullRequestRef]),
    ) -> Result<Option<String>, PassError> {
        let change = &ask.change();
        let in_line = |tip: &Tip| self.line.holds(&ask.repo, &tip.branch);
        let stands = ask.tip.as_ref().is_some_and(in_line);
        Ok(self.staff.read(|index, roster| {
            let plans = RowPlans { crowd: self, index };
            let look = Look::of((index, roster), &self.board, open)
                .with_pieces(&plans, few.limits, ask.branch());
            let asker = asking.name.as_str();
            let row = look.row(asker, &ask.repo, |task| self.open_rows(task));
            let rows = Vec::from_iter(row.map(|row| (row.task.to_string(), row.row)));
            let piece = change.piece(plans.counted(&rows), ask.lines);
            let pieces = [self.as_said(ask, piece)];
            let sized = (change, &pieces[..]);
            let all = || look.done.iter().chain(&look.drafts).copied();
            let features = plans.features(&rows);
            let fits = |one: &&OpenPull| {
                let theirs = plans.features(&plans.rows(Some(&one.pr), &[]));
                change.overlaps(one) || !features.is_disjoint(&theirs)
            };
            let repo = &ask.repo;
            let fits = |one: &&OpenPull| fits(one) && (one.draft || !change.may_wait());
            if !stands && let Some(nearest) = look.nearest(sized, all().filter(fits)) {
                let else_ = match nearest.into.draft {
                    true => format!(
                        ". Has it to keep apart? A team lead or the manager says so: `co pr apart <your branch> --repo {repo} \
                         --because \"<why>\"`"
                    ),
                    false => format!(
                        ". Does it not fit? Say why in one sentence, in a line of its text, `{WAITS} <why>`"
                    ),
                };
                return Some(format!(
                    "Refused: an open request of {repo} fits yours, so yours goes into it. {}{else_}",
                    nearest.joins(asker)
                ));
            }
            if !ask.draft || drafts.len() < few.most_drafts {
                return None;
            }
            let into = self.draft_for(asking, ask, &look, sized);
            let refused = NoDraft {
                repo,
                drafts,
                most: few.most_drafts,
                into: into.map_or_else(
                    || look.why_none(&pieces, look.drafts.iter().copied()).to_string(),
                    |nearest| nearest.joins(asker),
                ),
            };
            Some(refused.to_string())
        })?)
    }

    /// Why there may not be the `draft` now, whoever asks; none where it may be, or is one already.
    pub(crate) fn no_draft(&self, draft: &NewDraft) -> Result<Option<String>, PassError> {
        let (repo, into) = match draft {
            NewDraft::Version(repo) => {
                (repo, "A version goes into none of them".to_owned())
            }
            NewDraft::Back(pr) => (
                &pr.repo,
                format!(
                    "{pr} stays ready: mend it while it is, or join two drafts first"
                ),
            ),
        };
        let few = Few::of(&MainRow::all(&self.build)?, repo);
        // One may have been opened a moment ago, before the event of that came.
        self.pulls.moves(repo);
        let drafts = self.drafts(repo, self.clock.now())?;
        let refused = NoDraft {
            repo,
            drafts: &drafts,
            most: few.most_drafts,
            into,
        };
        let is_one = matches!(draft, NewDraft::Back(pr) if drafts.contains(pr));
        Ok((drafts.len() >= few.most_drafts && !is_one).then(|| refused.to_string()))
    }

    /// Why the change of `ask` gets no pull request of its own now, where as many others as may be are ready:
    /// what each of these needs, and which one takes it in. One that is finished and says why it waits is in line for a place
    /// from then on.
    pub(crate) fn refusal(
        &self,
        asking: &Asking,
        ask: &CrowdAsk,
    ) -> Result<Option<String>, PassError> {
        let now = self.clock.now();
        let is_design = self.is_design(ask, now)?;
        if is_design && !ask.draft {
            return Ok(None);
        }
        let few = Few::of(&MainRow::all(&self.build)?, &ask.repo);
        if ask.own.is_some() || ask.draft {
            // A request may have been opened or its text changed a moment ago, before the event of that came.
            self.pulls.moves(&ask.repo);
        }
        let drafts = self.drafts(&ask.repo, now)?;
        if is_design {
            let refused = NoDraft {
                repo: &ask.repo,
                drafts: &drafts,
                most: few.most_drafts,
                into: "A design goes into none of them".to_owned(),
            };
            return Ok((drafts.len() >= few.most_drafts).then(|| refused.to_string()));
        }
        let open = self.changes(&ask.repo, now)?;
        self.let_go(&ask.repo, &open, now)?;
        let own = open.iter().find(|one| Some(&one.pr) == ask.own.as_ref());
        let change = own.map_or(ask.change(), OpenPull::change);
        if let Some(tip) = &ask.tip {
            let mends = || {
                let named = change.mends()?;
                self.stopped_by(&ask.repo, &named)
            };
            if let Some(opener) = self.line.taken_in_by(&ask.repo, &tip.branch)
                && mends().is_none()
            {
                let how = match &opener.own {
                    Some(own) => {
                        format!("run `co pr join {own}` from the folder of your branch")
                    }
                    None => format!(
                        "{} opens it as a draft, and you hear its link",
                        opener.name
                    ),
                };
                return Ok(Some(format!(
                    "Refused: `{}` goes into one request with `{}`, {}'s, which gets the place: {how}. A team lead alone has \
                     it go in by itself: `co pr apart {} --because \"<why>\"`",
                    tip.branch, opener.tip.branch, opener.name, tip.branch
                )));
            }
        }
        self.settle_pushes(&ask.repo, &open);
        // GitHub is asked for the checks only where the ask is refused: a place that is free needs none.
        let free = self.staff.read(|index, roster| {
            let look = Look::of((index, roster), &self.board, &open);
            self.taken(&look, ask, few.most, now).leave_one(few.most)
        })?;
        if ask.own.is_none()
            && (free || ask.draft)
            && let Some(why) = self.sent_into(asking, ask, &open, (&few, &drafts))?
        {
            return Ok(Some(why));
        }
        if ask.draft {
            // The others in line put their commits into the draft of one that takes them in, which has no place by that.
            if let Some(tip) = &ask.tip
                && !self.line.takes_others_in(&ask.repo, &tip.branch)
            {
                self.line.drafts_by(&ask.repo, &tip.branch, now);
            }
            return Ok(None);
        }
        let tested = match free {
            true => BTreeMap::new(),
            false => self.tested(&open, now),
        };
        let lines = own.map(|own| own.lines).or(ask.lines);
        let (refused, rows) = self.staff.read(|index, roster| {
            let plans = RowPlans { crowd: self, index };
            let look = Look::of((index, roster), &self.board, &open)
                .with_tested(tested)
                .with_pieces(&plans, few.limits, ask.branch());
            let rows = match &ask.own {
                Some(own) => plans.rows(Some(own), &[]),
                None => {
                    let row = look
                        .row(asking.name.as_str(), &ask.repo, |task| self.open_rows(task));
                    Vec::from_iter(row.map(|row| (row.task.to_string(), row.row)))
                }
            };
            let rows = plans.counted(&rows);
            let piece = change.piece(rows.clone(), lines);
            let pieces = [self.as_said(ask, piece)];
            let others = || look.done.iter().copied().filter(|one| Some(&one.pr) != ask.own.as_ref());
            let (repo, most) = (&ask.repo, few.most);
            let taken = self.taken(&look, ask, most, now);
            if taken.leave_one(most) {
                return (None, rows);
            }
            let start = format!(
                "Refused: {repo} has {} open requests, and at most {most} may be",
                taken.done
            );
            let ahead = match taken.ahead {
                0 => String::new(),
                1 => ", and 1 change is in line before yours".to_owned(),
                ahead => format!(", and {ahead} changes are in line before yours"),
            };
            let told = self.standings.told();
            let mut lines = String::new();
            for one in others() {
                let takes = look.takes(one, (&change, &pieces));
                let stands = told.of(&one.pr);
                let help = Help::of(&look, one, stands, asking.member.as_str(), takes);
                lines.push_str(&format!("\n- {help}"));
            }
            let sized = (&change, &pieces[..]);
            let waits = ask.branch().is_some_and(|branch| self.line.holds(repo, branch));
            let draft = match waits || ask.own.is_some() {
                true => None,
                false => self.draft_for(asking, ask, &look, sized),
            };
            let joins = draft.is_some();
            let into = draft.or_else(|| look.nearest(sized, others()));
            let into = into.map_or_else(
                || look.why_none(&pieces, others()).to_string(),
                |nearest| nearest.joins(asking.name.as_str()),
            );
            let rest = format!(
                ". Work with their authors: help \
                 one of them to its merge, or put your change into one together with its author.{lines}\n{into}.\nWhat is \
                 not finished stays on your branch, without a request. \
                 Once it waits in line, it stays by itself only by a team lead's word, `co pr apart <branch> --because \
                 \"<why>\"`. \
                 One that mends the red main branch names the run, `{MENDS} <its link>`, and goes first"
            );
            let finished = |tip: &&Tip| ask.own.as_ref().is_none_or(|own| look.finished(own, tip, told.carried()));
            let text = NoPlace { start, ahead, rest };
            let next = match ask.tip.as_ref().is_some_and(|tip| finished(&tip)) {
                _ if joins => Next::Draft,
                true => Next::Place,
                false => Next::Review,
            };
            (Some((text, next)), rows)
        })?;
        let Some(tip) = &ask.tip else {
            return Ok(refused.map(|(text, _)| text.to_string()));
        };
        let change_in_line = |mends| Finished {
            own: ask.own.clone(),
            rows,
            mends,
            asked: ask.own.is_some(),
            unbuilt: ask.unbuilt,
            ..Finished::of(
                (asking.member.as_str(), asking.name.as_str()),
                &ask.repo,
                tip.clone(),
                (&change, lines),
                now.into(),
            )
        };
        Ok(match refused {
            None if ask.unbuilt => {
                let told = self.standings.told();
                let finished = self.staff.read(|index, roster| {
                    let look = Look::of((index, roster), &self.board, &open);
                    ask.own
                        .as_ref()
                        .is_none_or(|own| look.finished(own, tip, told.carried()))
                })?;
                if !finished {
                    return Ok(Some(format!(
                        "Its last commit is not built yet, and your own review of it at {} is not recorded. Record it, then \
                         ask once more: `co` marks it ready by itself then",
                        tip.head.short_sha()
                    )));
                }
                self.line.join(change_in_line(None));
                Some(format!(
                    "It stays a draft until its last commit is built. {BY_ITSELF}. {}",
                    tip.leaves(ask.own.as_ref())
                ))
            }
            None => {
                match ask.own {
                    Some(_) => self.line.goes_in(change_in_line(None), now),
                    None => self.line.drafts_by(&ask.repo, &tip.branch, now),
                }
                None
            }
            Some((text, Next::Draft)) => Some(text.to_string()),
            Some((text, Next::Review)) => Some(format!(
                "{text}. Once your own review of it at {} is recorded, ask again: then you may put it \
                 into one of them, or in line for a place",
                tip.head.short_sha()
            )),
            Some((text, Next::Place))
                if !change.may_wait()
                    && !self.line.holds(&ask.repo, &tip.branch)
                    && !self.stands_alone(ask) =>
            {
                Some(match ask.own {
                    None => format!(
                        "{text}. Does neither fit, no help and no join? Open it as a draft, `gh pr create --draft`: a draft \
                         takes no place"
                    ),
                    Some(_) => format!(
                        "{text}. Does neither fit, no help and no join? Say why in one sentence, in a line of its text, \
                         `{WAITS} <why>`, and ask again: then it waits in line for a place"
                    ),
                })
            }
            Some((text, Next::Place)) => {
                let mends = change
                    .mends()
                    .and_then(|named| self.stopped_by(&ask.repo, &named));
                let mend = mends.as_ref().map_or_else(String::new, |run| {
                    format!(
                        ". The main branch is red, {run}, and yours mends that, so it goes before all that does not, and a \
                         team lead makes room for it"
                    )
                });
                let before = self.line.join(change_in_line(mends));
                let held = self.line.held(&ask.repo, &tip.branch, now);
                let first = self.line.first(&ask.repo, &tip.branch);
                let first = first.and_then(|one| one.goes_first());
                let then = match ask.own {
                    Some(_) => format!(". {BY_ITSELF}"),
                    None => ", and you hear of it".to_owned(),
                };
                Some(format!(
                    "{}{}{mend}. Until it is joined or has a place it waits in line for a place, {before} before it{}. \
                     {held}Help one of those above meanwhile: that is what frees a place{then}. {}",
                    text.start,
                    text.rest,
                    first.unwrap_or_default(),
                    tip.leaves(ask.own.as_ref())
                ))
            }
        })
    }
}
