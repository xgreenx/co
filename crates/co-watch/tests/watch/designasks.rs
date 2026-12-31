//! The question about the design of a request, which is answered before its architect is called.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    Decision,
    Presence,
    PullRequestRef,
    Refusal,
    Sha,
    ShapeAsked,
};
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_ledger::reviews::ReviewStands;
use co_store::roster::Change;
use co_watch::{
    calls::{
        Design,
        KnowsDesigns,
        WaitsForDesign,
    },
    designasks::{
        AsksDesigns,
        Came,
        DesignAsks,
        Unwritten,
        Work,
    },
    duty::{
        Duty as _,
        Passed,
    },
};

use crate::calls::{
    ARCHITECT,
    AUTHOR,
    DESIGN,
    FIRST,
    LEAD,
    NEXT,
    PASSED,
    READY,
    Seats,
    Told,
};

/// Another architect.
const OTHER: &str = "local_other-architect";
const LINE: &str = "- **What was asked about its design:** the answer.";

/// The questions of one request, and what the tasks hold of them.
#[derive(Default)]
struct Questions {
    /// How many were asked.
    asked: Mutex<usize>,
    /// How many events do not write yet.
    unwritable: Mutex<usize>,
    /// What was written, in its order.
    written: Mutex<Vec<ShapeAsked>>,
    /// Whether the question ends without an answer.
    fails: bool,
    /// What a member's question brings while the daemon's waits for its turn.
    beside: Mutex<Option<ShapeAsked>>,
}

impl KnowsDesigns for Questions {
    fn design(&self, _: &str, _: &PullRequestRef, _: &Sha) -> Design {
        match self.written.lock().unwrap().last() {
            Some(told) => Design::Told(match &told.failed {
                Some(why) => format!("{LINE} {why}"),
                None => LINE.to_owned(),
            }),
            None => Design::Waits,
        }
    }
}

impl AsksDesigns for Questions {
    fn ask(&self, of: &WaitsForDesign) -> Came {
        if let Some(beside) = self.beside.lock().unwrap().take() {
            self.note_all(beside);
            return Came::Stood;
        }
        *self.asked.lock().unwrap() += 1;
        let asked = match self.fails {
            true => self.unanswered(of, "it broke"),
            false => self.answer(of),
        };
        Came::Asked(Unwritten { asked, turn: None })
    }

    fn unanswered(&self, _: &WaitsForDesign, why: &str) -> ShapeAsked {
        ShapeAsked {
            row: "Menu".to_owned(),
            pr: None,
            head: None,
            seconds: 1,
            answer: None,
            failed: Some(why.to_owned()),
        }
    }

    fn note(&self, _: &WaitsForDesign, asked: &ShapeAsked) -> Result<(), Refusal> {
        let mut unwritable = self.unwritable.lock().unwrap();
        if *unwritable > 0 {
            *unwritable -= 1;
            return Err(Refusal::new("the store is taken"));
        }
        self.written.lock().unwrap().push(asked.clone());
        Ok(())
    }
}

/// The seats of a request that needs an architect, whose design is asked about by `questions`.
struct Bench {
    seats: Seats,
    questions: Arc<Questions>,
    duty: DesignAsks,
}

impl Bench {
    fn of(told: Told, questions: Questions) -> Bench {
        let mut seats = Seats::of(Told {
            file: DESIGN,
            ..told
        });
        let questions = Arc::new(questions);
        seats.duty.designs = questions.clone();
        let duty = Bench::duty(&seats, &questions);
        Bench {
            seats,
            questions,
            duty,
        }
    }

    fn duty(seats: &Seats, questions: &Arc<Questions>) -> DesignAsks {
        DesignAsks {
            board: seats.duty.board.clone(),
            news: seats.duty.news.clone(),
            asks: questions.clone(),
            work: Work::default(),
        }
    }

    /// The daemon ended and started: what the duty held in memory is gone.
    fn anew(&mut self) {
        self.duty = Bench::duty(&self.seats, &self.questions);
    }

