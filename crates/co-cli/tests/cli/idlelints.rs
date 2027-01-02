//! The duty that names a lint which asks in vain.

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
};

use co_cli::cmd::daemon::idlelints::IdleLints;
use co_core::{
    At,
    Build,
    TEAM_LEAD,
};
use co_fixtures::tasks::{
    REPO,
    TaskFolder,
    URL,
};
use co_lints::KeptRules;
use co_review::{
    answers::{
        AnswerRow,
        LintCount,
    },
    keptanswers::KeptRow,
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
        build: folder.build().clone(),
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

/// Breaks: tell of it each day, or of the lints' settings; or judge the check by what another text of it asked.
#[test]
fn a_kept_check_with_more_reasons_than_mends_is_told_once() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let now = Timestamp::now();
    let at = At::from(now);
    let build = tempfile::tempdir().expect("a folder");
    let checks = build.path().join("intents").join(REPO);
    fs::create_dir_all(&checks).expect("a folder");
    let keeps = |place: &str| {
        let text = format!(
            "because a link\nsaid no at a place\ncheck it\nfind  call of stop\nmust  in {place}\n"
        );
        fs::write(checks.join("stops-once.txt"), text).expect("a check");
    };
    keeps("main");
    let build = Build::at(build.path());
    let rules = KeptRules::of(&build).expect("the checks");
    let of = rules.of_repo(&REPO.parse().expect("a repository"));
    let check = of.and_then(|of| of.check("stops-once")).expect("the check");
    let sum = serde_json::to_string(&check.sum()).expect("its digest");
    let each = |one: &dyn Fn(usize) -> String| {
        let all: Vec<String> = (1..=LintCount::JUDGED_FROM).map(one).collect();
        all.join(",")
    };
    let place = |nth: usize| {
        format!(r#""file":"a.rs","function":"go","text":"stop();","nth":{nth}"#)
    };
    let places = each(&|nth| {
        format!(
            r#"{{{},"line":{nth},"stands":"no","asked":true}}"#,
            place(nth)
        )
    });
    let reasons = each(&|nth| {
        format!(
            r#"{{"check":"stops-once","sum":{sum},{},"why":"it is another"}}"#,
            place(nth)
        )
    });
    let rows: Vec<KeptRow> = [
        format!(
            r#""kind":"asked","checks":[{{"name":"stops-once","sum":{sum},"said":{{"looked":[{places}]}}}}]"#
        ),
        format!(r#""kind":"answered","answers":[{reasons}]"#),
    ]
    .iter()
    .map(|body| {
        let line = format!(
            r#"{{"at":"{at}","session":"local_developer","url":"{URL}","sha":"{}",{body}}}"#,
            "a".repeat(40)
        );
        serde_json::from_str(&line).expect("a line of the log")
    })
    .collect();
    let store = folder.store();
    store
        .write(|write| write.add_task_rows(&task.id, &rows, "kept checks"))
        .expect("the log");

    let mut duty = IdleLints {
        store: Arc::clone(folder.shared().reading()),
        build,
    };
    let mut told = BTreeSet::new();
    let tells = duty.pass(&mut told, now).expect("a pass");
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    assert_eq!(tell.address, TEAM_LEAD);
    for said in [
        &format!("`{REPO}/stops-once`"),
        "build/intents/strength.toml",
    ] {
        assert!(tell.text.contains(said), "{said}: {}", tell.text);
    }
    assert!(!tell.text.contains("lints.toml"), "{}", tell.text);
    assert_eq!(duty.pass(&mut told, now).expect("a pass"), []);

    keeps("start");
    assert_eq!(duty.pass(&mut BTreeSet::new(), now).expect("a pass"), []);
}
