//! The rows that wait no more: who hears of one, what a lead hears, and a pass that is the first, repeated or failed.

use std::fs;
use std::slice;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use co_core::{Finished, Moved, Orbit, Paused, PrLinked, PrSettled, PrState, Refusal, Resumed, RowMoved};
use co_fixtures::pr;
use co_fixtures::tasks::{pull, session, step};
use co_messages::messages::record::Wake;
use co_messages::messages::room::Part;
use co_store::task::Step;
use co_watch::duty::{Duty as _, Passed, Tell};
use co_watch::resolved::{Offer, Offering, Resolved, ResolvedTold, Vacancy};

use crate::duties::Desk;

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
struct AtWork;

impl Offering for To {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        let offer = |one: &Vacancy<'_>| {
            let had = one.had.map(|had| format!(", {had} had it")).unwrap_or_default();
            let text = format!("{} {} is free{had}", one.task.id, one.row.id());
            match self.0 {
                [] => Offer::Nobody(Some("Each is off.".to_owned())),
                members => {
                    let tell = |member: &&str| Tell::notice(*member, text.clone(), Wake::Now);
                    Offer::Told(members.iter().map(tell).collect())
                }
            }
        };
        Ok(rows.iter().map(offer).collect())
    }
}

impl Offering for AtWork {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        Ok(rows.iter().map(|_| Offer::AtWork).collect())
    }
}

impl Desk {
    /// The desk with the staffed task's developer, peer and team lead on the staff, its plan the rows `lines`, each a
    /// label, an owner, an `after` cell and a state.
    fn waits(lines: &[&str]) -> Desk {
        let desk = Desk::planned(&[]);
        desk.hire(PEER, "dry-peer", "developer");
        desk.after(lines);
        desk
    }

    /// Writes the plan's rows anew.
    fn after(&self, lines: &[&str]) {
        let text = format!(
            "| task | owner | after | state |\n|---|---|---|---|\n{}\n",
            lines.join("\n")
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
                dropped: None,
            },
        );
    }

    /// The task links `url`, which then stands as `state`.
    fn settled(&self, url: &str, state: PrState) {
        let (linked, author) = (pull(url), String::new());
        let link = PrLinked { url: linked, author };
        self.tasks.append(TASK, &session(DEVELOPER), link.into(), None).unwrap();
        let settled = PrSettled { url: pull(url), state };
        self.tasks
            .append(TASK, &session(MANAGER), settled.into(), None)
            .unwrap();
    }

    fn log(&self, by: &str, finished: Finished) {
        self.tasks.append(TASK, &session(by), finished.into(), None).unwrap();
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
            room: Arc::clone(&self.room),
            offers,
            owes: Arc::default(),
            rest: Duration::ZERO,
        }
    }

    /// Whom a pass told, whether it asks, and what.
    fn heard(&self) -> Vec<(String, bool, String)> {
        self.heard_at(NOW)
    }

    fn heard_at(&self, now: &str) -> Vec<(String, bool, String)> {
        let Passed::Told(ids) = self.pass_at(now, &[PEER]) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), !sent.notice, sent.text)).collect()
    }
}

fn told(to: &str, text: &str) -> (String, bool, String) {
    (to.to_owned(), false, text.to_owned())
}

/// Break: drop the results from the message, or tell the owner while one of the two names is open.
#[test]
fn a_row_that_waited_for_two_is_told_at_the_end_of_the_second_with_what_both_left() {
    let last = "| Last: the page | dry-peer | Mark, Runs | waiting |";
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Runs | dry-team-lead | | open |",
        last,
    ]);
    assert_eq!(desk.heard(), []);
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
    let text = "T-0001 row `Last` waits for nothing now: go on with it.\n- `Mark` is done: docs/mark.md\n- `Runs` is \
                done.\nLast: the page";
    assert_eq!(desk.heard(), [told(PEER, text)]);
    assert_eq!(desk.heard(), [], "a later pass");
}

