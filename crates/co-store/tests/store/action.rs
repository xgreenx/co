//! What an action is stored as, how a person types it, and whether it is over.

use std::{
    error::Error,
    fs,
};

use co_core::{
    ActionSummed,
    PrSettled,
    PrState,
    ReviewEnded,
    ReviewOwed,
};
use co_fixtures::tasks::{
    HEAD,
    TaskFolder,
    URL,
    commit_id,
    linked,
    pull,
    session,
    takes,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
        NamedAction,
    },
    roster::{
        Roster,
        TellsConversation,
    },
    task::Tasks as _,
};

/// A command that runs in this conversation.
struct In(&'static str);

impl TellsConversation for In {
    fn conversation(&self, _: &Roster) -> Option<String> {
        Some(self.0.to_owned())
    }
}

/// Breaks: give an action two texts, and what is kept by one is not found by the other; store it in another form than it is
/// told in; drop an act of a later version; or let a key lead out of the folder of the file that it names.
#[test]
fn an_action_has_one_text() {
    for text in [
        "developer/work/T-0001/Menu",
        "developer/work/T-0001/Меню.2",
        "developer/review/acme/.github#7",
        "security-auditor/review/acme/shop#7",
        "developer/review/acme/shop#7/2",
        "developer/review/C-0001",
        "developer/review/C-0001/2",
        "architect/cover/acme/shop#7",
        "architect/draft/T-0001/Menu/1",
        "security-auditor/agree/T-0001",
        "developer/look/T-0001/Menu",
        "architect/research/T-0001/Menu",
        "architect/research/T-0001/Menu.fire",
        "architect/ask/M-0001",
        "developer/bake/T-0001/Menu",
    ] {
        let action: Action = text.parse().expect(text);
        assert_eq!(action.to_string(), text);
        let stored = serde_json::to_string(&action).expect("JSON");
        assert_eq!(stored, format!("{text:?}"));
        let read: Action = serde_json::from_str(&stored).expect("an action");
        assert_eq!(read, action);
    }
    for text in [
        "T-0001/Menu",
        "work/T-0001/Menu",
        "developer/T-0001/Menu",
        "developer/work/Menu",
        "developer/draft/T-0001/Menu",
        "developer/research/T-0001",
        "developer/research/../../keys",
        "developer/work/T-0001/..",
        "developer/work/T-0001/Menu/",
        "../work/T-0001/Menu",
        "developer/research/T-0001/a word",
        "developer/research/T-0001/a/b",
        "developer/research/T-0001/$(id)",
        "developer/research/T-0001/`id`",
        "developer/research/T-0001/a;b",
        "developer/research/T-0001/--help",
        "developer/research/T-0001/Меню",
        "/work/T-0001/Menu",
        "a developer/work/T-0001/Menu",
        "developer/review/acme/shop",
        "developer/review/Acme/shop#7",
        "developer/review/acme/shop#07",
        "developer/review/acme/shop#7/1",
        "developer/review/acme/shop#7/0",
        "developer/review/acme/shop#7/2/3",
        "developer/review/https://github.com/acme/shop/pull/7",
    ] {
        let refused = text.parse::<Action>().expect_err(text);
        assert!(refused.to_string().contains("names no action"), "{refused}");
    }
}

/// Break: let a name of any length pass, and the disk refuses the file of the conversation once its chat's process has ended.
#[test]
fn the_name_of_a_research_is_short() {
    let named = |length: usize| {
        let name = "a".repeat(length);
        format!("developer/research/T-0001/{name}").parse::<Action>()
    };
    named(Act::RESEARCH_NAME).expect("the longest name");
    named(Act::RESEARCH_NAME + 1).expect_err("a longer one");
}

/// Breaks: build a key that does not read back, and the line of who was given it is refused.
#[test]
fn every_row_and_request_has_an_action() {
    for row in [
        "T-0001/Menu",
        "T-0001/Меню",
        "T-0001/.hidden",
        "T-0001/a\\b",
    ] {
        let action = Action::work("developer", row.parse().expect("a row"));
        assert_eq!(action.to_string().parse(), Ok(action));
    }
    for link in [
        "https://github.com/acme/.github/pull/7",
        "https://github.com/acme/shop.web/pull/7",
        "C-0001",
    ] {
        let action = Action::review("developer", link.parse().expect("a change"));
        assert_eq!(action.to_string().parse(), Ok(action));
    }
}

/// Breaks: take a link without a role, since then nobody knows whose review; or tell apart two ways to type one action.
#[test]
fn a_person_types_a_row_or_a_link_with_a_role() {
    let typed = |text: &str| text.parse::<NamedAction>();
    let row = typed("T-0001/Menu").expect("a row");
    assert_eq!(row, NamedAction::Row("T-0001/Menu".parse().expect("a row")));
    let key = "developer/review/acme/shop#7";
    let link = typed("https://github.com/acme/shop/pull/7#developer").expect("a link");
    assert_eq!(link.to_string(), key);
    assert_eq!(typed(key).expect("a key"), link);
    let change = typed("C-0001#architect").expect("a change");
    assert_eq!(change.to_string(), "architect/review/C-0001");
    for text in [
        "T-0001",
        "https://github.com/acme/shop/pull/7",
        "https://github.com/acme/shop/pull/7#",
        "https://github.com/acme/shop/pull/7#a developer",
        "https://github.com/acme/shop/issues/7#developer",
    ] {
        let refused = typed(text).expect_err(text).to_string();
        assert!(refused.contains("names no action"), "{refused}");
    }
}

/// Breaks: name a row's work in one role alone; look for a reviewer's review under a position that no verdict has; leave a
/// change by its number where its request is known; or call over what has more to do, as a review that outlives its request.
#[test]
fn the_tasks_tell_whose_a_row_is_and_what_is_over() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu. it | dry-developer | open |\n\
        | Bell. it | free (architect) | open |\n| Fee. it | dry-developer | done |\n| Oven. it | some-one | open |\n";
    fs::write(folder.root().join(&task).join("plan.md"), plan)?;
    folder.append(&task, &session("local_developer"), takes("Menu"), None)?;
    folder.numbers(&task, "local_developer");
    let holds = |at: u8, role: &str| {
        format!(
            r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T1{at}:00:00+00:00", "session": "local_{role}", "conversation": "c-{at}", "actions": ["{role}/work/{task}/Menu"]}}"#
        )
    };
    let staff = [holds(0, "developer"), holds(1, "architect")].join("\n");
    let roster: Roster = staff.parse()?;
    let store = folder.store().reading();
    let work = |role: &str, row: &str| format!("{role}/work/{task}/{row}");
    let mut endings = Endings::of(store);
    let mut all = |typed: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let named: NamedAction = typed.parse()?;
        let all = named.all(&mut endings, &roster)?;
        Ok(all.iter().map(ToString::to_string).collect())
    };
    let menu = all(&format!("{task}/Menu"))?;
    assert_eq!(menu, [work("architect", "Menu"), work("developer", "Menu")]);
    assert!(all(&format!("{task}/Bell"))?.is_empty());
    let request = Action::review("architect", pull(URL).into());
    assert_eq!(all("C-0001#architect")?, [request.to_string()]);
    let peers = Action::review("developer", pull(URL).into());
    assert_eq!(all(&format!("{URL}#reviewer"))?, [peers.to_string()]);

    let mut endings = Endings::of(store);
    let mut over = |action: &str| -> Result<bool, Box<dyn Error>> {
        Ok(endings.is_over(&action.parse()?)?)
    };
    assert!(!over(&work("developer", "Menu"))?);
    assert!(over(&work("developer", "Fee"))?);
    assert!(over(&work("developer", "Gone"))?);
    assert!(!over(&request.to_string())?);
    let asks = |on: &str| format!("architect/research/{task}/{on}");
    assert!(!over(&asks("Menu"))? && !over(&asks("fire"))?);
    assert!(over(&asks("Fee"))?, "its row is done");
    assert!(over("architect/research/T-0999/Menu")?);
    assert!(!over("developer/ask/M-1")?);
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    let (url, head) = (pull(URL), commit_id(HEAD));
    let owed = ReviewOwed {
        url: url.clone(),
        head: head.clone(),
    };
    let manager = session("local_manager");
    folder.append(&task, &manager, owed.into(), None)?;
    folder.append(&task, &manager, settled.into(), None)?;
    assert!(!Endings::of(store).is_over(&request)?);
    folder.append(&task, &manager, ReviewEnded { url, head }.into(), None)?;
    let mut endings = Endings::of(store);
    assert!(endings.is_over(&request)?);
    let by_number: Action = "architect/review/C-0001".parse()?;
    assert!(endings.is_over(&by_number)?);
    assert_eq!(endings.shown(&by_number)?, request);

    // Its author opened it again, and another task reviews it.
    let again = folder.create("Its new commits", &manager).id;
    folder.append(&again, &manager, linked(URL), None)?;
    assert!(!Endings::of(store).is_over(&request)?);
    Ok(())
}

