//! Whether a test holds each guard that a change adds to a contract. A run on another machine switches each off in turn;
//! its end is read when the lints are asked again.

use std::{
    collections::BTreeMap,
    path::Path,
};

use co_callers::Switched;
use co_core::{
    Clock as _,
    CommandRunner,
    Refusal,
    Sha,
    SystemClock,
};
use co_facts::Find;
use co_lints::{
    Gap,
    Lint,
    Linted,
};
use co_run::{
    Adder,
    End,
    Entry,
    Heard,
    InTurn,
    Lane,
    Lanes,
    State,
    What,
};
use co_watch::lints::{
    ByIndex as _,
    LintAsk,
    TriedGuards,
};
use jiff::SignedDuration;

use crate::{
    Company,
    cmd::run::Queue,
};

/// How many guards one run tries: the job's first line holds a word for each.
const MOST: usize = 300;
/// How far back a run for the same files is looked for: each run of the queue has a file.
pub(crate) const BACK: SignedDuration = SignedDuration::from_hours(48);
/// What runs a project's tests, each time with the same made-up values.
const TESTS: [&str; 4] = ["forge", "test", "--fuzz-seed", "0x1"];

/// The run that tries the guards of a project.
pub(crate) trait TriesGuards {
    /// The tree of the commit `head` of `clone`, and what the run gets in turn.
    fn in_turn(
        &self,
        runner: &dyn CommandRunner,
        clone: &Path,
        head: &Sha,
    ) -> Result<(Sha, InTurn), Refusal>;

    /// Whether `run` tries the same guards of the same files, by `turn`.
    fn is_tried_by(&self, run: &Entry, turn: &InTurn) -> bool;

    /// The run of `owner` for `change` in `clone`, by what [`TriesGuards::in_turn`] told.
    fn run(
        &self,
        owner: String,
        change: &LintAsk,
        clone: &Path,
        in_turn: (Sha, InTurn),
    ) -> What;
}

impl TriesGuards for Switched {
    fn in_turn(
        &self,
        runner: &dyn CommandRunner,
        clone: &Path,
        head: &Sha,
    ) -> Result<(Sha, InTurn), Refusal> {
        let mut words = self.words();
        words.truncate(MOST);
        let places = self.finds(Lint::UNTESTED_GUARD.name, |index| index < MOST);
        let names = places
            .iter()
            .map(|find| format!("{}:{} {}", find.file, find.line, find.key));
        let (head, tree) = InTurn::trees(runner, clone, head, &self.files)?;
        let turn = InTurn {
            tree,
            option: self.option().to_owned(),
            first: self.first(),
            words,
            names: names.collect(),
            sets: self.sets_block.clone(),
        };
        Ok((head, turn))
    }

    fn is_tried_by(&self, run: &Entry, turn: &InTurn) -> bool {
        run.what.in_turn.as_ref() == Some(turn)
            && Path::new(&self.folder) == run.what.folder
    }

    fn run(
        &self,
        owner: String,
        change: &LintAsk,
        clone: &Path,
        (tree, turn): (Sha, InTurn),
    ) -> What {
        What {
            owner,
            task: None,
            row: None,
            repo: Some(change.repo.clone()),
            clone: clone.to_owned(),
            folder: self.folder.trim_end_matches('/').into(),
            commit: Some(change.head.clone()),
            of_commit: false,
            tree: Some(tree),
            command: TESTS.map(str::to_owned).into(),
            lane: Lane::Away,
            front: None,
            alone: false,
            mac: None,
            server: Some("it tries the tests of a change without its guards".to_owned()),
            public: false,
            part: None,
            in_turn: Some(turn),
            carries: Vec::new(),
            carried_by: None,
            picked: None,
            push: None,
            trial: false,
            adder: Adder::default(),
            github: None,
        }
    }
}

/// The guards of a change, in the clone that holds it.
pub(crate) struct Guards<'c, 'e> {
    pub(crate) company: &'c Company<'e>,
    pub(crate) clone: &'c Path,
    pub(crate) runner: &'c dyn CommandRunner,
}

/// What is known of the guards of one project.
enum Tried {
    /// What the tests noticed of each, and which tests may hold one all the same, a text for each reason.
    Heard(Vec<Heard>, Vec<String>),
    /// Nothing yet, with the reason.
    Not(String),
}

impl Tried {
    fn going(id: u64, turn: &InTurn) -> Tried {
        Tried::Not(format!(
            "run {id} switches each of the {} off in turn; ask again once a message tells its end",
            turn.words.len()
        ))
    }
}

/// What the runs over the guards of a change told.
struct Told {
    linted: Linted,
    finds: Vec<Find>,
    /// Whether a test that no run hears may hold one of them.
    may_hold: bool,
}

impl Told {
    /// Adds that the guards of `project` were not all tried, and why.
    fn miss(&mut self, project: &Switched, why: String) {
        let below = format!("./{}", project.folder);
        let lint = Lint::UNTESTED_GUARD.name();
        self.linted.miss(lint, &below, Gap::Tool(why));
    }