    /// One turn of the duty that has them asked.
    fn asks(&mut self) {
        let passed = self.seats.desk.duties.turn(&mut self.duty);
        assert_eq!(passed, Passed::Told(Vec::new()));
    }

    fn asked(&self) -> usize {
        *self.questions.asked.lock().unwrap()
    }

    fn written(&self) -> Vec<Option<String>> {
        let written = self.questions.written.lock().unwrap();
        written.iter().map(|told| told.failed.clone()).collect()
    }
}

/// Breaks: call the architect at once; tell the others what was asked; or ask again at the next look or commit.
#[test]
fn an_architect_is_called_once_the_question_is_answered_and_its_ask_says_so() {
    let mut bench = Bench::of(READY, Questions::default());
    assert_eq!(bench.seats.called(), [FIRST, LEAD]);
    let waits = bench.seats.duty.board.waiting();
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].pr.to_string(), URL);
    bench.asks();
    assert_eq!(bench.asked(), 0, "the start is written down first");
    bench.asks();
    bench.asks();
    bench.asks();
    assert_eq!(bench.asked(), 1, "the calls were not looked at again yet");
    assert_eq!(bench.seats.called(), [ARCHITECT]);
    let ask = bench.seats.take(ARCHITECT, Some(URL)).unwrap();
    assert!(ask.ends_with(&format!("\n{LINE}")), "{ask}");
    let ask = bench.seats.take(FIRST, Some(URL)).unwrap();
    assert!(!ask.contains(LINE), "{ask}");
    bench.seats.github(Told { sha: NEXT, ..READY });
    bench.seats.called();
    bench.asks();
    bench.asks();
    assert_eq!(bench.asked(), 1);
}

/// Breaks: write a second event for an answer that a member got; or leave the seat waiting for one of the daemon's own.
#[test]
fn an_answer_that_a_member_got_meanwhile_opens_the_seat() {
    let mut bench = Bench::of(READY, Questions::default());
    bench.seats.called();
    let of = bench.seats.duty.board.waiting().remove(0);
    let beside = bench.questions.answer(&of);
    *bench.questions.beside.lock().unwrap() = Some(beside);
    bench.asks();
    bench.asks();
    bench.asks();
    assert_eq!((bench.asked(), bench.written()), (0, vec![None]));
    assert_eq!(bench.seats.called(), [ARCHITECT]);
}

/// Break: let the seat wait for an answer that does not come.
#[test]
fn a_question_that_fails_opens_the_seat() {
    let mut bench = Bench::of(
        READY,
        Questions {
            fails: true,
            ..Questions::default()
        },
    );
    bench.seats.called();
    bench.asks();
    bench.asks();
    assert_eq!(bench.written(), [Some("it broke".to_owned())]);
    assert_eq!(bench.seats.called(), [ARCHITECT]);
    let ask = bench.seats.take(ARCHITECT, Some(URL)).unwrap();
    assert!(ask.contains("it broke"), "{ask}");
}

/// Breaks: count no start, and each restart pays for another question; or leave the seat waiting after the last one.
#[test]
fn a_question_that_the_daemon_s_end_cuts_twice_opens_the_seat() {
    let mut bench = Bench::of(READY, Questions::default());
    bench.seats.called();
    for _ in 0..2 {
        bench.asks();
        assert_eq!(bench.written(), []);
        bench.anew();
    }
    bench.asks();
    assert_eq!(bench.asked(), 0);
    let why = "the daemon ended in the middle of the question each time";
    assert_eq!(bench.written(), [Some(why.to_owned())]);
    assert_eq!(bench.seats.called(), [ARCHITECT]);
}

