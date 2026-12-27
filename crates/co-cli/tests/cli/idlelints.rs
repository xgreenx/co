//! The duty that names a lint which asks in vain.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_cli::cmd::daemon::idlelints::IdleLints;
use co_core::{
    At,
    TEAM_LEAD,
};
use co_fixtures::tasks::{
    TaskFolder,
    URL,
};
use co_review::answers::{
    AnswerRow,
    LintCount,
};
use co_watch::duty::Duty as _;
use jiff::Timestamp;

/// Breaks: tell of it each day; or tell of a lint whose finds are mended as often.
#[test]
fn a_lint_with_more_reasons_than_mends_is_told_once() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let now = Timestamp::now();
    let at = At::from(now);
    let line = |sha: &str, body: &str| {
        format!(
            r#"{{"at":"{at}","session":"local_developer","url":"{URL}","sha":"{}",{body}}}"#,
            sha.repeat(40)
        )
    };
    let each = |one: &dyn Fn(usize) -> String| {
        let all: Vec<String> = (1..=LintCount::JUDGED_FROM).map(one).collect();
        all.join(",")
    };
    let point = |lint: &str, nth: usize| {
        format!(
            r#"{{"set":"lints","place":{{"file":"a.rs","text":"fn {lint}","nth":{nth},"of":"{lint}","line":1}},"questions":["{lint}"]}}"#
        )
    };
    let read = r#""lints":["idle","mended"]"#;
    let why = |lint: &str, nth: usize| {
        format!(
            r#"{{"set":"lints","place":{{"file":"a.rs","text":"fn {lint}","nth":{nth}}},"question":"{lint}","cannot":"a macro takes it"}}"#
        )
    };
    let lines = [
        line(
            "a",
            &format!(
                r#""kind":"asked","points":[{},{}],{read}"#,
                each(&|nth| point("idle", nth)),
                each(&|nth| point("mended", nth))
            ),
        ),
        line(
            "a",
            &format!(
                r#""kind":"answered","answers":[{}]"#,
                each(&|nth| why("idle", nth))
            ),
        ),
        line(
            "b",
            &format!(
                r#""kind":"asked","points":[{}],{read}"#,
                each(&|nth| point("idle", nth))
            ),
        ),
    ];
    let rows: Vec<AnswerRow> = lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("a line of the answers"))
        .collect();
    let store = folder.store();
    store
        .write(|write| write.add_task_rows(&task.id, &rows, "answers"))
        .expect("the answers");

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
