//! What the reviews of merged requests left: the known issues that stay as they are, what waits for a row, and by weeks how
//! many findings of each kind there were, how many of them were mended, and what each round of a review found.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        btree_map::Entry,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    Became,
    ChangeName,
    Leftover,
    Mend,
    Repo,
    ReviewRound,
    Sha,
};
use co_store::{
    Plan,
    store::ReadStore,
    task::{
        MergedReview,
        Task,
        Tasks as _,
    },
};
use jiff::{
    ToSpan as _,
    civil::Date,
};

use crate::company::{
    Company,
    CompanyError,
};

/// Which merged requests are read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked<'r> {
    /// Those of this repository; none for all.
    pub repo: Option<&'r Repo>,
    /// Those that merged on this day or later; none for all.
    pub since: Option<Date>,
}

impl Asked<'_> {
    /// Whether it takes a request of `repo` that merged on that `day`.
    fn takes(&self, repo: &Repo, day: Date) -> bool {
        self.repo.is_none_or(|only| only == repo)
            && self.since.is_none_or(|since| day >= since)
    }

    /// The reviews of `task` that it takes, each with its repository.
    fn of<'t>(&self, task: &'t Task) -> Vec<(Repo, MergedReview<'t>)> {
        let taken = task.merged_reviews().into_iter().filter_map(|review| {
            let repo = task.repo_of(&review.change)?;
            let is_taken = self.takes(&repo, review.day());
            is_taken.then_some((repo, review))
        });
        taken.collect()
    }
}

/// What one reviewer says of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// Who found it.
    pub reviewer: String,
    /// The commit that was reviewed, which the place is of.
    pub sha: Option<Sha>,
    /// What is wrong there.
    pub text: String,
}

impl Said {
    /// Its text on one line.
    fn line(&self) -> String {
        let text: Vec<&str> = self.text.split_whitespace().collect();
        text.join(" ")
    }

    /// ` at <commit>`; empty where none is known.
    fn at(&self) -> String {
        let sha = self.sha.as_ref();
        sha.map(|sha| format!(" at {sha}")).unwrap_or_default()
    }
}

/// A place of a merged request where its reviews left something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftThere {
    /// The place, as its reviewers name it.
    pub place: String,
    /// The request, by its link where it has one.
    pub request: String,
    /// The day that the request merged.
    pub merged: Date,
    /// What each finding there says, in the order of the reviews.
    pub said: Vec<Said>,
}

impl fmt::Display for LeftThere {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LeftThere {
            place,
            request,
            merged,
            said,
        } = self;
        if let [one] = &said[..] {
            writeln!(f, "- `{place}`: {}", one.line())?;
            let (at, reviewer) = (one.at(), &one.reviewer);
            return writeln!(f, "  {request}{at}, found by {reviewer}, merged {merged}");
        }
        writeln!(f, "- `{place}`, found {} times:", said.len())?;
        for one in said {
            writeln!(f, "  - {}{}: {}", one.reviewer, one.at(), one.line())?;
        }
        writeln!(f, "  {request}, merged {merged}")
    }
}

/// What merged requests left, by repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// The known issues: what is true and stays as it is.
    pub issues: BTreeMap<Repo, Vec<LeftThere>>,
    /// What somebody comes back to, and no row holds yet.
    pub waiting: BTreeMap<Repo, Vec<LeftThere>>,
}

impl Known {
    /// Adds what `review` of `task`, on a request of `repo`, left, where a task `gathers` what is for later.
    fn add(
        &mut self,
        (task, gathers): (&Task, bool),
        repo: &Repo,
        review: &MergedReview<'_>,
    ) {
        let given = &review.given;
        for one in &review.findings {
            let part = match one.mend {
                Mend::Leave if one.is_left() => &mut self.issues,
                Mend::Later if one.waits(task, gathers) => &mut self.waiting,
                Mend::Leave | Mend::Later | Mend::Now => continue,
            };
            let shown = task.shown_by(&review.change);
            let request =
                shown.map_or_else(|| review.change.to_string(), ToString::to_string);
            let by = task.member_id(given.session);
            let said = Said {
                reviewer: task.reviewer(by, given.body).to_owned(),
                sha: given.body.sha.clone(),
                text: one.tags.text.clone(),
            };
            let place = one.tags.place.trim();
            let places = part.entry(repo.clone()).or_default();
            let same =
                |left: &&mut LeftThere| left.place == place && left.request == request;
            match places.iter_mut().find(same) {
                Some(left) => left.said.push(said),
                None => places.push(LeftThere {
                    place: place.to_owned(),
                    request,
                    merged: review.day(),
                    said: vec![said],
                }),
            }
        }
    }