/// Breaks: let a conversation that worked on the request, or that nobody wrote down, stand for one that was begun for its
/// review; go on by what an earlier conversation of the chat was begun for; go by the log alone where the command runs in another one;
/// or leave the word with a conversation that went to another chat.
#[test]
fn a_conversation_reviews_apart_where_it_was_begun_for_the_review_alone()
-> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    folder.numbers(&task, "local_developer");
    let task = folder.store().load(&task)?;
    let own = "local_developer";
    let hired = format!(
        r#"{{"v": 1, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "{own}", "name": "dry-developer", "role": "developer"}}"#
    );
    let began = |conversation: &str| {
        format!(
            r#"{{"v": 1, "kind": "began", "at": "2026-12-17T10:34:00+00:00", "session": "{own}", "conversation": "{conversation}", "empty": true}}"#
        )
    };
    let holds = |conversation: &str, actions: &[&str]| {
        format!(
            r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T10:35:00+00:00", "session": "{own}", "conversation": "{conversation}", "actions": {actions:?}, "begun": true}}"#
        )
    };
    let review = Action::review("developer", pull(URL).into()).to_string();
    let by_number = "developer/review/C-0001";
    let work = "developer/work/T-0001/Menu";
    let auditors = Action::review("security-auditor", pull(URL).into()).to_string();
    let apart = |lines: &[String]| -> Result<bool, Box<dyn Error>> {
        let roster: Roster = format!("{hired}\n{}\n", lines.join("\n")).parse()?;
        Ok(roster.reviews_apart((own, &In("c-1")), &task, (&pull(URL), "developer")))
    };
    assert!(apart(&[began("c-1"), holds("c-1", &[&review])])?);
    assert!(apart(&[began("c-1"), holds("c-1", &[by_number])])?);
    for lines in [
        vec![began("c-1")],
        vec![holds("c-1", &[&review])],
        vec![began("c-1"), holds("c-1", &[&review, work])],
        vec![began("c-1"), holds("c-1", &[work, &review])],
        vec![began("c-1"), holds("c-1", &[&auditors])],
        vec![began("c-1"), holds("c-1", &[&review]), began("c-2")],
        vec![began("c-2"), holds("c-2", &[&review])],
        vec![
            holds("c-1", &[&review]).replace(own, "local_peer"),
            began("c-1"),
        ],
        vec![
            began("c-1"),
            holds("c-1", &[&review]).replace(r#", "begun": true"#, ""),
        ],
    ] {
        assert!(!apart(&lines)?, "{lines:?}");
    }
    Ok(())
}