/// Break: wait on where the store takes no event.
#[test]
fn an_answer_that_does_not_write_opens_the_seat_without_it() {
    let mut bench = Bench::of(
        READY,
        Questions {
            unwritable: Mutex::new(3),
            ..Questions::default()
        },
    );
    bench.seats.called();
    bench.asks();
    bench.asks();
    assert_eq!(bench.seats.called(), [""; 0]);
    let now = "2026-12-17T10:05:00Z".parse().unwrap();
    assert!(bench.duty.next(now) > Some(now), "not upon the last try");
    bench.asks();
    bench.asks();
    assert_eq!((bench.asked(), bench.written()), (1, Vec::new()));
    assert_eq!(bench.seats.called(), [ARCHITECT]);
    let ask = bench.seats.take(ARCHITECT, Some(URL)).unwrap();
    assert!(!ask.contains(LINE), "{ask}");
}

/// Breaks: leave the waiting seat out of what a request lacks, and its team lead is asked about the other one alone; or
/// count it as one that nobody takes.
#[test]
fn a_request_that_waits_for_the_answer_alone_is_no_ask_of_the_lead() {
    let mut bench = Bench::of(PASSED, Questions::default());
    bench.seats.verdict(LEAD, "team-lead", Decision::Approve);
    assert_eq!(bench.seats.called(), [FIRST]);
    bench.seats.desk.at("2026-12-17T10:35:00Z");
    assert_eq!(bench.seats.called(), [""; 0], "two seats are left");
    bench.seats.verdict(FIRST, "developer", Decision::Approve);
    for at in ["2026-12-17T10:40:00Z", "2026-12-17T11:40:00Z"] {
        bench.seats.desk.at(at);
        assert_eq!(bench.seats.called(), [""; 0], "{at}");
    }
    bench.asks();
    bench.asks();
    assert_eq!(bench.seats.called(), [ARCHITECT]);
}

/// Break: have a seat wait whose architect was called before.
#[test]
fn a_seat_that_was_called_already_stays_called() {
    let mut bench = Bench::of(READY, Questions::default());
    let answered = bench.questions.answer(&WaitsForDesign {
        pr: URL.parse().unwrap(),
        task: String::new(),
        author: String::new(),
    });
    bench.questions.note_all(answered);
    assert_eq!(bench.seats.called(), [ARCHITECT, FIRST, LEAD]);
    bench.questions.written.lock().unwrap().clear();
    assert_eq!(bench.seats.called(), [""; 0]);
    assert_eq!(bench.seats.duty.board.waiting(), []);
    bench.seats.take(ARCHITECT, Some(URL)).unwrap();
}

/// Break: have the seat wait of an architect who judged the request before the question was answered.
#[test]
fn an_architect_who_judged_the_request_before_is_called_at_once_after_a_push() {
    let mut bench = Bench::of(READY, Questions::default());
    assert_eq!(bench.seats.called(), [FIRST, LEAD]);
    bench
        .seats
        .verdict(ARCHITECT, "architect", Decision::Changes);
    assert_eq!(bench.seats.called(), [""; 0]);
    bench.seats.github(Told {
        sha: NEXT,
        file: DESIGN,
        ..READY
    });
    assert!(bench.seats.called().contains(&ARCHITECT.to_owned()));
    assert_eq!(bench.seats.duty.board.waiting(), []);
}

/// Breaks: offer the seat to an architect whose turn ends while it waits; or keep it from that architect after the answer.
#[test]
fn an_architect_whose_turn_ends_hears_of_the_seat_once_the_question_is_answered() {
    let mut bench = Bench::of(READY, Questions::default());
    bench.seats.is(ARCHITECT, "architect", Presence::Working);
    bench.seats.desk.hire(OTHER, "dry-other", "architect");
    bench.seats.is(OTHER, "architect", Presence::Idle);
    bench.seats.called();
    bench.seats.desk.at("2026-12-17T10:08:00Z");
    assert_eq!(bench.seats.hears(ARCHITECT), None);
    bench.asks();
    bench.asks();
    assert_eq!(bench.seats.called(), [OTHER]);
    bench.seats.desk.at("2026-12-17T10:12:00Z");
    assert!(bench.seats.hears(ARCHITECT).is_some());
}

