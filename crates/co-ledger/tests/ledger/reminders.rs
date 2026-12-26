//! test_needs.py's reminder cases: the reminders log, its open reminders by due day, links and postponements.

use std::error::Error;

use co_core::{
    At,
    Refusal,
    ReminderId,
};
use co_ledger::{
    Day,
    LogError,
    Reminder,
    Reminders,
    reminders::{
        Found,
        Line,
        Look,
    },
};
use co_store::log::LogRow as _;

type Outcome = Result<(), Box<dyn Error>>;

/// The line breaks Python's `str.splitlines` reads beyond `\n` and `\r`, which a log line keeps.
const UNICODE_BREAKS: [char; 3] = ['\u{2028}', '\u{2029}', '\u{85}'];

/// A reminders log a test writes through the same calls `co remind` makes.
#[derive(Default)]
struct Log(String);

impl Log {
    fn reminders(&self) -> Result<Reminders, LogError> {
        self.0.parse()
    }

    /// The reminder a change returns, its line appended to the log.
    fn kept(
        &mut self,
        (reminder, line): (Reminder, Line),
    ) -> Result<Reminder, Box<dyn Error>> {
        self.0.push_str(&format!("{}\n", line.line()?));
        Ok(reminder)
    }

    fn remind(
        &mut self,
        due: &str,
        text: &str,
        link: &str,
    ) -> Result<Reminder, Box<dyn Error>> {
        let added = self
            .reminders()?
            .add(due.parse()?, text, Some(link), now()?)?;
        self.kept(added)
    }

    fn postpone(
        &mut self,
        id: ReminderId,
        due: &str,
    ) -> Result<Reminder, Box<dyn Error>> {
        let moved = self.reminders()?.postpone(id, due.parse()?, now()?)?;
        self.kept(moved)
    }

    fn done(&mut self, id: ReminderId) -> Result<Reminder, Box<dyn Error>> {
        let closed = self.reminders()?.close(id, None, now()?)?;
        self.kept(closed)
    }
}

fn now() -> Result<At, Box<dyn Error>> {
    Ok("2026-12-17T10:00:00+00:00".parse()?)
}

/// The reason a change was refused.
fn refused<T>(outcome: Result<T, Box<dyn Error>>) -> Option<String> {
    outcome
        .err()
        .and_then(|e| e.downcast::<Refusal>().ok())
        .map(|r| r.reason().to_owned())
}

/// test_a_reminder_keeps_a_line_break_of_unicode
#[test]
fn a_reminder_keeps_a_line_break_of_unicode() -> Outcome {
    for mark in UNICODE_BREAKS {
        let mut log = Log::default();
        let kept = log.remind("2026-10-07", &format!("a{mark}b"), "")?;
        let read = log.reminders()?;
        let texts: Vec<_> = read
            .by_due()
            .into_iter()
            .map(|r| (r.id, r.text.as_str()))
            .collect();
        assert_eq!(texts, [(kept.id, format!("a{mark}b").as_str())]);
    }
    Ok(())
}

/// test_a_reminder_keeps_its_link_apart_and_counts_each_postponement
#[test]
fn a_reminder_keeps_its_link_apart_and_counts_each_postponement() -> Outcome {
    let mut log = Log::default();
    let kept = log.remind(
        "2026-10-07",
        "Decide who opens",
        "https://github.com/acme/infra/issues/8",
    )?;
    // Reminders written before they kept a link carry it in their text.
    log.remind(
        "2026-11-05",
        "Drop the coupons in store (https://github.com/acme-labs/Engine/pull/16)",
        "",
    )?;
    log.postpone(kept.id, "2026-10-20")?;
    log.postpone(kept.id, "2026-11-03")?;

    let read = log.reminders()?;
    let [first, second] = read.by_due()[..] else {
        panic!("two open reminders: {read:?}");
    };
    assert_eq!(
        (
            first.text.as_str(),
            first.link.as_deref(),
            first.due,
            first.postponed
        ),
        (
            "Decide who opens",
            Some("https://github.com/acme/infra/issues/8"),
            "2026-11-03".parse::<Day>()?,
            2
        )
    );
    assert_eq!(
        (
            second.text.as_str(),
            second.link.as_deref(),
            second.postponed
        ),
        (
            "Drop the coupons in store",
            Some("https://github.com/acme-labs/Engine/pull/16"),
            0
        )
    );
    assert_eq!(
        refused(log.postpone("R-0009".parse()?, "2026-12-01")),
        Some("R-0009 is done or unknown; open: R-0001, R-0002".to_owned())
    );
    Ok(())
}

