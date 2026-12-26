//! `co research` on the binary: a research from its first command to a plan that a round could start from.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
    slice,
};

use co_cli::{
    Company,
    Context,
    cmd::research::ResearchCommand,
};
use co_core::{
    Build,
    Env,
    Refusal,
    SystemClock,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use co_research::Research;
use co_roles::roles::AGENTS;
use co_store::{
    roster::{
        Agreed,
        Change,
    },
    store::Store,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What an architect is asked today.
const QUESTIONS: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
asked_at_once = { small = 3, large = 4, lines = 10, review = 3, first = 2 }
[[set]]
name = "design"
role = "architect"
any = true
question = [{ name = "owner", text = "Who owns the fact?", card = "cards/architect.md:1" }]
"#;

/// A claude that keeps its arguments, judges an answer that it is given as a hit, and answers anything else. With the file
/// `odd` in its home its judges say nothing that reads.
const CLAUDE: &str = r#"#!/bin/sh
printf '%s\n' "$@" > "$HOME/argv/$$"
answer='a guard'
grep -q '^You judge one answer' && [ ! -e "$HOME/odd" ] && answer='{\"mark\": \"hit\", \"false_alarms\": [], \"quotes\": [\"a guard\"]}'
printf '{"type":"result","is_error":false,"result":"%s","modelUsage":{},"total_cost_usd":0.5}' "$answer"
"#;

/// A home without a research.
struct Desk(TempDir);

impl Desk {
    fn co(&self, args: &[&str]) -> Outcome<Output> {
        Ok(Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("research")
            .args(args)
            .env_clear()
            .env("CO_STORE", self.0.path().join("tasks"))
            .env("HOME", self.0.path())
            .env("PATH", "/bin:/usr/bin")
            .output()?)
    }

    /// The research `wallet`, where the sample's settings put it.
    fn wallet(&self) -> PathBuf {
        self.0.path().join("ada/research/wallet")
    }

    /// The manager's yes to the round `round` of the research, up to `dollars`, said once it had cost `spent`.
    fn agrees(&self, round: usize, dollars: u32, spent: u32) -> Outcome {
        let agreed = Change::Agreed(Agreed {
            at: "2026-12-26T10:00:00+00:00".parse()?,
            research: "wallet".to_owned(),
            round,
            cents: dollars * 100,
            spent: spent * 100,
            by: "local_manager".to_owned(),
        });
        let store = Store::folder(self.0.path().join("tasks"));
        store.write(|write| write.add_rows(slice::from_ref(&agreed), "agreed"))?;
        Ok(())
    }

    /// Writes a word into each empty file of the research, and a file into the folder of each case's code.
    fn fills(&self) -> Outcome {
        fs::write(self.wallet().join("asks/new-way.md"), "a word")?;
        for case in ["better-known", "right-as-it-is"] {
            let case = self.wallet().join("cases").join(case);
            for text in ["goals.md", "accepted.md", "key.md", "code/a.sol"] {
                fs::write(case.join(text), "a word")?;
            }
        }
        Ok(())
    }
}

/// Break: take a card from the working tree; start a round above the limit; leave the answers without their judges; or let a round that
/// is refused use up the yes to it; or let one yes pay for the judges of earlier answers and a whole round after them.
#[test]
fn a_round_gives_each_agent_its_role_s_card_and_ends_with_its_table() -> Outcome {
    let desk = Desk(tempfile::tempdir()?);
    let home = desk.0.path();
    fs::create_dir(home.join("tasks"))?;
    let checkout = home.join("company");
    let card = checkout.join(AGENTS).join("architect.md");
    fs::create_dir_all(card.parent().ok_or("no folder")?)?;
    fs::write(&card, "---\nname: architect\n---\nYou design.\n")?;
    let copied = Command::new("cp")
        .arg("-R")
        .args([Build::compiled().path(), &checkout])
        .status()?;
    assert!(copied.success());
    fs::write(checkout.join("build/questions.toml"), QUESTIONS)?;
    checkout.init("main");
    checkout.commit_paths(&["."], "cards");
    checkout.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fs::write(&card, "a card that nobody merged")?;
    let argv = home.join("argv");
    fs::create_dir(&argv)?;
    let started = || -> Outcome<Vec<String>> {
        let each = fs::read_dir(&argv)?;
        each.map(|file| Ok(fs::read_to_string(file?.path())?))
            .collect()
    };
    fs::create_dir(home.join("bin"))?;
    home.join("bin/claude").script(CLAUDE)?;
    desk.co(&["new", "wallet"])?;
    desk.fills()?;
    let file = desk.wallet().join("research.toml");
    let plan = fs::read_to_string(&file)?
        .replace("question = \"\"", "question = \"Which question helps?\"")
        .replace("# [bar]", "[bar]")
        .replace("# hits_percent", "hits_percent")
        .replace("# false_alarms_percent", "false_alarms_percent");

    let path = format!("{}:/bin:/usr/bin", home.join("bin").display());
    let env = [
        ("HOME", home.as_os_str().to_owned()),
        ("PATH", path.into()),
        ("CO_STORE", home.join("tasks").into()),
    ];
    let env = Env(env.map(|(name, value)| (name.into(), value)).into());
    let does = |command| -> Outcome<Result<String, Refusal>> {
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(checkout.join("build")), SystemClock),
            out: &mut out,
        };
        let ran = ctx.run(command);
        Ok(ran.map(|_| String::from_utf8_lossy(&out).into_owned()))
    };
    let run = || {
        does(ResearchCommand::Run {
            name: "wallet".parse()?,
            arms: Vec::new(),
            cases: Vec::new(),
        })
    };
    let show = || {
        does(ResearchCommand::Show {
            name: "wallet".parse()?,
        })
    };

    fs::write(&file, plan.replace("runs = 3", "runs = 5"))?;
    let refused = run()?.err().ok_or("it ran")?.to_string();
    assert!(refused.contains("The manager says yes first"), "{refused}");
    let line = "`co research agree wallet --dollars 39`";
    assert!(refused.contains(line), "{refused}");
    assert_eq!(started()?.len(), 0);

    // A file that a member writes is no yes, and neither is one to another round.
    fs::write(
        desk.wallet().join("agreed.json"),
        r#"{"round": 1, "dollars": 1000}"#,
    )?;
    desk.agrees(2, 39, 0)?;
    assert!(run()?.is_err());
    assert_eq!(started()?.len(), 0);

    desk.agrees(1, 39, 0)?;
    let questions = checkout.join("build/questions.toml");
    fs::write(&questions, QUESTIONS.replace("architect", "developer"))?;
    for refused in [show()??, run()?.err().ok_or("it ran")?.to_string()] {
        assert!(
            refused.contains("ask the role architect nothing"),
            "{refused}"
        );
    }
    assert!(!desk.wallet().join("round-1").exists());
    fs::write(&questions, QUESTIONS)?;

    fs::write(home.join("odd"), "")?;
    let told = run()??;
    assert!(
        told.starts_with("20 of 20 agents answered. The round took "),
        "{told}"
    );
    assert!(told.contains(" s and $20.00: "), "{told}");
    assert_eq!(told.matches(" has no score: ").count(), 20, "{told}");
    for number in 1..=20 {
        let answer = desk.wallet().join(format!("round-1/answers/{number}.md"));
        assert_eq!(fs::read_to_string(answer)?, "a guard");
    }
    let started = started()?;
    let agents = started
        .iter()
        .filter(|argv| argv.contains("--system-prompt\nYou design.\n"));
    assert_eq!(agents.count(), 20, "{started:?}");

    let shown = show()??;
    let first = "`co research run` first gives 20 earlier answers their judges.\n";
    assert!(shown.starts_with("| arm | runs |"), "{shown}");
    assert!(shown.ends_with(first), "{shown}");
    fs::remove_file(home.join("odd"))?;
    desk.agrees(2, 20, 20)?;
    let told = run()??;
    assert!(
        told.starts_with("20 of the 20 answers without a score have one now: "),
        "{told}"
    );
    assert!(told.contains("| new-way | 10 | 2 | 10 | 0 | 0 |"), "{told}");
    assert!(!desk.wallet().join("round-2").exists());
    assert!(run()?.is_err(), "nothing is left");
    let table = told
        .find("| arm |")
        .map(|at| &told[at..])
        .ok_or("no table")?;
    let shown = show()??;
    let (again, left) = shown.split_at(table.len());
    assert_eq!(again, table);
    assert!(left.starts_with("\nNothing is left to ask: "), "{left}");

    // The judges took ten of the twenty dollars, and the next round may need more than what is left.
    let more = "\n[[arm]]\nname = \"third-way\"\nasks = [\"asks/new-way.md\"]\nrole = \"architect\"\nruns = 3\n";
    fs::write(&file, fs::read_to_string(&file)? + more)?;
    let refused = run()?.err().ok_or("it ran")?.to_string();
    assert!(
        refused.contains("What is left of the manager's yes"),
        "{refused}"
    );
    desk.agrees(2, 20, 30)?;
    run()??;
    assert!(desk.wallet().join("round-2").exists());
    Ok(())
}

