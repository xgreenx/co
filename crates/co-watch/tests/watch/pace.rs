//! The weekly budget's duty: when it tells, which accounts count, and what `budget.toml` may hold.

use std::{
    fs,
    path::Path,
};

use co_core::{
    Build,
    ConfigError,
    Home,
    MANAGER,
    Refusal,
};
use co_messages::messages::record::Wake;
use co_usage::{
    Document,
    document::TaskSpend,
};
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    pace::{
        Budget,
        Pace,
        PaceError,
        PaceTold,
        Spending,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};
use tempfile::TempDir;

const NOON: &str = "2026-12-23T12:00:00Z";
const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// What the tasks used: each with its USD, or a tally that does not answer.
struct Spent(Option<Vec<(&'static str, f64)>>);

impl Spending for Spent {
    fn since(&self, since: Date, _: Timestamp) -> Result<Document, Refusal> {
        assert_eq!(since.to_string(), "2026-12-17", "seven days with today");
        let tasks = self.0.as_ref().ok_or_else(|| Refusal::new("no tally"))?;
        let mut document = Document::default();
        for (task, usd) in tasks {
            let mut spend = TaskSpend::default();
            spend.total.usd = *usd;
            document.tasks.insert((*task).to_owned(), spend);
        }
        Ok(document)
    }
}

/// The duty over an accounts' file.
struct Desk {
    folder: TempDir,
    duty: Pace<Spent>,
    told: PaceTold,
}

impl Desk {
    fn new(spent: Option<Vec<(&'static str, f64)>>) -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let duty = Pace {
            file: folder.path().join("accounts.json"),
            counted: None,
            spending: Spent(spent),
        };
        Desk {
            folder,
            duty,
            told: PaceTold::default(),
        }
    }

    /// A pass at `now` over a file whose accounts are `rows`.
    fn pass(&mut self, rows: &str, now: Timestamp) -> Vec<Tell> {
        fs::write(
            &self.duty.file,
            format!(r#"{{"accounts": {{{rows}}}, "updated": 1}}"#),
        )
        .expect("the file");
        self.duty.pass(&mut self.told, now).expect("a pass")
    }

    fn budget(&self, text: &str) -> Result<Budget, ConfigError> {
        fs::write(self.folder.path().join("budget.toml"), text).expect("the settings");
        Budget::of(&Build::at(self.folder.path()))
    }
}

/// An account that used `used` and whose week ends `left` hours after noon.
fn week(name: &str, used: f64, left: i64) -> String {
    let reset = (noon() + HOUR * i32::try_from(left).expect("hours")).as_second();
    format!(
        r#""{name}": {{"error": null, "7d": {{"utilization": {used}, "reset": {reset}, "status": "x"}}}}"#
    )
}

fn noon() -> Timestamp {
    NOON.parse().expect("a time")
}

/// Breaks: take any answer for a limit, or a limit from before; or ask for a file that no setting names.
#[test]
fn a_limit_counts_that_an_account_reached_since() {
    let desk = Desk::new(None);
    let home = Home::at(desk.folder.path());
    let (at, name) = (noon().as_second(), "budget.json");
    let budget = Budget {
        accounts: Some(name.into()),
        counted: None,
    };
    let limited = |accounts: &str| {
        let text = format!(r#"{{"accounts": {{{accounts}}}}}"#);
        fs::write(desk.folder.path().join(name), text).expect("the file");
        budget.limited_since(&home, noon()).expect("it reads")
    };
    let account = |status: &str, checked: i64| {
        format!(r#""a": {{"status": {status}, "checked": {checked}}}"#)
    };
    assert!(limited(&account(r#""rejected""#, at + 1)));
    assert!(
        !limited(&account(r#""rejected""#, at)),
        "it was at it before"
    );
    for open in [r#""allowed""#, r#""allowed_warning""#, "null"] {
        assert!(!limited(&account(open, at + 1)), "{open}");
    }
    let none = Budget::default().limited_since(&home, noon());
    assert!(!none.expect("nothing to read"));
}

/// Half of the week has passed at 84 hours left. Break: compare each account with its own week, and the first pass
/// tells; or keep no time, and each change of the file tells again.
#[test]
fn the_manager_hears_once_a_day_while_more_is_used_than_has_passed() {
    let mut desk = Desk::new(Some(vec![
        ("T-1", 3.0),
        ("T-2", 90.4),
        ("T-3", 0.0),
        ("T-4", 20.0),
        ("T-5", 7.0),
    ]));
    let even = [week("a", 0.8, 84), week("b", 0.2, 84)].join(",");
    assert_eq!(desk.pass(&even, noon()), [], "as much as has passed");
    let ahead = [week("a", 0.9, 84), week("b", 0.2, 84)].join(",");
    let text = "**The week's budget runs out early: 55.0% of it is used, and 50.0% of the week has passed.** Nothing \
                is stopped. The accounts, each counted alike:\n\n- `a`: 90% used, 50% passed\n- `b`: 20% used, 50% \
                passed\n\nThe tasks that used the most since 2026-12-17, at list prices:\n- T-2: $90\n- T-4: $20\n- \
                T-5: $7";
    assert_eq!(
        desk.pass(&ahead, noon()),
        [Tell::notice(MANAGER, text, Wake::Now)]
    );
    assert_eq!(desk.pass(&ahead, noon() + HOUR), [], "told");
    assert_eq!(desk.pass(&even, noon() + HOUR), [], "behind again");
    assert_eq!(
        desk.pass(&ahead, noon() + HOUR * 2),
        [],
        "a use that wavers"
    );
    desk.duty.spending = Spent(None);
    desk.told.at = Some(noon() - HOUR * 24);
    let tells = desk.pass(&ahead, noon());
    assert_eq!(tells.len(), 1, "a day later");
    assert!(
        tells[0]
            .text
            .ends_with("What the tasks used does not read: no tally"),
        "{}",
        tells[0].text
    );
}

/// Break: count an account whose week is over, or refuse the file for one odd account.
#[test]
fn an_account_without_a_week_that_runs_is_named_and_not_counted() {
    let mut desk = Desk::new(Some(Vec::new()));
    let rows = [
        week("counts", 0.6, 84),
        week("over", 0.0, 0),
        week("far", 0.0, 200),
        r#""none": {"7d": null}"#.to_owned(),
        r#""absent": {}"#.to_owned(),
        r#""odd": {"7d": {"utilization": "much"}}"#.to_owned(),
    ];
    let tells = desk.pass(&rows.join(","), noon());
    let text = &tells.first().expect("a message").text;
    assert!(
        text.contains("60.0% of it is used, and 50.0% of the week"),
        "{text}"
    );
    for line in [
        "- `over`: not counted, its week is over",
        "- `far`: not counted, no week",
        "- `none`: not counted, no week",
        "- `absent`: not counted, no week",
        "- `odd`: not counted, no week",
        "No task's use is known.",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    assert_eq!(
        desk.pass(&rows[3..].join(","), noon() + HOUR * 48),
        [],
        "none counts"
    );
}

/// Where a list names the accounts that count, the others are neither counted nor named, and one the accounts' file
/// lacks is not known. A list that names nobody is an error, not a quiet week. Break: count every account, or take an
/// absent one for unused.
#[test]
fn a_list_names_the_accounts_that_count() {
    let mut desk = Desk::new(Some(Vec::new()));
    let list = desk.folder.path().join("list");
    desk.duty.counted = Some(list.clone());
    fs::write(&list, "a b\ngone\n").expect("the list");
    let rows = [week("a", 0.8, 84), week("b", 0.4, 84), week("c", 0.0, 84)].join(",");
    let tells = desk.pass(&rows, noon());
    let text = &tells.first().expect("a message").text;
    assert!(
        text.contains("60.0% of it is used, and 50.0% of the week"),
        "{text}"
    );
    assert!(
        text.contains("- `gone`: not counted, its use is not known"),
        "{text}"
    );
    assert!(!text.contains("`c`"), "{text}");
    assert_eq!(desk.duty.follows(), [desk.duty.file.clone(), list.clone()]);
    fs::write(&list, "\n").expect("the list");
    let error = desk.duty.pass(&mut desk.told, noon()).expect_err("nobody");
    assert!(matches!(error, PaceError::NoneCount { .. }), "{error}");
}

/// A change of the file brings a pass. Break: follow nothing, and only the day's pass reads it.
#[test]
fn it_follows_the_accounts_file_and_fails_without_it() {
    let mut desk = Desk::new(None);
    assert_eq!(desk.duty.follows(), [desk.duty.file.clone()]);
    let error = desk.duty.pass(&mut desk.told, noon()).expect_err("no file");
    assert!(matches!(error, PaceError::Unread { .. }), "{error}");
    fs::write(&desk.duty.file, "[]").expect("the file");
    let error = desk
        .duty
        .pass(&mut desk.told, noon())
        .expect_err("no accounts");
    assert!(matches!(error, PaceError::Accounts { .. }), "{error}");
}

#[test]
fn the_settings_name_the_file_or_none() {
    let desk = Desk::new(None);
    let missing =
        Budget::of(&Build::at(desk.folder.path())).expect("no file is no budget");
    assert_eq!(missing, Budget::default());
    let budget = desk
        .budget("accounts = \"a/b.json\"")
        .expect("the settings");
    assert_eq!(budget.accounts.as_deref(), Some(Path::new("a/b.json")));
    assert_eq!(budget.counted, None);
    let listed = desk
        .budget("accounts = \"a\"\ncounted = \"b\"")
        .expect("the settings");
    assert_eq!(listed.counted.as_deref(), Some(Path::new("b")));
    assert_eq!(desk.budget("# none").expect("the settings").accounts, None);
    assert!(matches!(
        desk.budget("file = \"a\""),
        Err(ConfigError::Toml { .. })
    ));
}

/// Whoever is about to spend asks once, by the files that the duty follows. Break: read them beside the home folder, or take
/// a company without accounts for one that is ahead.
#[test]
fn whoever_spends_hears_how_far_the_accounts_are_ahead() {
    let mut desk = Desk::new(Some(Vec::new()));
    let home = Home::at(desk.folder.path());
    fs::write(desk.folder.path().join("list"), "a").expect("the list");
    let rows = [week("a", 0.8, 84), week("b", 0.1, 84)].join(",");
    desk.pass(&rows, noon());
    let ahead = |settings: &str| {
        let budget = desk.budget(settings).expect("the settings");
        let ahead = budget.ahead(&home, noon());
        ahead.map(|ahead| ahead.map(|ahead| ahead.to_string()))
    };
    let accounts = "accounts = \"accounts.json\"\n";
    assert_eq!(ahead("").expect("no accounts"), None);
    assert_eq!(ahead(accounts).expect("both"), None, "45% on the whole");
    assert_eq!(
        ahead(&format!("{accounts}counted = \"list\"")).expect("one"),
        Some("80.0% of it is used, and 50.0% of the week has passed".to_owned())
    );
    assert!(matches!(
        ahead("accounts = \"none.json\""),
        Err(PaceError::Unread { .. })
    ));
}
