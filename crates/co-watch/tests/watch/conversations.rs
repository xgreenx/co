//! Where the conversation of an action lies, how long it is, and until when the cache holds it.

use std::{
    error::Error,
    fs,
};

use co_core::{
    Build,
    Home,
    daemon::StoreId,
};
use co_fixtures::tasks::TaskFolder;
use co_store::{
    action::{
        Action,
        Endings,
    },
    roster::Roster,
};
use co_watch::conversations::Conversations;
use tempfile::TempDir;

/// The staff log: a chat was given a row, then a review in another conversation.
const STAFF: &str = r#"{"v": 1, "kind": "hired", "at": "2026-12-17T09:00:00+00:00", "session": "local_a1", "name": "dev-9", "role": "developer"}
{"v": 1, "kind": "holds", "at": "2026-12-17T10:00:00+00:00", "session": "local_a1", "conversation": "7d0c1f9e-5b2a-4c3d-8e4f-000000000001", "actions": ["developer/work/T-0001/Menu", "developer/work/T-0001/Bell"]}
{"v": 1, "kind": "holds", "at": "2026-12-17T11:00:00+00:00", "session": "local_a1", "conversation": "7d0c1f9e-5b2a-4c3d-8e4f-000000000002", "actions": ["developer/review/acme/shop#7"]}
"#;

/// Breaks: read the call of another conversation; count the cache from now; leave out a conversation that no chat holds, or
/// look for it by another action than the one it is kept by; or keep silent on an action that no task tells of.
#[test]
fn a_conversation_tells_its_place_its_size_and_the_end_of_its_cache()
-> Result<(), Box<dyn Error>> {
    let (home, build) = (TempDir::new()?, TempDir::new()?);
    let rule =
        "for = []\nafter = 13\nlatest = 15\n[rest]\nover = 100000\ncached = \"1h\"\n";
    fs::write(build.path().join("fresh.toml"), rule)?;
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    assert_eq!(task, "T-0001");
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu. it | dev-9 | open |\n| Bell. it | dev-9 | open |\n";
    fs::write(folder.root().join(&task).join("plan.md"), plan)?;
    let (home, id) = (Home::at(home.path()), StoreId::of(home.path())?);
    let conversations = Conversations::of(&home, &id, &Build::at(build.path()))?;
    let call = |tokens: u32| {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-17T12:00:00Z","message":{{"usage":{{"input_tokens":{tokens}}}}}}}"#
        ) + "\n"
    };
    let projects = home.claude_projects().join("-dev");
    fs::create_dir_all(&projects)?;
    let first = projects.join("7d0c1f9e-5b2a-4c3d-8e4f-000000000001.jsonl");
    fs::write(first, call(70_000))?;
    let [menu, bell]: [Action; 2] = [
        "developer/work/T-0001/Menu".parse()?,
        "developer/work/T-0001/Bell".parse()?,
    ];
    let stored = conversations.stored(&menu);
    let below = stored.parent().ok_or("a file in a folder")?;
    fs::create_dir_all(below)?;
    fs::write(&stored, call(80_000))?;

    let roster: Roster = STAFF.parse()?;
    let store = folder.store().reading();
    let mut endings = Endings::of(store);
    let held = conversations.held(&roster, &mut endings, &bell)?;
    let read = |tokens: u32| {
        format!(
            "its last call read {tokens} tokens at 2026-12-17T12:00:00+00:00, and the cache holds it until \
             2026-12-17T13:00:00+00:00"
        )
    };
    let told = format!(
        "{bell}:\n- in no chat, kept as {menu}; {}\n- conversation 7d0c1f9e-5b2a-4c3d-8e4f-000000000001, in the chat of \
         dev-9 since 2026-12-17T10:00:00+00:00, which runs another one now; {}",
        read(80_000),
        read(70_000)
    );
    assert_eq!(held.to_string(), told);

    // Another conversation is given the row since, and the one in no chat is told all the same.
    let later = r#"{"v": 1, "kind": "holds", "at": "2026-12-17T12:00:00+00:00", "session": "local_a2", "conversation": "c-3", "actions": ["developer/work/T-0001/Oven", "developer/work/T-0001/Bell"]}"#;
    let since: Roster = format!("{STAFF}{later}\n").parse()?;
    let held = conversations.held(&since, &mut endings, &bell)?.to_string();
    let stored = format!("{bell}:\n- in no chat, kept as {menu}; ");
    assert!(held.starts_with(&stored), "{held}");
    assert!(
        held.contains("conversation c-3, in the chat of local_a2"),
        "{held}"
    );

    let open = conversations.open(store, &roster)?;
    let open: Vec<String> = open.iter().map(|one| one.action.to_string()).collect();
    let all = [
        "developer/work/T-0001/Bell",
        "developer/work/T-0001/Menu",
        "developer/review/acme/shop#7",
    ];
    assert_eq!(open, all);
    Ok(())
}
