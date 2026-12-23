//! The log of moves: where each move places a task, the list's order from it, and what is refused.

use std::error::Error;

use co_core::{At, Build, Config, Routing, StepTaken};
use co_fixtures::Suite;
use co_store::orbit::{FOLDER, Move, Orbit, OrbitError, Orbits};
use co_store::roster::Session;
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, NoCarry, Tasks};

type Outcome = Result<(), Box<dyn Error>>;

/// A task's title, with its orbit.
type Entry = (String, Option<Orbit>);

/// When each move is written: all in one second, as a script writes them.
const AT: &str = "2026-12-17T10:00:00+00:00";

/// A store with five open tasks, titled `a` to `e` in the order of their ids.
struct Sky {
    store: Store,
    routing: Routing,
    manager: Session,
    _suite: Suite,
}

impl Sky {
    fn new() -> Result<Sky, Box<dyn Error>> {
        let suite = Suite::open()?;
        let build = Build::compiled();
        let sky = Sky {
            store: Store::folder(suite.root().join("tasks")),
            routing: Config::load(&build)?.routing,
            manager: Session {
                id: "local_manager".into(),
                claude: None,
            },
            _suite: suite,
        };
        for title in ["a", "b", "c", "d", "e"] {
            sky.store
                .create(title, &["ada/company".into()], sky.writer(&mut NoCarry), &build)?;
        }
        Ok(sky)
    }

    fn writer<'w>(&'w self, carry: &'w mut NoCarry) -> Writer<'w, NoCarry> {
        Writer {
            session: &self.manager,
            routing: &self.routing,
            carry,
        }
    }

    /// The id of the task titled `title`.
    fn id(&self, title: &str) -> Result<String, Box<dyn Error>> {
        let task = self.store.tasks()?.tasks.into_iter().find(|task| task.title == title);
        Ok(task.ok_or("no such task")?.id)
    }

    /// The manager's move of the task titled `title`.
    fn place(&self, title: &str, to: Orbit) -> Result<Result<(), OrbitError>, Box<dyn Error>> {
        Ok(self.store.move_to_orbit(Move {
            at: AT.parse()?,
            session: "local_manager".into(),
            task: self.id(title)?.parse()?,
            to,
        }))
    }

    /// The titles in the list's order, each with its orbit.
    fn listed(&self) -> Result<Vec<Entry>, Box<dyn Error>> {
        let orbits = Orbits::of(&self.store)?;
        let mut tasks = self.store.tasks()?.tasks;
        orbits.sort(&mut tasks);
        let listed = |task: &co_store::task::Task| (task.title.clone(), orbits.place(task).map(|place| place.orbit));
        Ok(tasks.iter().map(listed).collect())
    }

    /// Closes the task titled `title`.
    fn close(&self, title: &str) -> Outcome {
        let done = StepTaken {
            step: "done".into(),
            note: "stopped: test".into(),
        };
        let mut carry = NoCarry;
        let writer = self.writer(&mut carry);
        self.store
            .append(&self.id(title)?, |_| Ok::<_, LoadError>(done.into()), writer, None)?;
        Ok(())
    }
}

/// `pairs` as [`Sky::listed`] gives them.
fn listed(pairs: &[(&str, Option<Orbit>)]) -> Vec<Entry> {
    pairs
        .iter()
        .map(|(title, orbit)| ((*title).to_owned(), *orbit))
        .collect()
}

/// The list goes by orbit, on each the longest placed first; the tasks nobody placed follow, and the closed ones end
/// it. Break: insert a moved task in its old turn, or leave `!task.open()` out of the sort's key.
#[test]
fn the_list_goes_by_orbit_and_a_moved_task_goes_last_on_its_own() -> Outcome {
    let sky = Sky::new()?;
    for (title, to) in [
        ("e", Orbit::Later),
        ("d", Orbit::Now),
        ("c", Orbit::Now),
        ("a", Orbit::Next),
    ] {
        sky.place(title, to)??;
    }
    let (now, next, later) = (Some(Orbit::Now), Some(Orbit::Next), Some(Orbit::Later));
    assert_eq!(
        sky.listed()?,
        listed(&[("d", now), ("c", now), ("a", next), ("e", later), ("b", None)])
    );

    sky.place("d", Orbit::Next)??;
    sky.place("d", Orbit::Now)??;
    sky.close("a")?;
    assert_eq!(
        sky.listed()?,
        listed(&[("c", now), ("d", now), ("e", later), ("b", None), ("a", None)])
    );
    Ok(())
}

/// A move is one line, with who made it.
#[test]
fn a_move_writes_one_line() -> Outcome {
    let sky = Sky::new()?;
    sky.place("b", Orbit::Next)??;
    let b = sky.id("b")?;
    assert_eq!(
        sky.store.read_log(FOLDER)?,
        format!(
            "{{\"v\": 1, \"kind\": \"moved\", \"at\": \"{AT}\", \"session\": \"local_manager\", \"task\": \"{b}\", \
             \"to\": \"next\"}}\n"
        )
    );
    Ok(())
}

/// A closed task and one the store does not hold are refused, and nothing is written. Break: place without the check.
#[test]
fn only_an_open_task_is_placed() -> Outcome {
    let sky = Sky::new()?;
    sky.close("b")?;
    let closed = sky.place("b", Orbit::Now)?.map_err(|error| error.to_string());
    let b = sky.id("b")?;
    assert_eq!(closed, Err(format!("{b} is closed; only an open task has an orbit")));
    let unknown = sky.store.move_to_orbit(Move {
        at: AT.parse::<At>()?,
        session: "local_manager".into(),
        task: "T-9999".parse()?,
        to: Orbit::Now,
    });
    assert!(matches!(unknown, Err(OrbitError::Task(LoadError::NoTask { .. }))));
    assert_eq!(sky.store.read_log(FOLDER)?, "");
    Ok(())
}

/// A line of another kind places nothing. A line that is no JSON, of a newer version or with an unknown orbit is
/// refused by its number. Break: read the version as any number.
#[test]
fn a_line_that_does_not_read_is_named_and_another_kind_passed_over() -> Outcome {
    let line = |v: u32, to: &str| {
        format!(
            "{{\"v\": {v}, \"kind\": \"moved\", \"at\": \"{AT}\", \"session\": \"m\", \"task\": \"T-0001\", \
             \"to\": \"{to}\"}}\n"
        )
    };
    let other = format!("{{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"feature\", \"tasks\": []}}\n");
    assert_eq!(other.parse::<Orbits>()?, Orbits::default());
    assert_ne!(line(1, "now").parse::<Orbits>()?, Orbits::default());
    for broken in ["not json\n".to_owned(), line(2, "now"), line(1, "soon")] {
        match format!("{other}{broken}").parse::<Orbits>() {
            Err(OrbitError::Line { line, .. }) => assert_eq!(line, 2, "{broken}"),
            read => return Err(format!("not refused: {read:?}").into()),
        }
    }
    Ok(())
}

/// An orbit reads as its name and nothing else.
#[test]
fn an_orbit_reads_as_its_name() {
    for orbit in [Orbit::Now, Orbit::Next, Orbit::Later] {
        assert_eq!(orbit.to_string().parse(), Ok(orbit));
    }
    let refused = "Now".parse::<Orbit>().map_err(|refusal| refusal.to_string());
    assert_eq!(refused, Err(r#"no orbit "Now"; orbits: now, next, later"#.to_owned()));
}