    /// Writes the `part` of it under `head`, a repository after the other.
    fn part(
        f: &mut fmt::Formatter<'_>,
        head: &str,
        part: &BTreeMap<Repo, Vec<LeftThere>>,
    ) -> fmt::Result {
        let all: usize = part.values().map(Vec::len).sum();
        writeln!(f, "{head}: {all}")?;
        for (repo, findings) in part {
            writeln!(f, "\n{repo}, {}:", findings.len())?;
            findings.iter().try_for_each(|one| write!(f, "{one}"))?;
        }
        Ok(())
    }
}

impl fmt::Display for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Known::part(f, "Known issues, which stay as they are", &self.issues)?;
        f.write_str("\n")?;
        let waits = "Waiting for a row, no known issues: somebody mends them";
        Known::part(f, waits, &self.waiting)
    }
}

/// How many findings of a kind there were, and how many of them are mended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// How many there were.
    pub found: usize,
    /// How many are mended: a later review says so, or the row that holds them is done.
    pub mended: usize,
}

/// What the reviews of the requests found that merged in one week.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Week {
    /// How many requests merged that a member reviewed.
    pub requests: usize,
    /// How often their reviewers sent them back.
    pub sent_back: usize,
    /// What was to be mended before the merge.
    pub now: Mended,
    /// What was left for later.
    pub later: Mended,
    /// What stays as it is.
    pub leave: usize,
}

impl Week {
    /// The Monday of the week in which the request of `review` merged.
    fn of(review: &MergedReview<'_>) -> Date {
        let merged = review.day();
        let since_monday = merged.weekday().to_monday_zero_offset();
        merged.saturating_sub(i64::from(since_monday).days())
    }

    /// Counts a finding of that kind.
    fn add(&mut self, mend: Mend, is_mended: bool) {
        let kind = match mend {
            Mend::Now => &mut self.now,
            Mend::Later => &mut self.later,
            Mend::Leave => {
                self.leave += 1;
                return;
            }
        };
        kind.found += 1;
        kind.mended += usize::from(is_mended);
    }
}

/// What one round of the reviews found and took, all reviews together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundSum {
    /// How many reviews had it.
    pub reviews: usize,
    /// How many findings it added.
    pub found: usize,
    /// How many were taken back in it.
    pub withdrawn: usize,
    /// How long it took.
    pub minutes: u64,
    /// In how many of them it is known what the reviewer did.
    pub worked: usize,
    /// The steps of these.
    pub steps: usize,
    /// How often `co code` was used in them.
    pub code: usize,
    /// How often files were searched by hand in them.
    pub searched: usize,
}

impl RoundSum {
    fn add(&mut self, round: &ReviewRound) {
        self.reviews += 1;
        self.found += round.found;
        self.withdrawn += round.withdrawn;
        self.minutes += round.minutes;
        if let Some(worked) = &round.worked {
            self.worked += 1;
            self.steps += worked.steps;
            self.code += worked.code;
            self.searched += worked.searched;
        }
    }
}

/// The reviews by weeks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Weeks {
    /// Each week with a merge, by its Monday.
    pub weeks: BTreeMap<Date, Week>,
    /// The rounds of the reviews that were asked in rounds, the first one first.
    pub rounds: Vec<RoundSum>,
}

impl Weeks {
    /// Counts the `rounds` of one review, each with those of its number.
    fn add(&mut self, rounds: &[ReviewRound]) {
        if self.rounds.len() < rounds.len() {
            self.rounds.resize(rounds.len(), RoundSum::default());
        }
        for (sum, round) in self.rounds.iter_mut().zip(rounds) {
            sum.add(round);
        }
    }
}

/// `sum` for each of `count`, with one place behind the point.
struct Each(usize, usize);

impl fmt::Display for Each {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Each(sum, count) = *self;
        match count {
            0 => f.write_str("–"),
            count => {
                let tenths = (sum * 10 + count / 2) / count;
                write!(f, "{}.{}", tenths / 10, tenths % 10)
            }
        }
    }
}

