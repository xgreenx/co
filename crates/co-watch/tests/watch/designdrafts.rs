//! The drafts of a design: who hands one in, who sees it when, and what goes out.

use std::sync::Arc;

use co_core::Presence;
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_messages::{
    answer::Answer,
    messages::record::{
        PrHold,
        PrUnhold,
        Record,
    },
};
use co_store::roster::Change;
use co_watch::{
    calls::CallNews,
    designdrafts::{
        DesignDrafts,
        DraftText,
        HandIn,
        HandInRoute,
        Handed,
    },
    duty::Passed,
};

use crate::calls::{
    ARCHITECT,
    DRAFT,
    FIRST,
    LEAD,
    SECOND,
    Seats,
    asking,
};

/// Words that stand in a draft alone.
const OURS: &str = "One table of dishes.";
const THEIRS: &str = "Two tables, joined.";

fn draft(text: &str) -> Handed {
    Handed::Draft(text.to_owned().try_into().unwrap())
}

impl Seats {
    /// A design that calls an architect and a developer from `at` on, each of whom took the seat.
    fn designing(at: &str) -> Seats {
        let mut seats = Seats::called_for(at);
        seats.turn();
        for member in [ARCHITECT, FIRST] {
            seats.take(member, Some(URL)).unwrap();
        }
        seats
    }

    /// The same, whose seats nobody took.
    fn called_for(at: &str) -> Seats {
        Seats::of(DRAFT).calling_at(at)
    }

    /// These, called for a design from `at` on.
    fn calling_at(self, at: &str) -> Seats {
        let seats = self;
        seats.desk.at(at);
        seats.desk.tasks.clock().set(at.parse().unwrap());
        seats.calls_designers();
        seats
    }

    /// What `member` hears when they hand in `handed`.
    fn hand_in(&self, member: &str, handed: Handed) -> Result<String, String> {
        let hand_in = HandIn {
            pr: pull(URL),
            handed,
        };
        let drafts = &*self.duty.drafts;
        Answer::<HandInRoute>::answer(drafts, &asking(member), hand_in)
            .map(|are| are.to_string())
            .map_err(|refusal| refusal.to_string())
    }

    /// One pass of the drafts' duty at `now`: whom it told, by name, and the words.
    fn sent(&self, now: &str) -> Vec<(String, String)> {
        let woken = self.wakes(now).into_iter();
        woken.map(|(to, _, text)| (to, text)).collect()
    }

    /// The same, with whether each wakes its reader.
    fn wakes(&self, now: &str) -> Vec<(String, bool, String)> {
        self.desk.at(now);
        let mut duty = DesignDrafts {
            drafts: Arc::clone(&self.duty.drafts),
            room: Arc::clone(&self.desk.room),
            next: None,
        };
        let Passed::Told(ids) = self.desk.duties.turn(&mut duty) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        let mut sent: Vec<_> = sent
            .map(|sent| (sent.to.join(" "), sent.prompts(), sent.text))
            .collect();
        sent.sort();
        sent
    }

    /// The architect's draft alone goes out, 30 minutes after [`LET_GO`] and not before.
    fn goes_out_after_let_go(&self) {
        assert_eq!(self.sent("2026-12-20T12:29:00Z"), []);
        let sent = self.sent("2026-12-20T12:30:00Z");
        let to: Vec<&str> = sent.iter().map(|(to, _)| to.as_str()).collect();
        assert_eq!(to, [ARCHITECT, LEAD]);
    }

    /// The daemon starts anew over what it kept.
    fn starts_anew(&mut self) {
        self.duty.drafts = Arc::new(Seats::drafts(
            &self.desk,
            &self.duty.staff,
            &self.duty.board,
            &CallNews::of(Arc::clone(&self.desk.room)),
        ));
    }
}

const CALLED: &str = "2026-12-20T10:00:00Z";
const SOON: &str = "2026-12-20T10:05:00Z";
const BEFORE_THE_END: &str = "2026-12-20T10:29:00Z";
const AT_THE_END: &str = "2026-12-20T10:30:00Z";
/// When a stop or a hold ends that began before the end.
const LET_GO: &str = "2026-12-20T12:00:00Z";

