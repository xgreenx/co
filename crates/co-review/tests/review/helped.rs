//! `co pr helped`: what a member did for somebody else's request beside a review.

use co_core::{
    At,
    PrHelped,
    PrRow,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    pr,
    tasks::{
        URL,
        linked,
        pull,
    },
};
use co_ledger::gripes::Minutes;
use co_review::helped::{
    Help,
    HelpDays,
};
use co_store::task::{
    Task,
    Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
    token,
};

/// A help with the developer's request at `url`.
fn help(url: &str, what: &str) -> Outcome<Help> {
    Ok(Help {
        pr: pull(url),
        what: what.parse()?,
        took: Minutes(10),
    })
}

/// A desk whose developer linked [`URL`].
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    desk.write_as("developer", linked(URL))?;
    Ok(desk)
}

/// Breaks: record the same words of a member a second time; take another member's same words for them; or leave the help out
/// of the thread.
#[test]
fn a_help_is_told_once_and_stands_in_the_thread_of_its_request() -> Outcome {
    let desk = desk()?;
    for _ in 0..2 {
        let told = desk.co("team-lead").helped(&help(URL, "merged main in")?)?;
        assert_eq!(
            told.help.to_string(),
            "dry-team-lead, 10 min: merged main in"
        );
    }
    desk.co("peer").helped(&help(URL, "merged main in")?)?;

    let task = desk.store().load(&desk.task)?;
    let helpers: Vec<&str> = task
        .helps
        .iter()
        .map(|help| &*help.body.help.name)
        .collect();
    assert_eq!(helpers, ["dry-team-lead", "dry-peer"]);
    let thread = desk.file(&Task::thread_path(&pull(URL)));
    assert!(
        thread.contains("· helped by dry-team-lead, 10 min: merged main in\n"),
        "{thread}"
    );
    assert_eq!(thread.matches("# https://").count(), 1, "{thread}");
    Ok(())
}

/// Breaks: take the author's own work for a help; one of a request that no task links, of somebody off the staff, or that
/// holds a credential; or a line of nothing.
#[test]
fn what_is_no_help_for_somebody_else_is_recorded_nowhere() -> Outcome {
    let desk = desk()?;
    let refused = |who: &str, help: Help| desk.co(who).helped(&help).refused();

    let own = refused("developer", help(URL, "merged main in")?);
    assert!(own.contains("is your own"), "{own}");
    let stray = refused("team-lead", help(pr!(11), "merged main in")?);
    assert!(stray.starts_with("no open task links"), "{stray}");
    let stranger = refused("nobody", help(URL, "merged main in")?);
    assert!(
        stranger.starts_with("only a member of the staff"),
        "{stranger}"
    );
    let secret = refused("team-lead", help(URL, &token())?);
    assert!(secret.contains("holds a credential"), "{secret}");
    assert!(help(URL, " ").is_err());

    let task = desk.store().load(&desk.task)?;
    assert!(task.helps.is_empty(), "{:?}", task.helps);
    Ok(())
}

/// Break: keep the help of another request at this one.
#[test]
fn a_request_has_its_own_helps_alone() -> Outcome {
    let desk = desk()?;
    desk.write_as("developer", linked(pr!(12)))?;
    desk.co("team-lead").helped(&help(URL, "mended a test")?)?;
    desk.co("team-lead")
        .helped(&help(pr!(12), "merged main in")?)?;

    let task = desk.store().load(&desk.task)?;
    let at = pull(URL);
    let own: Vec<&PrHelped> = task.helps_of(&at).map(|help| &help.body).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].help.what, "mended a test");
    Ok(())
}

/// The team lead's row goes into the developer's request, and the developer's second one too. Breaks: count the piece of the
/// author's own; count a request twice on one day; pass over the join; name the longest wait as the middle one; or count
/// what was before `since`.
#[test]
fn a_day_counts_each_request_that_somebody_else_helped_with() -> Outcome {
    let desk = desk()?;
    let taken = |who: &str, row: &str| Taken {
        role: who.to_owned(),
        member: format!("local_{who}"),
        name: format!("dry-{who}"),
        row: row.to_owned(),
        repos: Vec::new(),
        word: None,
        goes_on: false,
        leaves: None,
        said: TakeSaid::default(),
    };
    let own = pr!(12);
    desk.write_as("developer", linked(own))?;
    desk.write_as("developer", taken("developer", "Oven"))?;
    desk.write_as("developer", taken("developer", "Door"))?;
    desk.write_as("team-lead", taken("team-lead", "Sign"))?;
    let rows = |url: &str, row: &str, beside: &[&str]| PrRow {
        url: pull(url).into(),
        row: row.to_owned(),
        beside: beside.iter().map(|row| (*row).to_owned()).collect(),
    };
    for (url, row, beside) in [
        (own, "Oven", &[][..]),
        (URL, "Oven", &[]),
        (own, "Door", &["Oven"]),
        (URL, "Sign", &["Oven"]),
    ] {
        desk.write_as("developer", rows(url, row, beside))?;
    }
    desk.co("team-lead").helped(&help(URL, "merged main in")?)?;
    let tasks = desk.store().tasks()?.tasks;
    let now = At::from(desk.store().now());
    let waits = [12, 40, 5].map(|minutes| (now, Minutes(minutes)));

    let days = HelpDays::of(&tasks, waits, "2020-01-01T00:00:00+00:00".parse()?);

    let told = days.to_string();
    let (_, line) = told.split_once(": ").ok_or("a day")?;
    assert_eq!(
        line,
        "1 request helped by somebody else than their author; 3 finished branches got a place or were joined, after \
         12 min, the middle one, and 40 min at most\n"
    );
    let later = HelpDays::of(&tasks, waits, "2100-01-01T00:00:00+00:00".parse()?);
    assert_eq!(later, HelpDays::default());
    Ok(())
}
