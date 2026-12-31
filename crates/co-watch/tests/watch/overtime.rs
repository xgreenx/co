//! The question at half of a row's time and at its end: whom it goes to, what it tells, and when nobody is asked.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::PathBuf,
    sync::Arc,
    thread,
};

use co_core::{
    At,
    Build,
    Clock as _,
    PrOutside,
};
use co_fixtures::tasks::{
    pull,
    session,
};
use co_messages::messages::{
    WatcherNotice,
    record::{
        MessageId,
        Parked,
        Record,
        Sent,
        Wake,
    },
    room::Part,
};
use co_run::Runs;
use co_store::{
    Need,
    Needed,
    Stands,
    roster::{
        Change,
        Except,
        Rest,
        RestEnd,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    overtime::Overtime,
    placeline::PlaceLine,
    rowruns::RowRuns,
};

use crate::duties::Desk;

const TASK: &str = "T-0001";
const COOK: &str = "local_cook";
/// A team lead, who gets asks by name.
const CHEF: &str = "local_chef";
/// The request of the row.
const URL: &str = "https://github.com/acme/shop/pull/12";

impl Desk {
    /// A desk where a cook may take rows of the plan, one line each, and a first pass was at ten.
    fn kitchen(rows: &[&str]) -> Desk {
        let desk = Desk::new();
        desk.hire(COOK, "cook", "developer");
        let head = "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
        fs::write(
            desk.task_file("plan.md"),
            format!("{head}{}\n", rows.join("\n")),
        )
        .unwrap();
        assert_eq!(desk.asks("10:00"), [""; 0]);
        desk
    }

    fn task_file(&self, name: &str) -> PathBuf {
        self.tasks.root().join(TASK).join(name)
    }

    /// A line of the log at `clock` by the cook.
    fn logs(&self, clock: &str, kind: &str, rest: &str) {
        let mut log = OpenOptions::new()
            .append(true)
            .open(self.task_file("events.jsonl"))
            .unwrap();
        writeln!(
            log,
            r#"{{"v":1,"at":"2026-12-17T{clock}:00+00:00","kind":"{kind}","session":"{COOK}",{rest}}}"#
        )
        .unwrap();
    }

    fn takes(&self, clock: &str, row: &str) {
        let rest = format!(
            r#""role":"developer","member":"{COOK}","name":"cook","row":"{row}","repos":[]"#
        );
        self.logs(clock, "taken", &rest);
    }

    /// The cook links the request to `row`.
    fn requests(&self, clock: &str, row: &str) {
        self.logs(clock, "pr", &format!(r#""url":"{URL}","author":"""#));
        self.logs(clock, "pr-row", &format!(r#""url":"{URL}","row":"{row}""#));
    }

    /// The owner stops all but another row.
    fn holds(&self, clock: &str) {
        let held = Change::Held {
            at: format!("2026-12-17T{clock}:00+00:00").parse().unwrap(),
            entry: format!("stop {clock}"),
            words: "stop".to_owned(),
            except: Except::from([format!("{TASK}/Flour")]),
        };
        self.roster(held, "held");
    }

    fn lifts(&self, clock: &str) {
        let lifted = Change::Lifted {
            at: format!("2026-12-17T{clock}:00+00:00").parse().unwrap(),
            entry: format!("lift {clock}"),
            words: "go on".to_owned(),
            stops: None,
        };
        self.roster(lifted, "lifted");
    }

    /// The member `name` is put to rest at `clock`.
    fn rests_from(&self, clock: &str, name: &str) {
        let rest = Rest {
            at: Desk::moment(clock),
            name: name.to_owned(),
            by: CHEF.to_owned(),
            why: "a test".to_owned(),
            size: None,
        };
        self.roster(Change::Rest(rest), "rest");
    }

    fn ends_rest(&self, clock: &str, name: &str) {
        let end = RestEnd {
            at: Desk::moment(clock),
            name: name.to_owned(),
            by: CHEF.to_owned(),
        };
        self.roster(Change::RestEnd(end), "rest");
    }

    /// What a pass at `clock` asked the cook, where one point has 15 minutes and three have 40.
    fn asks(&self, clock: &str) -> Vec<String> {
        self.asks_of(COOK, clock)
    }

    /// The same of `member`, and of nobody else.
    fn asks_of(&self, member: &str, clock: &str) -> Vec<String> {
        let sent = self.sends(clock).into_iter();
        sent.map(|(to, _, text)| {
            assert_eq!(to, [member]);
            text
        })
        .collect()
    }

    /// The cook answers in the talk of `row` why its time ran out, about `part`.
    fn answers(&self, clock: &str, row: &str, part: &str) {
        let late = format!(
            r#""text":"The reviews came late.","late":{{"row":"{row}","part":"{part}"}}"#
        );
        self.logs(clock, "told", &late);
    }

    /// How many asks `member` has open.
    fn open(&self, member: &str) -> usize {
        self.room
            .read(|mailroom| mailroom.inbox(member).queue().count())
    }

    /// What a pass at `clock` sent, each with its readers and whether it is a notice.
    fn sends(&self, clock: &str) -> Vec<(Vec<String>, bool, String)> {
        self.at(&format!("2026-12-17T{clock}:00Z"));
        let Passed::Told(ids) = self.duties.turn(&mut self.overtime()) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| (sent.to, sent.notice, sent.text)).collect()
    }

    /// The duty as a pass now finds it.
    fn overtime(&self) -> Overtime {
        let [build, queue] = ["build", "queue"].map(|name| self.tasks.root().join(name));
        for folder in [&build, &queue] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(
            build.join("times.toml"),
            "[points]\n1 = \"15m\"\n3 = \"40m\"\n",
        )
        .unwrap();
        let line = PlaceLine::open(
            self.tasks.root().join(PlaceLine::FILE),
            Arc::clone(&self.room),
            Arc::new(self.tasks.clock().clone()),
        )
        .unwrap();
        let runs = RowRuns::of(Some(Runs::at(queue).unwrap()));
        runs.renew(self.tasks.clock().now()).unwrap();
        Overtime {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(&self.room),
            runs: Arc::new(runs),
            line: Arc::new(line),
            build: Build::at(build),
            sends: self.duties.sends.clone(),
        }
    }
}

impl Desk {
    /// An ask of the baker's that `reader` reads at `clock`.
    fn hands(&self, reader: &str, clock: &str, id: &str) -> MessageId {
        let (id, at) = (id.parse().unwrap(), Desk::moment(clock));
        let ask = WatcherNotice {
            address: reader.to_owned(),
            to: vec![reader.to_owned()],
            text: "Which flour?".to_owned(),
            at,
            wake: Wake::Now,
        };
        let sent = Sent {
            sender: "local_baker".to_owned(),
            name: "baker".to_owned(),
            notice: false,
            ..ask.sent(id)
        };
        self.room.add(vec![Record::Sent(sent)]).unwrap();
        self.room.mark_read(reader, &[id], at).unwrap();
        id
    }

    /// The chef parks the ask `id` until run 128.
    fn waits_for_a_run(&self, clock: &str, id: MessageId) {
        let parked = Parked {
            id,
            by: CHEF.to_owned(),
            at: Desk::moment(clock),
            until: "run 128".parse().unwrap(),
            reason: "It weighs the flour.".to_owned(),
        };
        self.room.add(vec![parked.into()]).unwrap();
    }

    fn moment(clock: &str) -> At {
        format!("2026-12-17T{clock}:00+00:00").parse().unwrap()
    }
}

/// Breaks: ask at each pass; count from when it was sent; ask of one that is parked, that a
/// worker has from before or whose member left; or count the time before the park's
/// end.
#[test]
fn an_ask_has_the_time_of_one_point_from_its_read_or_the_end_of_its_park() {
    let desk = Desk::kitchen(&[]);
    desk.hire(CHEF, "chef", "team-lead");
    let [first, second] = [("10:00", "M-200101"), ("10:04", "M-200102")]
        .map(|(clock, id)| desk.hands(CHEF, clock, id));
    desk.hands("local_gone", "10:00", "M-200103");
    desk.hands(COOK, "10:00", "M-200104");
    desk.waits_for_a_run("10:05", second);
    assert_eq!(desk.asks_of(CHEF, "10:14"), [""; 0]);
    let question = |ask: MessageId, used: &str| {
        format!(
            "The time of these asks is over, 15 min each. What holds them up?\n- {ask} from baker, {used} with you\nAnswer \
             each now, hand it on, or park it until what it waits for: `co msg park M-… --until <cause> --reason <why>`. \
             Work that is larger gets a row of a plan, and the ask an answer that names it."
        )
    };
    assert_eq!(desk.asks_of(CHEF, "10:15"), [question(first, "15 min")]);
    assert_eq!(desk.asks_of(CHEF, "10:40"), [""; 0]);

    let over = Needed {
        need: Need::of("run 128"),
        stands: Stands::Done,
    };
    desk.room.meet(&[over], Desk::moment("11:00")).unwrap();
    assert_eq!(desk.asks_of(CHEF, "11:14"), [""; 0]);
    assert_eq!(desk.asks_of(CHEF, "11:16"), [question(second, "16 min")]);
}

/// Break: ask at the first pass of asks that lay there before it.
#[test]
fn the_first_pass_asks_of_no_ask() {
    let desk = Desk::new();
    desk.hire(CHEF, "chef", "team-lead");
    desk.hands(CHEF, "10:00", "M-200101");
    assert_eq!(desk.asks_of(CHEF, "12:00"), [""; 0]);
    assert_eq!(desk.asks_of(CHEF, "12:05"), [""; 0]);
}

const OVEN: &str =
    "| Oven. bake | cook (took; was free (developer)) | a.rs | – | 3 | open |";
const DOOR: &str =
    "| Door. open | cook (took; was free (developer)) | b.rs | – | 3 | open |";

/// Breaks: ask at each pass; ask at the end alone; or forget at half what was asked before.
#[test]
fn a_member_is_asked_once_at_half_of_the_time_and_once_at_its_end() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    assert_eq!(desk.asks("10:19"), [""; 0]);

    let half = desk.asks("10:20");
    assert_eq!(
        half,
        [
            "The time of T-0001/Oven is half over: 20 min used of 40 min, and no request is open. What holds it up, and is \
             there a quicker way? Most of it went to work, 20 min of it writing: `co` saw 0 min in reviews and 0 min in queues. Name each other blocker: `co gripe \"<one line>\" --lost 20m \
          --row T-0001/Oven`, so that it is mended for everybody. Leave out no review and no test for the time."
        ]
    );
    assert_eq!(desk.asks("10:39"), [""; 0]);

    let end = desk.asks("10:40");
    assert!(
        end[0].starts_with(
            "The time of T-0001/Oven is over: 40 min used of 40 min. What held it up?"
        ),
        "{end:?}"
    );
    let later = desk.sends("12:00");
    assert!(later.iter().all(|(to, ..)| *to != [COOK]), "{later:?}");
}

/// The question at the end stands until the row's talk answers it, and names how to answer. Breaks: send it as a notice;
/// or leave out the command that answers it.
#[test]
fn the_question_at_the_end_waits_for_its_answer() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    assert!(desk.sends("10:20")[0].1);
    let end = desk.sends("10:40");
    assert_eq!(
        (&end[0].0, end[0].1),
        (&vec![COOK.to_owned()], false),
        "{end:?}"
    );
    assert!(
        end[0].2.contains(
            "`co tell T-0001 --row Oven --part <work|reviews|queues> --body-file -`"
        ),
        "{end:?}"
    );
}

/// Without an answer in the row's talk the task's lead hears of it once, ten minutes after the question, by a notice; an
/// answer before that ends it, and takes the question back. Breaks: tell the lead before the ten minutes, again at each
/// pass, beside an answer, or by an ask; or leave the member's question open once answered.
#[test]
fn the_lead_hears_of_a_question_at_the_end_that_nobody_answers() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.sends("10:20");
    desk.sends("10:40");
    assert_eq!(desk.sends("10:49"), []);
    let lead = desk.sends("10:50");
    assert_eq!(lead.len(), 1, "{lead:?}");
    assert_ne!(lead[0].0, [COOK]);
    assert!(lead[0].1, "a notice: {lead:?}");
    assert!(
        lead[0].2.starts_with("co asked cook at 2026-12-17T10:40:00+00:00 why Oven of T-0001 ran over its time"),
        "{lead:?}"
    );
    assert_eq!(desk.sends("11:00"), []);

    let answered = Desk::kitchen(&[OVEN]);
    answered.takes("10:00", "Oven");
    answered.sends("10:20");
    answered.sends("10:40");
    assert_eq!(answered.open(COOK), 1);
    answered.answers("10:45", "Oven", "reviews");
    assert_eq!(answered.sends("10:50"), []);
    assert_eq!(answered.open(COOK), 0);
}

/// Break: look at the duty's pace alone, and an answered question keeps its member for minutes.
#[test]
fn an_answer_in_the_talk_has_the_duty_look_at_once() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    let news = desk.overtime().news().expect("its news");
    let mut news = news.expect("it hears of answers");
    news.wait().expect("the first look");
    thread::scope(|scope| {
        let waits = scope.spawn(move || news.wait());
        desk.requests("10:10", "Oven");
        desk.room.moved(Part::Store);
        desk.answers("10:45", "Oven", "reviews");
        desk.room.moved(Part::Store);
        waits.join().expect("the wait").expect("the answer");
    });
}

