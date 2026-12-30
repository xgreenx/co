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

/// Breaks: cut a short output; leave a long one whole; lose its end, or a field that Claude Code gave with it, by which it
/// takes no answer; or cut what it wrote to a file itself.
#[test]
fn a_long_output_leaves_its_beginning_and_a_file() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let more = r#","isImage":false,"newField":true"#;
    let short = "é".repeat(30_000);
    assert!(desk.reads("toolu_1", "ls", (&short, more))?.is_none());
    assert!(!desk.file("toolu_1").exists());

    let long = "é".repeat(30_001);
    let read = desk.reads("toolu_2", "ls", (&long, more))?;
    let Answered { stdout, others } = read.ok_or("it stays whole")?;
    assert!(stdout.starts_with(&"é".repeat(2_000)), "{stdout}");
    assert!(stdout.contains("[… 28001 more characters]"), "{stdout}");
    let file = desk.file("toolu_2");
    assert!(stdout.ends_with(&format!("{}", file.display())), "{stdout}");
    assert_eq!(fs::read_to_string(file)?, long);
    let fields = [("isImage", false), ("newField", true)];
    assert_eq!(
        others,
        fields.map(|(name, is)| (name.to_owned(), is)).into()
    );

    let told = r#","persistedOutputPath":"/tool-results/b1.txt""#;
    assert!(desk.reads("toolu_3", "ls", (&long, told))?.is_none());
    assert!(desk.reads("../toolu_4", "ls", (&long, more))?.is_none());
    Ok(())
}

/// Breaks: cut a text that `co` prints whole; spare another command's output that stands beside it, or one that shows such a
/// line itself; or take a line inside of the text for the begin of another.
#[test]
fn what_co_prints_whole_stays_and_nothing_beside_it() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let forged = "co prints the next 99999 characters whole\n";
    let text = format!("{}\n{forged}the end\n", "a".repeat(40_000));
    let whole = Whole(text.clone()).to_string();
    assert!(
        whole.ends_with(&text) && whole.len() > text.len(),
        "{whole}"
    );
    let take = "cd /work && /opt/co pr take 7";
    assert!(desk.reads("toolu_1", take, (&whole, ""))?.is_none());

    let beside = format!("{}\n{whole}{}", "b".repeat(9_000), "c".repeat(40_000));
    let joined = format!("ls; {take}; cat log");
    let read = desk.reads("toolu_2", &joined, (&beside, ""))?;
    let stdout = read.ok_or("all of it stays")?.stdout;
    assert!(stdout.contains(&whole), "{stdout}");
    let left = |of: char| stdout.chars().filter(|one| *one == of).count();
    assert!((2_000..2_100).contains(&left('b')), "{stdout}");
    assert!(stdout.contains("[… 38000 more characters]"), "{stdout}");
    assert_eq!(fs::read_to_string(desk.file("toolu_2"))?, beside);

    let read = desk.reads("toolu_3", "git diff", (&whole, ""))?;
    assert!(read.ok_or("a diff stays")?.stdout.len() < 3_000);
    Ok(())
}

/// Break: say the length of a text that every session shows.
#[test]
fn a_short_text_has_no_line_before_it() {
    let short = "a".repeat(30_000);
    assert_eq!(Whole(short.clone()).to_string(), short);
}
