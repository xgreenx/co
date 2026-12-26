//! The rows whose requests are all merged: who is asked to end one, when, and what takes the ask back.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Body,
    PrRow,
    PrSettled,
    PrState,
    TakeSaid,
    Taken,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    cost::Cost,
    github::FakeGitHub,
    pr,
    tasks::{
        AT,
        URL,
        commit_id,
        linked,
        pull,
        session,
    },
};
use co_github::{
    Settlement,
    Title,
};
use co_ledger::{
    Reminders,
    reminders::Look,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::Record,
        taken::Taken as Answered,
    },
};
use co_store::steps::{
    StepRow,
    StepText,
};
use co_watch::{
    duty::Passed,
    lastmerge::LastMerge,
    program::Program,
};

use crate::{
    duties::Desk,
    program::Holding,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const PEER: &str = "local_peer";
const NOW: &str = "2026-12-17T10:05:00Z";
/// Another request of the task.
const OTHER: &str = pr!(10);
const TAKEN: &str = "| Menu: the page | dry-peer (took; was free (developer)) | | open |";

/// A desk whose peer took the row `Menu`, and the duty over it.
struct Case {
    desk: Desk,
    duty: LastMerge<FakeGitHub>,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        desk.hire(PEER, "dry-peer", "developer");
        let duty = Case::duty(&desk, FakeGitHub::new(), None);
        let case = Case { desk, duty };
        case.plan(TAKEN);
        case.takes();
        case
    }

    /// The row with its one request merged.
    fn merged() -> Case {
        let case = Case::new();
        case.links(URL);
        case.settles(URL, PrState::Merged);
        case
    }

    fn duty(
        desk: &Desk,
        github: FakeGitHub,
        program: Option<&str>,
    ) -> LastMerge<FakeGitHub> {
        let store = desk.store.reading();
        let staff = Arc::new(KeptStaff::of(Arc::clone(store)));
        let sends = desk.duties.sends.clone();
        let github = Arc::new(github);
        LastMerge::new(
            staff,
            Arc::clone(store),
            sends,
            Arc::clone(&github),
            program
                .map(|commit| Arc::new(Holding::of(&github, commit)) as Arc<dyn Program>),
        )
    }

    /// A program built at `program` serves, on a GitHub where request `url` merged as `merge`, a commit that the
    /// program's history holds where `holds` says so.
    fn serves(&mut self, program: &str, url: &str, merge: Option<&str>, holds: bool) {
        self.duty = Case::duty(
            &self.desk,
            Case::telling(program, url, merge, holds),
            Some(program),
        );
    }

    /// The GitHub that [`Case::serves`] asks.
    fn telling(program: &str, url: &str, merge: Option<&str>, holds: bool) -> FakeGitHub {
        let mut github = FakeGitHub::new();
        let settled = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "The page".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            branch: "page".to_owned(),
            fork: false,
            head: commit_id("ee"),
            commit: merge.map(commit_id),
        };
        github.settled.insert(url.to_owned(), settled);
        if let Some(merge) = merge {
            let asked = (
                PROGRAM_REPOSITORY.to_string(),
                commit_id(merge).to_string(),
                program.to_owned(),
            );
            match holds {
                true => github.holds.insert(asked),
                false => github.lacks.insert(asked),
            };
        }
        github
    }

    fn plan(&self, row: &str) {
        let text =
            format!("| task | owner | after | state |\n|---|---|---|---|\n{row}\n");
        fs::write(self.desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    }

    fn takes(&self) {
        self.log(Taken {
            role: "developer".to_owned(),
            member: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            row: "Menu".to_owned(),
            repos: vec!["acme/company".to_owned()],
            said: TakeSaid::default(),
        });
    }

    /// The peer links `url` for its row.
    fn links(&self, url: &str) {
        self.log(linked(url));
        self.log(PrRow {
            url: pull(url),
            row: "Menu".to_owned(),
            beside: Vec::new(),
        });
    }

    fn settles(&self, url: &str, state: PrState) {
        self.log(PrSettled {
            url: pull(url),
            state,
        });
    }

    fn log(&self, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(PEER), body.into(), None)
            .unwrap();
    }

    /// One turn: whom it asked, and what.
    fn told(&mut self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// The peer's open asks.
    fn open(&self) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(PEER).queue().count())
    }

    /// The peer answers its open asks with no word.
    fn answers(&self) {
        let at = NOW.parse::<jiff::Timestamp>().unwrap().into();
        let records = |mailroom: &Mailroom| -> Vec<Record> {
            let asks = mailroom.inbox(PEER).queue();
            let taken = asks.map(|ask| Answered {
                id: ask.id,
                by: PEER.to_owned(),
                to: ask.sender.clone(),
                at,
            });
            taken.map(Record::Taken).collect()
        };
        self.desk
            .room
            .append(
                |mailroom| Ok::<_, std::io::Error>((records(mailroom), ())),
                |_, ()| (),
            )
            .unwrap();
    }
}

