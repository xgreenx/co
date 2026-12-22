//! test_rank.py: the manager's order of the feature and the tooling tasks, and the rank each open task shows from it.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use co_core::{At, Build, Config, Routing, StepTaken};
use co_fixtures::Suite;
use co_store::rank::{FOLDER, Kind, Rank, RankError, Ranks};
use co_store::roster::Session;
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, NoCarry, Tasks};

type Outcome = Result<(), Box<dyn Error>>;

/// When each order is written.
const AT: &str = "2026-12-17T10:00:00+00:00";

/// A store with five open tasks, `a` to `e`, each opened by the manager, and their ids by name.
struct Ranked {
    store: Store,
    ids: BTreeMap<char, String>,
    routing: Routing,
    manager: Session,
    _suite: Suite,
}

impl Ranked {
    fn new() -> Result<Ranked, Box<dyn Error>> {
        let suite = Suite::open()?;
        let store = Store::folder(suite.root().join("tasks"));
        let build = Build::compiled();
        let routing = Config::load(&build)?.routing;
        let manager = Session {
            id: "local_manager".into(),
            claude: None,
        };
        let mut ids = BTreeMap::new();
        for name in ['a', 'b', 'c', 'd', 'e'] {
            let writer = Writer {
                session: &manager,
                routing: &routing,
                carry: &mut NoCarry,
            };
            let task = store.create(&name.to_string(), &["ada/company".into()], writer, &build)?;
            ids.insert(name, task.id);
        }
        Ok(Ranked {
            store,
            ids,
            routing,
            manager,
            _suite: suite,
        })
    }

    /// The ids of the tasks `names` names.
    fn ids(&self, names: &str) -> Vec<String> {
        names.chars().map(|name| self.ids[&name].clone()).collect()
    }

    /// The manager's order of `kind`: the tasks `names` names, first to last.
    fn rank(&self, kind: Kind, names: &str) -> Result<Ranks, RankError> {
        self.store
            .rank(kind, &self.ids(names), AT.parse::<At>().expect("a moment"))
    }

    /// The open tasks' ids.
    fn open(&self) -> Result<BTreeSet<String>, Box<dyn Error>> {
        let listing = self.store.tasks()?;
        Ok(listing
            .tasks
            .into_iter()
            .filter(|task| task.open())
            .map(|task| task.id)
            .collect())
    }

    /// Each ranked open task by name, with the rank it shows.
    fn shown(&self) -> Result<BTreeMap<char, String>, Box<dyn Error>> {
        let shown = Ranks::of(&self.store)?.shown(&self.open()?);
        let name = |id: &str| self.ids.iter().find(|(_, of)| of.as_str() == id).map(|(name, _)| *name);
        Ok(shown
            .into_iter()
            .filter_map(|(id, rank)| Some((name(&id)?, rank.to_string())))
            .collect())
    }

    /// Closes the task `name` names.
    fn close(&self, name: char) -> Result<(), LoadError> {
        let writer = Writer {
            session: &self.manager,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let done = StepTaken {
            step: "done".into(),
            note: "stopped: test".into(),
        };
        self.store
            .append(&self.ids[&name], |_| Ok::<_, LoadError>(done.into()), writer, None)?;
        Ok(())
    }
}

/// The ranks `pairs` names, each a task name and the rank it shows.
fn shown(pairs: &[(char, &str)]) -> BTreeMap<char, String> {
    pairs.iter().map(|(name, rank)| (*name, (*rank).to_owned())).collect()
}

#[test]
fn when_feature_1_closes_the_next_feature_is_1_and_tooling_stays_2() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.rank(Kind::Feature, "abc")?;
    ranked.rank(Kind::Tooling, "de")?;
    let all = [('a', "1"), ('d', "2.1"), ('e', "2.2"), ('b', "3"), ('c', "4")];
    assert_eq!(ranked.shown()?, shown(&all));
    ranked.close('a')?;
    assert_eq!(
        ranked.shown()?,
        shown(&[('b', "1"), ('d', "2.1"), ('e', "2.2"), ('c', "3")])
    );
    let ranks = Ranks::of(&ranked.store)?;
    let ids = ranked.ids("abcde");
    let ordered = ranks.ordered(&ranked.open()?, ids.iter().map(String::as_str));
    assert_eq!(ordered[..4], ranked.ids("bdec"));
    Ok(())
}

/// test_task_list_prints_ranked_tasks_first_and_the_rest_by_id, its order half.
#[test]
fn ranked_tasks_come_first_and_the_rest_by_id() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.rank(Kind::Tooling, "e")?;
    ranked.rank(Kind::Feature, "c")?;
    let ids = ranked.ids("dbaec");
    let ordered = Ranks::of(&ranked.store)?.ordered(&ranked.open()?, ids.iter().map(String::as_str));
    assert_eq!(ordered, ranked.ids("ceabd"));
    Ok(())
}

/// test_a_new_order_replaces_the_whole_kind
#[test]
fn a_new_order_replaces_the_whole_kind() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.rank(Kind::Feature, "ab")?;
    ranked.rank(Kind::Feature, "c")?;
    assert_eq!(ranked.shown()?, shown(&[('c', "1")]));
    Ok(())
}