/// Breaks: lose the summary of a review once a request shows its change; read an older one; or go by the name that the change
/// was given under, and whoever had it before counts as the last.
#[test]
fn a_review_keeps_its_summary_and_its_holder_once_a_request_shows_it()
-> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let (numbered, request) = (
        "architect/review/C-0001",
        Action::review("architect", pull(URL).into()),
    );
    let sums_up = |action: &str, text: &str| {
        let summed = ActionSummed {
            action: action.to_owned(),
            text: text.to_owned(),
        };
        folder.append(&task, &session("local_architect"), summed.into(), None)
    };
    sums_up(numbered, "Half of it.")?;
    folder.numbers(&task, "local_developer");
    let store = folder.store().reading();
    let text = || -> Result<Option<String>, Box<dyn Error>> {
        let task = request.task(store)?.ok_or("its task")?;
        Ok(task.summary_of(&request).map(|one| one.text.clone()))
    };
    assert_eq!(text()?.as_deref(), Some("Half of it."));
    sums_up(numbered, "All of it.")?;
    assert_eq!(text()?.as_deref(), Some("All of it."));

    let holds = |at: u8, action: &str| {
        format!(
            r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T1{at}:00:00+00:00", "session": "local_{at}", "conversation": "c-{at}", "actions": ["{action}"]}}"#
        )
    };
    let hired = |chat: u8| {
        format!(
            r#"{{"v": 1, "kind": "hired", "at": "2026-12-17T09:00:00+00:00", "session": "local_{chat}", "name": "arch-{chat}", "role": "architect"}}"#
        )
    };
    let staff = [
        hired(0),
        hired(1),
        holds(0, &request.to_string()),
        holds(1, numbered),
    ];
    let staff = staff.join("\n");
    let roster: Roster = staff.parse()?;
    for (chat, has) in [("local_0", false), ("local_1", true)] {
        for named in [&numbered.parse()?, &request] {
            let of = request.task(store)?.ok_or("its task")?;
            let by = (&roster, (chat, &In("c-1") as &dyn TellsConversation));
            let lets = Endings::of(store).lets_sum_up(by, &of, named)?;
            assert_eq!(lets, has, "{chat} {named}");
        }
    }
    Ok(())
}