/// Breaks: ask while another request of the row is open; ask at each pass; or leave out what merged.
#[test]
fn the_last_merge_of_a_row_asks_its_member_once_to_end_it() {
    let mut case = Case::new();
    case.links(URL);
    case.links(OTHER);
    case.settles(URL, PrState::Merged);
    assert_eq!(case.told(), [], "one request is open");
    case.settles(OTHER, PrState::Merged);
    let text = format!(
        "Each request linked for your row `Menu` of T-0001 is merged:\n- {URL}\n- {OTHER}\nIs it live, and did \
         you see it work? `bin/co finish T-0001 Menu --seen \"<what, where, what it showed>\"` ends the row, and what \
         waits for it starts. Is something left? Link its next request with `bin/co pr link`. Not live yet, or more to \
         come? Answer `bin/co msg taken` with this message's id: you are asked again later."
    );
    assert_eq!(case.told(), [(PEER.to_owned(), text)]);
    assert_eq!(case.told(), []);
    assert_eq!(case.open(), 1, "it holds the member's turn");
}

/// Break: ask about a row whose request closed with its work not in.
#[test]
fn a_row_whose_request_was_closed_unmerged_asks_nobody() {
    let mut case = Case::new();
    case.links(URL);
    case.settles(URL, PrState::Closed);
    assert_eq!(case.told(), []);
}

/// Breaks: count a merge from before the take; or ask about a row that a person holds or that nobody took.
#[test]
fn only_a_merge_since_the_take_of_an_open_row_asks() {
    for row in [
        "| Menu: the page | dry-peer (took; was free (developer)) | | held (the printer) |",
        "| Menu: the page | free (developer) | | open |",
    ] {
        let mut case = Case::merged();
        case.plan(row);
        assert_eq!(case.told(), [], "{row}");
    }
    let mut case = Case::merged();
    case.desk
        .tasks
        .clock()
        .set("2026-12-17T11:00:00Z".parse().unwrap());
    case.takes();
    assert_eq!(case.told(), [], "whoever took it again goes on from there");
}

/// Break: take no ask back.
#[test]
fn an_ask_is_taken_back_once_the_row_ends_or_has_an_open_request() {
    let passes: [&dyn Fn(&Case); 2] = [
        &|case| {
            case.plan(
                "| Menu: the page | dry-peer (took; was free (developer)) | | done |",
            )
        },
        &|case| case.links(OTHER),
    ];
    for (n, pass) in passes.into_iter().enumerate() {
        let mut case = Case::merged();
        assert_eq!(case.told().len(), 1, "{n}");
        pass(&case);
        assert_eq!(case.told(), [], "{n}");
        assert_eq!(case.open(), 0, "{n}");
    }
}

/// Breaks: forget an ask that was answered, and the same merge asks again; or ask no more about the row at all.
#[test]
fn a_member_who_says_that_more_comes_is_asked_again_after_the_next_merge() {
    let mut case = Case::merged();
    assert_eq!(case.told().len(), 1);
    case.answers();
    assert_eq!((case.told(), case.open()), (vec![], 0));
    case.links(OTHER);
    assert_eq!(case.told(), []);
    case.settles(OTHER, PrState::Merged);
    assert_eq!(case.told().len(), 1);
}

/// A request of co's own code.
fn program() -> String {
    format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7")
}

/// Breaks: ask about a row of other code only once; ask at each pass or at each start.
#[test]
fn a_row_of_other_code_that_still_stands_is_asked_about_each_day() {
    let mut case = Case::merged();
    assert_eq!(case.told().len(), 1);
    for (at, asks) in [("2026-12-17T11:00:00Z", 0), ("2026-12-18T11:00:00Z", 1)] {
        case.answers();
        case.desk.at(at);
        assert_eq!(case.told().len(), asks, "at {at}");
    }
}