/// A question at the end of a time is over once its row is no longer its member's: it is taken back, and the lead hears
/// nothing. Breaks: keep the question of a row let go; or tell the lead of it.
#[test]
fn the_question_at_the_end_ends_with_its_take() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.sends("10:20");
    desk.sends("10:40");
    assert_eq!(desk.open(COOK), 1);
    let left = r#""name":"cook","row":"Oven","waits":[],"done":"","left":"","tried":"","known":"","changes":"""#;
    desk.logs("10:42", "left", left);
    assert_eq!(desk.sends("10:50"), []);
    assert_eq!(desk.open(COOK), 0);
}

/// Breaks: ask at half beside an open request; or hold the end back for it.
#[test]
fn an_open_request_is_an_answer_at_half_and_none_at_the_end() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.requests("10:15", "Oven");
    assert_eq!(desk.asks("10:30"), [""; 0]);
    assert_eq!(desk.asks("10:45").len(), 1);
}

/// Breaks: count the time of the member before for the one that took the row after; or pass over the second because the first
/// was asked.
#[test]
fn whoever_takes_a_row_that_was_let_go_has_the_whole_time() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    assert_eq!(desk.asks("10:38").len(), 1);
    let left = r#""name":"cook","row":"Oven","waits":[],"done":"","left":"","tried":"","known":"","changes":"""#;
    desk.logs("10:38", "left", left);
    desk.takes("10:50", "Oven");

    assert_eq!(desk.asks("11:09"), [""; 0]);
    assert!(
        desk.asks("11:10")[0]
            .starts_with("The time of T-0001/Oven is half over: 20 min used of 40 min")
    );
    assert!(
        desk.asks("11:30")[0]
            .starts_with("The time of T-0001/Oven is over: 40 min used of 40 min.")
    );
}