/// Break: tell the owners of each row whose wait is over, and the first daemon with the duty rings everybody.
#[test]
fn the_first_pass_gives_the_lead_one_list_and_rings_no_owner() {
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | done |",
        "| Gone | dry-developer | | dropped |",
        "| Last | dry-peer | Mark | waiting |",
        "| Lost | dry-peer | Gone | open |",
        "| Free | dry-peer | | open |",
        "| Held | dry-peer | Free | open |",
    ]);
    let list = "Unfinished rows whose wait is over, or never ends:\n- T-0001 `Last`, waiting: `Mark` has come\n- T-0001 \
                `Lost`, open: `Gone` (dropped) never comes\n";
    assert_eq!(desk.heard(), [told(LEAD, list)]);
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
    let write = |desk: &Desk, rows: [String; 3]| desk.after(&rows.each_ref().map(String::as_str));
    let desk = Desk::waits(&[]);
    write(&desk, rows("open", "Mark"));
    assert_eq!(desk.heard(), []);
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
    let desk = Desk::waits(&[]);
    assert_eq!(desk.heard(), []);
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
    let free = "| Last | free (developer) | Mark | waiting |";
    let (open, done) = (
        ["| Mark | dry-developer | | open |", free],
        ["| Mark | dry-developer | | done |", free],
    );
    let desk = Desk::waits(&open);
    assert_eq!(desk.heard(), []);
    desk.after(&done);
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Last is free")]);
    assert_eq!(desk.heard(), []);
    desk.after(&open);
    assert_eq!(desk.heard(), []);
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
        heard.into_iter().map(|(_, _, text)| text).collect::<Vec<_>>()
    };
    let free = "T-0001 New is free";
    assert_eq!(offers("| New | free (developer) | | open |"), [free]);
    assert_eq!(offers("| New: in blue | free (developer) | | open |"), [""; 0]);
    assert_eq!(offers("| New | free (reviewer) | | open |"), [free]);
    assert_eq!(
        offers("| New | dry-peer (took; was free (developer)) | | open |"),
        [""; 0]
    );
    let let_go = "T-0001 New is free, dry-peer had it";
    assert_eq!(offers("| New | free (developer) | | open |"), [let_go]);
    assert_eq!(offers("| New | free (developer) | | held (a yes) |"), [""; 0]);
    assert_eq!(offers("| New | free (developer) | | open |"), [free]);
    let twice = "| New one | free (developer) | | open |\n| New two | free (developer) | | open |";
    assert_eq!(offers(twice), [""; 0]);
    let renamed = twice.replace("New two", "Next two");
    assert_eq!(offers(&renamed), [free, "T-0001 Next is free"]);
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
    desk.tasks.append(TASK, &session(MANAGER), moved.into(), None).unwrap();
    let placed = Moved {
        to: Orbit::Now,
        word: None,
    };
    desk.tasks.append(TASK, &session(MANAGER), placed.into(), None).unwrap();
    desk.after(&[
        "| First | free (developer) | | open |",
        "| Second | free (developer) | | open |",
    ]);
    let texts: Vec<String> = desk.heard().into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(texts, ["T-0001 Second is free", "T-0001 First is free"]);
}

