//! The topic `runs`: on GitHub the tests of one request run, a second one is through but for a check that waits for a
//! machine, and a third failed; in this machine's queue one run goes, two wait, and the last ones ended in each way.

use std::sync::Arc;

use co_core::{
    At,
    Refusal,
    daemon::Serves as _,
};
use co_fixtures::github::ci_at;
use co_github::{
    CheckStands,
    HeadCheck,
    Outcome as Ends,
};
use co_page::runs::{
    KnownChecks,
    RecentRuns,
    RunQueue,
    TestRuns,
    ToldChecks,
};
use co_run::{
    Adder,
    End,
    Entry,
    Lane,
    State,
    What,
};

use crate::{
    Company,
    Hand,
    NOW,
    Outcome,
};

/// The moment `time`, as `10:05`, of the day.
fn at(time: &str) -> Outcome<At> {
    Ok(format!("2026-05-04T{time}:00+00:00").parse()?)
}

/// What a read of GitHub told.
#[derive(Default)]
struct Told(Vec<(&'static str, &'static str, At, Vec<HeadCheck>)>);

impl Told {
    /// The request at `path`, called `title`, had `checks` when it was read at `read`.
    fn add(
        &mut self,
        path: &'static str,
        title: &'static str,
        read: &str,
        checks: [(&str, CheckStands); 3],
    ) -> Outcome {
        let checks = checks.map(|(name, stands)| HeadCheck {
            name: name.into(),
            stands,
        });
        self.0.push((path, title, at(read)?, checks.into()));
        Ok(())
    }
}

impl KnownChecks for Told {
    fn told(&self, _: At) -> Vec<ToldChecks> {
        let requests = self.0.iter().filter_map(|(path, title, read, checks)| {
            let mut ci = ci_at("3".repeat(40), None, "seeds", "main");
            ci.title = (*title).into();
            ci.required = vec!["Tests on Linux".into()];
            let passed = checks.iter().filter(|check| {
                matches!(
                    check.stands,
                    CheckStands::Ended {
                        outcome: Some(Ends::Passed),
                        ..
                    }
                )
            });
            ci.passed = passed.map(|check| check.name.clone()).collect();
            ci.checks.clone_from(checks);
            Some(ToldChecks {
                pr: format!("https://github.com/acme/{path}").parse().ok()?,
                ci,
                read: *read,
            })
        });
        requests.collect()
    }
}

/// The queue.
struct Queue(Vec<(Entry, State)>);