/// Breaks: give each row of one take its own time alone; or ask once for each of them.
#[test]
fn rows_taken_together_have_their_times_together() {
    let desk = Desk::kitchen(&[OVEN, DOOR]);
    desk.takes("10:00", "Oven");
    desk.takes("10:00", "Door");
    assert_eq!(desk.asks("10:39"), [""; 0]);
    let half = desk.asks("10:40");
    assert_eq!(half.len(), 1);
    assert!(
        half[0].starts_with(
            "The time of T-0001/Oven, T-0001/Door is half over: 40 min used of 1 h 20 min"
        ),
        "{half:?}"
    );
}

/// Breaks, each in turn: ask about a row that waits for another; one whose merged request waits to be seen live; or the time
/// that the owner's hold took; or forget over a hold that it was asked.
#[test]
fn nobody_is_asked_about_a_row_that_is_not_in_their_hands() {
    let waits = OVEN.replace("–", "Flour");
    let flour = "| Flour. mill | free (developer) | c.rs | – | 3 | open |";
    let desk = Desk::kitchen(&[&waits, flour]);
    desk.takes("10:00", "Oven");
    assert_eq!(desk.asks("11:00"), [""; 0], "it waits");

    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.requests("10:05", "Oven");
    desk.logs(
        "10:10",
        "settled",
        &format!(r#""url":"{URL}","state":"merged""#),
    );
    assert_eq!(desk.asks("11:00"), [""; 0], "it merged");

    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.holds("10:10");
    assert_eq!(desk.asks("11:00"), [""; 0], "the owner holds it");
    desk.lifts("11:00");
    assert_eq!(desk.asks("11:09"), [""; 0], "it had 19 minutes");
    assert_eq!(desk.asks("11:10").len(), 1);
    desk.holds("11:11");
    assert_eq!(desk.asks("11:12"), [""; 0]);
    desk.lifts("11:13");
    assert_eq!(desk.asks("11:14"), [""; 0], "it was asked before the hold");
}

/// Breaks: hold the review of a request from outside with the rest, or take the stop's time off its own; or go on with the
/// review of one of ours.
#[test]
fn a_stop_that_excepts_a_row_asks_on_about_the_review_of_a_request_from_outside() {
    let review = format!(
        "| Oven. {URL} | cook (took; was free (developer)) | review {URL} | – | 1 | open |"
    );
    let ours = Desk::kitchen(&[&review]);
    ours.takes("10:00", "Oven");
    ours.holds("10:01");
    assert_eq!(ours.asks("10:20"), [""; 0]);

    let theirs = Desk::kitchen(&[&review]);
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    theirs
        .tasks
        .append(TASK, &session(COOK), outside.into(), None)
        .unwrap();
    theirs.takes("10:00", "Oven");
    theirs.holds("10:01");
    assert_eq!(theirs.asks("10:20").len(), 1);
}

/// Break: go by the last take alone, and a member is asked about a row that the plan gave to another.
#[test]
fn nobody_is_asked_about_a_row_that_the_plan_gave_to_another() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    let plan = desk.task_file("plan.md");
    let given = fs::read_to_string(&plan).expect("the plan");
    let cell = OVEN.split('|').nth(2).expect("an owner");
    fs::write(&plan, given.replace(cell, " baker ")).expect("the plan");
    assert_eq!(desk.asks("11:00"), [""; 0]);
}