/// Break: read who had the row from the last pass alone, and the member who lost it is offered it once at rest.
#[test]
fn an_offer_that_waits_keeps_who_had_the_row() {
    let desk = Desk::waits(&["| New | dry-peer (took; was free (developer)) | | open |"]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| New | free (developer) | | open |"]);
    for _ in 0..2 {
        assert_eq!(desk.duties.turn(&mut desk.duty(AtWork)), Passed::Told(Vec::new()));
    }
    assert_eq!(desk.heard(), [told(PEER, "T-0001 New is free, dry-peer had it")]);
}

/// Break: tell nobody, and a member whose own row was let go by the one who took it never hears that it is theirs.
#[test]
fn a_row_meant_for_a_member_is_told_to_them_when_another_lets_it_go() {
    let desk = Desk::waits(&["| Till: the drawer | dry-developer (took; was dry-peer) | | open |"]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Till: the drawer | dry-peer | | open |"]);
    let text = "T-0001 row `Till` was let go by dry-developer: it is yours to begin.\nTill: the drawer";
    assert_eq!(desk.heard(), [told(PEER, text)]);
    assert_eq!(desk.heard(), []);
}

/// A record that names the waiting rows alone was written by a program whose commands offered every other free row.
/// Break: read it as none, or as one that knows no free row, and a restart offers each free row again.
#[test]
fn a_record_of_the_waiting_rows_alone_offers_none_but_those() {
    let desk = Desk::waits(&[
        "| Old | free (developer) | | open |",
        "| Last | free (developer) | | open |",
    ]);
    let mut told: ResolvedTold = serde_json::from_str(r#"{"waiting": {"T-0001": ["Last"]}}"#).unwrap();
    let mut duty = desk.duty(To(&[PEER]));
    let now = NOW.parse().unwrap();
    let offer = Tell::notice(PEER, "T-0001 Last is free", Wake::Now);
    assert_eq!(duty.pass(&mut told, now).unwrap(), [offer]);
    assert_eq!(duty.pass(&mut told, now).unwrap(), []);
}

/// Breaks: tell the lead that no member can take the row, or forget it once nobody at rest heard of it; follow the
/// store alone, and the last wait never ends.
#[test]
fn a_free_row_is_offered_once_a_member_comes_to_rest() {
    let free = "| Last | free (developer) | Mark | waiting |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", free]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Mark | dry-developer | | done |", free]);
    let mut busy = desk.duty(AtWork);
    let mut news = busy.news().unwrap().unwrap();
    news.wait().unwrap();
    assert_eq!(desk.duties.turn(&mut busy), Passed::Told(Vec::new()));
    desk.room.moved(Part::Staff);
    news.wait().unwrap();
    assert_eq!(desk.heard(), [told(PEER, "T-0001 Last is free")]);
    assert_eq!(desk.heard(), []);
}

/// Break: ask whether an offer is owed before the wait and not at each look, and the row waits for the next change of a
/// plan.
#[test]
fn a_wait_that_began_before_an_offer_was_owed_ends_with_the_sessions() {
    let desk = Desk::waits(&[]);
    assert_eq!(desk.heard(), []);
    desk.after(&["| Last | free (developer) | | open |"]);
    let mut busy = desk.duty(AtWork);
    let mut news = busy.news().unwrap().unwrap();
    news.wait().unwrap();
    let (says, heard) = mpsc::channel();
    let waiting = thread::spawn(move || {
        says.send(()).unwrap();
        news.wait().unwrap();
        says.send(()).unwrap();
    });
    heard.recv().unwrap();
    let still = heard.recv_timeout(Duration::from_millis(200));
    assert_eq!(still, Err(RecvTimeoutError::Timeout), "nothing ends the wait yet");
    assert_eq!(desk.duties.turn(&mut busy), Passed::Told(Vec::new()));
    desk.room.moved(Part::Staff);
    heard.recv_timeout(Duration::from_secs(10)).unwrap();
    waiting.join().unwrap();
}

/// Breaks: bring a pass at each change of the sessions, forget one that came while they rested, or let a change of the
/// plan wait with them.
#[test]
fn the_sessions_bring_a_pass_once_in_their_rest_and_the_plan_at_once() {
    let free = "| Last | free (developer) | | open |";
    let desk = Desk::waits(&[]);
    assert_eq!(desk.heard(), []);
    desk.after(&[free]);
    let mut busy = desk.duty(AtWork);
    busy.rest = Duration::from_millis(300);
    let mut news = busy.news().unwrap().unwrap();
    assert_eq!(desk.duties.turn(&mut busy), Passed::Told(Vec::new()));
    let first = Instant::now();
    news.wait().unwrap();
    desk.room.moved(Part::Staff);
    news.wait().unwrap();
    assert!(first.elapsed() >= busy.rest, "{:?}", first.elapsed());

    busy.rest = Duration::from_secs(60 * 60);
    let mut news = busy.news().unwrap().unwrap();
    news.wait().unwrap();
    desk.room.moved(Part::Staff);
    desk.after(&[free, "| More | free (developer) | | open |"]);
    desk.room.moved(Part::Store);
    let changed = Instant::now();
    news.wait().unwrap();
    assert!(changed.elapsed() < busy.rest);
}

/// Break: tell the owner of a row that a person holds, or of an edit that took the name out as of an end.
#[test]
fn a_held_row_is_the_lead_s_and_an_edit_says_that_the_plan_names_nothing_more() {
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Held | dry-peer | Mark | parked (a yes) |",
        "| Last | dry-peer | Mark | open |",
    ]);
    assert_eq!(desk.heard(), []);
    desk.after(&[
        "| Mark | dry-developer | | open |",
        "| Held | dry-peer | Mark | parked (a yes) |",
        "| Last | dry-peer | | open |",
    ]);
    let text =
        "T-0001 row `Last` waits for nothing now: go on with it.\nThe plan names nothing more to wait for.\nLast";
    assert_eq!(desk.heard(), [told(PEER, text)]);
    desk.after(&[
        "| Mark | dry-developer | | done |",
        "| Held | dry-peer | Mark | parked (a yes) |",
    ]);
    let text = "What T-0001 row `Held` names has come, and its state still holds it: `parked (a yes)`. Open it, or leave \
                it held.\n- `Mark` is done.\n";
    assert_eq!(desk.heard(), [told(LEAD, text)]);
}

