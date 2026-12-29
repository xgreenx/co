use std::error::Error;

use co_core::{
    ChangeName,
    Event,
    PullRequestRef,
};
use co_store::task::{
    LinkedRequest,
    Of,
    RequestKind,
    Task,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A log's line by `who`, as a store of any version holds it.
fn line(kind: &str, who: &str, rest: &str) -> String {
    format!(
        r#"{{"v":1,"at":"2026-12-17T10:00:00+00:00","kind":"{kind}","session":"local_{who}",{rest}}}"#
    )
}

fn url(number: u32) -> String {
    format!("https://github.com/acme/shop/pull/{number}")
}

fn pull(number: u32) -> Outcome<PullRequestRef> {
    Ok(url(number).parse()?)
}

/// `who` links the pull request.
fn links(who: &str, number: u32) -> String {
    line(
        "pr",
        who,
        &format!(r#""url":"{}","author":"""#, url(number)),
    )
}

/// Its link names `row`, and those `beside` it, as JSON strings.
fn names(number: u32, row: &str, beside: &str) -> String {
    let rest = format!(
        r#""url":"{}","row":"{row}","beside":[{beside}]"#,
        url(number)
    );
    line("pr-row", "ada", &rest)
}

/// The tag that makes it a design.
fn designs(number: u32) -> String {
    let rest = format!(
        r#""url":"{}","importance":"design:architect","groups":[["architect"]]"#,
        url(number)
    );
    line("tagged", "lead", &rest)
}

/// What its files said it holds.
fn holds(number: u32, design: bool) -> String {
    let rest = format!(r#""url":"{}","design":{design}"#, url(number));
    line("pr-holds", "ada", &rest)
}

fn mends(number: u32, merged: u32) -> String {
    let rest = format!(r#""url":"{}","mends":"{}""#, url(number), url(merged));
    line("pr-mends", "ada", &rest)
}

fn merges(number: u32) -> String {
    let rest = format!(r#""url":"{}","state":"MERGED""#, url(number));
    line("settled", "lead", &rest)
}

fn task(lines: &[String]) -> Outcome<Task> {
    let created = line("created", "lead", r#""title":"shop","repos":["acme/shop"]"#);
    let mut events = Vec::new();
    for line in [&created].into_iter().chain(lines) {
        events.push(Event::from_json(line)?.ok_or("a kind nobody knows")?);
    }
    Ok(Task::fold("T-0001", events)?)
}

/// Breaks: tell a design as work of its row, or work as its design; or give a row's requests without their kind.
#[test]
fn a_reader_gets_the_requests_of_the_kinds_that_it_names() -> Outcome {
    let task = task(&[
        links("ada", 1),
        names(1, "Oven", ""),
        links("ada", 2),
        names(2, "Oven", ""),
        designs(2),
        links("ada", 3),
        names(3, "Oven", ""),
        mends(3, 1),
        merges(1),
    ])?;
    let (work, design, repair) = (pull(1)?, pull(2)?, pull(3)?);
    for (of, all) in [
        (Of::Work, vec![&work, &repair]),
        (Of::Design, vec![&design]),
        (Of::Any, vec![&work, &design, &repair]),
    ] {
        let named: Vec<_> = all
            .iter()
            .map(|pr| ChangeName::from((*pr).clone()))
            .collect();
        assert!(task.requests_of("Oven", of).eq(&named), "{of:?}");
        let open = named.iter().filter(|pr| !task.merged(*pr));
        assert!(task.open_requests_of("Oven", of).eq(open), "{of:?}");
        for pr in [&work, &design, &repair] {
            let rows = task.rows_of(pr, of);
            assert_eq!(
                rows.contains(&"Oven".to_owned()),
                all.contains(&pr),
                "{of:?}"
            );
        }
    }
    let kind = |pr| task.request(pr).map(LinkedRequest::kind).cloned();
    assert_eq!(kind(&work), Some(RequestKind::Work { mends: None }));
    assert_eq!(kind(&design), Some(RequestKind::Design));
    let mends = Some(pull(1)?.into());
    assert_eq!(kind(&repair), Some(RequestKind::Work { mends }));
    Ok(())
}

/// Breaks: leave the request with the rows of its first author; forget what it was last for; take a design's rows from it; or
/// give it back its old place among a row's requests.
#[test]
fn a_link_by_another_member_takes_the_rows_of_work_alone() -> Outcome {
    let mut lines = vec![
        links("ada", 1),
        names(1, "Oven", ""),
        links("ada", 2),
        names(2, "Oven", ""),
        links("ada", 3),
        names(3, "Oven", ""),
        designs(3),
        links("eve", 1),
        links("eve", 3),
    ];
    let anew = task(&lines)?;
    let (first, second, design) = (pull(1)?, pull(2)?, pull(3)?);
    assert!(anew.rows_of(&first, Of::Any).is_empty());
    assert_eq!(anew.rows_of(&design, Of::Design), ["Oven"]);
    let request = anew.request(&first).ok_or("a request")?;
    assert_eq!(request.last_rows(), ["Oven"]);

    lines.push(names(1, "Oven", ""));
    let named = task(&lines)?;
    let order: [ChangeName; 2] = [second.into(), first.into()];
    assert!(named.requests_of("Oven", Of::Work).eq(&order));
    Ok(())
}

/// Breaks: let a row that leaves a request name its rows again, or keep the row in what the request was last for; or let a
/// design leave its row.
#[test]
fn a_row_leaves_the_work_of_its_request() -> Outcome {
    let leaves = |number| {
        let rest = format!(r#""url":"{}","row":"Oven""#, url(number));
        line("pr-row-left", "ada", &rest)
    };
    let beside = r#""Oven""#;
    let mut lines = vec![
        links("ada", 1),
        names(1, "Door", beside),
        links("ada", 2),
        names(2, "Oven", ""),
        designs(2),
        leaves(1),
        leaves(2),
    ];
    let (work, design) = (pull(1)?, pull(2)?);
    let left = task(&lines)?;
    assert_eq!(left.rows_of(&work, Of::Work), ["Door"]);
    assert_eq!(left.rows_of(&design, Of::Design), ["Oven"]);

    lines.truncate(2);
    lines.extend([links("eve", 1), leaves(1)]);
    let left = task(&lines)?;
    assert!(left.rows_of(&work, Of::Any).is_empty());
    let request = left.request(&work).ok_or("a request")?;
    assert_eq!(request.last_rows(), ["Door"]);
    Ok(())
}

/// Breaks: lose what was recorded of a pull request once it shows a change that has a record of its own; or let it win over
/// what the change itself names.
#[test]
fn a_change_takes_what_its_pull_request_was_recorded_with() -> Outcome {
    let opened = line(
        "change-opened",
        "ada",
        &format!(
            r#""change":"C-0001","repo":"acme/shop","branch":"oven","base":"{0}","head":"{0}""#,
            "a".repeat(40)
        ),
    );
    let shown = line(
        "change-shown",
        "ada",
        &format!(r#""change":"C-0001","url":"{}""#, url(1)),
    );
    let own = |row: &str| {
        let rest = format!(r#""url":"C-0001","row":"{row}","beside":[]"#);
        line("pr-row", "ada", &rest)
    };
    let own_holds = |design: bool| {
        let rest = format!(r#""url":"C-0001","design":{design}"#);
        line("pr-holds", "ada", &rest)
    };
    let own_mends = line(
        "pr-mends",
        "ada",
        &format!(r#""url":"C-0001","mends":"{}""#, url(9)),
    );
    let of_link = vec![links("ada", 1), names(1, "Oven", "")];
    let work = |mends: Option<u32>| -> Outcome<RequestKind> {
        let mends = mends.map(pull).transpose()?.map(ChangeName::from);
        Ok(RequestKind::Work { mends })
    };
    let with = |line: String| [of_link.clone(), vec![line]].concat();
    for (says, of_change, of_link, rows, kind) in [
        (
            "the link's rows",
            vec![],
            of_link.clone(),
            "Oven",
            work(None)?,
        ),
        (
            "its own rows",
            vec![own("Door")],
            of_link.clone(),
            "Door",
            work(None)?,
        ),
        (
            "the link's design",
            vec![],
            with(designs(1)),
            "Oven",
            RequestKind::Design,
        ),
        (
            "the link's design, for its own rows",
            vec![own("Door")],
            with(designs(1)),
            "Door",
            RequestKind::Design,
        ),
        (
            "the link's files, over its tag",
            vec![],
            [of_link.clone(), vec![holds(1, false), designs(1)]].concat(),
            "Oven",
            work(None)?,
        ),
        (
            "the link's files, once it is no work any more",
            vec![],
            with(holds(1, true)),
            "Oven",
            RequestKind::Design,
        ),
        (
            "the link's files, over its own",
            vec![own_holds(true)],
            with(holds(1, false)),
            "Oven",
            work(None)?,
        ),
        (
            "its own files, over the link's tag",
            vec![own_holds(false)],
            with(designs(1)),
            "Oven",
            work(None)?,
        ),
        (
            "the link's repair",
            vec![own("Door")],
            with(mends(1, 8)),
            "Door",
            work(Some(8))?,
        ),
        (
            "its own repair, for the link's rows",
            vec![own_mends],
            with(mends(1, 8)),
            "Oven",
            work(Some(9))?,
        ),
    ] {
        let lines = [
            vec![opened.clone()],
            of_change,
            of_link,
            vec![shown.clone()],
        ];
        let task = task(&lines.concat())?;
        for name in ["C-0001", &url(1)] {
            let name: ChangeName = name.parse()?;
            assert_eq!(task.rows_of(&name, Of::Any), [rows], "{says}, {name}");
            let request = task.request(&name).ok_or("a request")?;
            assert_eq!(*request.kind(), kind, "{says}, {name}");
        }
        assert_eq!(task.requests_of(rows, Of::Any).count(), 1, "{says}");
    }
    Ok(())
}