/// Break: ask at the first pass about the time that went before it.
#[test]
fn the_first_pass_asks_nobody() {
    let desk = Desk::new();
    desk.hire(COOK, "cook", "developer");
    let head =
        "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
    fs::write(desk.task_file("plan.md"), format!("{head}{OVEN}\n")).unwrap();
    desk.takes("10:00", "Oven");
    assert_eq!(desk.asks("12:00"), [""; 0]);
    assert_eq!(desk.asks("12:05"), [""; 0]);
}

/// Breaks: ask a member that works on something else, whom the question would only interrupt; or never ask it again.
#[test]
fn who_left_a_row_for_another_piece_is_asked_once_it_goes_on_there() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    let oven = "developer/work/T-0001/Oven";
    desk.works(&[(oven, COOK)], &[]);
    assert_eq!(desk.asks("10:20"), [""; 0]);
    desk.works(&[(oven, COOK)], &[(oven, COOK)]);
    let sent = desk.sends("10:21");
    let to: Vec<_> = sent.into_iter().flat_map(|(to, ..)| to).collect();
    assert_eq!(to, [oven], "it lies at the row");
}

/// Break: name both rows, and the question about a piece of two lies at neither.
#[test]
fn the_question_about_rows_taken_together_lies_at_the_first() {
    let desk = Desk::kitchen(&[OVEN, DOOR]);
    desk.takes("10:00", "Oven");
    desk.takes("10:00", "Door");
    let [oven, door] = ["developer/work/T-0001/Oven", "developer/work/T-0001/Door"];
    let both = [(oven, COOK), (door, COOK)];
    desk.works(&both, &both);
    let sent = desk.sends("10:40").into_iter();
    let to: Vec<_> = sent.flat_map(|(to, ..)| to).collect();
    assert_eq!(to, [oven]);
}

