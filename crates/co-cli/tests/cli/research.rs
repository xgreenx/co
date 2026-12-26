//! `co research` on the binary: a research from its first command to a plan that a round could start from.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
};

use co_core::{
    Build,
    company::CHECKOUT,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use co_roles::roles::AGENTS;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What an architect is asked today.
const QUESTIONS: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
[[set]]
name = "design"
role = "architect"
any = true
question = [{ name = "owner", text = "Who owns the fact?", card = "cards/architect.md:1" }]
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
            .env(
                "PATH",
                format!("{}:/bin:/usr/bin", self.0.path().join("bin").display()),
            )
            .output()?)
    }

    /// The research `wallet`, where the sample's settings put it.
    fn wallet(&self) -> PathBuf {
        self.0.path().join("ada/research/wallet")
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

/// Break: take a card from the working tree; tell an arm beside its number; start a round above the limit.
#[test]
fn a_round_gives_each_agent_its_role_s_card_and_ends_with_the_answers_by_number() -> Outcome
{
    let desk = Desk(tempfile::tempdir()?);
    let home = desk.0.path();
    fs::create_dir(home.join("tasks"))?;
    let checkout = home.join(&*CHECKOUT);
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
    fs::create_dir(home.join("bin"))?;
    home.join("bin/claude").script(
        "#!/bin/sh\ncat > /dev/null\nprintf '%s\\n' \"$@\" >> \"$HOME/argv\"\nprintf '%s' \
         '{\"type\":\"result\",\"is_error\":false,\"result\":\"a guard\",\"modelUsage\":{},\"total_cost_usd\":0.5}'\n",
    )?;
    desk.co(&["new", "wallet"])?;
    desk.fills()?;
    let file = desk.wallet().join("research.toml");
    let plan = fs::read_to_string(&file)?
        .replace("question = \"\"", "question = \"Which question helps?\"")
        .replace("# [bar]", "[bar]")
        .replace("# hits", "hits")
        .replace("# false", "false");

    fs::write(&file, plan.replace("runs = 3", "runs = 5"))?;
    let refused = desk.co(&["run", "wallet"])?;
    let told = String::from_utf8(refused.stderr)?;
    assert!(told.contains("the manager says yes first"), "{told}");
    assert!(!home.join("argv").exists());

    fs::write(&file, plan.replace("runs = 3", "runs = 1"))?;
    let ran = desk.co(&["run", "wallet"])?;
    let told = String::from_utf8(ran.stdout)?;
    assert!(told.starts_with("4 of 4 agents answered in "), "{told}{:?}", ran.stderr);
    assert!(told.contains(" s, for $2.00: "), "{told}");
    assert!(!told.contains("new-way"), "{told}");
    for number in 1..=4 {
        let answer = desk.wallet().join(format!("round-1/answers/{number}.md"));
        assert_eq!(fs::read_to_string(answer)?, "a guard");
    }
    let argv = fs::read_to_string(home.join("argv"))?;
    assert_eq!(argv.matches("--system-prompt\nYou design.\n").count(), 4, "{argv}");
    Ok(())
}

/// Break: start from a plan without a hit, and its table says nothing.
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
        .replace("# hits", "hits")
        .replace("# false", "false");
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
        "Which question helps?\nThe first round asks for 20 answers at once, for about $26.00:\n- today, 5 times on each \
         of better-known, right-as-it-is\n- new-way, 5 times on each of better-known, right-as-it-is\nThat is above \
         $25.00, so the manager says yes first.\n"
    );
    Ok(())
}
