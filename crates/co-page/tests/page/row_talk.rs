//! The talk of a row: what stands in it, what is unread there, and what of a row the page never shows.

use co_core::{PrRow, Told, Way};
use co_ledger::decisions::{Draft, Ends, Level, Reach, RowName, Spoken};
use co_messages::msg::press::routes::KeepsSeen as _;
use co_messages::word::Word;
use co_page::mail::TaskMail;
use co_page::talk::{Ask, Entry, Talk, What};

use crate::day::created;
use crate::decisions::cart;
use crate::mail::{Desk, about};
use crate::talk::{question, task};
use crate::tasks::plan;

const DEV: &str = "local_dev";

fn row(name: &str) -> RowName {
    name.parse().expect("a row")
}

/// Each entry in short, the newest first, with its row behind it.
fn short(talk: &Talk) -> Vec<String> {
    let one = |entry: &Entry| {
        let what = match &entry.what {
            What::Word { id, .. } => id.to_string(),
            What::Said { .. } => "saying".to_owned(),
            What::Answer { text, .. } | What::Note { text, .. } => {
                text.as_ref().map(|text| text.as_str().to_owned()).unwrap_or_default()
            }
            What::Question { n, .. } => format!("item {n}"),
            What::Merged { prs } => {
                let prs: Vec<String> = prs.iter().map(|pr| pr.number.to_string()).collect();
                format!("merged {}", prs.join(" "))
            }
        };
        match &entry.row {
            Some(row) => format!("{what}/{row}"),
            None => what,
        }
    };
    talk.entries.iter().map(one).collect()
}

/// The unread entries of each task, and of each row of it.
fn counts(mail: &[TaskMail]) -> Vec<String> {
    let one = |task: &TaskMail| {
        let rows = task.rows.iter().map(|row| format!(" {} {}", row.row, row.unread));
        format!("{} {}{}", task.task, task.unread, rows.collect::<String>())
    };
    mail.iter().map(one).collect()
}

impl Desk {
    /// T-0001 with the rows Menu and Till.
    fn rowed() -> Desk {
        let desk = Desk::open("2026-01-01T00:00:00Z");
        let rows = ["Menu | dev-1 | open", "Till | dev-1 | open"];
        desk.said.page.write("T-0001", "plan.md", &plan(&rows));
        desk
    }

    fn asks_about(&self, n: u32, of: &str, answer: &str) {
        let about = about(of);
        let word = Word::About {
            task: about.task,
            row: about.row,
            text: "Is it dry?".into(),
        };
        let id = self.said.say(n, word);
        self.said.answer(id, "M-0001".parse().expect("an id"), answer);
    }

    fn told(&self, second: u32, of: &str, text: &str) {
        let about = about(of);
        let told = Told {
            text: text.into(),
            row: about.row.as_ref().map(ToString::to_string),
            files: Vec::new(),
        };
        self.said.page.log(about.task.as_str(), second, DEV, told.into());
    }

    fn merged(&self, second: u32, of: &str, number: u32) {
        let about = about(of);
        let url = format!("https://github.com/acme/shop/pull/{number}");
        self.said.page.merges(about.task.as_str(), second, &url);
        if let Some(row) = about.row {
            let row = PrRow {
                url: url.parse().expect("a link"),
                row: row.to_string(),
            };
            self.said.page.log(about.task.as_str(), second, DEV, row.into());
        }
    }

    fn talk_of(&self, of: &str) -> Talk {
        let about = about(of);
        let ask = Ask {
            task: Some(about.task),
            row: about.row,
            before: None,
        };
        self.said.talk(ask).expect("a talk")
    }

    /// The owner is shown the talk of `of` to its end.
    fn reads_all(&self, of: &str) {
        let newest = self.talk_of(of).entries.remove(0);
        let marked = self.seen.seen(&about(of), &newest.place.to_string());
        marked.expect("a mark");
    }
}

/// Breaks: leave the answer to a word on a row out of its talk, or the row off an entry; take a word on the task, or on
/// another row, into it; or leave what is of a row out of the task's talk.
#[test]
fn a_rows_talk_holds_what_is_of_it_and_the_tasks_talk_holds_all() {
    let desk = Desk::rowed();
    desk.told(10, "T-0001/Menu", "The menu is in.");
    desk.told(20, "T-0001/Till", "The till is in.");
    desk.told(30, "T-0001", "All goes well.");
    desk.asks_about(1, "T-0001/Menu", "Menu dry.");
    desk.asks_about(2, "T-0001", "All dry.");
    desk.said.asks_on(question(), "T-0001/Menu");

    let menu = short(&desk.talk_of("T-0001/Menu"));
    let mut sorted = menu.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        ["Menu dry./Menu", "The menu is in./Menu", "W-0001/Menu", "item 1/Menu"]
    );
    assert_eq!(short(&desk.talk_of("T-0001/Till")), ["The till is in./Till"]);
    let all = short(&desk.talk_of("T-0001"));
    assert_eq!(all.len(), 8, "{all:?}");
    assert!(menu.iter().all(|entry| all.contains(entry)), "{all:?}");
    assert_eq!(
        desk.said.item(1).row.map(|row| row.to_string()).as_deref(),
        Some("Menu")
    );
}

