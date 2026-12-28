//! `ScriptedGh`: a `gh` that gives a test's answers in order.

use std::{
    collections::BTreeSet,
    error::Error,
    io,
    process::Command,
    thread,
};

use co_fixtures::github::{
    Answer,
    ScriptedGh,
};

/// Breaks: read the last call's number and write the next in two steps, so that two calls get one answer.
#[test]
fn calls_at_the_same_moment_get_an_answer_each() -> Result<(), Box<dyn Error>> {
    const CALLS: usize = 16;
    let answers: Vec<String> = (0..CALLS).map(|n| format!("answer {n}")).collect();
    let script = ScriptedGh::new(&answers.iter().map(Answer::ok).collect::<Vec<_>>());
    let gh = script.path();
    let said: Vec<io::Result<_>> = thread::scope(|threads| {
        let calls: Vec<_> = (0..CALLS)
            .map(|_| threads.spawn(|| Command::new(&gh).arg("api").output()))
            .collect();
        let joined = calls.into_iter().map(|call| call.join());
        joined.map(|said| said.expect("no call panics")).collect()
    });
    let said: BTreeSet<String> = said
        .into_iter()
        .map(|said| Ok(String::from_utf8(said?.stdout)?))
        .collect::<Result<_, Box<dyn Error>>>()?;
    assert_eq!(said, answers.into_iter().collect());
    assert_eq!(script.calls(), vec![vec!["api".to_owned()]; CALLS]);
    Ok(())
}
