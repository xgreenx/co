//! What `co hook post` says of an edit in a clone whose branch is of another piece than the chat works on.

use std::{
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
};

use co_core::daemon::{
    Request,
    Route as _,
};
use co_review::own_piece::{
    ActOn,
    Piece,
    Strange,
    StrangeRoute,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::{
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// What the daemon is asked.
#[derive(Deserialize)]
#[serde(untagged)]
enum Ask {
    Acts(ActOn),
    Other(IgnoredAny),
}

/// Breaks: say it at each edit; name a clone whose branch is the chat's own; or say it of one and never of the next.
#[test]
fn an_edit_of_another_piece_is_told_once_for_each_clone() -> Result<(), Box<dyn Error>> {
    let (home, tasks, work) = (short_home(), tempfile::tempdir()?, tempfile::tempdir()?);
    fs::create_dir_all(tasks.path().join("T-0001"))?;
    for name in ["own", "menu", "again"] {
        let git = work.path().join(name).join(".git");
        fs::create_dir_all(&git)?;
        fs::write(git.join("HEAD"), format!("ref: refs/heads/{name}\n"))?;
        let origin = "[remote \"origin\"]\n\turl = https://github.com/acme/shop.git\n";
        fs::write(git.join("config"), origin)?;
    }
    let stand_in = StandIn {
        home: home.path(),
        tasks: tasks.path(),
    };
    stand_in.serve(
        |asked: Request<Ask>| match (asked.route.as_str(), asked.ask) {
            (StrangeRoute::NAME, Ask::Acts(on)) => {
                let is_own = on.branches.iter().all(|(_, name)| name == "own");
                Answer::of(&(!is_own).then(|| Strange {
                    to: Piece::Row("T-0001/Menu".parse().expect("a row")),
                    does: on.does,
                    stays: None,
                }))
            }
            _ => Answer::refused("not this one"),
        },
    );
    let edits = |clone: &str| -> Result<String, Box<dyn Error>> {
        let file = work.path().join(clone).join("a.rs");
        let input = format!(
            r#"{{"session_id":"5f1c-a7","hook_event_name":"PostToolUse","tool_name":"Edit","tool_use_id":"toolu_1","tool_input":{{"file_path":"{}"}},"tool_response":{{}}}}"#,
            file.display()
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "post"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        Ok(String::from_utf8(child.wait_with_output()?.stdout)?)
    };
    for (clone, told) in [
        ("own", false),
        ("menu", true),
        ("menu", false),
        ("again", true),
    ] {
        let said = edits(clone)?;
        assert_eq!(
            said.contains("`co take T-0001 Menu`"),
            told,
            "{clone}: {said}"
        );
    }
    Ok(())
}
