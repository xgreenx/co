//! What `co hook post` says of an edit in a clone whose branch is of another piece than the chat works on.

use std::{
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
    sync::atomic::{
        AtomicBool,
        Ordering,
    },
};

use co_core::daemon::{
    Request,
    Route as _,
};
use co_review::own_piece::{
    ActOn,
    GoesOn,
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

/// Breaks: say it at each edit; name a clone whose branch is the chat's own; say it of one clone or branch and never of the next;
/// or mark a look that the daemon did not answer, or a branch whose piece it could not tell yet, and it is never said.
#[test]
fn an_edit_of_another_piece_is_told_once_for_each_branch_of_a_clone()
-> Result<(), Box<dyn Error>> {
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
    let (refuses, unopened) = (AtomicBool::new(true), AtomicBool::new(true));
    stand_in.serve(
        move |asked: Request<Ask>| match (asked.route.as_str(), asked.ask) {
            (StrangeRoute::NAME, Ask::Acts(on)) => {
                if refuses.swap(false, Ordering::Relaxed) {
                    return Answer::refused("not now");
                }
                let is_at =
                    |branch: &str| on.branches.iter().all(|(_, name)| name == branch);
                // The second look finds the request that was opened since.
                if is_at("later") && unopened.swap(false, Ordering::Relaxed) {
                    return Answer::of(&GoesOn::<Strange>::Unknown);
                }
                Answer::of(&match is_at("own") {
                    true => GoesOn::Here,
                    false => GoesOn::Elsewhere(Strange {
                        to: Piece::Row("T-0001/Menu".parse().expect("a row")),
                        does: on.does,
                        stays: None,
                    }),
                })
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
    for (clone, branch, told) in [
        ("menu", "menu", false),
        ("menu", "menu", true),
        ("menu", "menu", false),
        ("own", "own", false),
        ("own", "next", true),
        ("again", "again", true),
        ("again", "later", false),
        ("again", "later", true),
        ("again", "later", false),
    ] {
        let head = work.path().join(clone).join(".git/HEAD");
        fs::write(head, format!("ref: refs/heads/{branch}\n"))?;
        let said = edits(clone)?;
        assert_eq!(
            said.contains("`co take T-0001 Menu`"),
            told,
            "{clone} at {branch}: {said}"
        );
    }
    Ok(())
}
