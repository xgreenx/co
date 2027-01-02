//! The rows that wait no more: who hears of one, what a lead hears, and a pass that is the first, repeated or failed.

use std::{
    collections::BTreeSet,
    fs,
    slice,
    sync::Arc,
};

use co_core::{
    Build,
    Config,
    Finished,
    Instead,
    Moved,
    Orbit,
    Paused,
    PieceNamed,
    PrLinked,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    Refusal,
    Resumed,
    RowMoved,
    RowsDesigned,
    RunOver,
    StaffLimits,
};
use co_fixtures::{
    orders::Orders as _,
    pr,
    settings::configured,
    tasks::{
        pull,
        session,
        step,
    },
};
use co_ledger::decisions::{
    Difference,
    On,
    Place,
    Placed,
    RowText,
    WordGiven,
};
use co_messages::messages::{
    WatcherNotice,
    mailroom::Mailroom,
    record::{
        MessageId,
        Record,
        Sent,
        Wake,
    },
    room::Part,
};
use co_store::{
    Row,
    action::Action,
    log::LogRow as _,
    roster::{
        Assigned,
        Change,
        Except,
        Member,
        Released,
        RestEnd,
        Roster,
        STARTED,
        Why,
    },
    task::{
        Step,
        Task,
        Tasks as _,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
        Tell,
    },
    resolved::{
        Offer,
        Offering,
        Resolved,
        ResolvedTold,
        Vacancy,
    },
};

use crate::{
    duties::{
        Desk,
        Wakes as _,
    },
    lastmerge::designs,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const DEVELOPER: &str = "local_developer";
const PEER: &str = "local_peer";
const MANAGER: &str = "local_manager";
const NOW: &str = "2026-12-18T10:00:00Z";

/// Offers each free row to these members; to nobody where there are none.
struct To(&'static [&'static str]);
/// Every member who can take a free row is at work.
pub(crate) struct AtWork;

impl Offering for To {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        let offer = |one: &Vacancy<'_>| {
            let had = one
                .had
                .map(|had| format!(", {had} had it"))
                .unwrap_or_default();
            let text = format!("{} {} is free{had}", one.task.id, one.row.id());
            match self.0 {
                [] => Offer::Nobody(Some("Each is off.".to_owned())),
                members => {
                    let tell =
                        |member: &&str| Tell::notice(*member, text.clone(), Wake::Now);
                    Offer::Told(members.iter().map(tell).collect())
                }
            }
        };
        Ok(rows.iter().map(offer).collect())
    }

    fn asks_steps(&self) -> bool {
        false
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn startable(&self, members: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        Ok(members.iter().map(|one| one.session.clone()).collect())
    }

    fn refusal(&self, _: &Task, _: &Row, _: &Member) -> Option<Refusal> {
        None
    }

    fn heard(&self, _: &[&Tell]) {}

    fn at_work(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

impl Offering for AtWork {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        Ok(rows.iter().map(|_| Offer::Later).collect())
    }

    fn asks_steps(&self) -> bool {
        false
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn startable(&self, _: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn refusal(&self, _: &Task, _: &Row, _: &Member) -> Option<Refusal> {
        None
    }

    fn heard(&self, _: &[&Tell]) {}

    fn at_work(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

impl Desk {
    /// The desk with the staffed task's developer, peer and team lead on the staff, its plan the rows `lines`, each a
    /// label, an owner, an `after` cell and a state; each has one point.
    fn waits(lines: &[&str]) -> Desk {
        let desk = Desk::planned(&[]);
        desk.hire(PEER, "dry-peer", "developer");
        desk.after(lines);
        desk
    }

    /// Writes the plan's rows anew.
    fn after(&self, lines: &[&str]) {
        let rows = lines.join("\n") + "\n";
        let text = format!(
            "| task | owner | after | state | points |\n|---|---|---|---|---|\n{}",
            rows.replace(" |\n", " | 1 |\n")
        );
        fs::write(self.store.root().join(TASK).join("plan.md"), text).unwrap();
    }

    /// The log says that the developer ended `row`, which left `result`.
    fn finished(&self, row: &str, result: &str) {
        self.log(
            DEVELOPER,
            Finished {
                row: row.to_owned(),
                results: vec![result.to_owned()],
                ..Finished::default()
            },
        );
    }

    /// The task links `url`, which then stands as `state`.
    fn settled(&self, url: &str, state: PrState) {
        let (linked, author) = (pull(url), String::new());
        let link = PrLinked {
            url: linked.into(),
            author,
        };
        self.tasks
            .append(TASK, &session(DEVELOPER), link.into(), None)
            .unwrap();
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        self.tasks
            .append(TASK, &session(MANAGER), settled.into(), None)
            .unwrap();
    }

    fn log(&self, by: &str, finished: Finished) {
        self.tasks
            .append(TASK, &session(by), finished.into(), None)
            .unwrap();
    }

    fn pass(&self, to: &'static [&'static str]) -> Passed {
        self.pass_at(NOW, to)
    }

    fn pass_at(&self, now: &str, to: &'static [&'static str]) -> Passed {
        self.at(now);
        self.duties.turn(&mut self.duty(To(to)))
    }

    fn duty<O: Offering>(&self, offers: O) -> Resolved<O> {
        Resolved {
            store: Arc::clone(self.store.reading()),
            staff: Arc::clone(&self.staff),
            settings: configured(
                asking_word(),
                StaffLimits {
                    designs_first: true,
                    ..StaffLimits::default()
                },
            ),
            room: Arc::clone(&self.room),
            offers,
            co: "bin/co".into(),
            again: None,
        }
    }

    /// Whom a pass told, whether it asks, and what. Each of them reads it at once.
    fn heard(&self) -> Vec<(String, bool, String)> {
        self.heard_at(NOW)
    }

    fn heard_at(&self, now: &str) -> Vec<(String, bool, String)> {
        let Passed::Told(ids) = self.pass_at(now, &[PEER]) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| {
            let at = now.parse::<jiff::Timestamp>().unwrap().into();
            for reader in &sent.to {
                self.room.mark_read(reader, &[sent.id], at).unwrap();
            }
            (sent.to.join(" "), !sent.notice, sent.text)
        })
        .collect()
    }

    /// The end of a turn names the row `id` to `member`.
    fn names_next(&self, member: &str, id: &str) {
        self.tasks.clock().set(NOW.parse().unwrap());
        let named = PieceNamed {
            member: member.to_owned(),
            row: id.to_owned(),
            why: None,
        };
        self.tasks
            .append(TASK, &session(MANAGER), named.into(), None)
            .unwrap();
    }

    /// A pass that calls each member to the row of `names` that it may begin, and tells nobody anything else.
    fn opens(&self, names: &[(&str, &str)]) {
        let called: Vec<_> = names.iter().map(|(to, id)| told(to, &call(id))).collect();
        assert_eq!(self.heard(), called);
    }
}

/// The build's settings, which ask for a word on the owner's orders.
fn asking_word() -> Config {
    let mut config = Config::load(&Build::compiled()).unwrap();
    config.routing.asks_word = true;
    config
}

fn told(to: &str, text: &str) -> (String, bool, String) {
    (to.to_owned(), false, text.to_owned())
}

/// Break: drop the results from the message, or tell the owner while one of the two names is open.
#[test]
fn a_row_that_waited_for_two_is_told_at_the_end_of_the_second_with_what_both_left() {
    let last = "| Last: the page | dry-peer | Mark, Runs | open |";
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Runs | dry-team-lead | | open |",
        last,
    ]);
    desk.opens(&[(DEVELOPER, "Mark"), (LEAD, "Runs")]);
    desk.finished("Mark", "docs/mark.md");
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Runs | dry-team-lead | | open |",
        last,
    ]);
    let end = told(
        LEAD,
        "T-0001 row `Mark` is done, says dry-developer. It leaves:\n- docs/mark.md",
    );
    assert_eq!(desk.heard(), slice::from_ref(&end));
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Runs | dry-team-lead | | done |",
        last,
    ]);
    let text = format!(
        "{}: the page\nWhat it waited for:\n- `Mark` is done: docs/mark.md\n- `Runs` is done.",
        call("Last")
    );
    assert_eq!(desk.heard(), [told(PEER, &text)]);
    assert_eq!(desk.heard(), [], "a later pass");
}