/// Break: tell of a row of a paused task, or forget it once the owner lets the task go on.
#[test]
fn a_row_of_a_paused_task_is_told_when_the_task_goes_on() {
    let (last, free) = (
        "| Last | dry-peer | Mark | waiting |",
        "| Free | free (developer) | | open |",
    );
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    assert_eq!(desk.heard(), []);
    let word: co_core::WordId = "W-0001".parse().unwrap();
    let manager = session("local_manager");
    desk.tasks.append(TASK, &manager, Paused { word }.into(), None).unwrap();
    desk.after(&["| Mark | dry-developer | | done |", last, free]);
    assert_eq!(desk.heard(), []);
    desk.tasks
        .append(TASK, &manager, Resumed { word }.into(), None)
        .unwrap();
    let heard = desk.heard();
    let [(owner, _, on), (taker, _, offer)] = &heard[..] else {
        panic!("the owner's row and the free one: {heard:?}");
    };
    assert_eq!((owner.as_str(), taker.as_str()), (PEER, PEER));
    assert!(on.starts_with("T-0001 row `Last` waits for nothing now"), "{on}");
    assert_eq!(offer, "T-0001 Free is free");
}

/// The owner's word that a task goes on reaches its members alone. Break: tell nobody of a row that names somebody else;
/// or tell the members a second time.
#[test]
fn a_member_named_on_a_row_of_another_task_hears_that_it_goes_on() {
    let rows = [
        "| Theirs | dry-other | | open |",
        "| Parked | dry-other | | parked (a yes) |",
        "| Ours | dry-developer | | open |",
    ];
    let desk = Desk::waits(&rows);
    desk.hire("local_other", "dry-other", "developer");
    let word: co_core::WordId = "W-0001".parse().unwrap();
    let manager = session("local_manager");
    desk.tasks.append(TASK, &manager, Paused { word }.into(), None).unwrap();
    assert_eq!(desk.heard(), []);
    desk.tasks
        .append(TASK, &manager, Resumed { word }.into(), None)
        .unwrap();
    let text = "T-0001 goes on, and its row `Theirs` is yours to begin.\nTheirs";
    assert_eq!(desk.heard(), [told("local_other", text)]);
    assert_eq!(desk.heard(), []);
}

