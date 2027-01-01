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
use co_fixtures::tasks::{
    TaskFolder,
    URL,
    pull,
};
use co_store::{
    action::{
        Action,
        Endings,
    },
    roster::Roster,
};
use co_watch::conversations::{
    Conversations,
    LiesAt,
    Place,
};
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
    let rule = "[rest]\nover = 100000\ncached = \"1h\"\n";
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
         dev-9 since 2026-12-17T10:00:00+00:00, which does not run it now; {}",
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

/// Breaks: look for a review by one name of its change alone; or tell a conversation that was given it by both since the
/// second time.
#[test]
fn a_review_is_found_by_both_names_of_its_change() -> Result<(), Box<dyn Error>> {
    let (home, build, folder) = (TempDir::new()?, TempDir::new()?, TaskFolder::open());
    let task = folder.staffed().id;
    folder.numbers(&task, "local_developer");
    let link = Action::review("developer", pull(URL).into());
    let number: Action = "developer/review/C-0001".parse()?;
    let holds = |hour: u8, conversation: &str, actions: &[&Action]| {
        let actions: Vec<String> =
            actions.iter().map(|one| format!("\"{one}\"")).collect();
        format!(
            r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T{hour}:00:00+00:00", "session": "local_{conversation}", "conversation": "{conversation}", "actions": [{}]}}"#,
            actions.join(", ")
        )
    };
    let staff = [
        holds(10, "c-1", &[&number]),
        holds(11, "c-2", &[&link]),
        holds(12, "c-1", &[&number, &link]),
    ];
    let roster: Roster = staff.join("\n").parse()?;
    let home = Home::at(home.path());
    let id = StoreId::of(home.path())?;
    let conversations = Conversations::of(&home, &id, &Build::at(build.path()))?;
    let store = folder.store().reading();
    let mut endings = Endings::of(store);
    for name in [&number, &link] {
        let held = conversations.held(&roster, &mut endings, name)?;
        assert_eq!(held.action, link);
        let told: Vec<(&str, String)> = held
            .known_by
            .iter()
            .filter_map(|one| match &one.place {
                Place::Chat {
                    conversation,
                    since,
                    ..
                } => Some((conversation.as_str(), since.to_string())),
                Place::Store(_) => None,
            })
            .collect();
        let since = |hour: u8| format!("2026-12-17T{hour}:00:00+00:00");
        assert_eq!(told, [("c-2", since(11)), ("c-1", since(10))], "{name}");
    }
    assert_eq!(conversations.open(store, &roster)?.len(), 1);
    Ok(())
}

const FIRST: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000001";
const SECOND: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000002";

/// A home in which the conversations [`FIRST`] and [`SECOND`] lie in Claude Code's folder, and one in the store by `menu`.
struct Lying {
    home: TempDir,
    conversations: Conversations,
    menu: Action,
}

impl Lying {
    fn open() -> Result<Lying, Box<dyn Error>> {
        let home = TempDir::new()?;
        let at = Home::at(home.path());
        let conversations =
            Conversations::of(&at, &StoreId::of(home.path())?, &Build::compiled())?;
        let menu: Action = "developer/work/T-0001/Menu".parse()?;
        let projects = at.claude_projects().join("-dev");
        fs::create_dir_all(&projects)?;
        for name in [FIRST, SECOND] {
            fs::write(projects.join(format!("{name}.jsonl")), name)?;
        }
        let stored = conversations.stored(&menu);
        fs::create_dir_all(stored.parent().ok_or("a folder")?)?;
        fs::write(&stored, "stored")?;
        Ok(Lying {
            home,
            conversations,
            menu,
        })
    }

    /// Where the one of `names` lies by the `lines` of a staff log: the text of its file, and whether a chat runs it.
    fn lies(&self, lines: &[String], names: &[&str]) -> Result<String, Box<dyn Error>> {
        let hired = ["local_a1", "local_a2"].map(|session| {
            format!(
                r#"{{"v": 1, "kind": "hired", "at": "2026-12-17T09:00:00+00:00", "session": "{session}", "name": "{session}", "role": "developer"}}"#
            )
        });
        let roster: Roster = [&hired[..], lines].concat().join("\n").parse()?;
        let names: Vec<Action> = names
            .iter()
            .map(|name| name.parse())
            .collect::<Result<_, _>>()?;
        Ok(match self.conversations.alone(&roster, &names)? {
            LiesAt::Here(here) => {
                let runs = if here.runs.is_some() { "runs" } else { "rests" };
                format!("{runs}: {}", fs::read_to_string(here.file)?)
            }
            other => format!("{other:?}"),
        })
    }
}

/// The chat of `session` runs `conversation`, an empty one, since the minute `at`.
fn began(at: u8, session: &str, conversation: &str) -> String {
    format!(
        r#"{{"v": 1, "kind": "began", "at": "2026-12-17T10:{at:02}:00+00:00", "session": "{session}", "conversation": "{conversation}", "empty": true}}"#
    )
}

/// The same conversation knows `actions` since then, and the daemon began it for them where it `begun`.
fn holds(
    at: u8,
    session: &str,
    conversation: &str,
    actions: &[&str],
    begun: bool,
) -> String {
    let actions: Vec<String> = actions.iter().map(|one| format!("\"{one}\"")).collect();
    format!(
        r#"{{"v": 1, "kind": "holds", "at": "2026-12-17T10:{at:02}:00+00:00", "session": "{session}", "conversation": "{conversation}", "actions": [{}], "begun": {begun}}}"#,
        actions.join(", ")
    )
}