/// Break: call a member to each of its rows at once.
#[test]
fn the_first_pass_gives_the_lead_one_list_and_calls_each_member_to_one_row() {
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | done |",
        "| Gone | dry-developer | | dropped |",
        "| Last | dry-peer | Mark | open |",
        "| Lost | dry-peer | Gone | open |",
        "| Free | dry-peer | | open |",
        "| Held | dry-peer | Free | open |",
    ]);
    let list = "Unfinished rows whose wait is over, or never ends:\n- T-0001 `Last`, open: `Mark` has come\n- T-0001 \
                `Lost`, open: `Gone` (dropped) never comes\n";
    let last = format!("{}\nWhat it waited for:\n- `Mark` is done.", call("Last"));
    assert_eq!(desk.heard(), [told(LEAD, list), told(PEER, &last)]);
    desk.opens(&[(PEER, "Free")]);
    assert_eq!(desk.heard(), []);
}

/// Break: open a row by a name that was given up, or ask the lead again at each pass.
#[test]
fn a_row_that_was_given_up_and_a_name_of_no_row_are_asked_of_the_lead_once() {
    let rows = |mark: &str, name: &str| {
        [
            format!("| Mark | dry-developer | | {mark} |"),
            format!("| Last | dry-peer | {name} | open |"),
            "| Next | dry-peer | Mark | open |".to_owned(),
        ]
    };
    let write =
        |desk: &Desk, rows: [String; 3]| desk.after(&rows.each_ref().map(String::as_str));
    let desk = Desk::waits(&[]);
    write(&desk, rows("open", "Mark"));
    desk.opens(&[(DEVELOPER, "Mark")]);
    write(&desk, rows("dropped", "Mark"));
    let text = "T-0001: `Mark` was given up, and `Last`, `Next` waits for it still. Name what comes in its place, take the \
                name out, or give the row up as well.";
    assert_eq!(desk.heard(), [(LEAD.to_owned(), true, text.to_owned())]);
    assert_eq!(desk.heard(), []);
    write(&desk, rows("dropped", "Mrak"));
    let heard = desk.heard();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(
        heard[0]
            .2
            .starts_with("T-0001: `Mrak` is a row of no plan, and `Last` waits"),
        "{heard:?}"
    );
}

/// Break: say of a draft's page that it is a row of no plan, and the lead looks for a row.
#[test]
fn a_drafts_page_is_asked_of_the_lead_with_what_to_write() {
    let desk = Desk::waits(&["| Core | dry-developer | | open |"]);
    desk.opens(&[(DEVELOPER, "Core")]);
    desk.after(&["| Last | dry-peer | https://github.com/ada/engine/releases/tag/untagged-0a1b2c | open |"]);
    let heard = desk.heard();
    let [(lead, true, text)] = &heard[..] else {
        panic!("one question: {heard:?}");
    };
    assert_eq!(lead, LEAD);
    assert!(text.contains("`release:ada/engine@<tag>`"), "{text}");
    assert_eq!(desk.heard(), []);
}

/// Break: offer a free row while it waits, offer it at each pass, or say nothing where nobody can take it.
#[test]
fn a_free_row_is_offered_once_when_its_wait_ends() {
    let free = "| Last | free (developer) | Mark | open |";
    let (open, done) = (
        ["| Mark | dry-developer | | open |", free],
        ["| Mark | dry-developer | | done |", free],
    );
    let desk = Desk::waits(&open);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.after(&done);
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Last is free")]);
    assert_eq!(desk.heard(), []);
    desk.after(&open);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.after(&done);
    let Passed::Told(ids) = desk.pass(&[]) else {
        panic!("the pass did not run")
    };
    let sent: Vec<_> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    assert_eq!((sent.len(), sent[0].to.join(" ")), (1, LEAD.to_owned()));
    let text = "T-0001 row `Last` is free, and no member can take it: send it to one.\nEach is off.";
    assert_eq!(sent[0].text, text);
}

/// Breaks: offer a row by its text and not by who can take it, and an edit offers it again; leave out one that no pass
/// saw before, one that a member or a hold let go, one free for another role, or two rows that shared a name.
#[test]
fn a_row_is_offered_once_whenever_somebody_can_take_it_who_could_not_before() {
    let desk = Desk::waits(&["| Old | free (developer) | | open |"]);
    assert_eq!(desk.heard(), [], "it was free before the first pass");
    let offers = |line: &str| {
        desk.after(&["| Old | free (developer) | | open |", line]);
        let heard = desk.heard();
        assert_eq!(desk.heard(), [], "a later pass");
        heard
            .into_iter()
            .map(|(_, _, text)| text)
            .collect::<Vec<_>>()
    };
    let free = "T-0001 New is free";
    assert_eq!(offers("| New | free (developer) | | open |"), [free]);
    assert_eq!(
        offers("| New: in blue | free (developer) | | open |"),
        [""; 0]
    );
    assert_eq!(offers("| New | free (reviewer) | | open |"), [free]);
    assert_eq!(
        offers("| New | dry-peer (took; was free (developer)) | | open |"),
        [""; 0]
    );
    let let_go = "T-0001 New is free, dry-peer had it";
    assert_eq!(offers("| New | free (developer) | | open |"), [let_go]);
    assert_eq!(
        offers("| New | free (developer) | | held (until run 128) |"),
        [""; 0]
    );
    assert_eq!(offers("| New | free (developer) | | open |"), [free]);
    let twice = "| New one | free (developer) | | open |\n| New two | free (developer) | | open |";
    assert_eq!(offers(twice), [""; 0]);
    let renamed = twice.replace("New two", "Next two");
    assert_eq!(offers(&renamed), [free, "T-0001 Next is free"]);
}

/// Breaks: offer a row that has no points; ask for each row by itself or at each pass; or forget the row once its lead
/// wrote them.
#[test]
fn free_rows_without_points_are_asked_for_once_and_offered_once_they_have_them() {
    let desk = Desk::waits(&["| Later | free (developer) | | held (until run 128) |"]);
    assert_eq!(desk.heard(), []);
    let [first, second] =
        ["First", "Second"].map(|id| format!("| {id} | free (developer) | | open |"));
    desk.after(&[&format!("{first} |"), &format!("{second} |")]);
    let [(to, _, text)] = &desk.heard()[..] else {
        panic!("one message")
    };
    assert_eq!(to, LEAD);
    assert!(
        text.ends_with("\n- T-0001 `First`\n- T-0001 `Second`"),
        "{text}"
    );
    assert_eq!(desk.heard(), []);
    desk.after(&[&first, &format!("{second} |")]);
    assert_eq!(desk.heard(), [told(PEER, "T-0001 First is free")]);
}

/// Breaks: offer a standing row whose feature a new order asks for before the word on that is whole; tell its lead nothing, or at each
/// pass; keep back the row of another feature; or not offer it once the word is whole.
#[test]
fn a_standing_row_that_a_new_order_rests_is_told_to_its_lead_once() {
    let desk = Desk::waits(&["| Later | free (developer) | | held (until run 128) |"]);
    assert_eq!(desk.heard(), []);
    let plan = "| task | owner | feature | after | state | points |\n|---|---|---|---|---|---|\n\
                | Bell | free (developer) | Bell | | open | 1 |\n\
                | Lamp | free (developer) | Lamp | | open | 1 |\n";
    fs::write(desk.store.root().join(TASK).join("plan.md"), plan).unwrap();
    let log = desk.store.root().join("decisions");
    fs::create_dir_all(&log).unwrap();
    let order = r#"{"v":1,"kind":"added","id":"P-0001","at":"2026-12-17T10:00:00+00:00","said":"2026-12-17","words":"Ring it.","settles":"It rings","task":"T-0001","source":"chat:1","supersedes":"","owes_word":true,"wanted":{"features":["T-0001/Bell"]}}"#;
    fs::write(log.join("events.jsonl"), format!("{order}\n")).unwrap();

    let heard = desk.heard();
    let [lamp, (to, asks, text)] = &heard[..] else {
        panic!("two messages: {heard:?}")
    };
    assert_eq!((to.as_str(), *asks), (LEAD, true));
    assert!(
        text.contains("\n- T-0001 row `Bell` rests: a sentence of P-0001 has no place"),
        "{text}"
    );
    assert_eq!(*lamp, told(PEER, "T-0001 Lamp is free"));
    assert_eq!(desk.heard(), []);

    let word = WordGiven {
        order: "P-0001".parse().unwrap(),
        places: vec![Placed {
            sentence: "Ring it.".to_owned(),
            place: Place::Settled,
            left: vec!["Ring it.".to_owned()],
        }],
        otherwise: Vec::new(),
        again: Vec::new(),
        same: Vec::new(),
        met: Vec::new(),
        dropped: Vec::new(),
        rows: desk
            .store
            .plan(TASK)
            .unwrap()
            .every()
            .iter()
            .filter(|row| row.id() == "Bell")
            .map(|row| RowText::of(&TASK.parse().unwrap(), row))
            .collect(),
        by: "dry-lead".to_owned(),
        at: "2026-12-17T11:00:00+00:00".parse().unwrap(),
    };
    let word = word.line().line().unwrap();
    fs::write(log.join("events.jsonl"), format!("{order}\n{word}\n")).unwrap();
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Bell is free")]);
}

