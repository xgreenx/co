//! Writes the answers of a made-up company that the page's own tests read, each by its route from the company's logs:
//! `cargo run -p co-page --example samples`. With `--check` it writes nothing and fails when a file is not what the
//! routes answer now.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use co_core::daemon::Serves as _;
use co_core::{
    Assigned, At, Blocker, Body, Build, Config, Created, Decision, Event, Moved, Orbit, PageScreen, PrLinked, Refusal,
    Screens, StepTaken, Stored, TaskId, Verdict,
};
use co_ledger::decisions::{Draft, Ends, LOG, Ledger, Level, Reach};
use co_messages::members::KeptStaff;
use co_page::tasks::{OpenTasks, Standing};
use co_store::roster::{Change, FOLDER as STAFF};
use co_store::store::{CURRENT, Store};
use tempfile::TempDir;

/// The members, each with its role, session and name.
const MEMBERS: [(&str, &str, &str); 4] = [
    ("team-lead", LEAD, "lead-1"),
    ("developer", "local_dev", "dev-1"),
    ("developer", "local_dev2", "dev-2"),
    ("reviewer", "local_rev", "rev-1"),
];

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The commit each verdict is on.
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
/// The member that opens the tasks and gives the last approve.
const LEAD: &str = "local_lead";

fn main() -> Outcome<ExitCode> {
    let check = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        other => return Err(format!("the one flag is --check, not {other:?}").into()),
    };
    let answers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/answers");
    let file = answers.join("page.tasks.ts");
    let sample = typescript(&Company::sample()?.standing()?)?;
    if !check {
        fs::write(&file, sample)?;
        return Ok(ExitCode::SUCCESS);
    }
    if fs::read_to_string(&file)? == sample {
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!(
        "{} is not what `page.tasks` answers: run `cargo run -p co-page --example samples`",
        file.display()
    );
    Ok(ExitCode::FAILURE)
}

/// `standing` as a constant of the type the page reads, so that the page's type check compares each value.
fn typescript(standing: &Standing) -> Outcome<String> {
    Ok(format!(
        "// `cargo run -p co-page --example samples` writes this file.\n\n\
         import type {{ Tasks }} from '../../answers.js'\n\n\
         export const tasks: Tasks = {}\n",
        serde_json::to_string_pretty(standing)?
    ))
}

/// The judge over an empty list.
struct Open(Build);

impl Screens for Open {
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let approvals = Config::load(&Build::compiled())
            .map_err(|error| Refusal::new(error.to_string()))?
            .approvals;
        let stored = std::collections::BTreeMap::<TaskId, Stored>::new();
        Ok(Arc::new(self.0.unnamed()?.screen(&stored, approvals)?))
    }
}

/// A company in a folder of its own.
struct Company {
    home: TempDir,
}

/// A task of the company.
struct Sample {
    id: &'static str,
    title: &'static str,
    goal: Option<&'static str>,
    orbit: Option<Orbit>,
    step: &'static str,
    /// How many rows of its plan are done.
    done: usize,
    /// Its open rows, each with its owners.
    open: &'static [(&'static str, &'static str)],
}