/// A row that ended, was opened again and ended again is a new end each time.
/// Break: count an end by the row's name alone.
#[test]
fn a_row_that_ends_a_second_time_opens_its_followers_again() {
    let last = "| Last | dry-peer | Mark | open |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    assert_eq!(desk.heard(), []);
    for result in ["docs/one.md", "docs/two.md"] {
        desk.finished("Mark", result);
        desk.after(&["| Mark | dry-developer | | done |", last]);
        let heard = desk.heard();
        assert_eq!(heard.len(), 2, "{heard:?}");
        assert!(heard[0].2.contains(&format!("`Mark` is done: {result}\n")), "{heard:?}");
        desk.after(&["| Mark | dry-developer | | open |", last]);
        assert_eq!(desk.heard(), []);
    }
}

/// Break: look for a name in the plans alone, and a row whose line left its plan holds its followers for good.
#[test]
fn a_row_that_ended_and_left_its_plan_opens_what_waited_for_it() {
    let last = "| Last | dry-peer | Mark | waiting |";
    let desk = Desk::waits(&["| Mark | dry-developer | | open |", last]);
    assert_eq!(desk.heard(), []);
    desk.finished("Mark", "docs/mark.md");
    desk.after(&[last]);
    let text = "T-0001 row `Last` waits for nothing now: go on with it.\n- `Mark` is done: docs/mark.md\nLast";
    assert!(desk.heard().contains(&told(PEER, text)));
}

/// With no lead and no manager on the staff the end of `Mark` goes to nobody, so that pass fails.
/// Break: move the record on before the messages are out, and the lead never hears of `Mark`.
#[test]
fn a_pass_that_fails_tells_its_news_at_the_next_with_what_came_in_between() {
    let (one, two) = ("| One | dry-peer | Mark | open |", "| Two | dry-peer | Runs | open |");
    let desk = Desk::waits(&[
        "| Mark | dry-developer | | open |",
        "| Runs | dry-developer | | open |",
        one,
        two,
    ]);
    assert_eq!(desk.heard(), []);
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
    let hears = |to: &str, part: &str| heard.iter().any(|(one, _, text)| one == to && text.contains(part));
    assert!(hears("local_next", "row `Mark` is done"), "{heard:?}");
    assert!(hears(PEER, "row `Two` waits for nothing now"), "{heard:?}");
    assert_eq!(desk.messages(), 3, "each is told once");
}

/// Break: tell the lead of a row that was given up as of one that is done.
#[test]
fn a_row_that_somebody_gave_up_reaches_the_lead_with_the_reason() {
    let desk = Desk::waits(&["| Mark | dry-developer | | open |"]);
    assert_eq!(desk.heard(), []);
    desk.log(
        DEVELOPER,
        Finished {
            row: "Mark".to_owned(),
            results: Vec::new(),
            dropped: Some("no use".to_owned()),
        },
    );
    desk.after(&["| Mark | dry-developer | | dropped |"]);
    let text = "T-0001 row `Mark` was given up by dry-developer: no use";
    assert_eq!(desk.heard(), [told(LEAD, text)]);
}

/// Break: let a row left open in a closed task count as one that may still end, and its followers wait for good unheard.
#[test]
fn a_row_left_open_in_a_closed_task_is_asked_of_the_lead_once() {
    let last = "| Last | dry-peer | T-0002 Mark | waiting |";
    let desk = Desk::waits(&[last]);
    let other = desk.tasks.create("Another", &session(MANAGER)).id;
    assert_eq!(other, "T-0002");
    let plan = "| task | owner | after | state |\n|---|---|---|---|\n| Mark | dry-developer | | open |\n";
    fs::write(desk.store.root().join(&other).join("plan.md"), plan).unwrap();
    assert_eq!(desk.heard(), []);
    let closed = step(Step::Done, "finished: the last pull request merged");
    desk.tasks.append(&other, &session(MANAGER), closed, None).unwrap();
    let text = "T-0001: `T-0002 Mark` stands open in a closed task, and `Last` waits for it still. Name what comes in \
                its place, take the name out, or give the row up as well.";
    assert_eq!(desk.heard(), [(LEAD.to_owned(), true, text.to_owned())]);
    assert_eq!(desk.heard(), []);
}