/// Breaks: leave a member at work on a row that rests; say of their row that nobody begins it; or let them wait once it goes on.
#[test]
fn whoever_has_a_row_hears_that_it_rests_and_that_it_goes_on() {
    let desk = Desk::waits(&["| Later | free (developer) | | held (until run 128) |"]);
    assert_eq!(desk.heard(), []);
    let plan = "| task | owner | feature | after | state | points |\n|---|---|---|---|---|---|\n\
                | Bell | dry-developer (took; was free (developer)) | Bell | | open | 1 |\n";
    fs::write(desk.store.root().join(TASK).join("plan.md"), plan).unwrap();
    let log = desk.store.root().join("decisions");
    fs::create_dir_all(&log).unwrap();
    let order = r#"{"v":1,"kind":"added","id":"P-0001","at":"2026-12-17T10:00:00+00:00","said":"2026-12-17","words":"Ring it.","settles":"It rings","task":"T-0001","source":"chat:1","supersedes":"","wanted":{"features":["T-0001/Bell"]}}"#;
    fs::write(log.join("events.jsonl"), format!("{order}\n")).unwrap();
    assert_eq!(desk.heard(), []);

    let id = "P-0001/d1".parse().unwrap();
    let word = |otherwise, dropped, rows| {
        let word = WordGiven {
            order: "P-0001".parse().unwrap(),
            places: Vec::new(),
            otherwise,
            again: Vec::new(),
            dropped,
            same: Vec::new(),
            met: Vec::new(),
            rows,
            by: "dry-lead".to_owned(),
            at: "2026-12-17T11:00:00+00:00".parse().unwrap(),
        };
        word.line().line().unwrap()
    };
    let hums = Difference {
        id,
        on: On::Sentence("Ring it.".to_owned()),
        instead: Instead {
            proposed: "it hums".to_owned(),
            why: "it is late".to_owned(),
        },
        rows: Vec::new(),
        not_built: false,
        finding: None,
        by: None,
    };
    let given = word(vec![hums], Vec::new(), Vec::new());
    fs::write(log.join("events.jsonl"), format!("{order}\n{given}\n")).unwrap();
    let heard = desk.heard();
    let text_to = |to: &str| {
        let text = heard.iter().find(|(whom, ..)| whom == to);
        &text.unwrap_or_else(|| panic!("{to}: {heard:?}")).2
    };
    assert_eq!(heard.len(), 2, "{heard:?}");
    let rests = "T-0001 row `Bell`, which you have in work, rests: ";
    assert!(text_to(DEVELOPER).starts_with(rests), "{heard:?}");
    assert!(
        text_to(LEAD).starts_with("These rows are in work and rest"),
        "{heard:?}"
    );
    assert_eq!(desk.heard(), []);

    let plan = desk.store.plan(TASK).unwrap();
    let bell = RowText::of(&TASK.parse().unwrap(), &plan.every()[0]);
    let dropped = word(Vec::new(), vec![id], vec![bell]);
    let all = format!("{order}\n{given}\n{dropped}\n");
    fs::write(log.join("events.jsonl"), all).unwrap();
    let goes_on = "T-0001 row `Bell` rests no more for the word on the owner's order: go on with it.";
    assert_eq!(desk.heard(), [told(DEVELOPER, goes_on)]);
}

/// Break: follow the plans alone, and a row whose word is whole is offered an hour later.
#[test]
fn a_word_on_an_order_brings_a_pass() {
    let desk = Desk::waits(&["| Last | free (developer) | | open |"]);
    let log = desk.store.root().join("decisions");
    fs::create_dir_all(&log).unwrap();
    let words = || {
        fs::write(log.join("events.jsonl"), "{}\n").unwrap();
        desk.room.moved(Part::Store);
    };
    assert!(desk.duty(AtWork).is_woken_by(words));
}

/// Offers as [`To`] does, where a row without steps is offered to nobody.
struct WithSteps;