const MENU: &str = "developer/work/T-0001/Menu";
const BELL: &str = "developer/work/T-0001/Bell";

/// Breaks: read the store's older file for a conversation that a chat has or had; show one that knows more, that its member
/// chose, or that another session runs by itself; or call the second row of one take a row that nobody began.
#[test]
fn a_conversation_that_was_begun_for_one_row_alone_is_found_where_it_lies()
-> Result<(), Box<dyn Error>> {
    let lying = Lying::open()?;
    let of = |lines: &[String], name: &str| lying.lies(lines, &[name]);
    let begun = vec![
        began(1, "local_a1", FIRST),
        holds(1, "local_a1", FIRST, &[MENU], true),
    ];
    let and = |more: &[String]| [&begun[..], more].concat();

    assert_eq!(of(&[], MENU)?, "Nowhere");
    assert_eq!(of(&begun, BELL)?, "Nowhere");
    assert_eq!(of(&begun, MENU)?, format!("runs: {FIRST}"));
    let cleared = and(&[began(2, "local_a1", SECOND)]);
    assert_eq!(of(&cleared, MENU)?, format!("rests: {FIRST}"));
    let gone_on = and(&[holds(2, "local_a1", FIRST, &[BELL], true)]);
    assert_eq!(of(&gone_on, MENU)?, "rests: stored");
    assert_eq!(of(&gone_on, BELL)?, format!("runs: {FIRST}"));

    let chosen = holds(2, "local_a2", SECOND, &[MENU], false);
    let chosen = [began(2, "local_a2", SECOND), chosen];
    assert_eq!(of(&chosen, MENU)?, "WithOthers");
    let second = and(&[holds(2, "local_a1", FIRST, &[MENU, BELL], false)]);
    for name in [MENU, BELL] {
        assert_eq!(of(&second, name)?, "WithOthers", "{name}");
    }
    let by_another = r#"{"v": 1, "kind": "began", "at": "2026-12-17T10:02:00+00:00", "session": "local_a2", "conversation": "7d0c1f9e-5b2a-4c3d-8e4f-000000000001", "empty": false}"#;
    assert_eq!(of(&and(&[by_another.to_owned()]), MENU)?, "WithOthers");

    fs::remove_file(lying.conversations.stored(&lying.menu))?;
    assert_eq!(of(&gone_on, MENU)?, "Gone");
    Ok(())
}

/// Break: take the older of two conversations that were begun for one review, by the change's number and by its link.
#[test]
fn of_a_review_s_two_conversations_the_newer_counts() -> Result<(), Box<dyn Error>> {
    let lying = Lying::open()?;
    let (number, link) = ("developer/review/C-0001", "developer/review/acme/shop#7");
    let lines = [
        began(1, "local_a1", FIRST),
        holds(1, "local_a1", FIRST, &[number], true),
        began(2, "local_a1", SECOND),
        holds(2, "local_a1", SECOND, &[link], true),
    ];
    for names in [[number, link], [link, number]] {
        assert_eq!(lying.lies(&lines, &names)?, format!("runs: {SECOND}"));
    }
    Ok(())
}

/// Breaks: tell a place while a chat is on its way from the conversation or to it, or while the file of that does not read; read
/// the chat of a member who left while another conversation is lent to it; or wait for the move of a chat that has nothing to do
/// with it.
#[test]
fn a_conversation_on_its_way_is_asked_for_again() -> Result<(), Box<dyn Error>> {
    let lying = Lying::open()?;
    let lines = [
        began(1, "local_a1", FIRST),
        holds(1, "local_a1", FIRST, &[MENU], true),
        holds(2, "local_a1", FIRST, &[BELL], true),
    ];
    let moves = lying.conversations.stored(&lying.menu);
    let moves = moves
        .ancestors()
        .nth(4)
        .ok_or("the store's folder")?
        .join(".moves");
    fs::create_dir_all(&moves)?;
    let goes = |chat: &str, from: &str, to: &str| {
        let one = format!(
            r#"{{"at":"2026-12-17T10:03:00+00:00","conversation":"c","folder":"/work","file":"/c","inode":1,"kept_by":"{from}","action":"{to}","read":[]}}"#
        );
        fs::write(moves.join(format!("{chat}.json")), one)
    };
    let oven = "developer/work/T-0001/Oven";
    for (from, to, again) in [(BELL, MENU, true), (MENU, BELL, true), (BELL, oven, false)]
    {
        goes("local_a2", from, to)?;
        let lies = lying.lies(&lines, &[MENU]);
        match again {
            true => {
                let why = lies.expect_err("it moves").to_string();
                assert!(why.contains("ask again"), "{from} to {to}: {why}");
            }
            false => assert_eq!(lies?, "rests: stored"),
        }
    }
    let lent = r#"{"v": 1, "kind": "lent", "at": "2026-12-17T10:02:00+00:00", "session": "local_a1", "folder": "/work", "actions": ["developer/work/T-0001/Oven"]}"#;
    let left = r#"{"v": 1, "kind": "fired", "at": "2026-12-17T10:03:00+00:00", "session": "local_a1", "name": "local_a1"}"#;
    let gone = [&lines[..2], &[lent.to_owned(), left.to_owned()]].concat();
    let why = lying
        .lies(&gone, &[MENU])
        .expect_err("it is lent")
        .to_string();
    assert!(why.contains("ask again"), "{why}");

    fs::write(moves.join("local_a2.json"), "{")?;
    lying.lies(&lines, &[MENU]).expect_err("nobody knows");
    drop(lying.home);
    Ok(())
}