    /// Adds what the tests of `project` noticed of each guard, where those that `unheard` tells of may hold one too.
    fn hear(&mut self, project: &Switched, heard: &[Heard], unheard: &[String]) {
        let missed = project.finds(Lint::UNTESTED_GUARD.name, |index| {
            heard.get(index) == Some(&Heard::Missed)
        });
        if unheard.is_empty() {
            self.finds.extend(missed);
        } else if !missed.is_empty() {
            self.may_hold = true;
            let places = missed
                .iter()
                .map(|find| format!("{}:{} {}", find.file, find.line, find.key));
            self.linted.by_hand.push(format!(
                "{}: no test misses them, but {}",
                places.collect::<Vec<_>>().join(", "),
                unheard.join(", and ")
            ));
        }
        let tried = heard.iter().filter(|one| **one != Heard::Unsure).count();
        let untried = project.words().len() - tried;
        if untried > 0 {
            self.miss(
                project,
                format!(
                    "the tests came to no end without {untried} of the guards there, or there was no time left"
                ),
            );
        }
    }

    /// All of it. Where each guard was tried and a test may hold one all the same, the lint has not looked: what it found
    /// before stands.
    fn linted(mut self) -> Linted {
        self.linted.by_index(&Lint::UNTESTED_GUARD, self.finds);
        let name = Lint::UNTESTED_GUARD.name;
        let read_all = |gaps: &BTreeMap<String, Gap>| gaps.is_empty();
        if self.may_hold && self.linted.looks.get(name).is_some_and(read_all) {
            self.linted.looks.remove(name);
        }
        self.linted
    }
}

impl Guards<'_, '_> {
    /// The guards of `switched` that no test misses. The lint has looked once the runs for all of them have ended, where
    /// `whole` says that each project was read.
    pub(crate) fn linted(
        &self,
        change: &LintAsk,
        switched: &[Switched],
        whole: bool,
    ) -> Result<Linted, Refusal> {
        let mut linted = Linted {
            by_hand: vec![format!("guards without a switch: {}", Switched::BY_HAND)],
            ..Linted::default()
        };
        if switched.is_empty() {
            if whole {
                linted.by_index(&Lint::UNTESTED_GUARD, []);
            }
            return Ok(linted);
        }
        let queue = Queue::of(self.company)?;
        let since = SystemClock.now() - BACK;
        let runs = queue.runs.added_since(since.into())?;
        let mut told = Told {
            linted,
            finds: Vec::new(),
            may_hold: false,
        };
        if !whole {
            let why = "the guards: not all that the change touches was read";
            for project in switched {
                told.miss(project, why.to_owned());
            }
        }
        for project in switched {
            if !project.reads_word.is_empty() {
                told.linted.by_hand.push(format!(
                    "each new guard below ./{}: the switches read the word of the block, and so do {}",
                    project.folder,
                    project.reads_word.join(", ")
                ));
                continue;
            }
            match self.tried(&queue, &runs, change, project)? {
                Tried::Heard(heard, unheard) => told.hear(project, &heard, &unheard),
                Tried::Not(why) => told.miss(project, format!("the guards: {why}")),
            }
        }
        Ok(told.linted())
    }

    /// What the run over the guards of `project` told, if it is among `runs`; else it is added. One that ended without
    /// its command's end tried nothing.
    fn tried(
        &self,
        queue: &Queue<'_, '_>,
        runs: &[Entry],
        change: &LintAsk,
        project: &Switched,
    ) -> Result<Tried, Refusal> {
        let (tree, turn) = project.in_turn(self.runner, self.clone, &change.head)?;
        let same = runs.iter().filter(|run| project.is_tried_by(run, &turn));
        let told = |state: &State| {
            matches!(
                state,
                State::Waiting
                    | State::AtLock
                    | State::Running
                    | State::Ended(End::Passed | End::Failed(_))
            )
        };
        let mut known = None;
        for run in same {
            let state = queue.runs.one(run.id)?.state;
            if told(&state) {
                known = Some((run, state));
                break;
            }
        }
        let Some((&Entry { id, ref what, .. }, state)) = known else {
            return self.add(queue, change, project, (tree, turn));
        };
        Ok(match state {
            State::Ended(End::Passed) => {
                let log = queue.runs.output(id)?;
                match TriedGuards::of(what, &log) {
                    Some(tried) => Tried::Heard(tried.heard, tried.unheard),
                    None => Tried::Not(format!("run {id} told nothing of them")),
                }
            }
            State::Waiting | State::AtLock | State::Running => Tried::going(id, &turn),
            State::Ended(_) | State::Out { .. } | State::Died { .. } => {
                Tried::Not(format!(
                    "run {id} did not try them, and its output says why: {}",
                    queue.runs.log(id).display()
                ))
            }
        })
    }

    /// Adds the run, whose files are those of a tree but for what the turn lays.
    fn add(
        &self,
        queue: &Queue<'_, '_>,
        change: &LintAsk,
        project: &Switched,
        in_turn: (Sha, InTurn),
    ) -> Result<Tried, Refusal> {
        let owner = self.company.caller(self.company.reader()?)?;
        let turn = in_turn.1.clone();
        let what = project.run(owner, change, self.clone, in_turn);
        if !Lanes::of(self.company.build())?.leaves(&what) {
            return Ok(Tried::Not(format!(
                "no other machine takes the runs of {}, and none here tries them",
                change.repo
            )));
        }
        queue.stopped(&what)?;
        Ok(Tried::going(queue.start(what)?, &turn))
    }
}