impl Offering for WithSteps {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        To(&[PEER]).offers(rows)
    }

    fn asks_steps(&self) -> bool {
        true
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn startable(&self, _: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn refusal(&self, _: &Task, _: &Row, _: &Member) -> Option<Refusal> {
        None
    }

    fn heard(&self, _: &[&Tell]) {}

    fn at_work(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

/// Offers as [`To`] does, where a row that names no feature is offered to nobody.
struct WithFeature;

impl Offering for WithFeature {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        To(&[PEER]).offers(rows)
    }

    fn asks_steps(&self) -> bool {
        false
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn startable(&self, _: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn refusal(&self, _: &Task, _: &Row, _: &Member) -> Option<Refusal> {
        None
    }

    fn heard(&self, _: &[&Tell]) {}

    fn at_work(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

/// Breaks: offer a row that has no steps; ask for each row by itself or at each pass; forget the row once its steps are
/// written; or keep every row back where the steps of its task do not read.
#[test]
fn free_rows_without_steps_are_asked_for_once_and_offered_once_they_have_them() {
    let desk = Desk::waits(&["| Later | free (developer) | | held (until run 128) |"]);
    let heard = || {
        desk.at(NOW);
        let Passed::Told(ids) = desk.duties.turn(&mut desk.duty(WithSteps)) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };
    let steps = |text: &str| {
        fs::write(desk.store.root().join(TASK).join("steps.jsonl"), text).unwrap();
        desk.after(
            &["First", "Second"]
                .map(|id| format!("| {id} | free (developer) | | open |"))
                .each_ref()
                .map(String::as_str),
        );
    };
    assert_eq!(heard(), []);
    steps("");
    let [(to, text)] = &heard()[..] else {
        panic!("one message")
    };
    assert_eq!(to, LEAD);
    let asked = "\n- `co plan steps T-0001/First --body-file -`\n- `co plan steps T-0001/Second --body-file -`";
    assert!(text.ends_with(asked), "{text}");
    assert_eq!(heard(), []);
    let first = "{\"at\":\"2026-07-01T10:00:00+00:00\",\"session\":\"local_lead\",\"row\":\"First\",\"kind\":\"written\",\
                 \"steps\":[\"see it\"]}\n";
    steps(first);
    assert_eq!(
        heard(),
        [(PEER.to_owned(), "T-0001 First is free".to_owned())]
    );
    steps(&format!("{first}no line of steps\n"));
    assert_eq!(
        heard(),
        [(PEER.to_owned(), "T-0001 Second is free".to_owned())]
    );
}

/// Breaks: offer a row that names no feature; ask for each by itself or at each pass; or forget the row once it says that it
/// serves none.
#[test]
fn free_rows_without_a_feature_are_asked_for_once_and_offered_once_they_name_one() {
    let desk = Desk::waits(&["| Later | free (developer) | | held (until run 128) |"]);
    let heard = || {
        desk.at(NOW);
        let Passed::Told(ids) = desk.duties.turn(&mut desk.duty(WithFeature)) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };
    let rows = |first: &str| {
        let head = "| task | owner | feature | state | points |\n|---|---|---|---|---|\n";
        let text = format!(
            "{head}| First | free (developer) | {first} | open | 1 |\n| Second | free (developer) | – | open | 1 |\n"
        );
        fs::write(desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    };
    assert_eq!(heard(), []);
    rows("");
    let [(to, text)] = &heard()[..] else {
        panic!("one message")
    };
    assert_eq!(to, LEAD);
    let named = "\n- T-0001 `First`\n- T-0001 `Second`";
    assert!(text.ends_with(named), "{text}");
    assert_eq!(heard(), []);
    rows("none");
    assert_eq!(
        heard(),
        [(PEER.to_owned(), "T-0001 First is free".to_owned())]
    );
}

/// Break: offer the rows as the plan has them.
#[test]
fn the_rows_that_come_free_at_once_are_offered_by_their_orbit() {
    let desk = Desk::waits(&["| Old | free (developer) | | open |"]);
    assert_eq!(desk.heard(), []);
    let moved = RowMoved {
        row: "Second".to_owned(),
        to: Some(Orbit::Now),
        word: None,
    };
    desk.tasks
        .append(TASK, &session(MANAGER), moved.into(), None)
        .unwrap();
    let placed = Moved {
        to: Orbit::Now,
        word: None,
    };
    desk.tasks
        .append(TASK, &session(MANAGER), placed.into(), None)
        .unwrap();
    desk.after(&[
        "| First | free (developer) | | open |",
        "| Second | free (developer) | | open |",
    ]);
    let texts: Vec<String> = desk.heard().into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(texts, ["T-0001 Second is free", "T-0001 First is free"]);
}

/// Breaks: offer the rows as the plan has them, or the tasks by their numbers; or read the place a task or a row was given
/// before.
#[test]
fn the_rows_that_come_free_at_once_are_offered_by_the_board_and_the_order_in_the_task() {
    let desk = Desk::waits(&["| Old | free (developer) | | open |"]);
    let second = desk.tasks.staffed().id;
    let till = |state: &str| {
        let head = "| task | owner | after | state | points |\n|---|---|---|---|---|\n";
        let plan = format!("{head}| Till | free (developer) | | {state} | 1 |\n");
        fs::write(desk.store.root().join(&second).join("plan.md"), plan).unwrap();
    };
    till("held (until run 128)");
    assert_eq!(desk.heard(), []);
    let placed = Moved {
        to: Orbit::Now,
        word: None,
    };
    desk.tasks
        .append(TASK, &session(MANAGER), placed.into(), None)
        .unwrap();
    let moved = RowMoved {
        row: "First".to_owned(),
        to: Some(Orbit::Now),
        word: None,
    };
    desk.tasks
        .append(TASK, &session(MANAGER), moved.into(), None)
        .unwrap();
    desk.store.order_tasks(&[&second, TASK]);
    desk.store.order_rows(TASK, &["Second", "First"]);
    desk.after(&[
        "| First | free (developer) | | open |",
        "| Second | free (developer) | | open |",
    ]);
    till("open");
    let texts: Vec<String> = desk.heard().into_iter().map(|(_, _, text)| text).collect();
    let order = [
        format!("{second} Till is free"),
        format!("{TASK} Second is free"),
        format!("{TASK} First is free"),
    ];
    assert_eq!(texts, order);
}

/// Breaks: tell it at each pass; tell it of a task that has an open row; or never again once it was told; or take a row for
/// open that is dropped with a note behind it.
#[test]
fn a_task_without_an_open_row_is_told_to_its_lead_once() {
    let desk = Desk::waits(&["| Old | dry-developer | | open |"]);
    let told = || {
        let told = desk.heard().into_iter();
        let told = told.filter(|(_, _, text)| {
            text.starts_with("These open tasks have no open subtask")
        });
        told.map(|(to, _, text)| {
            assert!(text.ends_with("\n- T-0001 Gate dry run"), "{text}");
            to
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(told(), [""; 0]);
    for (name, ended) in [("Old", "done"), ("New", "dropped (it moved)")] {
        desk.after(&[&format!("| {name} | dry-developer | | open |")]);
        assert_eq!(told(), [""; 0], "{name} is open");
        desk.after(&[&format!("| {name} | dry-developer | | {ended} |")]);
        assert_eq!(told(), [LEAD], "{name} is {ended}");
        assert_eq!(told(), [""; 0], "a later pass");
    }
}

/// Break: tell nobody, and a member whose own row was let go by the one who took it never hears that it is theirs.
#[test]
fn a_row_meant_for_a_member_is_told_to_them_when_another_lets_it_go() {
    let desk = Desk::waits(&[
        "| Till: the drawer | dry-developer (took; was dry-peer) | | open |",
    ]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Till: the drawer | dry-peer | | open |"]);
    let text = format!("{}: the drawer", call("Till"));
    assert_eq!(desk.heard(), [told(PEER, &text)]);
    assert_eq!(desk.heard(), []);
}

/// A record that names the waiting rows alone was written by a program whose commands offered every other free row.
/// The rows it kept back for a member at rest are not offered again.
/// Break: read it as none, or as one that knows no free row, and a restart offers each free row again.
#[test]
fn a_record_of_the_waiting_rows_alone_offers_none_but_those() {
    let desk = Desk::waits(&[
        "| Old | free (developer) | | open |",
        "| Last | free (developer) | | open |",
    ]);
    let record = r#"{"waiting": {"T-0001": ["Last"]}, "owed": {"T-0001": ["Old"]}, "had": {"T-0001": {"Old": "dry-peer"}}}"#;
    let mut told: ResolvedTold = serde_json::from_str(record).unwrap();
    let mut duty = desk.duty(To(&[PEER]));
    let now = NOW.parse().unwrap();
    let offer = Tell::notice(PEER, "T-0001 Last is free", Wake::Now);
    assert_eq!(duty.pass(&mut told, now).unwrap(), [offer]);
    assert_eq!(duty.pass(&mut told, now).unwrap(), []);
}

/// Breaks: tell the lead that no member can take the row; forget one of which the end of no turn told; or offer it again once
/// somebody heard.
#[test]
fn a_row_that_comes_free_while_its_takers_work_is_offered_once_one_rests() {
    let free = "| Last | free (developer) | Mark | open |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", free]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.after(&["| Mark | dry-developer | | done |", free]);
    for pass in ["first", "later"] {
        let mut duty = desk.duty(AtWork);
        let told = desk.duties.turn(&mut duty);
        assert_eq!(told, Passed::Told(Vec::new()), "the {pass} pass");
        assert!(duty.again.is_some(), "no event tells of a turn's end");
    }
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Last is free")]);
    assert_eq!(desk.heard(), []);
}

/// Breaks: tell whoever takes such a row that it waits for nothing now; or forget who had it.
#[test]
fn a_row_that_nobody_heard_of_changes_from_how_it_stands() {
    let last = |owner: &str| format!("| Last | {owner} | Mark | open |");
    let desk = Desk::waits(&[
        "| Mark | dry-team-lead | | open |",
        &last("free (developer)"),
    ]);
    desk.opens(&[(LEAD, "Mark")]);
    let asleep = || {
        let told = desk.duties.turn(&mut desk.duty(AtWork));
        assert_eq!(told, Passed::Told(Vec::new()));
    };
    let plan = |owner: &str| {
        desk.after(&["| Mark | dry-team-lead | | done |", &last(owner)]);
    };
    plan("free (developer)");
    asleep();
    plan("dry-peer (took; was free (developer))");
    assert_eq!(desk.heard(), [], "its taker knows of it");
    plan("free (developer)");
    asleep();
    asleep();
    assert_eq!(
        desk.heard(),
        [told(PEER, "T-0001 Last is free, dry-peer had it")]
    );
}

/// Break: offer it to a member again that heard of it as its turn ended.
#[test]
fn a_free_row_that_the_end_of_a_turn_named_is_offered_to_nobody() {
    let desk = Desk::waits(&["| Last | free (developer) | | held (until run 128) |"]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Last | free (developer) | | open |"]);
    assert_eq!(
        desk.duties.turn(&mut desk.duty(AtWork)),
        Passed::Told(Vec::new())
    );
    desk.names_next(PEER, "Last");
    assert_eq!(desk.heard(), []);
    assert_eq!(desk.heard(), [], "a later pass");
}

/// Breaks: keep the review of a request from outside from its takers, or from the managers what holds it, until a stop
/// ends that lets it go on; or tell of the review of one of ours meanwhile.
#[test]
fn a_stop_that_excepts_a_row_keeps_no_review_of_a_request_from_outside() {
    let (ours, theirs) = (pr!(41), pr!(42));
    let plan = |mark: &str, state: &str| {
        let review = |name: &str, url: &str, after: &str, state: &str| {
            format!(
                "| {name}: {url} | free (developer) | review {url} | {after} | {state} | 1 |\n"
            )
        };
        format!(
            "| task | owner | files | after | state | points |\n|---|---|---|---|---|---|\n\
             | Mark | dry-developer | a.rs | | {mark} | 1 |\n{}{}{}{}",
            review("Ours", ours, "Mark", "open"),
            review("Theirs", theirs, "Mark", "open"),
            review("Wet", ours, "", state),
            review("Damp", theirs, "", state),
        )
    };
    let desk = Desk::waits(&[]);
    let writes = |text: String| {
        fs::write(desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    };
    writes(plan("open", "open"));
    let outside = PrOutside {
        url: pull(theirs),
        author: "grace".to_owned(),
    };
    desk.tasks
        .append(TASK, &session(MANAGER), outside.into(), None)
        .unwrap();
    desk.heard();
    let held = Change::Held {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        entry: "stop".to_owned(),
        words: "stop".to_owned(),
        except: Except::from([format!("{TASK}/Door")]),
    };
    desk.roster(held, "held");
    writes(plan("done", "held (the paint dries)"));
    let heard = desk.heard();
    let hears = |what: &str| {
        heard
            .iter()
            .filter(|(_, _, text)| text.contains(what))
            .count()
    };
    assert_eq!(hears("T-0001 Theirs is free"), 1, "{heard:?}");
    assert_eq!(hears("`Damp` is held (the paint dries)"), 1, "{heard:?}");
    assert_eq!(hears("Ours") + hears("Wet"), 0, "{heard:?}");
}

impl Desk {
    /// The request at `url` is the open design of the row `id`.
    fn design_opens(&self, url: &str, id: &str) {
        self.settled(url, PrState::Open);
        let of = PrRow {
            url: pull(url).into(),
            row: id.to_owned(),
            beside: Vec::new(),
        };
        for body in [of.into(), designs(url).into()] {
            self.tasks.append(TASK, &session(LEAD), body, None).unwrap();
        }
    }

    /// The merged design at `url` leaves the row `id` one piece.
    fn left_whole(&self, url: &str, id: &str) {
        let whole = RowsDesigned {
            rows: Vec::new(),
            of: id.to_owned(),
            url: pull(url),
            commit: "d".repeat(40).parse().unwrap(),
        };
        self.tasks
            .append(TASK, &session(MANAGER), whole.into(), None)
            .unwrap();
    }
}

/// Breaks: offer a large row, or call the one whom it names, while its design is open or may still be split; or take it for
/// one that stood open all the time, and nobody hears of it once its design left it one piece.
#[test]
fn a_large_row_reaches_its_takers_once_its_design_left_it_one_piece() {
    for (owner, hears) in [
        ("free (developer)", "T-0001 Last is free".to_owned()),
        ("dry-peer", format!("{}: the page", call("Last"))),
    ] {
        let desk = Desk::waits(&[]);
        desk.heard();
        desk.design_opens(pr!(31), "Last");
        desk.after(&[&format!("| Last: the page | {owner} | | open | 13 |")]);
        assert_eq!(desk.heard(), [], "{owner}: its design is open");
        desk.settled(pr!(31), PrState::Merged);
        assert_eq!(desk.heard(), [], "{owner}: it may list rows");
        desk.left_whole(pr!(31), "Last");
        assert_eq!(desk.heard(), [told(PEER, &hears)]);
        assert_eq!(desk.heard(), [], "{owner}: a later pass");
    }
}

/// Breaks: say nothing of a large row that has no design, or not how to open one; tell its lead while the command that wrote the
/// row still opens it; or tell it again.
#[test]
fn a_large_row_without_a_design_is_told_to_its_lead_once_after_a_while() {
    let desk = Desk::waits(&[]);
    desk.heard();
    desk.after(&["| Last | free (developer) | | open | 13 |"]);
    let heard = |now: &str| {
        let Passed::Told(ids) = desk.pass_at(now, &[]) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };
    assert_eq!(heard(NOW), [], "its design may be on its way");
    assert_eq!(heard("2026-12-18T10:02:59Z"), []);
    let text = "Nobody can take a free row yet: row Last of T-0001 has 13 points, so it is designed before anybody builds it: \
                `co pr design T-0001/Last` opens its design.";
    assert_eq!(
        heard("2026-12-18T10:03:00Z"),
        [(LEAD.to_owned(), text.to_owned())]
    );
    assert_eq!(heard("2026-12-18T10:04:00Z"), []);
}

/// Break: tell the lead of a row whose design was linked a moment after the row was written.
#[test]
fn a_large_row_whose_design_comes_after_it_is_told_to_nobody() {
    let desk = Desk::waits(&[]);
    desk.heard();
    desk.after(&["| Last | free (developer) | | open | 13 |"]);
    assert_eq!(desk.heard(), []);
    desk.design_opens(pr!(31), "Last");
    assert_eq!(desk.heard_at("2026-12-18T10:05:00Z"), []);
}

/// Break: keep how a row stood before its design through the owner's stop, and nobody hears of it once the stop ends.
#[test]
fn a_row_whose_design_merged_under_a_stop_is_offered_once_that_ends() {
    let desk = Desk::waits(&["| Last | free (developer) | | open | 13 |"]);
    desk.heard();
    let at = NOW.parse::<jiff::Timestamp>().unwrap().into();
    let held = Change::Held {
        at,
        entry: "stop".to_owned(),
        words: "stop".to_owned(),
        except: Except::from([format!("{TASK}/Door")]),
    };
    desk.roster(held, "held");
    desk.design_opens(pr!(31), "Last");
    assert_eq!(desk.heard(), []);
    desk.settled(pr!(31), PrState::Merged);
    desk.left_whole(pr!(31), "Last");
    assert_eq!(desk.heard(), [], "the owner's stop");
    let lifted = Change::Lifted {
        at,
        entry: "go on".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    };
    desk.roster(lifted, "lifted");
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Last is free")]);
}

/// Break: follow the merge of a design alone, which comes before it is known whether it lists rows, and the row is offered an
/// hour later.
#[test]
fn a_design_that_left_its_row_one_piece_brings_a_pass() {
    let desk = Desk::waits(&["| Last | free (developer) | | open | 13 |"]);
    desk.design_opens(pr!(31), "Last");
    desk.settled(pr!(31), PrState::Merged);
    let whole = || {
        desk.left_whole(pr!(31), "Last");
        desk.room.moved(Part::Store);
    };
    assert!(desk.duty(AtWork).is_woken_by(whole));
}

/// Break: follow no change of the store, and a row that comes free is offered an hour later.
#[test]
fn a_changed_plan_brings_a_pass() {
    let desk = Desk::waits(&[]);
    let mut news = desk.duty(AtWork).news().unwrap().unwrap();
    news.wait().unwrap();
    desk.after(&["| Last | free (developer) | | open |"]);
    desk.room.moved(Part::Store);
    news.wait().unwrap();
}

/// Break: tell the owner of a row that a person holds, or of an edit that took the name out as of an end.
#[test]
fn a_held_row_is_the_lead_s_and_an_edit_says_that_the_plan_names_nothing_more() {
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Held | dry-peer | Mark | held (until run 128) |",
        "| Last | dry-peer | Mark | open |",
    ]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.after(&[
        "| Mark | dry-developer | | open |",
        "| Held | dry-peer | Mark | held (until run 128) |",
        "| Last | dry-peer | | open |",
    ]);
    desk.opens(&[(PEER, "Last")]);
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Held | dry-peer | Mark | held (until run 128) |",
    ]);
    let text = "What T-0001 row `Held` names has come, and its state still holds it: `held (until run 128)`. Open it, or leave \
                it held.\n- `Mark` is done.\n";
    assert_eq!(desk.heard(), [told(LEAD, text)]);
}

/// Break: tell of a row of a paused task, or forget it once the owner lets the task go on.
#[test]
fn a_row_of_a_paused_task_is_told_when_the_task_goes_on() {
    let (last, free) = (
        "| Last | dry-peer | Mark | open |",
        "| Free | free (developer) | | open |",
    );
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    let word: co_core::WordId = "W-0001".parse().unwrap();
    let manager = session("local_manager");
    desk.tasks
        .append(TASK, &manager, Paused { word }.into(), None)
        .unwrap();
    desk.after(&["| Mark | dry-developer | | done |", last, free]);
    assert_eq!(desk.heard(), []);
    desk.tasks
        .append(TASK, &manager, Resumed { word }.into(), None)
        .unwrap();
    let heard = desk.heard();
    let [(taker, _, offer), (owner, _, on)] = &heard[..] else {
        panic!("the owner's row and the free one: {heard:?}");
    };
    assert_eq!((owner.as_str(), taker.as_str()), (PEER, PEER));
    assert!(on.starts_with(&call("Last")), "{on}");
    assert_eq!(offer, "T-0001 Free is free");
}

/// Break: call nobody to the rows of a task that goes on, or to one that its state holds.
#[test]
fn the_rows_of_a_task_that_goes_on_call_whom_they_name() {
    let rows = [
        "| Theirs | dry-other | | open |",
        "| Parked | dry-other | | held (until run 128) |",
        "| Ours | dry-developer | | open |",
    ];
    let desk = Desk::waits(&rows);
    desk.hire("local_other", "dry-other", "developer");
    let word: co_core::WordId = "W-0001".parse().unwrap();
    let manager = session("local_manager");
    desk.tasks
        .append(TASK, &manager, Paused { word }.into(), None)
        .unwrap();
    assert_eq!(desk.heard(), []);
    desk.tasks
        .append(TASK, &manager, Resumed { word }.into(), None)
        .unwrap();
    desk.opens(&[("local_other", "Theirs"), (DEVELOPER, "Ours")]);
    assert_eq!(desk.heard(), []);
}

/// A row that ended, was opened again and ended again is a new end each time.
/// Break: count an end by the row's name alone.
#[test]
fn a_row_that_ends_a_second_time_opens_its_followers_again() {
    let last = "| Last | dry-peer | Mark | open |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    for result in ["docs/one.md", "docs/two.md"] {
        desk.finished("Mark", result);
        desk.after(&["| Mark | dry-developer | | done |", last]);
        let heard = desk.heard();
        assert_eq!(heard.len(), 2, "{heard:?}");
        assert!(
            heard[1].2.ends_with(&format!("`Mark` is done: {result}")),
            "{heard:?}"
        );
        desk.after(&["| Mark | dry-developer | | open |", last]);
        desk.opens(&[(DEVELOPER, "Mark")]);
    }
}

/// Break: leave out a row that its state held, and nobody wakes its owner.
#[test]
fn the_owner_of_a_held_row_hears_once_it_is_opened() {
    let desk = Desk::waits(&["| Mark | dry-developer | | held (until run 128) |"]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Mark | dry-developer | | open |"]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    assert_eq!(desk.heard(), [], "a later pass");
}

/// Break: look for a name in the plans alone, and a row whose line left its plan holds its followers for good.
#[test]
fn a_row_that_ended_and_left_its_plan_opens_what_waited_for_it() {
    let last = "| Last | dry-peer | Mark | open |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.finished("Mark", "docs/mark.md");
    desk.after(&[last]);
    let text = format!(
        "{}\nWhat it waited for:\n- `Mark` is done: docs/mark.md",
        call("Last")
    );
    assert!(desk.heard().contains(&told(PEER, &text)));
}

/// With no lead and no manager on the staff the end of `Mark` goes to nobody, so that pass fails.
/// Break: move the record on before the messages are out, and the lead never hears of `Mark`.
#[test]
fn a_pass_that_fails_tells_its_news_at_the_next_with_what_came_in_between() {
    let (one, two) = (
        "| One | dry-peer | Mark | open |",
        "| Two | dry-peer | Runs | open |",
    );
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Runs | dry-developer | | open |",
        one,
        two,
    ]);
    desk.opens(&[(DEVELOPER, "Mark")]);
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
    desk.finished("Mark", "docs/mark.md");
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Runs | dry-developer | | open |",
        one,
        two,
    ]);
    assert_eq!(desk.pass(&[]), Passed::Failed);
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Runs | dry-developer | | done |",
        one,
        two,
    ]);
    desk.hire("local_next", "next-manager", "manager");
    let heard = desk.heard();
    let hears = |to: &str, part: &str| {
        heard
            .iter()
            .any(|(one, _, text)| one == to && text.contains(part))
    };
    assert!(hears("local_next", "row `Mark` is done"), "{heard:?}");
    assert!(hears(PEER, "- `Mark` is done: docs/mark.md"), "{heard:?}");
    assert_eq!(heard.len(), 2, "each is told once: {heard:?}");
    let two = format!("{}\nWhat it waited for:\n- `Runs` is done.", call("Two"));
    assert_eq!(desk.heard(), [told(PEER, &two)]);
    assert_eq!(desk.heard(), []);
}

/// Break: tell the lead of a row that was given up as of one that is done.
#[test]
fn a_row_that_somebody_gave_up_reaches_the_lead_with_the_reason() {
    let other = "| Last | dry-peer | | open |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", other]);
    desk.opens(&[(DEVELOPER, "Mark"), (PEER, "Last")]);
    desk.log(
        DEVELOPER,
        Finished {
            row: "Mark".to_owned(),
            dropped: Some("no use".to_owned()),
            ..Finished::default()
        },
    );
    desk.after(&["| Mark | dry-developer | | dropped |", other]);
    let text = "T-0001 row `Mark` was given up by dry-developer: no use";
    assert_eq!(desk.heard(), [told(LEAD, text)]);
}

/// Breaks: tell the lead of the split row alone; or leave out which rows came in its place.
#[test]
fn a_row_that_waits_for_a_split_row_of_another_task_reaches_its_lead() {
    let desk = Desk::waits(&["| Last | dry-peer | T-0002 Menu | open |"]);
    let other = desk.tasks.create("Another", &session(MANAGER)).id;
    let plan = |state: &str| {
        let text = format!(
            "| task | owner | after | state |\n|---|---|---|---|\n| Menu | free (developer) | | {state} |\n"
        );
        fs::write(desk.store.root().join(&other).join("plan.md"), text).unwrap();
    };
    plan("open");
    assert_eq!(desk.heard(), []);
    let split = "its design made it these rows: List, Page";
    let ended = Finished {
        row: "Menu".to_owned(),
        dropped: Some(split.to_owned()),
        ..Finished::default()
    };
    desk.tasks
        .append(&other, &session(MANAGER), ended.into(), None)
        .unwrap();
    plan("dropped");
    let heard = desk.heard();
    let text = format!(
        "T-0001: `T-0002 Menu` was given up ({split}), and `Last` waits for it still"
    );
    let named = heard
        .iter()
        .filter(|(to, _, said)| to == LEAD && said.starts_with(&text));
    assert_eq!(named.count(), 1, "{heard:?}");
}

/// Break: let a row left open in a closed task count as one that may still end, and its followers wait for good unheard.
#[test]
fn a_row_left_open_in_a_closed_task_is_asked_of_the_lead_once() {
    let last = "| Last | dry-peer | T-0002 Mark | open |";
    let desk = Desk::waits(&[last]);
    let other = desk.tasks.create("Another", &session(MANAGER)).id;
    assert_eq!(other, "T-0002");
    let plan = "| task | owner | after | state |\n|---|---|---|---|\n| Mark | dry-developer | | open |\n";
    fs::write(desk.store.root().join(&other).join("plan.md"), plan).unwrap();
    let text = "T-0002 row `Mark` waits for nothing and is yours to begin: run `bin/co take T-0002 Mark`.\nMark";
    assert_eq!(desk.heard(), [told(DEVELOPER, text)]);
    let closed = step(Step::Done, "finished: the last pull request merged");
    desk.tasks
        .append(&other, &session(MANAGER), closed, None)
        .unwrap();
    let text = "T-0001: `T-0002 Mark` stands open in a closed task, and `Last` waits for it still. Name what comes in \
                its place, take the name out, or give the row up as well.";
    assert_eq!(desk.heard(), [(LEAD.to_owned(), true, text.to_owned())]);
    assert_eq!(desk.heard(), []);
}

/// Break: tell of a request once it is closed, whether it was merged or not; or pass over one that no task links.
#[test]
fn a_row_waits_for_a_request_until_it_is_merged() {
    let (one, two, three) = (pr!(31), pr!(32), pr!(33));
    let desk = Desk::waits(&[&format!("| Last | dry-peer | {one} | open |")]);
    desk.settled(one, PrState::Open);
    assert_eq!(desk.heard(), []);
    desk.settled(one, PrState::Merged);
    let text = format!(
        "{}\nWhat it waited for:\n- `{one}` is merged.",
        call("Last")
    );
    assert_eq!(desk.heard(), [told(PEER, &text)]);
    desk.settled(two, PrState::Closed);
    desk.after(&[&format!("| Last | dry-peer | {two}, {three} | open |")]);
    let heard: Vec<String> = desk.heard().into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with(&format!(
        "T-0001: `{two}` was closed without a merge, and `Last` waits"
    )));
    assert!(heard[1].starts_with(&format!(
        "T-0001: `{three}` is linked in no task, so nobody hears"
    )));
}

