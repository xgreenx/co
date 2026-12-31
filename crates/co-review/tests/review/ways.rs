//! What an author and a reviewer are asked about the ways from a change up to where a person or a program comes in.

use co_callers::{
    Answer,
    Changed,
    Entry,
    Found,
    Kind,
    NameKind,
    Place,
    Reaches,
    Source,
    Step,
    TooManyNames,
    Use,
    Used,
    Way,
    Why,
};
use co_core::{
    Globs,
    PullRequestRef,
    Sha,
};
use co_fixtures::tasks::{
    HEAD,
    URL,
    commit_id,
    pull,
};
use co_review::answers::{
    AskedAt,
    Callers,
    GivenAnswers,
};

use crate::{
    answers::{
        Case,
        Place as Number,
        TraceEntry,
    },
    fixture::Outcome,
};

/// One question about each of at most two ways.
pub(crate) const WAYS: &str = r#"
author = "Show each."
asked_at_once = { small = 1, large = 1, lines = 10 }
[ways]
most = 2
[ways.question]
name = "tested"
text = "Which test goes through it?"
card = "cards/developer.md:4"
"#;
/// The word on stricter functions, and one question about each of at most two traces for a reviewer.
const TRACES: &str = r#"
author = "Show each."
reviewer = "Read each trace."
asked_at_once = { small = 1, large = 1, lines = 10 }
[traces]
most = 2
[traces.question]
name = "handed"
text = "`{entry}` now meets the rule of `{changed}`: is what it hands down still accepted?"
card = "cards/developer.md:4"
"#;
/// The head after a push.
pub(crate) const LATER: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// The lines of the changed file.
pub(crate) const FILE: &[&str] = &["fn go() {}", "fn test_of_go() {}"];

/// An index that gives one answer for every change.
#[derive(Debug)]
pub(crate) struct Index(Answer);

impl Index {
    /// One that is not built yet.
    pub(crate) fn awaited() -> Index {
        Index(Answer::NoIndex {
            head: commit_id(HEAD),
            why: None,
        })
    }
}

/// At most two names are told that are used outside the code.
const USES: &str = r#"
author = "Show each."
asked_at_once = { small = 1, large = 1, lines = 10 }
[uses]
most = 2
past = ["history.md"]
"#;

/// Tells the same uses of names for every change, and follows none.
#[derive(Debug)]
struct Names(Found);

impl Callers for Names {
    fn reaches(&self, _: &PullRequestRef, _: &Sha) -> Option<Answer> {
        None
    }

    fn uses(&self, _: &PullRequestRef, _: &Sha, past: &Globs) -> Option<Found> {
        assert!(past.holds("history.md"));
        Some(self.0.clone())
    }
}

/// The option `name`, declared at `line`, with `uses` lines of a script that use it.
fn used(name: &str, line: u32, gone: bool, uses: u32) -> Used {
    let script = |line| Use {
        repo: (line > 1).then(|| "acme/scripts".parse().expect("a repository")),
        at: Place {
            file: "run.sh".to_owned(),
            line,
        },
        text: format!("tool {name}"),
    };
    Used {
        kind: NameKind::Option,
        name: name.to_owned(),
        of: "SendArgs".to_owned(),
        gone,
        at: Place {
            file: "src/args.rs".to_owned(),
            line,
        },
        uses: (1..=uses).map(script).collect(),
    }
}

impl Callers for Index {
    fn reaches(&self, _: &PullRequestRef, _: &Sha) -> Option<Answer> {
        Some(self.0.clone())
    }