/// What a conversation knew after each take, by the texts of its actions.
type Takes<'a> = &'a [&'a [&'a String]];

/// Breaks: tell the work on another row than the command names; drop the review from which a run names a row; tell no piece where
/// the conversation was given more than one; tell a row that is over, or that its member gave back; tell a review, which may be
/// over, before a row that goes on; look for the member by its session, which no command names; or name the work of a reviewer by
/// the role that it was hired in.
#[test]
fn a_command_is_started_from_the_newest_open_piece_of_its_conversation()
-> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu. it | dry-developer | open |\n\
        | Till. it | dry-developer | open |\n| Fee. it | dry-developer | done |\n\
        | Bell. it | free (developer) | open |\n| Oven. it | some-one | open |\n";
    fs::write(folder.root().join(&task).join("plan.md"), plan)?;
    let store = folder.store().reading();
    let own = "local_developer";
    let work = |row: &str| format!("developer/work/{task}/{row}");
    let (menu, till, fee) = (&work("Menu"), &work("Till"), &work("Fee"));
    let (bell, oven) = (&work("Bell"), &work("Oven"));
    let review = &"developer/review/C-0001".to_owned();
    let of = task.parse()?;
    // What each take left the conversation with, the row that the command names, and what it is started from.
    let cases: [(Takes<'_>, Option<&str>, Option<&String>); 17] = [
        (&[&[menu]], None, Some(menu)),
        (&[&[menu]], Some("Menu"), Some(menu)),
        (&[&[menu]], Some("Till"), Some(till)),
        (&[&[menu]], Some("Fee"), None),
        (&[&[review]], Some("Menu"), Some(menu)),
        (&[&[review]], Some("Oven"), Some(review)),
        (&[&[menu, till]], None, Some(menu)),
        (&[&[menu], &[menu, till]], None, Some(till)),
        (&[&[menu], &[menu, till]], Some("Menu"), Some(menu)),
        (&[&[menu], &[menu, fee]], None, Some(menu)),
        (&[&[menu], &[menu, bell]], None, Some(menu)),
        (&[&[menu], &[menu, oven]], None, Some(menu)),
        (&[&[fee]], None, None),
        (&[&[menu], &[menu, review]], None, Some(menu)),
        (&[&[menu], &[menu, review]], Some("Menu"), Some(menu)),
        (&[&[menu], &[menu, review]], Some("Till"), Some(till)),
        (&[&[fee], &[fee, review]], None, Some(review)),
    ];
    let hired = ["developer", "reviewer"]
        .into_iter()
        .flat_map(|role| cases.map(|case| (role, case)));
    for (role, (takes, row, told)) in hired {
        let mut lines = vec![
            format!(
                r#"{{"v": 1, "kind": "hired", "at": "2026-12-17T10:33:00+00:00", "session": "{own}", "name": "dry-developer", "role": "{role}"}}"#
            ),
            format!(
                r#"{{"v": 1, "kind": "began", "at": "2026-12-17T10:34:00+00:00", "session": "{own}", "conversation": "c-1", "empty": true}}"#
            ),
        ];
        lines.extend(takes.iter().map(|actions| {
            format!(
                r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T10:35:00+00:00", "session": "{own}", "conversation": "c-1", "actions": {actions:?}}}"#
            )
        }));
        let roster: Roster = format!("{}\n", lines.join("\n")).parse()?;
        let named = row.map(|row| (&of, row));
        let action = Endings::of(store).started_from(&roster, "dry-developer", named)?;
        let action = action.map(|action| action.to_string());
        assert_eq!(action.as_ref(), told, "{role} {takes:?} {row:?}");
    }
    Ok(())
}
