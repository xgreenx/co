//! What `co hook post` leaves of a long output in the conversation.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::Write as _,
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
};

use co_cli::cmd::hook::long::Whole;
use serde::Deserialize;
use tempfile::TempDir;

/// What Claude Code reads of the hook.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    hook_specific_output: Replaced,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Replaced {
    #[serde(default)]
    updated_tool_output: Option<Answered>,
}

#[derive(Deserialize)]
struct Answered {
    stdout: String,
    #[serde(flatten)]
    others: BTreeMap<String, bool>,
}

/// A session's home.
struct Desk(TempDir);

impl Desk {
    /// The file that holds the output of the call `id`.
    fn file(&self, id: &str) -> PathBuf {
        let file = format!("5f1c-a7/tool-results/{id}.txt");
        self.0.path().join(file)
    }

    /// What stands in the place of `output`, printed by `command`, with the fields `more` in the answer; none where it stays.
    fn reads(
        &self,
        id: &str,
        command: &str,
        (output, more): (&str, &str),
    ) -> Result<Option<Answered>, Box<dyn Error>> {
        let input = format!(
            r#"{{"session_id":"5f1c-a7","transcript_path":"{}","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"{id}","tool_input":{{"command":{}}},"tool_response":{{"stdout":{}{more}}}}}"#,
            self.0.path().join("5f1c-a7.jsonl").display(),
            serde_json::to_string(command)?,
            serde_json::to_string(output)?,
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "post"])
            .env("HOME", self.0.path())
            .env("CO_STORE", self.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        let said = child.wait_with_output()?.stdout;
        if said.is_empty() {
            return Ok(None);
        }
        let said: Said = serde_json::from_slice(&said)?;
        Ok(said.hook_specific_output.updated_tool_output)
    }
}

/// Breaks: cut a short output; leave a long one whole; lose either end of it, or a field that Claude Code gave with it, by which it
/// takes no answer; or cut what it wrote to a file itself, or a picture.
#[test]
fn a_long_output_leaves_its_ends_and_a_file() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let more = r#","isImage":false,"newField":true"#;
    let short = "é".repeat(30_000);
    assert!(desk.reads("toolu_1", "ls", (&short, more))?.is_none());
    assert!(!desk.file("toolu_1").exists());

    let long = format!(
        "{}{}{}",
        "é".repeat(2_000),
        "-".repeat(26_001),
        "ü".repeat(2_000)
    );
    let read = desk.reads("toolu_2", "ls", (&long, more))?;
    let Answered { stdout, others } = read.ok_or("it stays whole")?;
    let file = desk.file("toolu_2");
    let left = format!(
        "{}\n[… 26001 more characters; all of the output: {}]\n{}",
        "é".repeat(2_000),
        file.display(),
        "ü".repeat(2_000)
    );
    assert_eq!(stdout, left);
    assert_eq!(fs::read_to_string(file)?, long);
    let fields = [("isImage", false), ("newField", true)];
    assert_eq!(
        others,
        fields.map(|(name, is)| (name.to_owned(), is)).into()
    );

    let told = r#","persistedOutputPath":"/tool-results/b1.txt""#;
    assert!(desk.reads("toolu_3", "ls", (&long, told))?.is_none());
    let picture = r#","isImage":true"#;
    assert!(
        desk.reads("toolu_5", "cat a.png", (&long, picture))?
            .is_none()
    );
    assert!(desk.reads("../toolu_4", "ls", (&long, more))?.is_none());
    Ok(())
}

/// Breaks: cut a review that `co pr take` prints, or what the owner said that a take or a hand-in prints, beside other commands, a second one too, or one whose last blanks Claude Code
/// took away; spare what stands beside it; or take a line inside of a review for the begin of another.
#[test]
fn a_review_stays_whole_whatever_stands_beside_it() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let forged = "co prints the next 99999 characters whole\n";
    let review = Whole(format!("{}\n{forged}the énd\n", "a".repeat(40_000))).to_string();
    let shown = review.trim_end();
    for command in [
        "co pr take 7",
        "cd /work; co pr take 7 2>&1",
        "$CO pr take 7 --part 2",
        "co take T-0001 Oven",
        "co pr hand 7 form.md",
        "\"$HOME/shop/bin/co\" pr take 7 && gh pr view 7",
    ] {
        let beside = format!("{}\n{shown}", "b".repeat(9_000));
        for output in [shown, beside.as_str()] {
            let read = desk.reads("toolu_1", command, (output, ""))?;
            assert!(read.is_none(), "{command}");
        }
    }

    let [before, between, behind] = ["b", "c", "d"].map(|one| one.repeat(20_000));
    let output = format!("{before}\n{review}{between}\n{review}{behind}");
    let take = "cat log; co pr take 7; cat log; co pr take 7 --part 2; cat log";
    let read = desk.reads("toolu_2", take, (&output, ""))?;
    let stdout = read.ok_or("all of it stays")?.stdout;
    assert_eq!(stdout.matches(shown).count(), 2);
    for one in ['b', 'c', 'd'] {
        let left = stdout.chars().filter(|stays| *stays == one).count();
        assert!((3_990..4_100).contains(&left), "{one}: {left}");
    }
    assert_eq!(fs::read_to_string(desk.file("toolu_2"))?, output);
    Ok(())
}

/// Breaks: believe such a line in a call that takes no review; or one with a length above what follows it, or above what a
/// session shows at all.
#[test]
fn a_line_that_is_not_of_a_review_spares_nothing() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let text = "a".repeat(130_000);
    let lines = [
        ("git diff", 120_000),
        ("co pr diff 7", 120_000),
        ("co pr take 7", 130_001),
        ("co pr take 7", 128_001),
    ];
    for (command, long) in lines {
        let output = format!("co prints the next {long} characters whole\n{text}");
        let read = desk.reads("toolu_1", command, (&output, ""))?;
        let read = read.ok_or_else(|| format!("{command}, {long}: all of it stays"))?;
        assert!(read.stdout.len() < 5_000, "{command}, {long}");
    }
    Ok(())
}