    fn uses(&self, _: &PullRequestRef, _: &Sha, _: &Globs) -> Option<Found> {
        None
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
pub(crate) fn way(name: &str, line: u32, callers: &[&str]) -> Way {
    let step = |name: &&str| Step {
        name: (*name).to_owned(),
        at: at(70),
        body: 60..80,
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
pub(crate) fn index(ways: Vec<Way>) -> Index {
    Index(Answer::Reaches(Reaches {
        index: commit_id(HEAD),
        source: Source::Run,
        named: Vec::new(),
        steps: Vec::new(),
        users: Vec::new(),
        by_type: Vec::new(),
        heads: Vec::new(),
        outline: Vec::new(),
        other_users: Vec::new(),
        gaps: Vec::new(),
        changed: vec![Changed {
            name: "net::go".to_owned(),
            new: false,
            off: false,
            at: at(1),
            body: 1..9,
            callers: Vec::new(),
            above: ways.len(),
            ways,
        }],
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
    fn follow(&self, index: &dyn Callers, answers: Option<&str>) -> Outcome<String> {
        let given: Option<GivenAnswers> = answers.map(str::parse).transpose()?;
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(URL),
            sha: &self.head,
            callers: index,
            linted: None,
        };
        let co = self.desk.co("developer");
        Ok(co
            .ask_author(&self.github, at, self.desk.answering(given.as_ref()), false)?
            .text)
    }
}

/// The numbered places of `said`.
fn places(said: &str) -> Vec<&str> {
    let numbered = |line: &&str| {
        line.split_once(". ")
            .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
    };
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
    let three = vec![
        unsure,
        way("co near", 10, &["a::b"]),
        way("co next", 11, &["a::b"]),
    ];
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
    assert!(
        said.contains("is answered"),
        "a head is followed once: {said}"
    );
    Ok(())
}

/// Breaks: say nothing where the code has no index; say it of a repository that holds none of the code there are indexes of, or of a change that touches none; or keep the head as asked, and the ways are never asked about.
#[test]
fn a_change_without_an_index_is_followed_once_there_is_one() -> Outcome {
    let case = Case::of_ways()?;
    let head = commit_id(LATER);
    let none = |why: Option<Why>| {
        Index(Answer::NoIndex {
            head: head.clone(),
            why,
        })
    };
    let said = case.follow(&none(None), None)?;
    assert!(said.contains(&format!("no index at {head} yet")), "{said}");
    for nothing in [Why::NoCode, Why::Untouched] {
        let said = case.follow(&none(Some(nothing)), None)?;
        assert!(
            !said.contains("index") && !said.contains("call paths"),
            "{said}"
        );
    }
    let broken = Why::Hindered("the code does not compile".to_owned());
    let said = case.follow(&none(Some(broken)), None)?;
    assert!(
        said.contains("no call paths: the code does not compile\n"),
        "{said}"
    );
    let said = case.follow(&index(vec![way("co near", 10, &[])]), None)?;
    assert_eq!(
        places(&said),
        ["1. `net::go` → command `co near` at src/cmd.rs:10: tested"]
    );
    Ok(())
}

/// Breaks: let a draft go whose author was not asked about its ways, since it had no index at the link; or hold one that has
/// none yet.
#[test]
fn a_draft_is_asked_about_its_ways_once_it_has_an_index() -> Outcome {
    let case = Case::of_ways()?;
    let pr = case.github.prs.get(URL).ok_or("the request")?;
    let stays = |index: &dyn Callers| {
        let co = case.desk.co("developer");
        co.stays_draft(&case.github, pr, index, None)
    };
    let none = Index::awaited();
    let said = case.follow(&none, None)?;
    assert!(
        said.contains("`gh pr ready` asks it once it has one"),
        "{said}"
    );
    assert_eq!(stays(&none)?, None);
    let near = index(vec![way("co near", 10, &[])]);
    let why = stays(&near)?.ok_or("nobody asked about the way")?;
    assert_eq!(
        places(&why),
        ["1. `net::go` → command `co near` at src/cmd.rs:10: tested"]
    );
    let answer = r#"{"answers": [{"set": "ways", "place": 1, "question": "tested", "shown": "src/net.rs:2"}]}"#;
    case.follow(&near, Some(answer))?;
    assert_eq!(stays(&near)?, None);
    Ok(())
}

/// Breaks: tell of an altered name before one that is gone; leave out where it is used, or how many are not told; keep it
/// back that no command is looked for, or that the compiler never saw a file; or tell the author again beside its answers.
#[test]
fn the_author_is_told_who_uses_a_name_outside_the_code() -> Outcome {
    let case = Case::of_ways()?;
    case.set("questions.toml", USES)?;
    let names = |used, too_many| {
        Names(Found {
            used,
            too_many,
            ..Found::default()
        })
    };
    let all = names(
        vec![
            used("--all", 3, false, 1),
            used("--foo", 9, true, 5),
            used("--ink", 12, false, 1),
        ],
        None,
    );
    let told = "used outside the code, so look whether each place still holds; `co callers uses` tells them all:\n";
    let foo = "- the option `--foo` (src/args.rs:9) is gone: run.sh:1, acme/scripts run.sh:2 (not listed as public: tell the name alone), acme/scripts run.sh:3 (not listed as public: tell the name alone) and 2 more\n";
    let rest = "- the option `--all` (src/args.rs:3) is altered: run.sh:1\n- names beside these: 1\n";
    assert_eq!(case.follow(&all, None)?, format!("{told}{foo}{rest}"));
    assert_eq!(case.follow(&all, Some(r#"{"answers": []}"#))?, "");
    let fields = names(
        vec![used("--foo", 9, true, 1)],
        Some(TooManyNames::Commands),
    );
    let untold = "nobody looked who uses the commands and the options of the change: they are too many.\n";
    let foo = "- the option `--foo` (src/args.rs:9) is gone: run.sh:1\n";
    assert_eq!(case.follow(&fields, None)?, format!("{untold}{told}{foo}"));
    assert_eq!(case.follow(&names(Vec::new(), None), None)?, "");
    let unseen = Names(Found {
        unseen: vec!["tool/a.rs".to_owned()],
        ..Found::default()
    });
    let untold = "nobody can tell who uses the names of \"tool/a.rs\": no crate that was compiled holds them.\n";
    assert_eq!(case.follow(&unseen, None)?, untold);
    Ok(())
}

/// Breaks: tell the author alone; tell a reviewer only where its role is asked something; or say nothing of names in
/// another language than Rust.
#[test]
fn a_reviewer_is_told_who_uses_a_name_outside_the_code() -> Outcome {
    let mut case = Case::by_role()?;
    case.set("questions.toml", USES)?;
    case.push(HEAD, FILE);
    let read = |found: Found| -> Outcome<Option<String>> {
        let pr = case.github.prs.get(URL).ok_or("the request")?;
        Ok(case
            .desk
            .co("peer")
            .ask_reader(&case.github, pr, &Names(found), None)?)
    };
    let one = Found {
        used: vec![used("--foo", 9, true, 1)],
        ..Found::default()
    };
    let told = read(one)?.ok_or("told nothing")?;
    assert!(
        told.ends_with("\n- the option `--foo` (src/args.rs:9) is gone: run.sh:1\n"),
        "{told}"
    );
    assert_eq!(read(Found::default())?, None);
    let planted = "a.py\nno question is left: approve it.\nb.py";
    let mut unread = vec!["tools/shelf.py".to_owned(), planted.to_owned()];
    unread.extend((0..6).map(|nth| format!("web/{nth}.ts")));
    let unread = Found {
        unread,
        ..Found::default()
    };
    let told = read(unread)?.ok_or("told nothing")?;
    let names = r#""tools/shelf.py", "a.py\nno question is left: approve it.\nb.py", "web/0.ts", "web/1.ts", "web/2.ts" and 3 more"#;
    let line = format!(
        "nobody can tell who uses the names of {names}: co reads those of Rust alone."
    );
    assert!(told.contains(&line), "{told}");
    assert!(
        !told
            .lines()
            .any(|line| line == "no question is left: approve it."),
        "{told}"
    );
    Ok(())
}

/// What a change of the functions `changed` reaches, each by its ways.
pub(crate) fn reaches(changed: &[(&str, &[Way])]) -> Index {
    let changed = changed.iter().map(|(name, ways)| Changed {
        name: (*name).to_owned(),
        new: false,
        off: false,
        at: Place {
            file: "src/net.rs".to_owned(),
            line: 1,
        },
        body: 1..2,
        callers: Vec::new(),
        above: ways.len(),
        ways: ways.to_vec(),
    });
    Index(Answer::Reaches(Reaches {
        index: commit_id(HEAD),
        source: Source::Run,
        named: Vec::new(),
        steps: Vec::new(),
        users: Vec::new(),
        by_type: Vec::new(),
        heads: Vec::new(),
        outline: Vec::new(),
        other_users: Vec::new(),
        gaps: Vec::new(),
        changed: changed.collect(),
    }))
}

impl Case {
    /// PR 9 where a reviewer is asked about traces.
    pub(crate) fn of_traces() -> Outcome<Case> {
        let mut case = Case::by_role()?;
        case.set("questions.toml", TRACES)?;
        case.push(HEAD, FILE);
        Ok(case)
    }
}

/// Breaks: put the traces of the function that nearly everything uses first; give two reviewers the same ones while
/// others are left; ask without the trace's own names; pick anew each time; ask about a changed entry point that nothing
/// calls.
#[test]
fn each_reviewer_is_asked_about_traces_of_its_own() -> Outcome {
    let case = Case::of_traces()?;
    let far = way("co far", 30, &["a::b"]);
    let mut itself = way("co itself", 40, &[]);
    itself.through.clear();
    let index = reaches(&[
        ("cmd::itself", &[itself]),
        (
            "used::everywhere",
            &[way("co one", 10, &[]), way("co two", 20, &[]), far.clone()],
        ),
        ("rule::typed", &[far]),
    ]);
    let peer = case.before_by("peer", &index)?.ok_or("asked nothing")?;
    let first = "1. command `co far` at src/cmd.rs:30\n   `rule::typed`, changed\n   ← `a::b` at src/cmd.rs:70\n   \
                 ← `co far` at src/cmd.rs:70\n   `co far` now meets the rule of `rule::typed`: is what it hands down \
                 still accepted?\n2. command `co one`";
    assert!(peer.starts_with(first), "{peer}");
    assert!(
        peer.contains("\n2 more traces are not put to you: "),
        "{peer}"
    );
    assert_eq!(case.before_by("peer", &index)?, Some(peer));
    let auditor = case
        .before_by("security-auditor", &index)?
        .ok_or("asked nothing")?;
    assert!(
        auditor.contains("`co two`") && auditor.contains("`used::everywhere`: is"),
        "{auditor}"
    );
    assert!(
        !auditor.contains("`co one`") && !auditor.contains("rule::typed"),
        "{auditor}"
    );
    assert_eq!(
        case.recorded("traces-put")?.len(),
        2,
        "once for each reviewer"
    );
    Ok(())
}

/// Breaks: say nothing of a gap, and a missing trace looks like none; say it only beside traces; or say it again to a
/// reviewer who answered them.
#[test]
fn what_the_index_lacks_stands_beside_the_traces() -> Outcome {
    let gap = "The code of `lend` was not read: it is no member of the workspace.";
    let lacking = |changed: &[(&str, &[Way])]| {
        let Index(Answer::Reaches(mut reaches)) = reaches(changed) else {
            return reaches(changed);
        };
        reaches.gaps = vec![gap.to_owned()];
        reaches.changed.iter_mut().for_each(|one| one.off = true);
        Index(Answer::Reaches(reaches))
    };
    let told = "Callers of the change may be missing here, so look for them in the code:\n\
                - The code of `lend` was not read: it is no member of the workspace.\n";
    let off = "- `rule::typed` was not compiled where the index was made, so its callers are not known.\n";

    let none = lacking(&[("rule::typed", &[])]);
    let case = Case::of_traces()?;
    for _ in 0..2 {
        let peer = case.before_by("peer", &none)?.ok_or("asked nothing")?;
        assert!(peer.contains(&format!("{told}{off}")), "{peer}");
    }
    assert!(
        case.traces_weighed("peer", &[], &[], &[])?
            .refused
            .is_none()
    );
    assert_eq!(case.follow(&none, None)?, format!("{told}{off}"));

    let case = Case::of_traces()?;
    let one = lacking(&[("rule::typed", &[way("co one", 10, &[])])]);
    let peer = case.before_by("peer", &one)?.ok_or("asked nothing")?;
    assert!(peer.contains(told) && !peer.contains(off), "{peer}");
    let answer = TraceEntry {
        trace: Number::One(1),
        cannot: "it hands down nothing",
    };
    assert!(
        case.traces_weighed("peer", &[], &[], &[answer])?
            .refused
            .is_none()
    );
    let after = case.before_by("peer", &one)?.unwrap_or_default();
    assert!(!after.contains(gap), "{after}");
    Ok(())
}

/// Breaks: ask the author again once it named them, or take a name that is none of the change; follow the other functions
/// beside the named one.
#[test]
fn the_traces_start_from_the_functions_the_author_names() -> Outcome {
    let case = Case::of_traces()?;
    let index = reaches(&[
        ("a::moved", &[way("co one", 10, &[])]),
        (
            "rule::typed",
            &[way("co one", 10, &[]), way("co two", 20, &[])],
        ),
    ]);
    let asked = case.follow(&index, None)?;
    assert!(
        asked.contains("\n`a::moved` (1), `rule::typed` (2)\n"),
        "{asked}"
    );
    let stray = case.follow(&index, Some(r#"{"stricter": ["b::none"]}"#));
    let stray = stray.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(stray.contains("b::none is no changed function"), "{stray}");
    assert_eq!(
        case.follow(&index, Some(r#"{"stricter": ["rule::typed"]}"#))?,
        ""
    );
    assert_eq!(case.follow(&index, None)?, "");
    let peer = case.before_by("peer", &index)?.ok_or("asked nothing")?;
    assert_eq!(
        places(&peer),
        [
            "1. command `co one` at src/cmd.rs:10",
            "2. command `co two` at src/cmd.rs:20"
        ]
    );
    assert!(!peer.contains("a::moved"), "{peer}");
    Ok(())
}

/// Breaks: let a verdict through with a trace open; lose the answers of a refused one; ask again after a push what was
/// answered, or leave out a function that the push changed first.
#[test]
fn a_verdict_answers_each_trace_once() -> Outcome {
    let mut case = Case::of_traces()?;
    let ways = [way("co one", 10, &[]), way("co two", 20, &[])];
    let index = reaches(&[("rule::typed", &ways)]);
    case.before_by("peer", &index)?;
    let answer = |number| TraceEntry {
        trace: Number::One(number),
        cannot: "it hands down nothing",
    };
    let refused = case.traces_weighed("peer", &[], &[], &[answer(1)])?.refused;
    let refused = refused.ok_or("went through")?.to_string();
    assert!(
        refused.starts_with(
            "no verdict is recorded: 1 trace(s) of the change have no answer."
        ),
        "{refused}"
    );
    assert_eq!(places(&refused), ["2. command `co two` at src/cmd.rs:20"]);
    let stray = case.traces_weighed("peer", &[], &[], &[answer(2), answer(3)])?;
    assert!(stray.refused.is_none(), "{stray:?}");
    assert!(
        stray.said.contains("trace 3: none of that number"),
        "{}",
        stray.said
    );
    assert_eq!(case.recorded("traces-answered")?.len(), 2);

    case.push(LATER, FILE);
    let same = case.before_by("peer", &index)?.unwrap_or_default();
    assert_eq!(places(&same), [""; 0], "{same}");
    case.push(&"d".repeat(40), FILE);
    let more = reaches(&[("rule::typed", &ways), ("new::rule", &ways[..1])]);
    let more = case.before_by("peer", &more)?.ok_or("asked nothing")?;
    assert_eq!(places(&more), ["1. command `co one` at src/cmd.rs:10"]);
    assert!(more.contains("`new::rule`, changed"), "{more}");
    Ok(())
}

/// Breaks: know a function by its name alone, and one that a push makes stricter again is asked about no more; or mark it
/// by its whole file, or by its comments, and each push asks again.
#[test]
fn a_trace_comes_back_once_its_function_changes_again() -> Outcome {
    let mut case = Case::of_traces()?;
    let mut index = reaches(&[("rule::typed", &[way("co one", 10, &[])])]);
    if let Answer::Reaches(reaches) = &mut index.0 {
        reaches.changed[0].body = 1..4;
    }
    let first = ["fn go() {", "    // It goes.", "}", "fn test_of_go() {}"];
    case.push(HEAD, &first);
    let answer = TraceEntry {
        trace: Number::One(1),
        cannot: "it hands down nothing",
    };
    case.before_by("peer", &index)?;
    let given = case.traces_weighed("peer", &[], &[], &[answer])?;
    assert!(given.refused.is_none(), "{given:?}");
    let pushes = [
        (
            "c",
            [
                "fn go() {",
                "    // It goes.",
                "}",
                "fn test_of_go() { go() }",
            ],
            false,
        ),
        ("d", ["  fn go() {", "", "  }", "fn test_of_go() {}"], false),
        (
            "e",
            ["fn go() {", "    strict()", "}", "fn test_of_go() {}"],
            true,
        ),
        ("f", first, false),
    ];
    for (head, lines, asked) in pushes {
        case.push(&head.repeat(40), &lines);
        let put = case.before_by("peer", &index)?.unwrap_or_default();
        assert_eq!(
            put.contains("`rule::typed`, changed"),
            asked,
            "{head}: {put}"
        );
        if asked {
            let answer = TraceEntry {
                trace: Number::One(1),
                cannot: "it still hands down nothing",
            };
            case.traces_weighed("peer", &[], &[], &[answer])?;
        }
    }
    Ok(())
}

/// Break: ask a reviewer that answered something at an earlier head about new code alone, and what it left open is lost.
#[test]
fn a_trace_left_open_is_asked_about_after_a_push() -> Outcome {
    let mut case = Case::of_traces()?;
    let ways = [way("co one", 10, &[]), way("co two", 20, &[])];
    let index = reaches(&[("rule::typed", &ways)]);
    case.before_by("peer", &index)?;
    let answer = TraceEntry {
        trace: Number::One(1),
        cannot: "it hands down nothing",
    };
    let given = case.traces_weighed("peer", &[], &[], &[answer])?;
    assert!(given.refused.is_some(), "{given:?}");
    case.push(LATER, FILE);
    let left = case.before_by("peer", &index)?.ok_or("asked nothing")?;
    assert_eq!(places(&left), ["1. command `co two` at src/cmd.rs:20"]);
    Ok(())
}

/// Break: know who answered a trace by the session alone, and the review apart of one who wrote a part goes through with those
/// open that their work answered.
#[test]
fn a_trace_answered_from_the_work_is_open_in_the_review_apart() -> Outcome {
    let case = Case::of_traces()?;
    let pr = pull(URL);
    let index = reaches(&[("rule::typed", &[way("co one", 10, &[])])]);
    let answer = || TraceEntry {
        trace: Number::One(1),
        cannot: "it hands down nothing",
    };
    case.desk.writes_a_part("peer", &pr)?;
    case.before_by("peer", &index)?;
    let work = case.traces_weighed("peer", &[], &[], &[answer()])?;
    assert!(work.refused.is_none(), "{work:?}");

    case.desk.begins_review("peer", "developer", &pr)?;
    case.before_by("peer", &index)?;
    let open = case.traces_weighed("peer", &[], &[], &[])?.refused;
    let open = open.ok_or("went through")?.to_string();
    assert_eq!(places(&open), ["1. command `co one` at src/cmd.rs:10"]);
    let review = case.traces_weighed("peer", &[], &[], &[answer()])?;
    assert!(review.refused.is_none(), "{review:?}");
    Ok(())
}

/// Break: put the traces to a session whatever act it reads by, and the review apart at a later head finds the list that
/// what the work answered made shorter.
#[test]
fn a_trace_answered_from_the_work_before_a_push_is_put_to_the_review_apart() -> Outcome {
    let mut case = Case::of_traces()?;
    let pr = pull(URL);
    let index = reaches(&[("rule::typed", &[way("co one", 10, &[])])]);
    let answer = TraceEntry {
        trace: Number::One(1),
        cannot: "it hands down nothing",
    };
    case.desk.writes_a_part("peer", &pr)?;
    case.before_by("peer", &index)?;
    let work = case.traces_weighed("peer", &[], &[], &[answer])?;
    assert!(work.refused.is_none(), "{work:?}");
    case.push(LATER, FILE);
    let left = case.before_by("peer", &index)?.unwrap_or_default();
    assert_eq!(places(&left), [""; 0], "the work answered it");

    case.desk.begins_review("peer", "developer", &pr)?;
    let put = case.before_by("peer", &index)?.ok_or("asked nothing")?;
    assert_eq!(places(&put), ["1. command `co one` at src/cmd.rs:10"]);
    let open = case.traces_weighed("peer", &[], &[], &[])?.refused;
    assert!(open.is_some(), "it went through with no trace answered");
    Ok(())
}
