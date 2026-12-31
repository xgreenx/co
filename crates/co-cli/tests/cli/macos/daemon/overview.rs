//! `co staff overview` through a real daemon: each part of the page from the store and the mailroom.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Body,
    Build,
    Config,
    Created,
    Home,
    daemon::StoreId,
};
use co_fixtures::tasks::{
    linked,
    session,
};
use co_review::state::Brief;
use co_store::{
    store::Writer,
    task::{
        LoadError,
        NoCarry,
    },
};

use super::Lab;

/// The request that dev-1 opened.
const OVEN: &str = "https://github.com/acme/widgets/pull/41";

/// dev-1 holds a row whose request is open, so it is free for another one, as dev-2 is. It holds the request back and asks
/// dev-2, who read that and promised something: the page of dev-2 says each once.
/// Breaks, each in turn: no `staff.overview` handler; list the promises of all; leave the holds, the free members or the
/// asks out; no `staff.requests` handler; tell a member's start of a request of somebody else; or leave out whom one waits for, as
/// the daemon before kept it, while GitHub's word of it is untold.
#[test]
fn the_overview_tells_each_part_once() -> Result<(), Box<dyn Error>> {
    let lab = Lab::installed()?;
    let (store, build) = (lab.store.store(), Build::compiled());
    let routing = Config::load(&build)?.routing;
    let author = session("local_dev");
    let mut opens = Writer {
        session: &author,
        routing: &routing,
        carry: &mut NoCarry,
    };
    let created = Created {
        title: "The oven".into(),
        repos: vec!["acme/widgets".into()],
        differs: None,
    };
    let task = store
        .write(|write| write.create(created.clone(), "", opens.again(), &build))?
        .id;
    let link = |_: &_| Ok::<Body, LoadError>(linked(OVEN));
    store.append(&task, link, opens.again(), None)?;
    let plan = "| row | owner | files | after | state | points |\n|---|---|---|---|---|---|\n\
                | Oven. bake it | dev-1 | docs/flow.md | any | open | 1 |\n\
                | Tray. clean it | free (developer) | docs/org.md | any | open | 1 |\n";
    fs::write(lab.store.root().join(&task).join("plan.md"), plan)?;
    lab.store.git(&["add", "-A"]);
    lab.store
        .git(&["commit", "-q", "-m", &format!("{task}: plan.md")]);
    fs::write(lab.store.outside().join(".git"), "gitdir: tasks/.git\n")?;
    lab.store
        .git(&["update-ref", "refs/co/tasks-moved", "HEAD"]);

    let state = Home::at(lab.home.path()).state_dir(&StoreId::of(lab.store.root())?);
    fs::create_dir_all(&state)?;
    let judged = format!(
        r#"{{"{OVEN}":{{"text":"a check failed","mover":{{"author":"mend"}},"at":"2026-01-02T03:04:05+00:00"}}}}"#
    );
    fs::write(state.join("merge-looks.json"), judged)?;
    lab.opens("The tray", "")?;
    let serving = lab.serving_by_home();
    let ask = lab.home.path().join("ask.md");
    fs::write(&ask, "which tray?\n")?;
    let ask = ask.to_str().ok_or("a path in UTF-8")?;
    let row = format!("{task}/Oven");
    let promise = "Promise of dev-2 to dev-1, by noon: the tray";
    let other = "Promise of dev-1 to dev-2, by noon: the oven";
    for (who, args) in [
        (
            "local_dev",
            &["pr", "hold", OVEN, "--reason", "too hot"][..],
        ),
        (
            "local_peer",
            &["remind", "add", "2999-01-01", promise, "--row", &row],
        ),
        (
            "local_dev",
            &["remind", "add", "2999-01-01", other, "--row", &row],
        ),
        // Asks are owed from here on.
        ("local_boss", &["msg", "gate", "on"]),
    ] {
        let ran = lab.run_as(who, args);
        assert_eq!(ran.code, Some(0), "{args:?}: {}", ran.err);
    }
    let send = ["msg", "send", "dev-2", "--ask", "--body-file", ask];
    let asked = lab.run_as("local_dev", &send).sent();
    // One that is not read yet comes with its own text, and the page leaves it out.
    let read = lab.run(&["msg", "read", &asked]);
    assert_eq!(read.code, Some(0), "{}", read.err);
    let page = lab.run(&["staff", "overview"]);
    let start = lab.run_as("local_dev", &["staff", "card"]);
    let other_s = lab.run(&["staff", "card"]);
    serving.crash();

    assert_eq!((page.code, page.err.as_str()), (Some(0), ""));
    let requests = format!("  {OVEN} ({task}, dev-1): ");
    for once in [
        "  free: dev-1, dev-2\n",
        &format!("  dev-1: {row}"),
        &requests,
        &format!(" holds {OVEN} since "),
        ": too hot\n",
        promise,
        &format!("  {task}/Tray"),
        " from dev-1, unanswered",
    ] {
        assert_eq!(page.out.matches(once).count(), 1, "{once}: {}", page.out);
    }
    assert!(!page.out.contains(other), "{}", page.out);
    for card in [&start, &other_s] {
        assert_eq!(card.code, Some(0), "{}", card.err);
    }
    let own = format!(
        "{}:\n  {OVEN}: waits for its author: ",
        Brief::heading("Your open requests")
    );
    assert!(start.out.contains(&own), "{}{}", start.out, start.err);
    assert!(!other_s.out.contains(OVEN), "{}", other_s.out);
    Ok(())
}