impl RunQueue for Queue {
    fn runs(
        &self,
        from: u64,
        asked: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<(Entry, State)>, Refusal> {
        let named = |run: &&(Entry, State)| run.0.id >= from && asked(run.0.id);
        Ok(self.0.iter().filter(named).cloned().collect())
    }

    fn begins(&self, since: At) -> Result<u64, Refusal> {
        let wanted =
            |(entry, state): &&(Entry, State)| state.open() || entry.added >= since;
        let next = self.0.iter().map(|(entry, _)| entry.id + 1).max();
        let begins = self
            .0
            .iter()
            .filter(wanted)
            .map(|(entry, _)| entry.id)
            .min();
        Ok(begins.or(next).unwrap_or_default())
    }
}

impl Queue {
    /// The next run, of `owner` for `task`: `command`, asked for at `added`; its turn came at `started`.
    fn add(
        &mut self,
        [owner, task, command]: [&str; 3],
        added: &str,
        started: Option<&str>,
        end: Option<(End, &str)>,
    ) -> Outcome<&mut What> {
        let (end, ended) = end.unzip();
        let state = match (&end, started) {
            (Some(end), _) => State::Ended(end.clone()),
            (None, Some(_)) => State::Running,
            (None, None) => State::Waiting,
        };
        let id = u64::try_from(self.0.len())? + 40;
        let entry = Entry {
            v: 1,
            id,
            what: What {
                owner: owner.into(),
                task: Some(task.parse()?),
                row: None,
                repo: Some("acme/site".parse()?),
                clone: "/work/site".into(),
                folder: "".into(),
                commit: None,
                of_commit: false,
                tree: None,
                command: command.split(' ').map(Into::into).collect(),
                lane: Lane::Main,
                front: None,
                alone: false,
                mac: None,
                server: None,
                public: false,
                part: None,
                in_turn: None,
                carries: Vec::new(),
                carried_by: None,
                picked: None,
                push: None,
                trial: false,
                adder: Adder::default(),
                github: None,
            },
            added: at(added)?,
            passes: None,
            process: None,
            started: started.map(at).transpose()?,
            place: None,
            quiet: false,
            slow_server: None,
            cleared: None,
            tells: None,
            shut: None,
            losses: 0,
            ended: ended.map(at).transpose()?,
            end,
        };
        self.0.push((entry, state));
        let last = self.0.last_mut().ok_or("a run was added")?;
        Ok(&mut last.0.what)
    }
}

pub(crate) fn sample() -> Outcome<TestRuns> {
    let company = Company::sample()?;
    let over = |outcome, started: &str, ended: &str| -> Outcome<CheckStands> {
        Ok(CheckStands::Ended {
            outcome: Some(outcome),
            started: Some(at(started)?),
            ended: Some(at(ended)?),
        })
    };
    let mut told = Told::default();
    told.add(
        "app/pull/7",
        "Show three buses at each stop",
        "10:18",
        [
            ("Lints", over(Ends::Passed, "10:14", "10:15")?),
            ("Tests on Linux", CheckStands::Runs(Some(at("10:14")?))),
            ("The shop's pages", CheckStands::Waits(Some(at("10:14")?))),
        ],
    )?;
    told.add(
        "site/pull/34",
        "Seeds by weight",
        "10:16",
        [
            ("Lints", over(Ends::Passed, "10:01", "10:02")?),
            ("Tests on Linux", over(Ends::Passed, "10:01", "10:06")?),
            ("Tests on a Mac", CheckStands::Waits(Some(at("10:01")?))),
        ],
    )?;
    told.add(
        "site/pull/36",
        "A calendar without the days nobody delivers",
        "09:52",
        [
            ("Lints", over(Ends::Passed, "09:45", "09:46")?),
            ("Tests on Linux", over(Ends::Failed, "09:45", "09:51")?),
            ("The shop's pages", over(Ends::Passed, "09:45", "09:48")?),
        ],
    )?;
    let mut queue = Queue(Vec::new());
    let dev = |command| ["dev-1", "T-0001", command];
    let rev = |command| ["rev-1", "T-0002", command];
    queue.add(
        dev("npm test"),
        "08:50",
        Some("08:51"),
        Some((End::Passed, "08:58")),
    )?;
    let answered = End::Answered("GitHub tested this commit: passed".into());
    queue.add(rev("npm test"), "08:55", None, Some((answered, "08:58")))?;
    queue.add(
        dev("npm run lint"),
        "09:10",
        Some("09:10"),
        Some((End::Passed, "09:12")),
    )?;
    queue.add(
        rev("npm run pages"),
        "09:15",
        None,
        Some((End::Moved, "09:20")),
    )?;
    queue.add(
        dev("npm test basket"),
        "09:30",
        Some("09:31"),
        Some((End::Failed(Some(1)), "09:36")),
    )?;
    queue.add(
        rev("npm test menu"),
        "09:40",
        Some("09:41"),
        Some((End::Passed, "09:44")),
    )?;
    queue.add(dev("npm test"), "10:02", Some("10:05"), None)?;
    queue.add(rev("npm run pages"), "10:08", None, None)?;
    queue
        .add(dev("npm test basket"), "10:12", None, None)?
        .front = Some("The shop is down without it.".into());
    let route = RecentRuns::of(
        Arc::new(told),
        Some(Arc::new(queue)),
        company.staff(),
        company.screens(),
        Arc::new(Hand::at(NOW)?),
    );
    Ok(route.serve(())?)
}
