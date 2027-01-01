//! `Reads::forget_stale` lets go of the read-state a restarted daemon need not keep, without losing a stop that
//! stands: the ids and prompts of a transcript silent too long or gone, and every trace of a gone one.

use std::{
    fs,
    time::{
        Duration,
        SystemTime,
    },
};

use co_session::conversation::Reads;

use crate::company::{
    Company,
    LATER,
    T,
    instant,
};

/// A chat that goes on after days, whose ids were let go while it was silent, is read anew and its person's stop still
/// stands. Break: `forget_stale` drops the marks with the ids, and the stop is forgotten.
#[test]
fn a_chat_that_goes_on_after_days_still_tells_its_stop() {
    let mut company = Company::new();
    // A stop in the first transcript, which an app restart continued into the current one: the two share an entry, so
    // reading the stop keeps the ids of both.
    company.stop("dev-1", T);
    company.restart("dev-1", &[]);
    let reads = Reads::default();
    let stop = |reads: &Reads| {
        company
            .staff(&[])
            .at(instant(LATER), reads)
            .stopped("dev-1")
    };
    assert!(stop(&reads).is_some(), "the stop stands when first read");

    // Days pass with the chat silent: judged from well past the retain window, so the ids of both halves are let go.
    // The marks stay while their files do, and a later judge reads the halves anew to group them, so the stop that
    // stands is still told.
    let days_later = SystemTime::now() + Duration::from_secs(30 * 24 * 60 * 60);
    reads.forget_stale(days_later);
    assert!(
        stop(&reads).is_some(),
        "the stop was forgotten with the ids it no longer needed"
    );
}

/// A transcript that is gone leaves no read-state behind, while one still written stays. Break: `forget_stale` keeps
/// the gone transcript's ids, marks and prompts, and the file it saves grows without bound.
#[test]
fn a_gone_transcript_leaves_nothing_behind() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.stop("dev-2", T);
    let reads = Reads::default();
    // Reads each transcript once, keeping its ids, marks and prompts.
    let cuts = company.staff(&[]);
    let at = cuts.at(instant(LATER), &reads);
    let _ = at.stopped("dev-1");
    let _ = at.stopped("dev-2");
    drop(at);
    drop(cuts);

    let gone = company.path("dev-1");
    let kept = company.path("dev-2");
    fs::remove_file(&gone).expect("the transcript is removed");
    reads.forget_stale(instant(LATER));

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