/// Breaks: tell of the hold while one of the names goes on, or of a request that no task links; ask at each pass; or keep
/// quiet of a request closed without a merge.
#[test]
fn a_hold_for_what_has_ended_is_asked_of_the_lead_once() {
    let (one, two, three) = (pr!(31), pr!(32), pr!(33));
    let held = format!("held ({one} merges first, then run 128)");
    let desk = Desk::waits(&[
        &format!("| Till | dry-peer | | {held} |"),
        &format!("| Sign | dry-peer | | held (somebody reads {three}) |"),
        &format!("| Door | dry-peer | | held (until {two} is in) |"),
    ]);
    desk.settled(one, PrState::Merged);
    desk.settled(two, PrState::Open);
    assert_eq!(desk.heard(), []);
    desk.settled(two, PrState::Closed);
    let ask = |row: &str, state: &str, ended: &str| {
        let text = format!(
            "T-0001 row `{row}` is held for what has ended: {state}\n{ended}\nWrite `open` as its state, or what holds it now."
        );
        (LEAD.to_owned(), true, text)
    };
    let closed = ask(
        "Door",
        &format!("held (until {two} is in)"),
        &format!("- `{two}` was closed without a merge."),
    );
    assert_eq!(desk.heard(), [closed]);
    let over = RunOver { run: 128 };
    desk.tasks
        .append(TASK, &session(MANAGER), over.into(), None)
        .unwrap();
    let ended = format!("- `{one}` is merged.\n- `run 128` is over.");
    assert_eq!(desk.heard(), [ask("Till", &held, &ended)]);
    assert_eq!(desk.heard(), []);
}