/// Breaks: start from a plan without a hit, and its table says nothing; or take a yes while a round runs, whose cost nobody
/// knows yet.
#[test]
fn a_research_is_refused_for_want_of_a_hit_and_then_shown_with_its_price() -> Outcome {
    let desk = Desk(tempfile::tempdir()?);
    fs::create_dir(desk.0.path().join("tasks"))?;
    let made = desk.co(&["new", "wallet"])?;
    assert_eq!(made.status.code(), Some(0), "{made:?}");
    desk.fills()?;
    let file = desk.wallet().join("research.toml");
    let plan = fs::read_to_string(&file)?
        .replace("question = \"\"", "question = \"Which question helps?\"")
        .replace("# [bar]", "[bar]")
        .replace("# hits_percent", "hits_percent")
        .replace("# false_alarms", "false_alarms");
    let key = "key = \"cases/better-known/key.md\"\n";
    fs::write(&file, plan.replace(key, "good = true\n"))?;

    let refused = desk.co(&["show", "wallet"])?;
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    let told = String::from_utf8(refused.stderr)?;
    assert!(told.contains("what counts as a hit?"), "{told}");
    assert_eq!(told.matches("\n- ").count(), 1, "{told}");

    fs::write(&file, plan.replace("runs = 3", "runs = 5"))?;
    let shown = desk.co(&["show", "wallet"])?;
    assert_eq!(
        String::from_utf8(shown.stdout)?,
        "Which question helps?\nThe next round asks for 20 answers at once, for about $26.00, at most $39.00:\n- today, 5 times on each \
         of better-known, right-as-it-is\n- new-way, 5 times on each of better-known, right-as-it-is\nThe manager says \
         yes first: that is above the $25.00 of one round.\nIt can't start yet: the settings ask the role architect \
         nothing about the code of a case, so its arm can't ask what co asks today\n"
    );

    let research = Research::at(&desk.0.path().join("ada/research"), &"wallet".parse()?);
    let held = research.hold()?;
    let early = desk.co(&["agree", "wallet", "--dollars", "30"])?;
    let why = String::from_utf8(early.stderr)?;
    assert!(why.contains("runs already"), "{why}");
    drop(held);
    let agreed = desk.co(&["agree", "wallet", "--dollars", "30"])?;
    assert_eq!(agreed.status.code(), Some(1), "{agreed:?}");
    assert!(
        !desk.0.path().join("tasks/staff").exists(),
        "no manager typed it"
    );
    Ok(())
}