/// Break: go by today's half an hour where the settings say another time, in when the drafts go out or in what the call says.
#[test]
fn the_settings_say_when_the_drafts_go_out() {
    let mut seats = Seats::waiting(DRAFT, "draft = \"50m\"").calling_at(CALLED);
    seats.turn();
    let mut said = String::new();
    for member in [ARCHITECT, FIRST] {
        said += &seats.take(member, Some(URL)).unwrap();
    }
    said.extend(seats.turn().into_iter().map(|(_, text)| text));
    assert!(said.contains("50 minutes after the call"), "{said}");
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    assert_eq!(seats.sent("2026-12-20T10:49:00Z"), []);
    assert_ne!(seats.sent("2026-12-20T10:50:00Z"), []);
}

/// Breaks: take a draft from a member who has no seat of the design; take a second one, or one after the others went out;
/// or answer with more than how many are in.
#[test]
fn a_draft_is_kept_and_shown_to_nobody() {
    let seats = Seats::designing(CALLED);
    seats.second("dry-second", Presence::Idle);

    assert_eq!(
        seats.hand_in(ARCHITECT, draft(OURS)).unwrap(),
        "1 of 2 are in"
    );
    assert_eq!(seats.sent(SOON), [], "nobody hears of a draft alone");

    for (member, why) in [
        (SECOND, "waits for no draft of yours"),
        (LEAD, "waits for no draft of yours"),
        (ARCHITECT, "nobody changes theirs"),
    ] {
        let refused = seats.hand_in(member, draft(THEIRS)).unwrap_err();
        assert!(refused.contains(why), "{member}: {refused}");
        assert!(!refused.contains(OURS), "{member}: {refused}");
    }
    let shown = seats.duty.board.seats(&pull(URL)).unwrap();
    assert!(!format!("{shown:?}").contains(OURS), "{shown:?}");

    seats.hand_in(FIRST, draft(THEIRS)).unwrap();
    let sent = seats.sent(SOON);
    assert!(sent.iter().all(|(_, text)| text.contains(OURS)), "{sent:?}");
}

/// Breaks: wait for the time though all are in; send once more after a restart, or at the next pass; or keep silent about
/// who writes the design.
#[test]
fn all_drafts_go_out_once_as_soon_as_the_last_is_in() {
    let mut seats = Seats::designing(CALLED);
    seats.hand_in(FIRST, draft(THEIRS)).unwrap();
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    seats.starts_anew();

    let woken = seats.wakes(SOON);

    let to: Vec<_> = woken.iter().map(|(to, wakes, _)| (&**to, *wakes)).collect();
    assert_eq!(to, [(ARCHITECT, true), (FIRST, false)], "its writer has it");
    let sent = woken.into_iter().map(|(to, _, text)| (to, text));
    let sent: Vec<(String, String)> = sent.collect();
    for (_, text) in &sent {
        for words in [
            OURS,
            THEIRS,
            "2 of 2 are in",
            "dry-architect writes `design.md`",
        ] {
            assert!(text.contains(words), "{words}: {text}");
        }
    }
    seats.starts_anew();
    assert_eq!(seats.sent(AT_THE_END), []);
}

/// Breaks: hold the drafts back until the last role answered; leave out who is missing; ask the lead though two are in, or
/// ask them twice; or take a draft after the others went out.
#[test]
fn the_drafts_go_out_when_their_time_is_over() {
    let mut seats = Seats::designing(CALLED);
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    assert_eq!(seats.sent(BEFORE_THE_END), []);

    let sent = seats.sent(AT_THE_END);

    let to: Vec<&str> = sent.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [ARCHITECT, LEAD]);
    for (_, text) in &sent {
        assert!(text.contains("1 of 2 are in"), "{text}");
        assert!(text.contains("None came from the developer"), "{text}");
    }
    assert!(
        sent[1].1.contains("Is one draft enough for the design"),
        "{}",
        sent[1].1
    );
    let late = seats.hand_in(FIRST, draft(THEIRS)).unwrap_err();
    assert!(late.contains("went out at"), "{late}");
    seats.starts_anew();
    assert_eq!(seats.sent("2026-12-20T11:30:00Z"), []);
}

