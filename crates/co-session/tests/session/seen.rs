//! A transcript's marks read pass by pass, each pass from the place the last one stopped at.

use std::fs;

use co_session::{
    conversation::Reads,
    mark::{
        Mark,
        Seen,
    },
    transcript::Transcript,
};

use crate::{
    asked::{
        CO,
        Fields,
    },
    company::{
        Company,
        LATER,
        NINE,
        Names,
        T,
        at,
        instant,
        uid,
    },
};

#[test]
fn a_pass_from_a_place_reads_only_the_bytes_past_it() {
    let company = Company::new();
    let peers: Vec<Fields> = (0..400)
        .map(|n| Fields::peer(&format!("x{n}"), T - 100.0 + f64::from(n)))
        .collect();
    company.say("dev-1", &peers);
    company.say("dev-1", &[Fields::cut("a", T)]);
    let transcript = Transcript::at(company.path("dev-1"));
    let first = transcript.seen(CO, None).expect("a pass");
    let before = fs::metadata(transcript.path())
        .expect("the transcript")
        .len();
    assert_eq!((first.names(), first.read), (vec![uid("a")], before));
    company.say(
        "dev-1",
        &[Fields::peer("x", T + 1.0), Fields::cut("b", T + 60.0)],
    );
    let grown = fs::metadata(transcript.path())
        .expect("the transcript")
        .len();
    let next = transcript.seen(CO, Some(first.seen)).expect("a pass");
    assert_eq!(
        (next.names(), next.read),
        (vec![uid("a"), uid("b")], grown - before)
    );
}

#[test]
fn a_pass_whose_place_no_longer_holds_reads_the_transcript_whole() {
    let company = Company::new();
    let transcript = Transcript::at(company.path("dev-1"));
    company.say("dev-1", &[Fields::peer("x", T + 1.0), Fields::cut("a", T)]);
    let first = transcript.seen(CO, None).expect("a pass");
    let anew = Fields::cut("b", T + 60.0).written() + "\n";
    for written in [anew.clone(), format!("{anew}{}\n", " ".repeat(2000))] {
        fs::write(transcript.path(), &written).expect("a transcript written anew");
        let next = transcript
            .seen(CO, Some(first.seen.clone()))
            .expect("a pass");
        assert_eq!(
            (next.names(), next.read),
            (vec![uid("b")], written.len() as u64)
        );
    }
}

#[test]
fn an_unfinished_last_line_is_read_each_pass_and_kept_once_it_ends() {
    let company = Company::new();
    let transcript = Transcript::at(company.path("dev-1"));
    company.raw("dev-1", &Fields::cut("a", T).written());
    let first = transcript.seen(CO, None).expect("a pass");
    assert_eq!((first.names(), first.seen.marks.len()), (vec![uid("a")], 0));
    let again = transcript.seen(CO, Some(first.seen)).expect("a pass");
    assert_eq!((again.names(), again.seen.marks.len()), (vec![uid("a")], 0));
    company.raw("dev-1", "\n");
    company.say("dev-1", &[Fields::cut("b", T + 60.0)]);
    let ended = transcript.seen(CO, Some(again.seen)).expect("a pass");
    assert_eq!(
        (ended.names(), ended.seen.marks.len()),
        (vec![uid("a"), uid("b")], 2)
    );
}

#[test]
fn a_removed_transcript_holds_no_marks() {
    let company = Company::new();
    let transcript = Transcript::at(company.path("dev-1"));
    company.say("dev-1", &[Fields::cut("a", T)]);
    let first = transcript.seen(CO, None).expect("a pass");
    fs::remove_file(transcript.path()).expect("a removed transcript");
    let gone = transcript.seen(CO, Some(first.seen)).expect("a pass");
    assert!(
        gone.marks().next().is_none() && gone.seen == Seen::default() && gone.read == 0
    );
}

#[test]
fn a_later_instant_opens_no_transcript_unchanged_since_an_earlier_one() {
    let mut company = Company::new();
    company.cut(&NINE);
    company.restart("dev-1", &[]);
    let Some(Mark::Cut(cut)) = company.marks("dev-1").pop() else {
        panic!("a marker");
    };
    let staff = company.staff(&[]);
    let kept = Reads::default();
    let read = |kept: &Reads| {
        let cuts = staff.at(instant(LATER), kept);
        (cuts.stopped("dev-1").is_none(), cuts.together(&cut).len())
    };
    assert_eq!(read(&kept), (true, NINE.len()));
    company.unreadable();
    assert_eq!(read(&kept), (true, NINE.len()));
}

