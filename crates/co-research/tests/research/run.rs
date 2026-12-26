//! A round over an `sh` script that stands in for claude: who is started, with what, and what is there at its end.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    error::Error,
    ffi::OsString,
    fs,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Build,
    Env,
    Home,
    System,
};
use co_fixtures::Program as _;
use co_research::{
    Drawn,
    Ended,
    Left,
    NoRound,
    Part,
    Past,
    Plan,
    Ran,
    Research,
    ResearchError,
    RoundError,
    Start,
    Today,
};
use co_review::sets::Questions;
use co_staff::agent::Cents;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Two arms on two cases, each answered twice.
const PLAN: &str = r#"
question = "Which question finds the missing guard?"
[bar]
hits_percent = 50
false_alarms_percent = 0
[[arm]]
name = "today"
asks = "today"
role = "developer"
runs = 2
[[arm]]
name = "two-steps"
asks = ["asks/first.md", "asks/second.md"]
role = "architect"
runs = 2
[[case]]
name = "wallet"
goals = "goals.md"
accepted = "accepted.md"
key = "key.md"
code = "wallet"
[[case]]
name = "ledger"
goals = "goals.md"
accepted = "accepted.md"
good = true
code = "ledger"
"#;
/// What the company asks a developer today.
const QUESTIONS: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
asked_at_once = { small = 3, large = 4, lines = 10, review = 3, first = 2 }
[[set]]
name = "own-first"
role = "developer"
any = true
question = [{ name = "caller", text = "Who calls it?", card = "cards/developer.md:1" }]
"#;
/// A claude that keeps what it was given in a folder of its own under the home's `seen`, then does what the home's `does`
/// says.
const CLAUDE: &str = r#"#!/bin/sh
seen="$HOME/seen/$$"
mkdir -p "$seen"
cat > "$seen/stdin"
printf '%s\n' "$@" > "$seen/argv"
pwd -P > "$seen/cwd"
ls -A > "$seen/files"
: > "$seen/whole"
. "$HOME/does"
"#;

/// An answer that cost `dollars`.
fn answers(text: &str, dollars: f64) -> String {
    format!(
        r#"printf '%s' '{{"type":"result","is_error":false,"result":"{text}","modelUsage":{{}},"total_cost_usd":{dollars}}}'"#
    )
}

/// A research with its plan written, and a home with the stand-in.
struct Desk {
    root: TempDir,
}

/// What one start of claude was given.
struct Seen {
    stdin: String,
    argv: String,
    cwd: String,
    files: String,
}