/// Break: tell of a request once it is closed, whether it was merged or not; or pass over one that no task links.
#[test]
fn a_row_waits_for_a_request_until_it_is_merged() {
    let (one, two, three) = (pr!(31), pr!(32), pr!(33));
    let desk = Desk::waits(&[&format!("| Last | dry-peer | {one} | waiting |")]);
    desk.settled(one, PrState::Open);
    assert_eq!(desk.heard(), []);
    desk.settled(one, PrState::Merged);
    let text = format!("T-0001 row `Last` waits for nothing now: go on with it.\n- `{one}` is merged.\nLast");
    assert_eq!(desk.heard(), [told(PEER, &text)]);
    desk.settled(two, PrState::Closed);
    desk.after(&[&format!("| Last | dry-peer | {two}, {three} | waiting |")]);
    let heard: Vec<String> = desk.heard().into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with(&format!("T-0001: `{two}` was closed without a merge, and `Last` waits")));
    assert!(heard[1].starts_with(&format!("T-0001: `{three}` is linked in no task, so nobody hears")));
}

/// Breaks: tell of the hold while one of the names has work left, of a request that no task links, or of a hold that
/// names nothing; ask at each pass; or keep quiet of a request closed without a merge.
#[test]
fn a_hold_for_what_has_ended_is_asked_of_the_lead_once() {
    let (one, two, three) = (pr!(31), pr!(32), pr!(33));
    let held = format!("held ({one} waits for the owner, and it is not 2026-12-20)");
    let desk = Desk::waits(&[
        &format!("| Till | dry-peer | | {held} |"),
        &format!("| Sign | dry-peer | | held (somebody reads {three}) |"),
        "| Lamp | dry-peer | | held (the paint dries) |",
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
    let ended = format!("- `{one}` is merged.\n- `2026-12-20` has begun.");
    assert_eq!(desk.heard_at("2026-12-20T00:00:00Z"), [ask("Till", &held, &ended)]);
    assert_eq!(desk.heard_at("2026-12-20T01:00:00Z"), []);
}

/// Breaks: judge only what rows wait for, and an ask parked until a row stays out for good; return what is open still.
#[test]
fn an_ask_parked_until_a_row_comes_back_as_the_row_ends_or_is_in_no_plan() {
    let desk = Desk::waits(&["| Menu | dry-developer | | open |"]);
    let asks = [("M-200101", "T-0001 Menu"), ("M-200102", "T-0001 Nowhere")].map(|(id, need)| desk.parks(id, need));
    assert_eq!(desk.queue(), []);
    desk.pass(&[]);
    assert_eq!(desk.queue(), [asks[1]], "no plan has it");
    desk.finished("Menu", "menu.md");
    desk.after(&["| Menu | dry-developer | | done |"]);
    desk.pass(&[]);
    assert_eq!(desk.queue(), asks);
}

/// Break: read the day once at the start, or sleep over its first hour.
#[test]
fn a_row_waits_for_a_day_until_it_begins() {
    let desk = Desk::waits(&["| Last | dry-peer | 2026-12-19 | waiting |"]);
    assert_eq!(desk.heard(), []);
    let resolved = desk.duty(To(&[]));
    let late = "2026-12-18T23:59:00Z".parse().unwrap();
    assert_eq!(resolved.every(late), Duration::from_secs(60));
    let text = "T-0001 row `Last` waits for nothing now: go on with it.\n- `2026-12-19` has begun.\nLast";
    assert_eq!(desk.heard_at("2026-12-19T00:00:00Z"), [told(PEER, text)]);
}
