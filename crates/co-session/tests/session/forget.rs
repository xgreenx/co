//! The read-state a restarted daemon need not keep is let go. A sibling silent past the retain window and holding no marks is
//! in no conversation of `Conversations::of`, and `Reads::forget_stale` lets its ids go, by the one window;
//! `Transcript::marks` asks each sibling for its marks whatever its age, and for the ids of those alone that hold some, so
//! no id is dropped that is still asked for. A sibling that holds marks is asked about however long it is silent, and its
//! ids stay, so a stop that stands only in it is never lost.

use std::{
    fs,
    sync::atomic::{
        AtomicBool,
        Ordering,
    },
    thread,
};

use co_session::{
    conversation::{
        Conversations,
        Reads,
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
        T,
        instant,
    },
};

/// Days in seconds after `START`, well past `SINCE` so the window does not floor there.
const DAY: f64 = 24.0 * 60.0 * 60.0;

/// The ids section of the saved reads, and the marks section: the form is `{"marks":[…],"ids":[…],"heard":[…]}`.
fn section(text: &str, key: &str, next: &str) -> String {
    text.split_once(&format!("\"{key}\":"))
        .and_then(|(_, rest)| rest.split_once(&format!(",\"{next}\":")))
        .map(|(part, _)| part.to_owned())
        .unwrap_or_default()
}

/// A sibling silent past the window and holding no marks loses its ids and is left out of a member's conversations,
/// while one still within it is read and linked. Break: `forget_stale` or the skip uses another window than the other,
/// so an id is dropped that `shares` still asks for within the window.
#[test]
fn a_markless_silent_sibling_loses_its_ids() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.say("dev-1", &[Fields::peer("earlier", T - 100.0)]);
    company.restart("dev-1", &[]);
    let current = Transcript::at(company.path("dev-1"));
    Company::touch(&old, 5.0 * DAY);
    Company::touch(&company.path("dev-1"), 6.0 * DAY);

    let reads = Reads::default();
    let linked = |now_days: f64| {
        Conversations::of(&current, &reads, instant(now_days * DAY))
            .expect("conversations")
            .transcripts()
            .iter()
            .any(|transcript| transcript.path() == old)
    };
    assert!(
        linked(6.0 + 0.01),
        "within the window the old sibling is read and linked"
    );

    // Days pass: the old sibling is now silent past the window and holds no marks, so it is left out and its ids go.
    let later = instant(8.0 * DAY);
    assert!(
        !linked(8.0),
        "the markless silent sibling is still asked about"
    );
    reads.forget_stale(later);

    let saved = old.with_file_name("saved-reads");
    reads.save(&saved).expect("the reads save");
    let text = fs::read_to_string(&saved).expect("the saved reads read");
    let path = old.to_str().expect("a path");
    assert!(
        !section(&text, "ids", "heard").contains(path),
        "the markless silent sibling's ids stayed behind"
    );
}

/// A person's stop that stands only in an old transcript, whose tail a restart dropped, is still found when that
/// transcript is silent past the window: it holds marks, so it is asked about and its ids are kept, while a markless
/// silent sibling's ids go. Break: the skip leaves out a silent sibling that holds a stop, so the member is freed
/// after the window with no lift and no person's words; or `forget_stale` drops its ids, so `shares` no longer links
/// it to the current transcript.
#[test]
fn a_stop_only_in_a_silent_old_transcript_is_kept_past_the_window() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.stop("dev-1", T);
    company.restart("dev-1", &[Fields::peer("peer", T + 60.0)]);
    Company::touch(&old, 5.0 * DAY);
    Company::touch(&company.path("dev-1"), 6.0 * DAY);

    let reads = Reads::default();
    let stopped = |now_days: f64| {
        company
            .staff(&[])
            .at(instant(now_days * DAY), &reads)
            .stopped("dev-1")
            .is_some()
    };
    // First read within the window, so the old transcript's marks are taken and kept.
    assert!(
        stopped(6.0 + 0.01),
        "the stop stands when the old half is read"
    );
    reads.forget_stale(instant(8.0 * DAY));
    assert!(
        stopped(8.0),
        "the stop in the silent old transcript was lost after the window"
    );

    // Its ids stay, since it holds marks, so three days on `shares` still links it.
    let saved = old.with_file_name("saved-reads");
    reads.save(&saved).expect("the reads save");
    let text = fs::read_to_string(&saved).expect("the saved reads read");
    let path = old.to_str().expect("a path");
    assert!(
        section(&text, "ids", "heard").contains(path),
        "the silent sibling's ids went though it holds a stop"
    );
}

/// Break: take a transcript that another look reads at this moment for one without marks, and a stop or a person's words that
/// stand in it alone are missed.
#[test]
fn a_silent_transcript_with_marks_is_found_while_another_look_reads_it() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.stop("dev-1", T);
    company.restart("dev-1", &[Fields::peer("peer", T + 60.0)]);
    Company::touch(&old, 5.0 * DAY);
    Company::touch(&company.path("dev-1"), 6.0 * DAY);
    let current = Transcript::at(company.path("dev-1"));
    let reads = Reads::default();
    current.marks(CO, &reads).expect("marks");

    let over = AtomicBool::new(false);
    let missed = thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    current.marks(CO, &reads).expect("marks");
                }
            });
        }
        let missed = (0..2_000).filter(|_| {
            let all = Conversations::of(&current, &reads, instant(8.0 * DAY));
            let all = all.expect("conversations");
            !all.transcripts().iter().any(|one| one.path() == old)
        });
        let missed = missed.count();
        over.store(true, Ordering::Relaxed);
        missed
    });
    assert_eq!(missed, 0);
}

/// A transcript that is gone leaves no read-state behind, while a sibling still written keeps its. Break: `forget_stale`
/// keeps the gone transcript's ids, marks and prompts, so the saved reads grow without bound.
#[test]
fn a_gone_transcript_leaves_nothing_behind() {
    let mut company = Company::new();
    let gone = company.path("dev-1");
    company.say("dev-1", &[Fields::cut("a", T)]);
    company.restart("dev-1", &[]);
    let kept = company.path("dev-1");
    let current = Transcript::at(kept.clone());
    Company::touch(&gone, 6.0 * DAY);
    Company::touch(&kept, 6.0 * DAY);

    // Read both within the window, so each keeps its ids and marks.
    let reads = Reads::default();
    Conversations::of(&current, &reads, instant(6.0 * DAY + 10.0))
        .expect("conversations");
    current.marks(CO, &reads).expect("marks");

    fs::remove_file(&gone).expect("the transcript is removed");
    reads.forget_stale(instant(6.0 * DAY + 20.0));

    let saved = kept.with_file_name("saved-reads");
    reads.save(&saved).expect("the reads save");
    let text = fs::read_to_string(&saved).expect("the saved reads read");
    assert!(
        !text.contains(gone.to_str().expect("a path")),
        "the gone transcript's read-state stays behind"
    );
    assert!(
        text.contains(kept.to_str().expect("a path")),
        "the transcript still written lost its read-state"
    );
}
