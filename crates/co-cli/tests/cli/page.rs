//! `co page`'s commands at the page's door: what a manager reads of the owner's list, and what each asks the daemon.

use std::process::{
    Command,
    ExitCode,
    Stdio,
};

use co_cli::cmd::page::{
    PageAdd,
    PageCommand,
};
use co_core::Way;
use co_messages::door::{
    Browser,
    BrowserHere,
    Closed,
    EnrollRoute,
    Enrolled,
    Knock,
    Listed,
    ProofKind,
    SignedIn,
};
use serde::Serialize;

use crate::msg::Scripted;

const AT: &str = "2026-12-23T18:00:00+00:00";

fn knock() -> Knock {
    Knock {
        device: "100.64.0.7".parse().expect("a device"),
        browser: "Safari, iPhone".parse().expect("a browser"),
    }
}

fn listed(n: u32, kind: ProofKind) -> Listed {
    Listed {
        n,
        kind,
        since: AT.parse().expect("a moment"),
    }
}

/// What `command` prints of `answer`, and the daemon that gave it.
fn printed(command: PageCommand, answer: &impl Serialize) -> (String, Scripted) {
    let daemon = Scripted::new().then(answer);
    let mut out = Vec::new();
    assert_eq!(command.answer(&daemon, &mut out), Ok(ExitCode::SUCCESS));
    (String::from_utf8(out).expect("text"), daemon)
}

/// Break: print a browser that is only known as one that is signed in.
#[test]
fn the_list_names_each_proof_and_browser_and_how_a_closed_page_opens() {
    let mail = ProofKind::Account("mail".parse().expect("a provider"));
    let known = BrowserHere {
        browser: Browser {
            name: knock().browser,
            since: AT.parse().expect("a moment"),
        },
        knock: knock(),
        way: Way::Inside,
        showed: [mail.clone(), ProofKind::Passkey].into(),
        used: AT.parse().expect("a moment"),
        is_in: false,
    };
    let away = BrowserHere {
        way: Way::Internet,
        is_in: true,
        ..known.clone()
    };
    let list = SignedIn {
        proofs: vec![listed(1, mail), listed(2, ProofKind::Passkey)],
        browsers: vec![known, away],
        closed: Some(Closed {
            since: AT.parse().expect("a moment"),
            code: "K7P4-Q2MX".parse().expect("a code"),
        }),
    };
    let browser = "a browser that says it is Safari, iPhone at 100.64.0.7";
    assert_eq!(
        printed(PageCommand::List, &list).0,
        format!(
            "closed to the internet since {AT}: it opens once the owner types K7P4-Q2MX\n- the account at mail (1), since \
             {AT}\n- a passkey (2), since {AT}\n- known: {browser}, since {AT}, last used {AT}, with the account at mail \
             and a passkey\n- Over the internet: signed in: {browser}, since {AT}, last used {AT}, with the account at \
             mail and a passkey\n"
        )
    );
}

/// Break: leave out what the account is called, and nobody sees that it is not the owner's.
#[test]
fn a_proof_that_joins_is_printed_with_what_its_account_is_called() {
    let code = "K7P4-Q2MX";
    let mail = listed(1, ProofKind::Account("mail".parse().expect("a provider")));
    let enrolled = Enrolled {
        added: vec![
            (
                mail,
                Some(serde_json::from_str("\"ada@mail.example\"").expect("a line")),
            ),
            (listed(2, ProofKind::Passkey), None),
        ],
        knock: knock(),
    };
    let add = PageCommand::Add(PageAdd {
        code: code.parse().expect("a code"),
    });
    let (text, daemon) = printed(add, &enrolled);
    assert_eq!(daemon.asked::<EnrollRoute>(0).0.to_string(), code);
    assert!(
        text.starts_with(
            "on the list: the account at mail (1), ada@mail.example\non the list: a passkey (2)\nbrought by"
        ),
        "{text}"
    );
}

/// Break: read it from a pipe, and the secret stands in the command that wrote it there.
#[test]
fn a_secret_is_taken_at_a_terminal_alone() {
    let home = tempfile::tempdir().expect("a folder");
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["page", "secret", "mail"])
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/bin:/usr/bin")
        .stdin(Stdio::null())
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(
        !done.status.success() && said.contains("in a terminal"),
        "{said}"
    );
}