/// Breaks: ask at the merge, before any program holds it; ask again at a program that does not hold it; leave out the
/// row's name, its `Done:` sentence or the command that ends it; or ask again once an older program serves again.
#[test]
fn a_row_of_co_is_asked_once_when_the_program_that_serves_holds_its_merges() {
    let url = &program();
    let mut case = Case::new();
    case.plan(
        "| **Menu: the page** It lists the dishes. Done: the page shows three dishes | dry-peer (took; was free \
               (developer)) | | open |",
    );
    case.links(url);
    case.settles(url, PrState::Merged);
    case.serves("aa", url, Some("cc"), false);
    assert_eq!(
        case.told(),
        [],
        "the program that serves was built before the merge"
    );
    case.serves("bb", url, Some("cc"), true);
    let text = format!(
        "Each request linked for your row `Menu` of T-0001 is merged, and the co that serves holds them:\n- {url}\nLook \
         at it live, once, 15 minutes: The page. Done: the page shows three dishes. Seen it work? `bin/co finish T-0001 \
         Menu --seen \"<what, where, what it showed>\"` ends the row, what waits for it starts, and you are free; whether \
         it still works on a later day, `bin/co remind add <day> \"<what to see, and the number to compare>\" --row \
         T-0001/Menu` asks you then. Not seen yet, since what shows it is still to come? The row stays open: with the same \
         reminder for the day it comes nobody asks you before, and you are free until then. Is something left? Link its next request with `bin/co pr link`."
    );
    assert_eq!(case.told(), [(PEER.to_owned(), text)]);
    assert_eq!(case.told(), []);
    case.answers();
    case.serves("cc0", url, Some("cc"), true);
    assert_eq!(case.told(), [], "a newer program holds it too");
    case.serves("aa", url, Some("cc"), false);
    assert_eq!(
        (case.told(), case.open()),
        (vec![], 0),
        "the older program serves again"
    );
}

/// Breaks: ask no more about a merge where the program knows no commit of its own; or ask about it again later.
#[test]
fn a_program_that_knows_no_commit_of_its_own_asks_once() {
    let url = &program();
    let mut case = Case::new();
    case.links(url);
    case.settles(url, PrState::Merged);
    assert_eq!(case.told().len(), 1);
    case.answers();
    case.duty = Case::duty(&case.desk, FakeGitHub::new(), None);
    assert_eq!(case.told(), []);
}

/// Breaks: take a merge whose commit GitHub does not tell yet for one the program can't know, and ask at once; or never
/// look it up again.
#[test]
fn a_merge_whose_commit_github_does_not_tell_yet_is_looked_up_again() {
    let url = &program();
    let mut case = Case::new();
    case.links(url);
    case.settles(url, PrState::Merged);
    case.serves("bb", url, None, false);
    assert_eq!(case.told(), [], "no commit yet");
    case.serves("bb", url, Some("cc"), true);
    assert_eq!(case.told().len(), 1);
}

impl Case {
    /// The row with a request of co's own code, merged and held by the program that serves.
    fn live(row: &str) -> Case {
        let url = &program();
        let mut case = Case::new();
        case.plan(row);
        case.links(url);
        case.settles(url, PrState::Merged);
        case.serves("bb", url, Some("cc"), true);
        case
    }

    /// The peer has itself reminded of a look at `row` on 19 December.
    fn looks_later(&self, row: &str) {
        let look = Look {
            row: format!("{TASK}/{row}").parse().unwrap(),
            by: "dry-peer".to_owned(),
            role: "developer".to_owned(),
        };
        let day = "2026-12-19".parse().unwrap();
        let at = AT.parse().unwrap();
        let store = &self.desk.store;
        let written = store.write(|write| {
            let (_, line) = Reminders::of(write)
                .unwrap()
                .add_look(day, "a guest reads it", look.clone(), at)
                .unwrap();
            write.add_rows(&[line], "reminder")
        });
        written.unwrap();
    }

    /// The row's steps are `list`, the first `done` of them marked.
    fn steps(&self, list: &[&str], done: usize) {
        let at = AT.parse().unwrap();
        let steps: Vec<StepText> =
            list.iter().map(|step| step.parse().unwrap()).collect();
        let marks = steps
            .iter()
            .take(done)
            .map(|step| StepRow::done(at, PEER, "Menu", step));
        let marks: Vec<StepRow> = marks.collect();
        let lines = [StepRow::written(
            at,
            PEER,
            "Menu",
            steps.try_into().unwrap(),
        )];
        let lines = lines.into_iter().chain(marks);
        let lines: String = lines
            .map(|line| serde_json::to_string(&line).unwrap() + "\n")
            .collect();
        fs::write(self.desk.store.root().join(TASK).join("steps.jsonl"), lines).unwrap();
    }
}