/// Breaks: ask a member at rest about its row; leave the question from before the rest open, or tell the lead that nobody answered
/// it; ask it no more once the rest ended; or count the rest as time used, also one that came and went between two passes.
#[test]
fn a_member_at_rest_is_asked_nothing_and_its_rest_is_no_time_used() {
    let desk = Desk::kitchen(&[OVEN]);
    desk.takes("10:00", "Oven");
    desk.rests_from("10:05", "cook");
    desk.ends_rest("10:15", "cook");
    assert_eq!(desk.asks("10:29"), [""; 0]);
    assert_eq!(
        desk.asks("10:30").len(),
        1,
        "half of its time without the rest"
    );
    assert_eq!(desk.asks("10:50").len(), 1, "all of it");
    assert_eq!(desk.open(COOK), 1);
    desk.rests_from("10:55", "cook");
    assert_eq!(desk.sends("11:05"), []);
    assert_eq!(desk.open(COOK), 0, "the question is taken back");
    assert_eq!(desk.sends("13:00"), []);
    desk.ends_rest("13:00", "cook");
    let again = desk.asks("13:05");
    assert!(
        matches!(&again[..], [one] if one.contains("50 min used of 40 min")),
        "{again:?}"
    );
}

/// Breaks: ask a lead at rest about the asks in its hands; count its rest for their time; or ask again of one that it was asked
/// about before the rest.
#[test]
fn a_lead_at_rest_is_asked_of_no_ask() {
    let desk = Desk::kitchen(&[]);
    desk.hire(CHEF, "chef", "team-lead");
    desk.hands(CHEF, "10:00", "M-200101");
    assert_eq!(desk.asks_of(CHEF, "10:15").len(), 1);
    let second = desk.hands(CHEF, "10:20", "M-200102");
    desk.rests_from("10:30", "chef");
    assert_eq!(desk.sends("11:30"), []);
    desk.ends_rest("11:30", "chef");
    assert_eq!(desk.sends("11:34"), []);
    let asked = desk.asks_of(CHEF, "11:35");
    let [asked] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert!(
        asked.contains(&format!("- {second} from baker, 15 min with you")),
        "{asked}"
    );
    assert!(!asked.contains("M-200101"), "{asked}");
}
