//! What an author is asked about the ways from its change up to where a person or a program comes in.

use co_callers::{Answer, Changed, Entry, Kind, Place, Reaches, Step, Way};
use co_core::{PullRequestRef, Sha};
use co_fixtures::tasks::{HEAD, URL, commit_id, pull};
use co_review::answers::{AskedAt, Callers, GivenAnswers};

use crate::answers::Case;
use crate::fixture::Outcome;

/// One question about each of at most two ways.
const WAYS: &str = r#"
author = "Show each."
asked_at_once = { small = 1, large = 1, lines = 10 }
[ways]
most = 2
[ways.question]
name = "tested"
text = "Which test goes through it?"
card = "cards/developer.md:4"
"#;
/// The head after a push.
const LATER: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The lines of the changed file.
const FILE: &[&str] = &["fn go() {}", "fn test_of_go() {}"];

/// An index that gives one answer for every change.
#[derive(Debug)]
struct Index(Answer);

impl Callers for Index {
    fn reaches(&self, _: &PullRequestRef, _: &Sha) -> Option<Answer> {
        Some(self.0.clone())
    }
}

/// Line `line` of the file of commands.
fn at(line: u32) -> Place {
    Place {
        file: "src/cmd.rs".to_owned(),
        line,
    }
}

/// The way up to the command `name` at `line` through `callers`.
fn way(name: &str, line: u32, callers: &[&str]) -> Way {
    let step = |name: &&str| Step {
        name: (*name).to_owned(),
        at: at(70),
        unsure: false,
    };
    Way {
        entry: Entry {
            kind: Kind::Command,
            name: name.to_owned(),
            at: at(line),
        },
        through: callers.iter().chain([&name]).map(step).collect(),
        tested: false,
    }
}

/// What a change of `net::go` reaches by `ways`.
fn index(ways: Vec<Way>) -> Index {
    Index(Answer::Reaches(Reaches {
        index: commit_id(HEAD),
        changed: vec![Changed {
            name: "net::go".to_owned(),
            at: at(1),
            ways,
        }],
        left_out: Vec::new(),
    }))
}

impl Case {
    /// PR 9 where the ways up from a change are asked about.
    fn of_ways() -> Outcome<Case> {
        let mut case = Case::by_role()?;
        case.set("questions.toml", WAYS)?;
        case.push(HEAD, FILE);
        Ok(case)
    }

    /// What `co pr link` prints for its author by `index`, once `answers` are recorded.
    fn follow(&self, index: &Index, answers: Option<&str>) -> Outcome<String> {
        let given: Option<GivenAnswers> = answers.map(str::parse).transpose()?;
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(URL),
            sha: &self.head,
            callers: index,
        };
        let co = self.desk.co("developer");
        Ok(co.ask_author(&self.github, at, given.as_ref(), false)?)
    }
}

/// The numbered places of `said`.
fn places(said: &str) -> Vec<&str> {
    let numbered = |line: &&str| line.split_once(". ").is_some_and(|(n, _)| n.parse::<usize>().is_ok());
    said.lines().filter(numbered).collect()
}

/// Breaks: ask about a way that a test goes through; put the longer way first; leave the rest without its number, or an
/// unsure call without its place.
#[test]
fn the_shortest_ways_without_a_test_are_put_to_the_author() -> Outcome {
    let case = Case::of_ways()?;
    let mut unsure = way("co far", 30, &["a::b", "c::d", "e::f", "g::h", "i::j"]);
    unsure.through[1].unsure = true;
    let tested = Way {
        tested: true,
        ..way("co safe", 20, &[])
    };
    let said = case.follow(
        &index(vec![unsure.clone(), tested, way("co near", 10, &["a::b"])]),
        None,
    )?;
    assert_eq!(
        places(&said),
        [
            "1. `net::go` → `a::b` → command `co near` at src/cmd.rs:10: tested",
            "2. `net::go` → `a::b` → 2 more → `g::h` → `i::j` → command `co far` at src/cmd.rs:30 (unsure at src/cmd.rs:70): \
             tested",
        ]
    );
    assert!(!said.contains("have no test"), "{said}");

    let mut case = Case::of_ways()?;
    case.push(LATER, FILE);
    let three = vec![unsure, way("co near", 10, &["a::b"]), way("co next", 11, &["a::b"])];
    let said = case.follow(&index(three), None)?;
    assert_eq!(places(&said).len(), 2, "{said}");
    assert!(said.contains("1 more ways up have no test"), "{said}");
    Ok(())
}

/// Breaks: know a way by its line or by the callers between its ends, and a later head asks again what was answered.
#[test]
fn an_answered_way_stays_answered_while_the_code_on_it_moves() -> Outcome {
    let mut case = Case::of_ways()?;
    let answer = r#"{"answers": [{"set": "ways", "place": 1, "question": "tested", "shown": "src/net.rs:2"}]}"#;
    let said = case.follow(&index(vec![way("co near", 10, &["a::b"])]), Some(answer))?;
    assert!(said.contains("is answered"), "{said}");

    case.push(LATER, FILE);
    let moved = way("co near", 44, &["a::b", "x::y"]);
    let said = case.follow(&index(vec![moved.clone()]), None)?;
    assert!(said.contains("is answered"), "{said}");
    let said = case.follow(&index(vec![moved, way("co new", 50, &[])]), None)?;
    assert!(said.contains("is answered"), "a head is followed once: {said}");
    Ok(())
}

/// Breaks: say nothing where the code has no index; or keep the head as asked, and the ways are never asked about.
#[test]
fn a_change_without_an_index_is_followed_once_there_is_one() -> Outcome {
    let case = Case::of_ways()?;
    let base = commit_id(LATER);
    let said = case.follow(&Index(Answer::NoIndex { base: base.clone() }), None)?;
    assert!(said.contains(&format!("no index at {base} yet")), "{said}");
    let said = case.follow(&index(vec![way("co near", 10, &[])]), None)?;
    assert_eq!(
        places(&said),
        ["1. `net::go` → command `co near` at src/cmd.rs:10: tested"]
    );
    Ok(())
}