/// A pass that began before a draft came gives the seat to another member of the role. Break: take a second draft of one
/// role, and it stands beside the first as if a role more had been called.
#[test]
fn a_role_hands_in_one_draft_whoever_has_its_seat() {
    let seats = Seats::designing(CALLED);
    seats.second("dry-second", Presence::Idle);
    seats.hand_in(FIRST, draft(OURS)).unwrap();
    let board = &seats.duty.board;
    let mut followed = board.seats(&pull(URL)).unwrap();
    for seat in &mut followed.seats {
        if seat.to.as_deref() == Some(FIRST) {
            seat.to = Some(SECOND.to_owned());
        }
    }
    let author = followed.author.clone();
    board.show(
        [(pull(URL).into(), followed)].into(),
        [(pull(URL), author)].into(),
    );

    let refused = seats.hand_in(SECOND, draft(THEIRS)).unwrap_err();

    assert!(refused.contains("waits for no draft of yours"), "{refused}");
    assert_eq!(
        seats.hand_in(ARCHITECT, draft(THEIRS)).unwrap(),
        "2 of 2 are in"
    );
}

/// Breaks: send the drafts of a design whose row a stop holds; lose them, and nobody hears once it ends; or count the time
/// of the stop, and the drafts are closed before anybody could hand one in.
#[test]
fn a_stop_of_its_row_ends_before_its_time_begins() {
    let seats = Seats::designing(CALLED);
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    let at = SOON.parse::<jiff::Timestamp>().unwrap().into();
    let held = Change::Held {
        at,
        entry: "u-1".into(),
        words: "every task but one".into(),
        except: ["T-0999".to_owned()].into(),
    };
    seats.desk.roster(held, "staff hold");
    assert_eq!(seats.sent(AT_THE_END), []);

    let lifted = Change::Lifted {
        at: LET_GO.parse::<jiff::Timestamp>().unwrap().into(),
        entry: "u-2".into(),
        words: "go on".into(),
        stops: None,
    };
    seats.desk.roster(lifted, "staff lift");
    seats.goes_out_after_let_go();
}

/// The lead's hold of the request from [`SOON`] on, for the finding of `finder`.
fn held(finder: Option<&str>) -> Record {
    Record::PrHeld(PrHold {
        pr: pull(URL),
        by: LEAD.into(),
        at: SOON.parse::<jiff::Timestamp>().unwrap().into(),
        reason: "The goal is wrong.".into(),
        finder: finder.map(str::to_owned),
    })
}

/// The end of [`held`] at `at`.
fn let_go(finder: Option<&str>, at: &str) -> Record {
    Record::PrUnheld(PrUnhold {
        pr: pull(URL),
        holder: LEAD.into(),
        finder: finder.map(str::to_owned),
        yes: None,
        by: LEAD.into(),
        at: at.parse::<jiff::Timestamp>().unwrap().into(),
    })
}

/// The same of a request that a member holds for a finding.
#[test]
fn a_hold_of_its_request_for_a_finding_ends_before_its_time_begins() {
    let seats = Seats::designing(CALLED);
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    seats.desk.room.add(vec![held(Some(LEAD))]).unwrap();
    assert_eq!(seats.sent(AT_THE_END), []);

    let end = let_go(Some(LEAD), LET_GO);
    seats.desk.room.add(vec![end]).unwrap();
    seats.goes_out_after_let_go();
}

/// Breaks: keep the drafts back under a hold that stops the merge alone; or begin their time anew as it ends.
#[test]
fn a_hold_that_stops_the_merge_alone_keeps_no_draft_back() {
    let ended = let_go(None, BEFORE_THE_END);
    for holds in [vec![held(None)], vec![held(None), ended]] {
        let seats = Seats::designing(CALLED);
        seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
        seats.desk.room.add(holds).unwrap();
        assert_ne!(seats.sent(AT_THE_END), []);
    }
}

