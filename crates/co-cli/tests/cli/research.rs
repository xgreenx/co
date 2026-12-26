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

use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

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
        "Which question helps?\nThe next round asks for 20 answers at once, for about $26.00:\n- today, 5 times on each \
         of better-known, right-as-it-is\n- new-way, 5 times on each of better-known, right-as-it-is\nThe manager says \
         yes first: that is above the $25.00 of one round.\n"
    );

    let agreed = desk.co(&["agree", "wallet", "--dollars", "30"])?;
    assert_eq!(agreed.status.code(), Some(1), "{agreed:?}");
    assert!(
        !desk.wallet().join("agreed.json").exists(),
        "no manager typed it"
    );
    Ok(())
}
