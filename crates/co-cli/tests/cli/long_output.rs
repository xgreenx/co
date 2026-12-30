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

/// Breaks: cut a review that `co pr take` prints alone; or spare the output of any command that stands beside it, that takes its
/// text on, or that only names it.
#[test]
fn a_review_stays_whole_where_its_command_stands_alone() -> Result<(), Box<dyn Error>> {
    let desk = Desk(tempfile::tempdir()?);
    let review = "a".repeat(120_000);
    let link = "https://github.com/acme/shop/pull/7";
    let alone = [
        format!("co pr take {link}"),
        format!("$HOME/shop/bin/co pr take {link} --part 2\n"),
        format!("/opt/bin/co-current pr take {link}"),
        format!("cd /work && co pr take {link}"),
    ];
    for command in alone {
        let read = desk.reads("toolu_1", &command, (&review, ""))?;
        assert!(read.is_none(), "{command}");
    }
    let joined = [
        format!("cat log && co pr take {link}"),
        format!("cd /work; cat log && co pr take {link}"),
        format!("cd $(cat log) && co pr take {link}"),
        format!("cd /work && cat log && co pr take {link}"),
        format!("cd /work && co pr take {link} && cat log"),
        format!("co pr take {link}; cat log"),
        format!("co pr take {link} | cat - log"),
        format!("co pr take {link} & cat log"),
        format!("co pr take {link}\ncat log"),
        "co pr take $(cat log)".to_owned(),
        "co pr take `cat log`".to_owned(),
        format!("co pr take {link} 2>&1"),
        format!("echo co pr take {link}"),
        format!("co pr diff {link}"),
        format!("disco pr take {link}"),
    ];
    for command in joined {
        let read = desk.reads("toolu_2", &command, (&review, ""))?;
        let read = read.ok_or_else(|| format!("{command}: all of it stays"))?;
        assert!(read.stdout.len() < 5_000, "{command}");
    }
    Ok(())
}