/// The company's tasks, in the page's order.
const TASKS: [Sample; 5] = [
    Sample {
        id: "T-0001",
        title: "Garden shop",
        goal: Some("Customers can order seeds for a day they choose. They pay at the door."),
        orbit: Some(Orbit::Now),
        step: "execution",
        done: 18,
        open: &[
            ("Calendar", "dev-1"),
            ("Basket", "dev-2, rev-1"),
            ("Receipt", "free (developer)"),
            ("Search", "free (developer)"),
            ("Labels", "free (developer)"),
            ("Opening", "free (developer)"),
            ("Stock", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0002",
        title: "Bus times",
        goal: Some("Each stop shows the next three buses."),
        orbit: Some(Orbit::Now),
        step: "execution",
        done: 9,
        open: &[
            ("Stops", "rev-1"),
            ("Routes", "free (developer)"),
            ("Delays", "free (developer)"),
            ("Holidays", "free (developer)"),
            ("Night", "free (developer)"),
            ("Map", "free (developer)"),
            ("Screen", "free (developer)"),
            ("Sound", "free (developer)"),
            ("Tickets", "free (developer)"),
            ("Colours", "free (developer)"),
            ("Print", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0003",
        title: "Recipe book",
        goal: Some("Families keep their recipes in one place."),
        orbit: Some(Orbit::Next),
        step: "execution",
        done: 8,
        open: &[],
    },
    Sample {
        id: "T-0004",
        title: "Old maps",
        goal: Some("The town's old maps can be seen online."),
        orbit: Some(Orbit::Later),
        step: "execution",
        done: 3,
        open: &[
            ("Scans", "free (developer)"),
            ("Names", "free (developer)"),
            ("Paper", "free (developer)"),
        ],
    },
    Sample {
        id: "T-0005",
        title: "Choir plan",
        goal: None,
        orbit: None,
        step: "discovery",
        done: 0,
        open: &[],
    },
];

impl Sample {
    fn plan(&self) -> String {
        let done = (1..=self.done).map(|n| format!("| Part{n} | dev-1 | done |\n"));
        let open = self
            .open
            .iter()
            .map(|(row, owner)| format!("| {row} | {owner} | open |\n"));
        let rows: String = done.chain(open).collect();
        format!("| row | owner | state |\n|---|---|---|\n{rows}")
    }
}

impl Company {
    /// The company with its tasks, two pull requests, two decisions and a blocker.
    fn sample() -> Outcome<Company> {
        let company = Company {
            home: tempfile::tempdir()?,
        };
        let build = company.home.path().join("build");
        fs::create_dir(&build)?;
        fs::write(build.join("page.toml"), "unnamed = []\n")?;
        company.hire()?;
        for (n, task) in TASKS.iter().enumerate() {
            company.open(task, n)?;
        }
        company.pull_request("T-0001", "https://github.com/acme/site/pull/12", "local_dev", true)?;
        company.pull_request("T-0002", "https://github.com/acme/app/pull/7", "local_rev", false)?;
        company.decide("2026-05-02", "The shop opens in one country first.")?;
        company.decide("2026-05-04", "Seeds are sold by weight.")?;
        let blocker = Blocker {
            id: "B1".into(),
            role: "developer".into(),
            what: "Which paper do the prints use?".into(),
            to: "team-lead".into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        };
        company.log("T-0004", "2026-05-04T08:00:00+00:00", "local_dev", blocker.into())?;
        Ok(company)
    }

    fn tasks(&self) -> PathBuf {
        self.home.path().join("tasks")
    }

    /// Puts every member on the staff.
    fn hire(&self) -> Outcome {
        let mut log = String::new();
        for (role, session, name) in MEMBERS {
            let hired = Change::Hired {
                at: "2026-05-01T08:00:00+00:00".parse()?,
                session: session.into(),
                name: name.into(),
                role: role.into(),
                harness: "claude".into(),
            };
            log += &format!("{}\n", hired.line()?);
        }
        let folder = self.tasks().join(STAFF);
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(CURRENT), log)?)
    }

    /// Opens `task`, the `nth` of the list, with its members, plan and goal.
    fn open(&self, task: &Sample, nth: usize) -> Outcome {
        let at = format!("2026-05-01T09:0{nth}:00+00:00");
        let created = Created {
            title: task.title.into(),
            repos: vec!["acme/site".into(), "acme/app".into()],
        };
        self.log(task.id, &at, LEAD, created.into())?;
        for (role, member, name) in MEMBERS {
            let assigned = Assigned {
                role: role.into(),
                member: member.into(),
                name: name.into(),
                repo: None,
                reviews: String::new(),
            };
            self.log(task.id, &at, LEAD, assigned.into())?;
        }
        let step = StepTaken {
            step: task.step.into(),
            note: String::new(),
        };
        self.log(task.id, &at, LEAD, step.into())?;
        if let Some(to) = task.orbit {
            self.log(task.id, &at, LEAD, Moved { to, word: None }.into())?;
        }
        let folder = self.tasks().join(task.id);
        if let Some(goal) = task.goal {
            fs::write(folder.join("intake.md"), format!("- **Goal**: {goal}\n"))?;
        }
        if task.done + task.open.len() > 0 {
            fs::write(folder.join("plan.md"), task.plan())?;
        }
        Ok(())
    }

    /// Links `url` in `task` as `author` with its own review, and the reviews it needs when it is `approved`.
    fn pull_request(&self, task: &str, url: &str, author: &str, approved: bool) -> Outcome {
        let link = PrLinked {
            url: url.into(),
            author: String::new(),
        };
        self.log(task, "2026-05-03T09:00:00+00:00", author, link.into())?;
        let verdict = |role: &str| Verdict {
            subject: url.into(),
            sha: Some(HEAD.into()),
            role: role.into(),
            decision: Decision::Approve,
            checks: Vec::new(),
            note: String::new(),
            required: vec![vec!["team-lead".to_owned()]],
            name: String::new(),
            base_sha: None,
            findings: Vec::new(),
            read: None,
            since_base: None,
            since: None,
            since_bytes: 0,
        };
        self.log(task, "2026-05-03T10:00:00+00:00", author, verdict("developer").into())?;
        if approved {
            self.log(task, "2026-05-03T11:00:00+00:00", LEAD, verdict("team-lead").into())?;
        }
        Ok(())
    }

    /// Records what the owner said on `said` for the first task.
    fn decide(&self, said: &str, settles: &str) -> Outcome {
        let folder = self.tasks().join(LOG.folder);
        fs::create_dir_all(&folder)?;
        let log = folder.join(CURRENT);
        let text = if log.exists() {
            fs::read_to_string(&log)?
        } else {
            String::new()
        };
        let level = Level::Task {
            task: "T-0001".parse()?,
            rows: Vec::new(),
        };
        let draft = Draft {
            said: said.parse()?,
            words: "Yes.".into(),
            settles: settles.into(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            reach: Some(Reach::of(level, Ends::Task)?),
            word: None,
        };
        let approvals = Config::load(&Build::compiled())?.approvals;
        let checked = draft.checked(&approvals, &Store::folder(self.tasks()))?;
        let (_, line) = text
            .parse::<Ledger>()?
            .add(checked, "2026-05-04T09:00:00+00:00".parse()?)?;
        Ok(fs::write(log, format!("{text}{}\n", line.trim_end()))?)
    }

    /// `body` at the end of the log of `task`, by `session`.
    fn log(&self, task: &str, at: &str, session: &str, body: Body) -> Outcome {
        let folder = self.tasks().join(task);
        fs::create_dir_all(&folder)?;
        let at: At = at.parse()?;
        let event = Event {
            at,
            session: session.into(),
            body,
        };
        let log = folder.join(CURRENT);
        let text = if log.exists() {
            fs::read_to_string(&log)?
        } else {
            String::new()
        };
        Ok(fs::write(log, format!("{text}{}\n", event.to_json()?))?)
    }

    /// What `page.tasks` answers of it.
    fn standing(&self) -> Outcome<Standing> {
        let store = Arc::new(Store::folder(self.tasks()));
        let route = OpenTasks {
            staff: Arc::new(KeptStaff::of(Arc::clone(&store))),
            screens: Arc::new(Open(Build::at(self.home.path().join("build")))),
            store,
        };
        Ok(route.serve(())?)
    }
}