impl fmt::Display for Weeks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "What the reviews of merged requests found, by the week of the merge. A finding from before its reviewer sorted it \
             counts by its severity.\n\n\
             | week from | requests | sent back, each | now | mended | later | mended | left as it is |\n\
             |---|---|---|---|---|---|---|---|\n",
        )?;
        for (monday, week) in &self.weeks {
            let Week {
                requests,
                sent_back,
                now,
                later,
                leave,
            } = week;
            writeln!(
                f,
                "| {monday} | {requests} | {} | {} | {} | {} | {} | {leave} |",
                Each(*sent_back, *requests),
                now.found,
                now.mended,
                later.found,
                later.mended
            )?;
        }
        if self.rounds.is_empty() {
            return Ok(());
        }
        f.write_str(
            "\nThe rounds of a review, for each review that had it:\n\n\
             | round | reviews | findings | taken back | minutes | steps | co code | searched by hand |\n\
             |---|---|---|---|---|---|---|---|\n",
        )?;
        for (number, round) in (1..).zip(&self.rounds) {
            let minutes = usize::try_from(round.minutes).unwrap_or(usize::MAX);
            writeln!(
                f,
                "| {number} | {} | {} | {} | {} | {} | {} | {} |",
                round.reviews,
                Each(round.found, round.reviews),
                Each(round.withdrawn, round.reviews),
                Each(minutes, round.reviews),
                Each(round.steps, round.worked),
                Each(round.code, round.worked),
                Each(round.searched, round.worked)
            )?;
        }
        Ok(())
    }
}

/// The plans of the tasks whose rows hold findings, each read once.
struct Plans<'s, S> {
    store: &'s S,
    read: BTreeMap<String, Arc<Plan>>,
}

impl<S: AsRef<ReadStore>> Plans<'_, S> {
    /// Whether the row that `held` names is done; `own` is the task whose log holds the line.
    fn done(&mut self, own: &Task, held: &Leftover) -> Result<bool, CompanyError> {
        let task = held
            .task
            .as_ref()
            .map_or(own.id.as_str(), |task| task.as_str());
        let plan = match self.read.entry(task.to_owned()) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(new) => new.insert(self.store.as_ref().plan(task)?),
        };
        Ok(plan.of_id(&held.row).any(|row| row.done()))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What the merged requests that `asked` takes left: the known issues, and what waits for a row.
    pub fn known_issues(&self, asked: Asked<'_>) -> Result<Known, CompanyError> {
        let gathers = self.build.later_task()?.is_some();
        let mut known = Known::default();
        let tasks: Vec<Arc<Task>> = self.store.as_ref().tasks()?.tasks;
        for task in &tasks {
            for (repo, review) in asked.of(task) {
                known.add((task, gathers), &repo, &review);
            }
        }
        for left in known.issues.values_mut().chain(known.waiting.values_mut()) {
            left.sort_by_key(|one| one.merged);
        }
        Ok(known)
    }

    /// What the reviews of the merged requests that `asked` takes found, by weeks and by rounds.
    pub fn reviewed_by_weeks(&self, asked: Asked<'_>) -> Result<Weeks, CompanyError> {
        let mut weeks = Weeks::default();
        let mut plans = Plans {
            store: &self.store,
            read: BTreeMap::new(),
        };
        let mut seen: BTreeSet<ChangeName> = BTreeSet::new();
        let tasks: Vec<Arc<Task>> = self.store.as_ref().tasks()?.tasks;
        for task in &tasks {
            for (_, review) in asked.of(task) {
                let week = weeks.weeks.entry(Week::of(&review)).or_default();
                // Several tasks may link one request.
                if seen.insert(review.change.clone()) {
                    week.requests += 1;
                    week.sent_back += task.rounds(&review.change).len();
                }
                for one in &review.findings {
                    let is_mended = match (one.became, one.held) {
                        (Some(became), _) => *became == Became::Fixed,
                        (None, Some(held)) => plans.done(task, held)?,
                        (None, None) => false,
                    };
                    week.add(one.mend, is_mended);
                }
                weeks.add(&review.given.body.rounds);
            }
        }
        Ok(weeks)
    }
}