/// Breaks: judge only what rows wait for, and an ask parked until a row stays out for good; return what is open still.
#[test]
fn an_ask_parked_until_a_row_comes_back_as_the_row_ends_or_is_in_no_plan() {
    let desk = Desk::waits(&["| Menu | dry-developer | | open |"]);
    let asks = [("M-200101", "T-0001 Menu"), ("M-200102", "T-0001 Nowhere")]
        .map(|(id, need)| desk.parks(id, need));
    assert_eq!(desk.queue(), []);
    desk.pass(&[]);
    assert_eq!(desk.queue(), [asks[1]], "no plan has it");
    desk.finished("Menu", "menu.md");
    desk.after(&["| Menu | dry-developer | | done |"]);
    desk.pass(&[]);
    assert_eq!(desk.queue(), asks);
}

/// Breaks: ask nobody of a hold that names nothing; ask at each pass; ask of one that names a run; or ask while the
/// owner holds the row.
#[test]
fn rows_held_for_nothing_that_ends_are_asked_of_the_managers_once() {
    let desk = Desk::waits(&[
        "| Lamp | dry-peer | | held (the paint dries) |",
        "| Till | dry-peer | | held (until 2026-12-19) |",
        "| Oven | dry-peer | | held (until run 128) |",
    ]);
    let text = "These rows are held for nothing whose end `co` can see, so nobody hears when one may go on. Name the row, \
                request, release, run or question that each waits for, or write `open` as its state.\n\
                - T-0001 `Lamp` is held (the paint dries)\n- T-0001 `Till` is held (until 2026-12-19)";
    assert_eq!(desk.heard(), [(MANAGER.to_owned(), true, text.to_owned())]);
    assert_eq!(desk.heard(), []);
}

