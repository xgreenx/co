//! `co` on the binary, called with a subcommand it no longer serves: clap's refusal, then what to run instead.

use std::process::Command;

use co_core::company::CHECKOUT;

/// `co <args>` with no company, home or session: what it printed on standard error, and its exit code.
fn refused(args: &[&str]) -> (String, Option<i32>) {
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(args)
        .env_clear()
        .output()
        .expect("co runs");
    (String::from_utf8_lossy(&done.stderr).into_owned(), done.status.code())
}

/// Names: a retired subcommand is refused as clap refuses an unknown one, with what replaced it last. Break: clap's
/// refusal alone.
#[test]
fn a_retired_subcommand_names_what_replaced_it() {
    let (err, code) = refused(&["pr", "check", "https://github.com/o/r/pull/1"]);
    assert!(err.starts_with("error: unrecognized subcommand 'check'"), "{err}");
    assert!(
        err.ends_with("co: `co pr check` is retired: run `gh pr checks <n> -R <owner/repo>`.\n"),
        "{err}"
    );
    assert_eq!(code, Some(2));
}

/// Names: a retired command of one word, whose name another command's subcommand still has. Break: match `check`
/// anywhere, and `co roles check` is retired too.
#[test]
fn a_retired_command_of_one_word_is_not_its_namesake_below_another() {
    for (args, retired) in [
        (&["check", "co-core"][..], true),
        (&["live", "session-browser"], true),
        (&["roles", "check", "--nothing"], false),
    ] {
        let (err, code) = refused(args);
        assert_eq!(err.contains("is retired"), retired, "{err}");
        assert_eq!(code, Some(2), "{err}");
    }
}

/// Names: an unknown subcommand no table row names gets clap's refusal alone. Break: a replacement named for any
/// unknown word.
#[test]
fn an_unknown_subcommand_no_row_names_gets_clap_s_refusal_alone() {
    let (err, code) = refused(&["pr", "nothing"]);
    assert!(err.starts_with("error: unrecognized subcommand 'nothing'"), "{err}");
    assert!(!err.contains("retired"), "{err}");
    assert_eq!(code, Some(2));
}

/// Issue 993: the open asks a refusal calls the queue, another member's state, and a task's status each name the
/// command that answers that question. Break: `co msg unread` for the queue, which leaves out an ask once read.
#[test]
fn the_queue_another_member_and_a_task_name_the_command_that_answers_them() {
    for (args, instead) in [
        (["msg", "queue"], "co: `co msg queue` is retired: run `co next`.\n"),
        (["msg", "open"], "co: `co msg open` is retired: run `co next`.\n"),
        (
            ["staff", "show"],
            "co: `co staff show` is retired: run `co staff list`, or `co staff card` for your own card.\n",
        ),
        (
            ["task", "show"],
            &format!(
                "co: `co task show` is retired: read `~/{CHECKOUT}/.tasks/<task>/status.md`, then `plan.md` and \
                 `intake.md`.\n"
            ),
        ),
    ] {
        let (err, code) = refused(&args);
        assert!(err.ends_with(instead), "{err}");
        assert_eq!(code, Some(2));
    }
}