/// Breaks: ask for the look once and no more; ask at each pass; ask again while another step of the row is open; or take
/// a last step without the word `live` for one that is still to be built.
#[test]
fn the_look_at_a_live_row_is_asked_for_each_hour_until_the_row_ends() {
    let mut case = Case::live(TAKEN);
    assert_eq!(case.told().len(), 1);
    case.answers();
    case.desk.at("2026-12-17T11:00:00Z");
    assert_eq!(case.told(), [], "before the hour is over");
    case.desk.at("2026-12-17T11:05:00Z");
    assert_eq!(case.told().len(), 1);
    assert_eq!(case.told(), []);
    assert_eq!(case.open(), 1);

    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    case.desk.at("2026-12-17T13:00:00Z");
    assert_eq!(case.told(), [], "a step is open");
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 2);
    assert_eq!(case.told().len(), 1);
    case.desk.at("2026-12-17T14:00:00Z");
    case.steps(&["Write the page", "Print it"], 1);
    assert_eq!(
        case.told().len(),
        1,
        "the last step is the look, whatever its name"
    );
    case.plan("| Menu: the page | dry-peer (took; was free (developer)) | | done |");
    case.desk.at("2026-12-17T15:00:00Z");
    assert_eq!((case.told(), case.open()), (vec![], 0));
}

/// Break: read the task's log again at each pass where a look is due and a step is still to be built.
#[test]
fn a_look_that_waits_for_a_step_reads_the_steps_and_no_log() {
    let mut case = Case::live(TAKEN);
    assert_eq!(case.told().len(), 1);
    case.answers();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    let files = |case: &mut Case| {
        let (told, cost) = Cost::of(&FakeGitHub::new(), || case.told());
        assert_eq!(told, []);
        cost.used.files
    };
    let early = files(&mut case);
    case.desk.at("2026-12-17T13:00:00Z");
    assert_eq!(
        files(&mut case),
        early + 1,
        "the steps alone, once the hour is over"
    );
}

/// Breaks: ask each hour for a look whose day is still to come; leave the ask open that stands; take another row's look for
/// this one's; or ask no more once the day is there.
#[test]
fn a_look_that_its_member_set_for_a_later_day_is_not_asked_for_before() {
    let mut case = Case::live(TAKEN);
    assert_eq!((case.told().len(), case.open()), (1, 1));
    case.looks_later("Fee");
    assert_eq!(
        (case.told().len(), case.open()),
        (0, 1),
        "a look at another row"
    );
    case.looks_later("Menu");
    assert_eq!((case.told().len(), case.open()), (0, 0));
    case.desk.at("2026-12-18T23:00:00Z");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-19T00:05:00Z");
    assert_eq!(case.told().len(), 1);
}

/// Break: ask for a look at a row that changes no program.
#[test]
fn a_row_that_changes_no_program_is_ended_without_a_look() {
    let row = "| **Menu: the list of prices** `[no build]` | dry-peer (took; was free (developer)) | | open |";
    let told = Case::live(row).told();
    assert!(
        told[0].1.ends_with(
            "It changes no program, so there is nothing to look at: `bin/co finish T-0001 Menu` ends it, and you are free. Is \
             something left? Link its next request with `bin/co pr link`."
        ),
        "{told:?}"
    );
}

/// Break: end the pass with an error where the limit of the account of co's code is used up, or ask as if that merge
/// were live.
#[test]
fn a_merge_that_was_not_read_is_asked_about_once_its_accounts_limit_is_back() {
    let url = &program();
    let mut case = Case::new();
    case.links(url);
    case.settles(url, PrState::Merged);
    let mut github = Case::telling("bb", url, Some("cc"), true);
    github
        .paused
        .extend(PROGRAM_REPOSITORY.split('/').next().map(str::to_owned));
    case.duty = Case::duty(&case.desk, github, Some("bb"));
    assert_eq!(case.told(), []);
    case.serves("bb", url, Some("cc"), true);
    assert_eq!(case.told().len(), 1);
}
