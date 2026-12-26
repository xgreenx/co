//! The duty that names a lint which asks in vain.

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
};

use co_cli::cmd::daemon::idlelints::IdleLints;
use co_core::TEAM_LEAD;
use co_fixtures::{
    store::git,
    tasks::{
        TaskFolder,
        URL,
        pull,
    },
};
use co_watch::duty::Duty as _;
use jiff::Timestamp;

/// Breaks: tell of it each day; or tell of a lint whose finds are mended as often.
#[test]
fn a_lint_with_more_reasons_than_mends_is_told_once() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let now = Timestamp::now();
    let line = |sha: &str, body: &str| {
        format!(
            r#"{{"at":"{now}","session":"local_developer","url":"{URL}","sha":"{}",{body}}}"#,
            sha.repeat(40)
        )
    };
    let point = |lint: &str| {
        format!(
            r#"{{"set":"lints","place":{{"file":"a.rs","text":"fn {lint}","nth":1,"of":"{lint}","line":1}},"questions":["{lint}"]}}"#
        )
    };
    let read = r#""lints":["idle","mended"]"#;
    let why = |lint: &str| {
        format!(
            r#"{{"set":"lints","place":{{"file":"a.rs","text":"fn {lint}","nth":1}},"question":"{lint}","cannot":"a macro takes it"}}"#
        )
    };
    let lines = [
        line(
            "a",
            &format!(
                r#""kind":"asked","points":[{},{}],{read}"#,
                point("idle"),
                point("mended")
            ),
        ),
        line(
            "a",
            &format!(r#""kind":"answered","answers":[{}]"#, why("idle")),
        ),
        line(
            "b",
            &format!(r#""kind":"asked","points":[{}],{read}"#, point("idle")),
        ),
    ];
    let pr = pull(URL);
    let answers = folder.root().join(&task.id).join("answers");
    fs::create_dir_all(&answers).expect("a folder");
    let name = format!("{}-{}.jsonl", pr.repo.as_str().replace('/', "-"), pr.number);
    fs::write(answers.join(name), lines.join("\n") + "\n").expect("the answers");
    git(folder.root(), &["add", "."]);
    git(folder.root(), &["commit", "-q", "-m", "answers"]);

    let mut duty = IdleLints {
        store: Arc::clone(folder.shared().reading()),
    };
    let mut told = BTreeSet::new();
    let tells = duty.pass(&mut told, now).expect("a pass");
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    assert_eq!(tell.address, TEAM_LEAD);
    assert!(tell.notice && tell.text.contains("`idle`"), "{}", tell.text);
    assert_eq!(duty.pass(&mut told, now).expect("a pass"), []);
}