/// Break: say of a waiting seat that it opened at the last look.
#[test]
fn a_waiting_seat_says_since_when_it_is_open() {
    let mut bench = Bench::of(READY, Questions::default());
    let since = |bench: &Bench| {
        let shown = bench.seats.duty.board.seats(&pull(URL)).unwrap().seats;
        shown.iter().find(|seat| seat.waits).unwrap().since
    };
    bench.seats.called();
    let first = since(&bench);
    bench.seats.desk.at("2026-12-17T10:08:00Z");
    bench.seats.called();
    assert_eq!(since(&bench), first);
}

/// Break: ask about all that wait at once, on a day when many requests become ready.
#[test]
fn three_questions_are_asked_side_by_side_and_the_next_one_after_them() {
    let mut bench = Bench::of(READY, Questions::default());
    let told = Told {
        file: DESIGN,
        ..READY
    };
    bench.seats.requests_like(&told, AUTHOR, 10..=12);
    bench.seats.called();
    assert_eq!(bench.seats.duty.board.waiting().len(), 4);
    bench.asks();
    bench.asks();
    assert_eq!(bench.asked(), 3);
    bench.asks();
    assert_eq!(bench.asked(), 4);
}

impl Questions {
    fn answer(&self, of: &WaitsForDesign) -> ShapeAsked {
        ShapeAsked {
            answer: Some("Main object: none".to_owned()),
            failed: None,
            ..self.unanswered(of, "")
        }
    }

    fn note_all(&self, asked: ShapeAsked) {
        self.written.lock().unwrap().push(asked);
    }
}

/// Breaks: give the seat to nobody while it waits; or pay for the question once somebody reads.
#[test]
fn a_waiting_seat_can_be_taken_and_is_asked_about_no_more() {
    let mut bench = Bench::of(READY, Questions::default());
    bench.seats.called();
    let shown = bench.seats.duty.board.seats(&pull(URL));
    let shown: Vec<String> = shown
        .unwrap()
        .seats
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        shown
            .iter()
            .any(|seat| seat.contains("called once the question")),
        "{shown:?}"
    );
    bench.asks();
    bench.seats.take(ARCHITECT, Some(URL)).unwrap();
    bench.seats.called();
    bench.asks();
    bench.asks();
    assert_eq!((bench.asked(), bench.written()), (0, Vec::new()));
    assert_eq!(bench.seats.open(ARCHITECT), 1);
}

/// Breaks: ask while the work is stopped, also by a stop that lets other work go on; count the question that a stop
/// kept back as one that was cut; or show the page that the seat waits for its answer meanwhile.
#[test]
fn a_stop_of_the_work_starts_no_question() {
    let mut bench = Bench::of(READY, Questions::default());
    bench.seats.called();
    assert_eq!(
        bench.seats.stands("architect"),
        ReviewStands::WaitsForDesign
    );
    bench.asks();
    let at = "2026-12-17T10:05:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .into();
    let held = |entry: &str, except: &[&str]| Change::Held {
        at,
        entry: entry.into(),
        words: "stop".into(),
        except: except.iter().map(|&task| task.to_owned()).collect(),
    };
    let lifted = |entry: &str| Change::Lifted {
        at,
        entry: entry.into(),
        words: "go on".into(),
        stops: None,
    };
    let desk = &bench.seats.desk;
    desk.roster(held("u-1", &[]), "staff hold");
    assert_eq!(desk.duties.turn(&mut bench.duty), Passed::Held);
    desk.roster(lifted("u-2"), "staff lift");
    desk.roster(held("u-3", &["T-0999"]), "staff hold");
    for _ in 0..3 {
        bench.seats.called();
        bench.asks();
    }
    assert_eq!((bench.asked(), bench.written()), (0, Vec::new()));
    assert_eq!(bench.seats.stands("architect"), ReviewStands::Stopped);
    bench.seats.desk.roster(lifted("u-4"), "staff lift");
    bench.seats.called();
    bench.asks();
    bench.anew();
    bench.asks();
    bench.asks();
    assert_eq!((bench.asked(), bench.written()), (1, vec![None]));
}