#[test]
fn a_later_instant_opens_no_transcript_of_a_member_whose_person_s_stop_stands() {
    let mut company = Company::new();
    company.stop("dev-1", T);
    company.restart("dev-1", &[Fields::peer("after", T + 60.0)]);
    let staff = company.staff(&[]);
    let kept = Reads::default();
    let read = |kept: &Reads| {
        let cuts = staff.at(instant(LATER), kept);
        let stands = cuts.stopped("dev-1").map(|stop| stop.line(str::to_owned));
        (stands, cuts.judge("dev-1", str::to_owned).line)
    };
    let first = read(&kept);
    assert!(
        first
            .0
            .as_deref()
            .is_some_and(|line| line.contains("stands")),
        "a person's stop stands"
    );
    company.unreadable();
    assert_eq!(read(&kept), first);
}

#[test]
fn a_later_instant_reads_a_grown_transcript_only_past_where_an_earlier_one_stopped() {
    let mut company = Company::new();
    let first = company.path("dev-1");
    let peers: Vec<Fields> = (0..3)
        .map(|n| Fields::peer(&format!("x{n}"), T + 1.0))
        .collect();
    company.say("dev-1", &[Fields::cut("a", T)]);
    company.say("dev-1", &peers);
    company.restart("dev-1", &[]);
    let current = Transcript::at(company.path("dev-1"));
    let kept = Reads::default();
    let names = |kept: &Reads| -> Vec<String> {
        let marks = current
            .marks(CO, kept, instant(LATER))
            .expect("readable marks");
        marks
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Cut(cut) => Some(cut.uuid),
                Mark::Unparsed(_) => None,
            })
            .collect()
    };
    assert_eq!(names(&kept), vec![uid("a")]);
    company.rewrite(
        &first,
        &[(uid("a"), uid("b")), (uid("dev-1 first"), uid("other"))],
    );
    company.write(&first, &[Fields::cut("c", T + 60.0)], "");
    assert_eq!(names(&kept), vec![uid("a"), uid("c")]);
}

#[test]
fn a_transcript_rewritten_to_the_same_length_is_read_whole() {
    let company = Company::new();
    let peers: Vec<Fields> = (0..3)
        .map(|n| Fields::peer(&format!("x{n}"), T + 1.0))
        .collect();
    company.say("dev-1", &[Fields::cut("a", T)]);
    company.say("dev-1", &peers);
    let transcript = Transcript::at(company.path("dev-1"));
    let kept = Reads::default();
    let names = |kept: &Reads| -> Vec<String> {
        let marks = transcript
            .marks(CO, kept, instant(LATER))
            .expect("readable marks");
        marks
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Cut(cut) => Some(cut.uuid),
                Mark::Unparsed(_) => None,
            })
            .collect()
    };
    assert_eq!(names(&kept), vec![uid("a")]);
    company.rewrite(&company.path("dev-1"), &[(uid("a"), uid("b"))]);
    assert_eq!(names(&kept), vec![uid("b")]);
}

#[test]
fn a_later_instant_reads_a_grown_conversation_s_prompts_only_past_where_an_earlier_one_stopped()
 {
    let company = Company::new();
    company.stop("dev-1", T);
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 60.0)]);
    let peers: Vec<Fields> = (0..3)
        .map(|n| Fields::peer(&format!("x{n}"), T + 61.0))
        .collect();
    company.say("dev-1", &peers);
    let staff = company.staff(&[]);
    let kept = Reads::default();
    let stands = |kept: &Reads| staff.at(instant(LATER), kept).stopped("dev-1").is_some();
    assert!(!stands(&kept), "a person's words after the stop");
    company.rewrite(&company.path("dev-1"), &[(at(T + 60.0), at(T - 60.0))]);
    company.say("dev-1", &[Fields::peer("later", T + 120.0)]);
    assert!(
        !stands(&kept),
        "the words read before the place stand as read"
    );
}