#[test]
fn a_task_moved_to_the_other_kind_leaves_its_old_one_in_the_same_write() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.rank(Kind::Tooling, "d")?;
    let written = ranked.rank(Kind::Feature, "ad")?;
    let ranks = Ranks::of(&ranked.store)?;
    assert_eq!(written, ranks);
    assert_eq!(ranks.order(Kind::Tooling), Vec::<String>::new());
    assert_eq!(ranked.shown()?, shown(&[('a', "1"), ('d', "3")]));
    assert_eq!(ranked.store.read_log(FOLDER)?.lines().count(), 3);
    Ok(())
}

/// test_a_task_is_open_and_named_once
#[test]
fn a_task_is_open_and_named_once() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.close('b')?;
    let refused = |result: Result<Ranks, RankError>| match result {
        Err(RankError::Refused(refusal)) => refusal.to_string(),
        other => panic!("not refused: {other:?}"),
    };
    let b = &ranked.ids[&'b'];
    assert_eq!(
        refused(ranked.rank(Kind::Feature, "b")),
        format!("{b} closed; only open tasks are ranked")
    );
    let a = &ranked.ids[&'a'];
    assert_eq!(
        refused(ranked.rank(Kind::Feature, "aa")),
        format!("{a} named twice; each task holds one place")
    );
    let at: At = AT.parse()?;
    assert_eq!(
        refused(ranked.store.rank(Kind::Feature, &["T-9999".into()], at)),
        "no task T-9999"
    );
    assert_eq!(
        refused(ranked.store.rank(Kind::Tooling, &[], at)),
        "name the tooling tasks in their order, first to last"
    );
    assert_eq!(Ranks::of(&ranked.store)?, Ranks::default(), "a refusal writes nothing");
    Ok(())
}

/// A kind reads as its name and nothing else.
#[test]
fn a_kind_reads_as_its_name() {
    assert_eq!("feature".parse::<Kind>(), Ok(Kind::Feature));
    assert_eq!("tooling".parse::<Kind>(), Ok(Kind::Tooling));
    let refused = "Feature".parse::<Kind>().map_err(|refusal| refusal.to_string());
    assert_eq!(refused, Err(r#"no kind "Feature"; kinds: feature, tooling"#.to_owned()));
}

/// The ranks a task shows sort as the list prints them: 1, 2.1, 2.2, 3.
#[test]
fn ranks_sort_as_the_list_prints_them() {
    let mut ranks = [
        Rank::Later(3),
        Rank::Tooling(2),
        Rank::First,
        Rank::Tooling(1),
        Rank::Later(4),
    ];
    ranks.sort();
    let printed: Vec<String> = ranks.iter().map(Rank::to_string).collect();
    assert_eq!(printed, ["1", "2.1", "2.2", "3", "4"]);
}

/// Each order writes as one line, the other kind's in the same write.
#[test]
fn each_order_writes_its_line() -> Outcome {
    let ranked = Ranked::new()?;
    ranked.rank(Kind::Tooling, "d")?;
    ranked.rank(Kind::Feature, "ad")?;
    let (a, d) = (&ranked.ids[&'a'], &ranked.ids[&'d']);
    let log = ranked.store.read_log(FOLDER)?;
    assert_eq!(
        log,
        format!(
            "{{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"tooling\", \"tasks\": [\"{d}\"]}}\n\
             {{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"feature\", \"tasks\": [\"{a}\", \"{d}\"]}}\n\
             {{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"tooling\", \"tasks\": []}}\n"
        )
    );
    Ok(())
}

/// Only a `ranked` line's `of` and `tasks` are read: a line of another kind, another version, a time that does not
/// parse or a kind co does not rank leaves the orders as they were, and a line that is no JSON is refused. Red when the
/// strict `Order` reads the log.
#[test]
fn the_ranks_log_reads_an_order_by_its_kind_and_tasks_alone() -> Outcome {
    let log = format!(
        "{{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"feature\", \"tasks\": [\"T-0001\"]}}\n\
         {{\"v\": 1, \"kind\": \"note\", \"text\": \"a later co's line\"}}\n\
         {{\"v\": 2, \"kind\": \"ranked\", \"at\": \"yesterday\", \"of\": \"tooling\", \"tasks\": [\"T-0002\"]}}\n\
         {{\"v\": 1, \"kind\": \"ranked\", \"at\": \"{AT}\", \"of\": \"research\", \"tasks\": [\"T-0003\"]}}\n"
    );
    let ranks: Ranks = log.parse()?;
    assert_eq!(ranks.order(Kind::Feature), ["T-0001"]);
    assert_eq!(ranks.order(Kind::Tooling), ["T-0002"]);
    for (broken, line) in [(format!("{log}not json\n"), 5), (format!("{log}{{\"v\": 1}}\n"), 5)] {
        match broken.parse::<Ranks>() {
            Err(RankError::Line { line: at, .. }) => assert_eq!(at, line, "{broken}"),
            other => return Err(format!("not refused: {other:?}").into()),
        }
    }
    Ok(())
}