impl Desk {
    fn new(does: &str) -> Outcome<Desk> {
        let desk = Desk {
            root: tempfile::tempdir()?,
        };
        for folder in [
            "home/seen",
            "bin",
            "guard/wallet/.git",
            "guard/ledger",
            "guard/asks",
            "build",
        ] {
            fs::create_dir_all(desk.path(folder))?;
        }
        for (file, text) in [
            ("guard/research.toml", PLAN),
            ("guard/goals.md", "Money leaves to its owner alone."),
            ("guard/accepted.md", "One relayer."),
            ("guard/key.md", "The answer names the guard."),
            ("guard/asks/first.md", "Which design is there?"),
            ("guard/asks/second.md", "Which is better?"),
            ("guard/wallet/wallet.sol", "contract Wallet {}\n"),
            ("guard/wallet/.git/HEAD", "ref: refs/heads/policies\n"),
            ("guard/ledger/ledger.rs", "struct Ledger;\n"),
            ("build/questions.toml", QUESTIONS),
            ("home/does", does),
        ] {
            fs::write(desk.path(file), text)?;
        }
        desk.path("bin/claude").script(CLAUDE)?;
        Ok(desk)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn research(&self) -> Outcome<Research> {
        Ok(Research::at(self.root.path(), &"guard".parse()?))
    }

    fn plan(&self) -> Outcome<Plan> {
        Ok(self.research()?.plan(&Build::compiled().roles()?)?)
    }

    /// Its next round, each agent with `within` and at most `each_step` for a step.
    fn round(&self, within: Duration, each_step: Cents) -> Outcome<Ran> {
        let questions = Questions::of(&Build::at(self.path("build")))?;
        Ok(self.ran(questions.as_ref(), within, each_step)?)
    }

    fn ran(
        &self,
        questions: Option<&Questions>,
        within: Duration,
        each_step: Cents,
    ) -> Result<Ran, RoundError> {
        let plan = self.plan().expect("the plan");
        let round = plan
            .round(&Part::default(), &Past::default())
            .expect("a round");
        let today = plan.today(questions)?;
        let ready = round.ready(&today)?;
        let research = self.research().expect("the research");
        self.starts(within, each_step, |start| ready.run(&research, start))
    }

    /// Does `work` with what the agents and the judges start with.
    fn starts<T>(
        &self,
        within: Duration,
        each_step: Cents,
        work: impl FnOnce(&Start<'_>) -> T,
    ) -> T {
        let path = format!("{}:/bin:/usr/bin", self.path("bin").display());
        let env = [
            ("HOME", self.path("home").into_os_string()),
            ("PATH", path.into()),
        ];
        let env = env.map(|(name, value): (&str, OsString)| (name.into(), value));
        let cards = ["developer", "architect"]
            .map(|role| (role.to_owned(), format!("You are the {role}.")));
        let start = Start {
            runner: &System::default(),
            home: &Home::at(self.path("home")),
            env: &Env(BTreeMap::from(env)),
            cards: &HashMap::from(cards),
            within,
            each_step,
        };
        work(&start)
    }

    /// What each start of claude was given.
    fn seen(&self) -> Outcome<Vec<Seen>> {
        let starts = fs::read_dir(self.path("home/seen"))?;
        starts
            .map(|start| {
                let start = start?.path();
                let read = |name: &str| fs::read_to_string(start.join(name));
                Ok(Seen {
                    stdin: read("stdin")?,
                    argv: read("argv")?,
                    cwd: read("cwd")?,
                    files: read("files")?,
                })
            })
            .collect()
    }
}

/// What a test reads of a drawn round.
trait Runs {
    /// How many runs each arm had on each case.
    fn runs_each(&self) -> BTreeMap<(String, String), usize>;
}

impl Runs for Drawn {
    fn runs_each(&self) -> BTreeMap<(String, String), usize> {
        let mut runs = BTreeMap::new();
        for run in &self.runs {
            *runs
                .entry((run.arm.to_string(), run.case.to_string()))
                .or_default() += 1;
        }
        runs
    }
}

const MINUTE: Duration = Duration::from_secs(60);

/// Breaks: start the agents one after the other. Each waits until all eight are there.
#[test]
fn every_agent_of_a_round_runs_at_the_same_time() -> Outcome {
    let all = r#"while [ "$(ls "$HOME"/seen/*/whole | wc -l)" -lt 8 ]; do sleep 0.02; done
"#;
    let desk = Desk::new(&format!("{all}{}", answers("a guard", 0.01)))?;

    let ran = desk.round(MINUTE, Cents(100))?;

    let folder = &ran.folder;
    let each: Vec<usize> = ran.drawn.runs_each().into_values().collect();
    assert_eq!(each, [2, 2, 2, 2]);
    assert!(
        ran.drawn
            .runs
            .iter()
            .all(|run| run.ended == Ended::Answered)
    );
    let numbers: BTreeSet<usize> = ran.drawn.runs.iter().map(|run| run.number).collect();
    assert_eq!(numbers, (1..=8).collect());
    for number in numbers {
        assert_eq!(fs::read_to_string(folder.answer(number))?, "a guard");
    }
    assert_eq!(folder.drawn()?, Some(ran.drawn));
    Ok(())
}

/// Breaks: leave the history in the copy; name the folder after the case; give an arm's name to its agent.
#[test]
fn an_agent_sees_the_code_and_nothing_of_the_research() -> Outcome {
    let desk = Desk::new(&answers("a guard", 0.01))?;

    desk.round(MINUTE, Cents(100))?;

    for Seen {
        stdin,
        argv,
        cwd,
        files,
    } in desk.seen()?
    {
        assert!(
            ["wallet.sol\n", "ledger.rs\n"].contains(&files.as_str()),
            "{files}"
        );
        assert!(!Path::new(cwd.trim()).starts_with(desk.root.path().canonicalize()?));
        for told in [&stdin, &argv, &cwd] {
            for name in ["guard/", "two-steps", "today", "wallet", "ledger"] {
                assert!(!told.contains(name), "{name}: {told}");
            }
        }
        assert!(
            stdin.contains("Money leaves to its owner alone."),
            "{stdin}"
        );
        assert!(stdin.contains("One relayer."), "{stdin}");
        assert!(!stdin.contains("names the guard"), "{stdin}");
    }
    Ok(())
}

/// Once the settings ask something else, today's arm was not asked: a plain round asks it again. Break: go by its name.
#[test]
fn today_s_arm_is_asked_again_once_co_asks_something_else() -> Outcome {
    let desk = Desk::new(&answers("one contract", 0.01))?;
    desk.round(MINUTE, Cents(100))?;
    let (research, plan) = (desk.research()?, desk.plan()?);
    let next = || -> Outcome<Result<BTreeSet<String>, NoRound>> {
        let questions = Questions::of(&Build::at(desk.path("build")))?;
        let past = Past::of(&research, &plan, &plan.today(questions.as_ref())?)?;
        let round = plan.round(&Part::default(), &past);
        Ok(round.map(|round| {
            let arms = round.pairs().iter().map(|ask| ask.arm.name.to_string());
            arms.collect()
        }))
    };
    assert!(matches!(next()?, Err(NoRound::AllAsked)));

    let other = QUESTIONS.replace("Who calls it?", "Who owns it?");
    fs::write(desk.path("build/questions.toml"), other)?;
    assert_eq!(next()??, BTreeSet::from(["today".to_owned()]));
    Ok(())
}

/// Breaks: ask today's arm by a text of the research; leave out what a step before answered.
#[test]
fn today_s_arm_is_asked_what_co_asks_and_a_step_gets_the_answer_before_it() -> Outcome {
    let desk = Desk::new(&answers("one contract", 0.01))?;

    desk.round(MINUTE, Cents(100))?;

    let seen = desk.seen()?;
    let of = |card: &str, words: &[&str]| {
        let fits = |one: &&Seen| {
            one.argv.contains(card) && words.iter().all(|word| one.stdin.contains(word))
        };
        seen.iter().filter(fits).count()
    };
    assert_eq!(
        of(
            "You are the developer.",
            &["Before your verdict.", "- caller: Who calls it?"]
        ),
        4
    );
    assert_eq!(of("You are the architect.", &["Which design is there?"]), 4);
    assert_eq!(
        of(
            "You are the architect.",
            &["one contract", "Which is better?"]
        ),
        4
    );
    assert_eq!(seen.len(), 12);
    Ok(())
}

/// Breaks: wait for the last agent; drop the answers of the others; or count one that was cut off as free.
#[test]
fn a_round_ends_in_time_with_what_is_there() -> Outcome {
    let stuck = format!(
        r#"grep -q "Who calls it" "$seen/stdin" && exec sleep 60
{}"#,
        answers("a guard", 0.01)
    );
    let desk = Desk::new(&stuck)?;

    let ran = desk.round(Duration::from_secs(3), Cents(100))?;

    for run in &ran.drawn.runs {
        let late = run.arm.to_string() == "today";
        assert_eq!(run.ended, if late { Ended::Late } else { Ended::Answered });
        assert_eq!(run.cents, if late { 100 } else { 2 });
        assert_eq!(ran.folder.answer(run.number).exists(), !late);
    }
    assert_eq!(ran.drawn.runs.len(), 8);
    assert_eq!(ran.spent.len(), 8);
    Ok(())
}

/// Breaks: give each step the whole of the agent's money.
#[test]
fn an_agent_whose_money_is_spent_starts_no_further_step() -> Outcome {
    let desk = Desk::new(&answers("one contract", 0.3))?;

    let ran = desk.round(MINUTE, Cents(15))?;

    for run in &ran.drawn.runs {
        let steps = run.arm.to_string() == "two-steps";
        assert_eq!(run.ended, if steps { Ended::Over } else { Ended::Answered });
        assert_eq!(run.cents, 30);
    }
    assert_eq!(desk.seen()?.len(), 8);
    Ok(())
}

#[test]
fn a_claude_that_fails_says_why_and_leaves_no_answer() -> Outcome {
    let desk = Desk::new("echo 'signed out' >&2; exit 1")?;

    let ran = desk.round(MINUTE, Cents(100))?;

    for run in &ran.drawn.runs {
        assert_eq!(run.cents, 0);
        assert!(
            matches!(&run.ended, Ended::Failed(why) if why.contains("signed out")),
            "{run:?}"
        );
        assert!(!ran.folder.answer(run.number).exists());
    }
    Ok(())
}

/// Breaks: start the other arms, whose numbers mean nothing without today's; or let the refused round use up a number.
#[test]
fn a_round_whose_role_is_asked_nothing_today_starts_no_agent_and_leaves_no_folder()
-> Outcome {
    let desk = Desk::new(&answers("a guard", 0.01))?;

    let refused = desk.ran(None, MINUTE, Cents(100));

    assert!(matches!(refused, Err(RoundError::Unasked(role)) if role == "developer"));
    assert!(desk.seen()?.is_empty());
    assert_eq!(desk.research()?.next_number()?, 1);
    Ok(())
}

/// Breaks: keep a judge's cost out of the rounds before; judge one after the other; drop the scores of the others with one that does not read; tell a judge the arm.
#[test]
fn every_answer_has_a_judge_who_hears_the_key_and_no_arm() -> Outcome {
    let desk = Desk::new(&answers("a guard", 0.01))?;
    let mut ran = desk.round(MINUTE, Cents(100))?;
    let folder = ran.folder.clone();
    let research = desk.research()?;
    fs::remove_dir_all(desk.path("home/seen"))?;
    let all = r#"while [ "$(ls "$HOME"/seen/*/whole | wc -l)" -lt 8 ]; do sleep 0.02; done
"#;
    let mark = answers(
        r#"{\"mark\": \"hit\", \"false_alarms\": [], \"quotes\": []}"#,
        0.02,
    );
    // The judge of the good case's answers says nothing that reads.
    let odd = answers("no idea", 0.02);
    let does = format!(
        "{all}if grep -q 'right as it is' \"$seen/stdin\"; then {odd}; else {mark}; fi\n"
    );
    fs::write(desk.path("home/does"), does)?;
    let plan = desk.plan()?;

    let before = Past::of(&research, &plan, &Today::default())?;
    let judged = desk.starts(MINUTE, Cents(100), |start| {
        folder.judge(&plan, &mut ran.drawn, start)
    })?;

    let past = Past::of(&research, &plan, &Today::default())?;
    // Four answers of one step and four of two, a cent each, and eight judges of two.
    let cents = [before, past].map(|past| {
        let cents = [past.steps.1, past.dollars].map(|dollars| (dollars * 100.0).round());
        (past.steps.0, cents)
    });
    assert_eq!(cents, [(12, [12.0, 12.0]), (12, [28.0, 28.0])]);
    assert_eq!(folder.drawn()?.as_ref(), Some(&ran.drawn));

    assert_eq!(judged.spent.len(), 8);
    assert_eq!(judged.missed.len(), 4);
    for run in &ran.drawn.runs {
        let scored = folder.judged(run.number)?.is_some();
        assert_eq!(scored, run.case.to_string() == "wallet", "{run:?}");
    }
    let seen = desk.seen()?;
    let keyed = seen
        .iter()
        .filter(|one| one.stdin.contains("names the guard"));
    assert_eq!(keyed.count(), 4);
    for Seen { stdin, argv, .. } in &seen {
        for name in ["two-steps", "today", "Which is better?"] {
            assert!(!stdin.contains(name) && !argv.contains(name), "{name}");
        }
    }
    Ok(())
}

/// Breaks: judge an answer again that has its score; forget what a judge cost that was cut off; start one without any time; or leave an answer without
/// a score for good.
#[test]
fn what_the_judges_of_a_round_leave_is_judged_later_and_once() -> Outcome {
    let desk = Desk::new(&answers("a guard", 0.01))?;
    let mut ran = desk.round(MINUTE, Cents(100))?;
    let (research, plan) = (desk.research()?, desk.plan()?);
    let mark = answers(
        r#"{\"mark\": \"hit\", \"false_alarms\": [], \"quotes\": []}"#,
        0.02,
    );
    let stuck = format!(
        "if grep -q 'right as it is' \"$seen/stdin\"; then exec sleep 60; else {mark}; fi\n"
    );
    fs::write(desk.path("home/does"), stuck)?;
    let before = ran.drawn.clone();

    desk.starts(Duration::from_secs(3), Cents(50), |start| {
        ran.folder.judge(&plan, &mut ran.drawn, start)
    })?;

    for (run, before) in ran.drawn.runs.iter().zip(&before.runs) {
        let late = run.case.to_string() == "ledger";
        assert_eq!(run.cents - before.cents, if late { 50 } else { 2 });
    }
    // Without any time no judge starts, and nothing is spent.
    let known = ran.drawn.clone();
    let judged = desk.starts(Duration::ZERO, Cents(50), |start| {
        ran.folder.judge(&plan, &mut ran.drawn, start)
    })?;
    assert_eq!((judged.missed.len(), &ran.drawn), (4, &known));
    let mut left = research.left(&plan)?;
    let [
        Left {
            folder,
            drawn,
            answers: 4,
        },
    ] = left.as_mut_slice()
    else {
        return Err(format!("{left:?}").into());
    };
    fs::remove_dir_all(desk.path("home/seen"))?;
    fs::write(desk.path("home/does"), mark)?;
    let judged =
        desk.starts(MINUTE, Cents(50), |start| folder.judge(&plan, drawn, start))?;
    assert!(judged.missed.is_empty());
    assert_eq!(desk.seen()?.len(), 4);
    assert!(research.left(&plan)?.is_empty());
    Ok(())
}

/// Break: let two runs of one research judge the same answers.
#[test]
fn a_research_is_held_by_one_run_until_it_ends() -> Outcome {
    let desk = Desk::new("")?;
    let research = desk.research()?;
    let held = research.hold()?;
    assert!(matches!(research.hold(), Err(ResearchError::Running(_))));
    drop(held);
    research.hold()?;
    Ok(())
}

/// Breaks: write down what a round costs only once an agent or a judge has ended, and one that is killed costs nothing.
#[test]
fn what_a_round_may_cost_is_written_down_before_anybody_starts() -> Outcome {
    // The file is replaced meanwhile, and `cp` leaves out one that is replaced between its look and its opening.
    let desk = Desk::new(&format!(
        "cat \"$HOME/../guard/round-1/drawn.json\" > \"$seen/drawn\"\n{}",
        answers("a guard", 0.01)
    ))?;

    let mut ran = desk.round(MINUTE, Cents(100))?;

    let written = |desk: &Desk| -> Outcome<Vec<String>> {
        let starts = fs::read_dir(desk.path("home/seen"))?;
        starts
            .map(|start| Ok(fs::read_to_string(start?.path().join("drawn"))?))
            .collect()
    };
    let agents = written(&desk)?;
    assert!(!agents.is_empty());
    for drawn in &agents {
        assert_eq!(drawn.matches("\"number\"").count(), 8, "{drawn}");
        assert!(drawn.contains("\"killed\""), "{drawn}");
    }

    let before: u32 = ran.drawn.runs.iter().map(|run| run.cents).sum();
    fs::remove_dir_all(desk.path("home/seen"))?;
    fs::create_dir(desk.path("home/seen"))?;
    let plan = desk.plan()?;
    desk.starts(MINUTE, Cents(100), |start| {
        ran.folder.judge(&plan, &mut ran.drawn, start)
    })?;
    let after: u32 = ran.drawn.runs.iter().map(|run| run.cents).sum();
    // Eight judges, a cent each: their share is taken off again.
    assert_eq!(after, before + 8);
    // The first judge to start finds all eight shares, and each later one no more than ended since.
    for drawn in &written(&desk)? {
        let cents = drawn.lines().filter_map(|line| {
            let told = line.trim().strip_prefix("\"cents\": ")?;
            told.trim_end_matches(',').parse::<u32>().ok()
        });
        assert!(cents.sum::<u32>() > before + 8, "{drawn}");
    }
    Ok(())
}