/// Break: take the row of a decision for one that every entry of its task has, or leave the owner's word beneath it out, or that word's
/// answer.
#[test]
fn the_word_on_which_a_rows_decision_stands_is_in_its_talk() {
    let desk = Desk::rowed();
    desk.asks_about(1, "T-0001", "All dry.");
    let only = Level::Task {
        task: task("T-0001"),
        rows: vec![row("Menu")],
    };
    desk.said.page.says([Draft {
        word: Some(Spoken {
            id: "W-0001".parse().expect("a word"),
            sentence: "About T-0001: Is it dry?".into(),
            way: Way::Inside,
        }),
        words: "Is it dry?".into(),
        reach: Some(Reach::of(only, Ends::Task).expect("a reach")),
        ..cart()
    }]);
    assert_eq!(short(&desk.talk_of("T-0001/Menu")), ["All dry.", "W-0001"]);
    assert_eq!(short(&desk.talk_of("T-0001/Till")), [""; 0]);
}

/// Breaks: read the whole task with one of its rows, count what was read in a row's talk again in the task's, or leave a
/// row unread that was read with its task; or lose the mark of a row as the daemon starts anew.
#[test]
fn a_rows_talk_is_read_by_itself_and_with_its_tasks() {
    let mut desk = Desk::rowed();
    desk.told(10, "T-0001/Menu", "The menu is in.");
    desk.told(20, "T-0001/Till", "The till is in.");
    desk.told(30, "T-0001", "All goes well.");
    desk.told(40, "T-0001/Menu", "The menu is dry.");
    assert_eq!(counts(&desk.mail()), ["T-0001 4 Menu 2 Till 1"]);
    desk.reads_all("T-0001/Menu");
    assert_eq!(counts(&desk.mail()), ["T-0001 2 Till 1"]);
    desk.again();
    assert_eq!(counts(&desk.mail()), ["T-0001 2 Till 1"]);
    desk.reads_all("T-0001");
    assert_eq!(counts(&desk.mail()), [""; 0]);
    desk.told(50, "T-0001/Till", "The till is dry.");
    assert_eq!(counts(&desk.mail()), ["T-0001 1 Till 1"]);
}

/// Breaks: show a row the request of another that merged on its day, or read the day once one of its rows is read.
#[test]
fn two_rows_that_merge_on_one_day_each_show_their_own_request() {
    let desk = Desk::rowed();
    desk.merged(10, "T-0001/Menu", 1);
    desk.merged(20, "T-0001/Till", 2);
    assert_eq!(short(&desk.talk_of("T-0001/Menu")), ["merged 1"]);
    assert_eq!(short(&desk.talk_of("T-0001/Till")), ["merged 2"]);
    assert_eq!(short(&desk.talk_of("T-0001")), ["merged 1 2"]);
    assert_eq!(counts(&desk.mail()), ["T-0001 1 Menu 1 Till 1"]);
    desk.reads_all("T-0001/Till");
    assert_eq!(counts(&desk.mail()), ["T-0001 1 Menu 1"]);
    desk.reads_all("T-0001/Menu");
    assert_eq!(counts(&desk.mail()), [""; 0]);
}

/// Breaks: judge a row's name without its task, count what stands on a held row, or say of a held task's row, or of a
/// held row, what is not said of one that is not there.
#[test]
fn a_held_row_looks_like_one_that_nobody_spoke_of() {
    let desk = Desk::rowed();
    desk.said.page.log("T-0004", 0, "local_manager", created());
    let rows = ["Prices | dev-1 | open", "Ink | dev-1 | open"];
    desk.said.page.write("T-0004", "plan.md", &plan(&rows));
    desk.told(10, "T-0004/Prices", "Three.");
    assert_eq!(counts(&desk.mail()), [""; 0]);
    desk.told(20, "T-0004/Ink", "Blue.");
    assert_eq!(counts(&desk.mail()), ["T-0004 1 Ink 1"]);
    assert_eq!(short(&desk.talk_of("T-0004")), ["Blue./Ink"]);
    assert_eq!(desk.talk_of("T-0004/Prices"), desk.talk_of("T-0004/Pen"));
    // T-0001 may have a row of the same name.
    desk.told(30, "T-0001/Prices", "Four.");
    assert_eq!(short(&desk.talk_of("T-0001/Prices")), ["Four./Prices"]);

    let refused = |of: &str| {
        let about = about(of);
        let id = about.task.to_string();
        let ask = Ask {
            task: Some(about.task),
            row: about.row,
            before: None,
        };
        let refusal = desk.said.talk(ask).expect_err("no talk").to_string();
        refusal.replace(&id, "it")
    };
    assert_eq!(refused("T-0008/Menu"), refused("T-0999/Menu"));
    let rowless = Ask {
        row: Some(row("Menu")),
        ..Ask::default()
    };
    desk.said.talk(rowless).expect_err("a row of no task");
}