/// Break: keep a draft, or a reason for none, that holds a credential.
#[test]
fn a_draft_with_a_credential_is_refused() {
    let seats = Seats::designing(CALLED);
    let words = "The password is hunter2.";
    let why = Handed::Nothing(words.to_owned().try_into().unwrap());
    for handed in [draft(words), why] {
        let refused = seats.hand_in(ARCHITECT, handed).unwrap_err();
        assert!(refused.contains("holds a credential"), "{refused}");
        assert!(!refused.contains("hunter2"), "{refused}");
    }
    assert_eq!(
        seats.hand_in(ARCHITECT, draft(OURS)).unwrap(),
        "1 of 2 are in"
    );
}

/// Break: ask the lead for a second draft alone, and nobody writes a design whose drafts are all by others.
#[test]
fn the_lead_names_who_writes_where_no_architect_drafted() {
    let mut seats = Seats::called_for(CALLED);
    seats.calls_designer("team-lead");
    seats.turn();
    for (member, text) in [(FIRST, OURS), (LEAD, THEIRS)] {
        seats.take(member, Some(URL)).unwrap();
        seats.hand_in(member, draft(text)).unwrap();
    }

    let sent = seats.sent(AT_THE_END);

    let asks = |(to, text): &&(String, String)| {
        to == LEAD && text.contains("Who writes the design")
    };
    assert_eq!(sent.iter().filter(asks).count(), 1, "{sent:?}");
}

/// Breaks: count a reason as a draft, and nobody is asked who writes the design; or send the reason to nobody.
#[test]
fn a_reason_for_no_draft_is_in_and_is_no_draft() {
    let seats = Seats::designing(CALLED);
    let why = Handed::Nothing("I built the old one.".to_owned().try_into().unwrap());
    seats.hand_in(ARCHITECT, why).unwrap();
    assert_eq!(
        seats.hand_in(FIRST, draft(THEIRS)).unwrap(),
        "2 of 2 are in"
    );

    let sent = seats.sent(SOON);

    let to: Vec<&str> = sent.iter().map(|(to, _)| to.as_str()).collect();
    assert_eq!(to, [ARCHITECT, FIRST, LEAD]);
    let all =
        |(_, text): &(String, String)| text.contains("No draft: I built the old one.");
    assert!(sent.iter().all(all), "{sent:?}");
    assert!(sent[2].1.contains("Who writes the design"), "{}", sent[2].1);
}

/// Breaks: call the role again whose draft is in, once the time of its reader is over; or call a role for a draft after
/// all went out.
#[test]
fn a_role_whose_draft_is_in_is_called_no_more() {
    let mut seats = Seats::called_for(CALLED);
    seats.turn();
    seats.take(ARCHITECT, Some(URL)).unwrap();
    seats.hand_in(ARCHITECT, draft(OURS)).unwrap();
    seats.desk.at(BEFORE_THE_END);
    seats.turn();
    let open = |seats: &Seats| -> Vec<String> {
        let shown = seats.duty.board.seats(&pull(URL));
        let seats = shown.into_iter().flat_map(|shown| shown.seats);
        seats.flat_map(|seat| seat.group).collect()
    };
    assert_eq!(open(&seats), ["developer"]);
    assert_eq!(seats.open(ARCHITECT), 0, "their ask is over");

    seats.sent(AT_THE_END);
    seats.turn();
    assert_eq!(open(&seats), Vec::<String>::new());
}

/// Breaks: let a draft be as long as its writer likes, and nobody reads five of them; or count the answers to the points of
/// the owner.
#[test]
fn a_draft_has_at_most_25_lines() {
    let of = |lines: usize| DraftText::try_from("a line\n\n".repeat(lines));
    assert!(of(DraftText::LINES).is_ok());
    assert!(of(DraftText::LINES + 1).is_err());
    let answers = "- P-0001.1=as asked\n".repeat(DraftText::LINES);
    let long = "a line\n".repeat(DraftText::LINES) + &answers;
    assert!(DraftText::try_from(long).is_ok(), "an answer is no line");
    assert!(
        DraftText::try_from(answers).is_err(),
        "answers alone are no draft"
    );
    assert!(DraftText::try_from(" \n ".to_owned()).is_err());
    assert!(DraftText::try_from("a".repeat(4_001)).is_err());
}
