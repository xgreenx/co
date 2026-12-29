//! Who a process in a sandbox is.

use super::*;

/// Breaks: take a sandboxed process for a terminal where no session names it; or for the lead whom its environment names.
#[test]
fn a_sandboxed_process_that_no_session_names_is_neither_a_terminal_nor_a_lead() -> Outcome
{
    let (home, installed) = shut_place()?;
    let tasks = tempfile::tempdir()?;
    let staff = tasks.path().join(FOLDER);
    fs::create_dir(&staff)?;
    let hire = hired(
        "2026-12-17T09:00:00+00:00",
        "local_team-lead",
        "team-lead",
        "team-lead",
    );
    fs::write(staff.join("events.jsonl"), hire + "\n")?;
    let check = |mut co: Command, lead: bool| -> Result<_, Box<dyn Error>> {
        co.args(["lock", "check", "--paths"])
            .env("HOME", home.path())
            .env("CO_STORE", tasks.path())
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove(HOST_SESSION);
        if lead {
            co.env(HOST_SESSION, "local_team-lead");
        }
        let ran = co.output()?;
        let said = String::from_utf8([ran.stdout, ran.stderr].concat())?;
        Ok((ran.status.code(), said))
    };
    for lead in [false, true] {
        let (code, said) = check(Command::new(installed.program()?), lead)?;
        assert!(
            code == Some(3) && said.contains("out leads out of it"),
            "{lead}, {code:?}: {said}"
        );

        let mut held = Command::new("/usr/bin/sandbox-exec");
        held.args(["-p", "(version 1)(allow default)"])
            .arg(installed.program()?);
        let (code, said) = check(held, lead)?;
        assert!(
            code == Some(1)
                && said.contains("ask a team lead to run it")
                && !said.contains("shut"),
            "{lead}, {code:?}: {said}"
        );
    }
    Ok(())
}