/// Breaks: tell nobody of a new row that waits for nothing, or of one that names another member now; tell a member anew of a row
/// that named it before; or tell the one that a row waits for.
#[test]
fn a_new_row_that_can_start_is_told_to_the_member_it_names() {
    let core = "| Core | dry-developer | | open |";
    let desk = Desk::waits(&[core]);
    desk.opens(&[(DEVELOPER, "Core")]);
    let hears = |rows: &[&str]| -> Vec<String> {
        desk.after(&[&[core], rows].concat());
        desk.heard().into_iter().map(|(to, ..)| to).collect()
    };
    let later = "| Page | dry-peer | Core | open |";
    assert_eq!(hears(&["| Menu | dry-peer | | open |", later]), [PEER]);
    assert_eq!(
        hears(&["| Menu | only dry-peer | | open |", later]),
        [""; 0]
    );
    let moved = hears(&["| Menu | dry-developer | | open |", later]);
    assert_eq!(moved, [DEVELOPER]);
}

/// Breaks: call one of two members whom a row names; or keep quiet of such a row as it opens, is let go or is in a task that goes on.
#[test]
fn a_row_that_names_two_members_is_told_to_both_where_it_waits() {
    let both = "only dry-peer, dry-other";
    let desk = Desk::waits(&[
        "| Mark | dry-peer (took; was only dry-peer) | | open |",
        &format!("| Last | {both} | Mark | open |"),
    ]);
    desk.hire("local_other", "dry-other", "developer");
    assert_eq!(desk.heard(), []);
    let hear = |text: &str| {
        let texts: BTreeSet<String> = desk
            .heard()
            .into_iter()
            .map(|(_, _, said)| said.lines().next().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(texts, [text.to_owned()].into());
        assert_eq!(desk.heard(), [], "a later pass");
    };
    let last = |owner: &str| {
        let done = "| Mark | dry-peer (took; was only dry-peer) | | done |";
        desk.after(&[done, &format!("| Last | {owner} | Mark | open |")]);
    };
    last(both);
    hear("T-0001 row `Last` waits for nothing now: go on with it.");
    last(&format!("dry-peer (took; was {both})"));
    assert_eq!(desk.heard(), []);
    last(both);
    hear("T-0001 row `Last` was let go by dry-peer: it is yours to begin.");
    desk.after(&[
        "| Mark | dry-peer (took; was only dry-peer) | | done |",
        &format!("| Last | {both} | Mark | open |"),
        &format!("| Next | {both} | | open |"),
    ]);
    hear("T-0001 row `Next` names you and waits for nothing: it is yours to begin.");
}

/// The member in another vendor's program, and its session.
const NEON: (&str, &str) = ("neon-1", "local_neon");

/// Offers no row to anybody.
struct Launched {
    /// Whether a message starts the members now.
    startable: bool,
    asks_feature: bool,
    /// Whether [`NEON`] has a row in work.
    at_work: bool,
    /// Why the take refuses it each row.
    refuses: Option<&'static str>,
}

impl Launched {
    const UP: Launched = Launched {
        startable: true,
        asks_feature: false,
        at_work: false,
        refuses: None,
    };
}

impl Offering for Launched {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        AtWork.offers(rows)
    }

    fn asks_steps(&self) -> bool {
        false
    }

    fn asks_feature(&self) -> Result<bool, Refusal> {
        Ok(self.asks_feature)
    }

    fn startable(&self, members: &[&Member]) -> Result<BTreeSet<String>, Refusal> {
        match self.startable {
            true => To(&[]).startable(members),
            false => Ok(BTreeSet::new()),
        }
    }

    fn refusal(&self, _: &Task, _: &Row, _: &Member) -> Option<Refusal> {
        self.refuses.map(Refusal::new)
    }

    fn heard(&self, _: &[&Tell]) {}

    fn at_work(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        let at_work = self.at_work.then(|| NEON.1.to_owned());
        Ok(at_work.into_iter().collect())
    }
}

impl Desk {
    /// The desk with [`NEON`] on the staff beside the others, and its plan the rows `lines`.
    fn launches(lines: &[&str]) -> Desk {
        let desk = Desk::waits(lines);
        let (name, session) = NEON;
        let hired = Change::Hired {
            at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
            session: session.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "antigravity".to_owned(),
        };
        desk.roster(hired, "staff hire");
        desk.works(&[], &[]);
        desk
    }

    /// The peer's ask `text` to whoever works on the row `id`.
    fn sends_to(&self, id: &str, text: &str) -> MessageId {
        let on = format!("developer/work/{TASK}/{id}");
        let ask = WatcherNotice {
            address: on.clone(),
            to: vec![on],
            text: text.to_owned(),
            at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
            wake: Wake::Now,
        };
        let id = self.room.read(Mailroom::next_id);
        let sent = Sent {
            sender: PEER.to_owned(),
            name: "dry-peer".to_owned(),
            notice: false,
            asks_back: true,
            ..ask.sent(id)
        };
        self.room.add(vec![Record::Sent(sent)]).unwrap();
        id
    }

    /// What [`NEON`] hears in a pass, which it reads at once, and whether the duty looks again within minutes.
    fn calls(&self, offers: Launched) -> (Vec<String>, bool) {
        self.at(NOW);
        let mut duty = self.duty(offers);
        let Passed::Told(ids) = self.duties.turn(&mut duty) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        let own: Vec<_> = sent
            .filter(|sent| sent.to.iter().any(|to| to == NEON.1))
            .collect();
        let read: Vec<_> = own.iter().map(|sent| sent.id).collect();
        let now: jiff::Timestamp = NOW.parse().unwrap();
        self.room.mark_read(NEON.1, &read, now.into()).unwrap();
        (
            own.into_iter().map(|sent| sent.text).collect(),
            duty.again.is_some(),
        )
    }
}

/// The call of the row `id`, whose label is its name.
fn call(id: &str) -> String {
    format!(
        "T-0001 row `{id}` waits for nothing and is yours to begin: run `bin/co take T-0001 {id}`.\n{id}"
    )
}

#[test]
fn an_open_row_calls_the_launched_member_who_alone_begins_it_once_each_time_it_opens() {
    let open = "| Read | only neon-1 | | open |";
    let desk = Desk::launches(&[open]);
    assert_eq!(
        desk.calls(Launched::UP),
        (vec![call("Read")], false),
        "at the first pass"
    );
    assert_eq!(desk.calls(Launched::UP), (vec![], false), "a later pass");
    desk.after(&["| Read | neon-1 (took; was only neon-1) | | open |"]);
    assert_eq!(desk.calls(Launched::UP), (vec![], false), "it has the row");
    desk.after(&[open]);
    assert_eq!(
        desk.calls(Launched::UP),
        (vec![call("Read")], false),
        "it is open again"
    );
    desk.after(&["| Read | only dry-peer | | open |"]);
    assert_eq!(desk.calls(Launched::UP), (vec![], false), "it is another's");
}

