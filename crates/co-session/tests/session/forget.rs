//! The read-state a restarted daemon need not keep is let go, and a sibling silent past the retain window is not asked
//! about: `Conversations::of` and `Transcript::marks` leave it out, and `Reads::forget_stale` lets its ids go, by the
//! one window, so no id is dropped that is still asked for. A stop that stands is never lost.

use std::fs;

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

/// A sibling silent past the window loses its ids but keeps its marks, and is left out of a member's conversations,
/// while one still within it is read and linked. Break: `forget_stale` or the skip uses another window than the other,
/// so an id is dropped that `shares` still asks for, or the marks go with the ids.
#[test]
fn a_sibling_silent_past_the_window_loses_its_ids_not_its_marks() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.say("dev-1", &[Fields::cut("old-stop", T)]);
    company.restart("dev-1", &[]);
    let current = Transcript::at(company.path("dev-1"));
    Company::touch(&old, 5.0 * DAY);
    Company::touch(&company.path("dev-1"), 6.0 * DAY);

    // Both within the window: the old sibling is read and shares the current, so its ids are kept.
    let reads = Reads::default();
    let within = |now_days: f64| {
        Conversations::of(&current, &reads, instant(now_days * DAY))
            .expect("conversations")
            .transcripts()
            .iter()
            .map(|transcript| transcript.path().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        within(6.0 + 0.01).contains(&old),
        "the old sibling, just within the window, is read and linked"
    );
    // Read its marks too within the window, so it has a marks slot to keep when its ids go.
    current
        .marks(CO, &reads, instant((6.0 + 0.01) * DAY))
        .expect("marks");

    // Days pass: the old sibling is now silent past the window, so it is left out and its ids are let go.
    let later = instant(8.0 * DAY);
    assert!(
        !Conversations::of(&current, &reads, later)
            .expect("conversations")
            .transcripts()
            .iter()
            .any(|transcript| transcript.path() == old),
        "the sibling silent past the window is still asked about"
    );
    reads.forget_stale(later);

    let saved = old.with_file_name("saved-reads");
    reads.save(&saved).expect("the reads save");
    let text = fs::read_to_string(&saved).expect("the saved reads read");
    let path = old.to_str().expect("a path");
    assert!(
        !section(&text, "ids", "heard").contains(path),
        "the silent sibling's ids stayed behind"
    );
    assert!(
        section(&text, "marks", "ids").contains(path),
        "the silent sibling's marks were let go with its ids"
    );
}

/// A person's stop in the member's current transcript stands even when an old sibling that held the earlier half is
/// silent past the window and left out. Break: the skip drops the current transcript, or reads the old half for the
/// stop and loses it with the skip.
#[test]
fn a_stop_in_the_current_transcript_stands_though_an_old_sibling_is_skipped() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.say("dev-1", &[Fields::peer("earlier", T - 100.0)]);
    company.restart("dev-1", &[Fields::cut("stop", T)]);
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
    assert!(stopped(6.0 + 0.01), "the stop stands when first read");
    reads.forget_stale(instant(8.0 * DAY));
    assert!(
        stopped(8.0),
        "the stop in the current transcript was lost when the old sibling was skipped"
    );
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
    current
        .marks(CO, &reads, instant(6.0 * DAY + 10.0))
        .expect("marks");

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