/// test_reminders_show_by_due_date_until_marked_done
#[test]
fn reminders_show_by_due_date_until_marked_done() -> Outcome {
    let mut log = Log::default();
    let later = log.remind(
        "2026-11-05",
        "Drop the @paper-shop late-night coupons in store",
        "",
    )?;
    let late = log.remind("2026-10-07", "Decide who opens the shop on Monday", "")?;
    let gone = log.remind("2026-10-01", "Done already", "")?;
    log.done(gone.id)?;

    assert_eq!(
        (late.id.to_string(), later.id.to_string()),
        ("R-0002".to_owned(), "R-0001".to_owned())
    );
    let read = log.reminders()?;
    assert_eq!(
        read.by_due()
            .iter()
            .map(|r| (r.id.to_string(), r.due.to_string()))
            .collect::<Vec<_>>(),
        [
            ("R-0002".to_owned(), "2026-10-07".to_owned()),
            ("R-0001".to_owned(), "2026-11-05".to_owned())
        ]
    );
    assert_eq!(
        refused(log.done(gone.id)),
        Some("R-0003 is done or unknown; open: R-0001, R-0002".to_owned())
    );
    assert_eq!(
        log.remind("2026-12-01", "Next", "")?.id.to_string(),
        "R-0004"
    );
    let open: Vec<String> = log
        .reminders()?
        .by_due()
        .iter()
        .map(|r| r.id.to_string())
        .collect();
    assert_eq!(open, ["R-0002", "R-0001", "R-0004"]);
    Ok(())
}

/// Each change writes its line as the Python co did: its fields in order, its text unescaped.
#[test]
fn each_line_is_written_as_the_python_co_wrote_it() -> Outcome {
    let mut log = Log::default();
    let kept = log.remind("2026-10-07", "  Ship “it” — now ", "")?;
    log.postpone(kept.id, "2026-10-08")?;
    log.done(kept.id)?;
    assert_eq!(
        log.0,
        "{\"v\": 1, \"kind\": \"added\", \"at\": \"2026-12-17T10:00:00+00:00\", \"id\": \"R-0001\", \"due\": \
         \"2026-10-07\", \"text\": \"Ship “it” — now\", \"link\": \"\"}\n\
         {\"v\": 1, \"kind\": \"moved\", \"at\": \"2026-12-17T10:00:00+00:00\", \"id\": \"R-0001\", \"due\": \
         \"2026-10-08\"}\n\
         {\"v\": 1, \"kind\": \"done\", \"at\": \"2026-12-17T10:00:00+00:00\", \"id\": \"R-0001\"}\n"
    );
    Ok(())
}

/// A blank text is refused before any line is written.
#[test]
fn a_reminder_needs_its_text() -> Outcome {
    let mut log = Log::default();
    assert_eq!(
        refused(log.remind("2026-10-07", " \u{2028} ", "")),
        Some("a reminder needs its text".to_owned())
    );
    assert_eq!(log.0, "");
    Ok(())
}

/// A line of another version, or of a kind no co writes, is refused rather than read as this version would.
#[test]
fn a_row_of_another_version_or_kind_is_refused() {
    let version = "{\"v\": 2, \"kind\": \"added\", \"id\": \"R-0001\"}\n"
        .parse::<Reminders>()
        .map(|_| ());
    assert_eq!(
        version.map_err(|e| e.to_string()),
        Err("reminders row R-0001 is version 2; this co reads 1".to_owned())
    );
    let kind = "{\"v\": 1, \"kind\": \"snoozed\", \"at\": \"2026-12-17T10:00:00+00:00\", \"id\": \"R-0001\"}\n"
        .parse::<Reminders>();
    assert!(
        matches!(kind, Err(LogError::Unread { line: 1, .. })),
        "{kind:?}"
    );
}

/// Breaks: put a later look among the owner's reminders; end it without what it showed; end a reminder of the owner's with a
/// finding; or lose what a look found.
#[test]
fn a_later_look_is_no_reminder_of_the_owner_and_ends_with_what_it_showed() -> Outcome {
    let mut log = Log::default();
    let owners = log.remind("2026-12-20", "Decide who opens", "")?;
    let look = Look {
        row: "T-0001/Oven".parse()?,
        by: "ada".to_owned(),
        role: "developer".to_owned(),
    };
    let added = log.reminders()?.add_look(
        "2026-12-19".parse()?,
        "loaves a day, 40 before",
        look.clone(),
        now()?,
    )?;
    let look_id = log.kept(added)?.id;

    let reminders = log.reminders()?;
    assert_eq!(
        reminders
            .by_due()
            .into_iter()
            .map(|one| one.id)
            .collect::<Vec<_>>(),
        [owners.id]
    );
    let looks: Vec<_> = reminders
        .looks()
        .into_iter()
        .map(|(one, look)| (one.id, look))
        .collect();
    assert_eq!(looks, [(look_id, &look)]);
    let end = |id, found| {
        reminders
            .close(id, found, now().expect("a moment"))
            .map(|_| ())
    };
    let blank = Found::Works(" ".to_owned());
    assert!(end(look_id, None).is_err_and(|why| why.reason().contains("--seen")));
    assert!(end(look_id, Some(blank)).is_err());
    assert!(end(owners.id, Some(Found::Works("44".to_owned()))).is_err());

    let found = Found::Works("44 loaves a day".to_owned());
    let closed = reminders.close(look_id, Some(found.clone()), now()?)?;
    log.kept(closed)?;
    let reminders = log.reminders()?;
    assert_eq!(reminders.looks(), []);
    assert_eq!(
        reminders.looked("T-0001").collect::<Vec<_>>(),
        [(&look, &found)]
    );
    assert_eq!(reminders.looked("T-0002").count(), 0);
    Ok(())
}