#[test]
fn an_open_row_calls_the_claude_member_it_names_alone_once() {
    let desk = Desk::waits(&["| Read | only dry-peer | | open |"]);
    let called = || {
        desk.at(NOW);
        let Passed::Told(ids) = desk.duties.turn(&mut desk.duty(Launched::UP)) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };
    assert_eq!(called(), [(PEER.to_owned(), call("Read"))]);
    assert_eq!(called(), [], "a later pass");
}

#[test]
fn a_row_that_the_end_of_a_turn_named_to_its_member_calls_nobody() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let asleep = || Launched {
        startable: false,
        ..Launched::UP
    };
    assert_eq!(desk.calls(asleep()), (vec![], true), "a turn runs");
    desk.names_next(NEON.1, "Read");
    assert_eq!(desk.calls(Launched::UP), (vec![], false));
}

#[test]
fn a_member_hired_anew_under_its_name_is_called_to_the_row_that_called_the_one_before() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], false));
    let hired = Change::Hired {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        session: "local_neon-2".to_owned(),
        name: NEON.0.to_owned(),
        role: "developer".to_owned(),
        harness: "antigravity".to_owned(),
    };
    desk.roster(hired, "staff hire");
    desk.at(NOW);
    let Passed::Told(ids) = desk.duties.turn(&mut desk.duty(Launched::UP)) else {
        panic!("the pass did not run")
    };
    let sent: Vec<_> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let own = sent.iter().filter(|sent| sent.to == ["local_neon-2"]);
    assert_eq!(
        own.map(|sent| &sent.text).collect::<Vec<_>>(),
        [&call("Read")]
    );
}

#[test]
fn a_row_that_waits_or_is_held_calls_its_launched_member_once_it_opens() {
    let desk = Desk::launches(&[
        "| Mark | dry-developer | | open |",
        "| Read | only neon-1 | Mark | open |",
    ]);
    assert_eq!(desk.calls(Launched::UP), (vec![], false));
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Read | only neon-1 | | held (until run 128) |",
    ]);
    assert_eq!(desk.calls(Launched::UP), (vec![], false));
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Read | only neon-1 | Mark | open |",
    ]);
    let came = format!("{}\nWhat it waited for:\n- `Mark` is done.", call("Read"));
    assert_eq!(desk.calls(Launched::UP), (vec![came], false));
}

#[test]
fn a_launched_member_at_work_is_called_to_its_next_row_once_that_ends() {
    let next = "| Next | only neon-1 | | open |";
    let desk =
        Desk::launches(&["| Read | neon-1 (took; was only neon-1) | | open |", next]);
    let at_work = Launched {
        at_work: true,
        ..Launched::UP
    };
    assert_eq!(
        desk.calls(at_work),
        (vec![], true),
        "a draft made ready ends its work without news"
    );
    desk.after(&["| Read | only neon-1 | | done |", next]);
    assert_eq!(desk.calls(Launched::UP), (vec![call("Next")], false));
}

#[test]
fn two_rows_call_a_launched_member_one_after_the_other() {
    let rows = [
        "| Read | only neon-1 | | open |",
        "| Next | only neon-1 | | open |",
    ];
    let desk = Desk::launches(&rows);
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], true));
    assert_eq!(desk.calls(Launched::UP), (vec![call("Next")], false));
    assert_eq!(desk.calls(Launched::UP), (vec![], false));
}

#[test]
fn a_member_with_a_review_or_that_no_message_starts_is_looked_at_again() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let asleep = Launched {
        startable: false,
        ..Launched::UP
    };
    assert_eq!(desk.calls(asleep), (vec![], true));
    let (at, action) = (
        NOW.parse::<jiff::Timestamp>().unwrap().into(),
        Action::review("developer", pull(pr!(7)).into()),
    );
    let group = vec!["developer".to_owned()];
    let assigned = Assigned {
        at,
        action: action.clone(),
        session: NEON.1.to_owned(),
        group: group.clone(),
    };
    let link = PrLinked {
        url: pull(pr!(7)).into(),
        author: String::new(),
    };
    desk.tasks
        .append(TASK, &session(DEVELOPER), link.into(), None)
        .unwrap();
    desk.roster(Change::Assigned(assigned), "seats");
    assert_eq!(desk.calls(Launched::UP), (vec![], true), "it reviews");
    let released = Released {
        at,
        action,
        session: NEON.1.to_owned(),
        group,
        why: Why::GivenBack,
    };
    desk.roster(Change::Released(released), "seats");
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], false));
}

#[test]
fn a_launched_member_that_rests_is_not_called() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    desk.rests(NEON.0);
    assert_eq!(desk.calls(Launched::UP), (vec![], false));
    let ends = || {
        let end = Change::RestEnd(RestEnd {
            at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
            name: NEON.0.to_owned(),
            by: MANAGER.to_owned(),
        });
        desk.roster(end, "rest end");
        desk.room.moved(Part::Store);
    };
    assert!(desk.duty(Launched::UP).is_woken_by(ends));
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], false));
}

#[test]
fn an_unread_answer_that_starts_no_turn_keeps_no_row_from_calling() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let answer = WatcherNotice {
        address: NEON.1.to_owned(),
        to: vec![NEON.1.to_owned()],
        text: "The second part.".to_owned(),
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        wake: Wake::Now,
    };
    let id = desk.room.read(Mailroom::next_id);
    let sent = Sent {
        sender: PEER.to_owned(),
        name: "dry-peer".to_owned(),
        notice: false,
        answer: true,
        ..answer.sent(id)
    };
    assert!(sent.prompts());
    desk.room.add(vec![Record::Sent(sent)]).unwrap();
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], false));
}

#[test]
fn a_row_whose_take_is_refused_calls_nobody_and_its_lead_hears_why_once() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let refused = || {
        desk.at(NOW);
        let offers = Launched {
            refuses: Some("it is too large."),
            ..Launched::UP
        };
        let mut duty = desk.duty(offers);
        let Passed::Told(ids) = desk.duties.turn(&mut duty) else {
            panic!("the pass did not run")
        };
        assert!(duty.again.is_some(), "the settings change without news");
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };
    let why = "T-0001 row `Read` names neon-1, and its take would be refused, so nobody is called to it: it is too large.";
    assert_eq!(refused(), [(LEAD.to_owned(), why.to_owned())]);
    assert_eq!(refused(), [], "a later pass");
    assert_eq!(desk.calls(Launched::UP), (vec![call("Read")], false));
}

/// Break: count a member whose program a person starts in a terminal as called, where no message starts it.
#[test]
fn a_row_of_a_member_started_in_a_terminal_keeps_its_word_at_the_row() {
    let desk = Desk::waits(&[]);
    let hired = Change::Hired {
        at: NOW.parse::<jiff::Timestamp>().unwrap().into(),
        session: NEON.1.to_owned(),
        name: NEON.0.to_owned(),
        role: "developer".to_owned(),
        harness: STARTED.to_owned(),
    };
    desk.roster(hired, "staff hire");
    desk.heard();
    desk.after(&["| Read | only neon-1 | | open |"]);
    let heard = desk.heard();
    let [(_, false, text)] = &heard[..] else {
        panic!("one word: {heard:?}")
    };
    assert!(text.starts_with("T-0001 row `Read` names you"), "{text}");
    assert_eq!(desk.heard(), []);
}

#[test]
fn a_call_names_the_messages_that_wait_at_its_row_and_they_are_the_takers() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let sent = desk.sends_to("Read", "Read the second part first.");
    let (heard, _) = desk.calls(Launched::UP);
    let waits = format!(
        "{}\nAt the row wait {sent} from dry-peer: they are yours once you took it, and `bin/co msg inbox` prints them then.",
        call("Read")
    );
    assert_eq!(heard, [waits]);
    let key = "developer/work/T-0001/Read";
    desk.works(&[(key, NEON.1)], &[(key, NEON.1)]);
    let own = |mailroom: &Mailroom| -> Vec<_> {
        mailroom
            .inbox(NEON.1)
            .unread()
            .map(|sent| sent.id)
            .collect()
    };
    assert_eq!(desk.room.read(own), [sent]);
}

#[test]
fn a_row_that_names_no_feature_is_asked_of_its_lead_before_it_calls() {
    let desk = Desk::launches(&["| Read | only neon-1 | | open |"]);
    let asks = || Launched {
        asks_feature: true,
        ..Launched::UP
    };
    let plan = |feature: &str| {
        let text = format!(
            "| task | owner | after | state | points | feature |\n|---|---|---|---|---|---|\n| Read | only neon-1 | | open | 1 | \
             {feature} |\n"
        );
        fs::write(desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    };
    plan("");
    assert_eq!(desk.calls(asks()), (vec![], false));
    plan("none");
    assert_eq!(desk.calls(asks()), (vec![call("Read")], false));
}
