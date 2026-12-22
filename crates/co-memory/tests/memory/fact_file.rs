//! The fact store in a folder: it reads the export's facts, passages and triggers, and leaves a fact another replaces
//! or one not current out of the passages and triggers, and gives a session the passages of the facts kept for its
//! roles; an add appends the fact under the next free id once per key, and a store opened before another writer's add
//! numbers past it.

use std::fs;
use std::path::Path;

use co_memory::{Cite, FactFile, FactId, FactKind, FactStore, Facts, HeldRoles, Load, NewFact, Passage, PassageOf};
use tempfile::TempDir;

/// An export of two entities and two facts, the second about both entities.
const GRAPH: &str = r#"{"type": "entity", "id": 1, "kind": "person", "name": "lead-1", "aliases": ["Lead One"], "note": "the team lead"}
{"type": "entity", "id": 2, "kind": "repo", "name": "company", "aliases": [], "note": "the company's repository"}
{"type": "fact", "id": 7, "kind": "rule", "text": "Ask lead-2 before cargo.", "because": "", "fixed_by": "", "at": "2026-12-01", "status": "current", "decision": "", "supersedes": [], "replaces": [], "about": [], "applies_to": [], "cites": []}
{"type": "fact", "id": 9, "kind": "decision", "text": "The lead merges company PRs.", "because": "Authors send the merge line.", "fixed_by": "", "at": "2026-12-02", "status": "current", "decision": "P-0047", "supersedes": [], "replaces": [], "about": [1, 2], "applies_to": [], "cites": []}
"#;
/// The situations of fact 9.
const APPLIES: &str = r#"{"id": 9, "situations": ["talks to: lead-1; runs: gh pr merge; machine: any; stage: just finished"], "events": ["gh pr merge"]}
"#;
/// The triggers of fact 7.
const TRIGGERS: &str = r#"{"id": 7, "triggers": ["about to run cargo test"], "at": "2026-12-19"}
"#;

/// Each passage as what it is of and its text.
fn listed(passages: &[Passage]) -> Vec<(PassageOf, &str)> {
    passages.iter().map(|p| (p.of.clone(), p.text.as_str())).collect()
}

/// The facts the passages are of, in order.
fn fact_ids(passages: &[Passage]) -> Vec<FactId> {
    passages
        .iter()
        .filter_map(|passage| match passage.of {
            PassageOf::Fact(id) => Some(id),
            PassageOf::Entity(_) => None,
        })
        .collect()
}

/// A store folder holding the export, its situations and its triggers.
fn folder() -> TempDir {
    let folder = tempfile::tempdir().expect("a folder");
    for (name, text) in [
        ("graph.jsonl", GRAPH),
        ("applies.jsonl", APPLIES),
        ("triggers.jsonl", TRIGGERS),
    ] {
        fs::write(folder.path().join(name), text).expect("a store file");
    }
    folder
}

fn open(folder: &Path) -> FactFile {
    FactFile::open(folder).expect("a store")
}

/// A fact from `memory.md`, under `key`, about lead-1 by its alias and a name the export lacks.
fn fact(key: &str) -> NewFact {
    NewFact {
        key: key.to_owned(),
        kind: FactKind::Rule,
        text: "Merge lines carry the head sha.".to_owned(),
        because: None,
        decision: Some("P-0086".to_owned()),
        cites: vec![Cite {
            source: "memory.md:3".to_owned(),
            line: Some("send the sha".to_owned()),
        }],
        about: vec!["LEAD one".to_owned(), "nobody-known".to_owned()],
        situations: Vec::new(),
        triggers: vec!["sending the merge line".to_owned()],
    }
}

#[test]
fn a_store_reads_each_facts_passage_and_triggers() {
    let folder = folder();
    let store = open(folder.path());

    assert_eq!(
        listed(store.passages()),
        [
            (PassageOf::Fact(FactId(7)), "Ask lead-2 before cargo."),
            (
                PassageOf::Fact(FactId(9)),
                "The lead merges company PRs. Because: Authors send the merge line. About: lead-1, company. \
                 Applies when: talks to: lead-1; runs: gh pr merge; machine: any; stage: just finished"
            ),
            (
                PassageOf::Entity("lead-1".to_owned()),
                "lead-1 (person; also Lead One): the team lead"
            ),
            (
                PassageOf::Entity("company".to_owned()),
                "company (repo; also no alias): the company's repository"
            ),
        ]
    );
    assert_eq!(
        listed(store.triggers()),
        [(PassageOf::Fact(FactId(7)), "about to run cargo test")]
    );
}

#[test]
fn an_added_fact_takes_the_next_id_and_joins_every_list() {
    let folder = folder();
    let mut store = open(folder.path());

    let added = store.add(fact("memory.md#00/0")).expect("an add");

    assert_eq!(
        (added.id, added.kind, added.decision.as_deref()),
        (FactId(10), FactKind::Rule, Some("P-0086"))
    );
    assert_eq!(added.at.as_deref().map(str::len), Some(10));
    let reopened = open(folder.path());
    assert_eq!(reopened.fact(FactId(10)), Some(&added));
    assert_eq!(
        listed(&reopened.passages()[2..3]),
        [(
            PassageOf::Fact(FactId(10)),
            "Merge lines carry the head sha. About: lead-1."
        )]
    );
    assert_eq!(
        listed(reopened.triggers()).last(),
        Some(&(PassageOf::Fact(FactId(10)), "sending the merge line"))
    );
}

#[test]
fn a_store_after_its_add_lists_what_a_fresh_open_lists() {
    let folder = folder();
    let mut store = open(folder.path());

    let added = store.add(fact("memory.md#00/0")).expect("an add");

    let reopened = open(folder.path());
    assert_eq!(store.passages(), reopened.passages());
    assert_eq!(store.triggers(), reopened.triggers());
    assert_eq!(store.all(), reopened.all());
    assert_eq!(store.fact(added.id), Some(&added));
}

#[test]
fn a_key_already_stored_returns_its_fact_and_adds_no_line() {
    let folder = folder();
    let mut store = open(folder.path());
    let first = store.add(fact("memory.md#00/0")).expect("an add");
    let after = fs::read(folder.path().join("graph.jsonl")).expect("the export");

    let again = store.add(fact("memory.md#00/0")).expect("a second add");

    assert_eq!(again, first);
    assert_eq!(fs::read(folder.path().join("graph.jsonl")).expect("the export"), after);
}

#[test]
fn a_store_opened_before_another_writers_add_numbers_past_it() {
    let folder = folder();
    let mut early = open(folder.path());
    let mut writer = open(folder.path());
    writer.add(fact("memory.md#00/0")).expect("an add");

    let added = early.add(fact("memory.md#00/1")).expect("an add from the older store");

    assert_eq!(added.id, FactId(11));
    assert!(early.fact(FactId(10)).is_some());
}

/// A fact any other fact's `replaces` names, in any scope, joins neither the passages nor the triggers, even when its
/// replacer is itself replaced, and still reads by id. Break: `Export::passages` lists every fact.
#[test]
fn a_replaced_fact_leaves_the_passages_and_triggers_and_reads_by_id() {
    let folder = folder();
    let replacers = [
        r#"{"type": "fact", "id": 12, "kind": "rule", "text": "Ask lead-2 for a cargo slot.", "status": "current", "replaces": [{"fact": 7, "scope": "under an open window"}], "about": [], "cites": []}"#,
        r#"{"type": "fact", "id": 13, "kind": "rule", "text": "Cargo runs under the lane lock.", "status": "current", "replaces": [{"fact": 12, "scope": "all"}], "about": [], "cites": []}"#,
    ];
    fs::write(
        folder.path().join("graph.jsonl"),
        format!("{GRAPH}{}\n", replacers.join("\n")),
    )
    .expect("the export");
    let store = open(folder.path());

    assert_eq!(fact_ids(store.passages()), [FactId(9), FactId(13)]);
    assert!(store.triggers().is_empty(), "fact 7's trigger leaves with it");
    assert_eq!(
        store.fact(FactId(7)).map(|fact| fact.text.as_str()),
        Some("Ask lead-2 before cargo.")
    );
}

/// A fact whose status is other than `current`, `superseded` or `unknown`, joins neither the passages nor the triggers
/// and still reads by id; a fact line with no status counts as current. Break: `Export::passages` reads no status.
#[test]
fn a_fact_not_current_leaves_the_passages_and_triggers_and_reads_by_id() {
    let folder = folder();
    let graph = GRAPH.replacen(r#""status": "current""#, r#""status": "superseded""#, 1);
    let others = [
        r#"{"type": "fact", "id": 14, "kind": "rule", "text": "Cargo needs no slot.", "status": "unknown", "replaces": [], "about": [], "cites": []}"#,
        r#"{"type": "fact", "id": 15, "kind": "rule", "text": "Cargo runs under the lane lock.", "about": [], "cites": []}"#,
    ];
    fs::write(
        folder.path().join("graph.jsonl"),
        format!("{graph}{}\n", others.join("\n")),
    )
    .expect("the export");
    let store = open(folder.path());

    assert_eq!(fact_ids(store.passages()), [FactId(9), FactId(15)]);
    assert!(store.triggers().is_empty(), "fact 7's trigger leaves with it");
    assert_eq!(
        store.fact(FactId(7)).map(|fact| fact.text.as_str()),
        Some("Ask lead-2 before cargo.")
    );
}

/// A fact kept for roles joins the passages a session searches only when the session holds one of them, `operator`
/// being the manager's; a fact naming no role, the curated export's task scope included, joins everyone's, and every
/// entity joins too. Each still reads by id. Break: `FactFile::passages_for` ignores the fact's scope, or
/// `HeldRoles::of` leaves out the manager's `operator`.
#[test]
fn a_fact_kept_for_roles_joins_only_the_passages_of_a_session_holding_one() {
    let folder = folder();
    let scoped = [
        r#"{"type": "fact", "id": 11, "kind": "rule", "text": "Run co memory write with a budget.", "status": "current", "about": [], "cites": [], "scope": {"task": null, "until": null, "role": ["operator"]}}"#,
        r#"{"type": "fact", "id": 12, "kind": "rule", "text": "Step a task once its round ends.", "status": "current", "about": [], "cites": [], "scope": {"role": ["manager", "team-lead"]}}"#,
        r#"{"type": "fact", "id": 13, "kind": "rule", "text": "Cargo runs under the lane lock.", "status": "current", "about": [], "cites": [], "scope": {"task": "T-0036", "until": "2026-12-31"}}"#,
        r#"{"type": "fact", "id": 14, "kind": "rule", "text": "Push only after every seat answered.", "status": "current", "about": [], "cites": [], "scope": {"role": ["developer"]}}"#,
    ];
    fs::write(
        folder.path().join("graph.jsonl"),
        format!("{GRAPH}{}\n", scoped.join("\n")),
    )
    .expect("the export");
    let store = open(folder.path());
    let searched = |held: &HeldRoles| fact_ids(&store.passages_for(held));

    let developer = HeldRoles::of(["developer"]);
    assert_eq!(searched(&developer), [FactId(7), FactId(9), FactId(13), FactId(14)]);
    assert_eq!(
        searched(&HeldRoles::of(["team-lead"])),
        [FactId(7), FactId(9), FactId(12), FactId(13)]
    );
    assert_eq!(
        searched(&HeldRoles::of(["manager"])),
        [FactId(7), FactId(9), FactId(11), FactId(12), FactId(13)]
    );
    assert_eq!(searched(&HeldRoles::default()), [FactId(7), FactId(9), FactId(13)]);
    let entities = store
        .passages_for(&developer)
        .into_iter()
        .filter(|passage| matches!(passage.of, PassageOf::Entity(_)))
        .count();
    assert_eq!(entities, 2);
    assert_eq!(
        store.fact(FactId(11)).map(|fact| fact.text.as_str()),
        Some("Run co memory write with a budget.")
    );
}

/// A fact kept for a role no session holds joins no session's passages, and the store still reads, the fact by id
/// too: the export, not the hook, refuses a role `build/roles.toml` lacks. Break: an unknown role read as every role,
/// or failing the store's read.
#[test]
fn a_fact_kept_for_a_role_no_session_holds_joins_none() {
    let folder = folder();
    let unknown = r#"{"type": "fact", "id": 11, "kind": "rule", "text": "Review the diff.", "status": "current", "about": [], "cites": [], "scope": {"role": ["retired-role"]}}"#;
    fs::write(folder.path().join("graph.jsonl"), format!("{GRAPH}{unknown}\n")).expect("the export");
    let store = open(folder.path());

    for held in [
        HeldRoles::of(["manager", "team-lead", "developer"]),
        HeldRoles::default(),
    ] {
        assert_eq!(fact_ids(&store.passages_for(&held)), [FactId(7), FactId(9)]);
    }
    assert_eq!(
        store.fact(FactId(11)).map(|fact| fact.text.as_str()),
        Some("Review the diff.")
    );
}

/// An export line or a triggers line the store's read cannot take names its file and line. Break: the parse error
/// alone, with neither.
#[test]
fn a_line_the_store_cannot_read_names_its_file_and_line() {
    let folder = folder();
    let graph = folder.path().join("graph.jsonl");
    let unread = r#"{"type": "fact", "id": 12, "kind": "rule", "text": "Ask first.", "about": [], "cites": [], "triggers": "ask"}"#;
    fs::write(&graph, format!("{GRAPH}{unread}\n")).expect("the export");

    let error = FactFile::open(folder.path()).err().expect("a refusal").to_string();
    assert!(error.contains(&format!("{} line 5: ", graph.display())), "{error}");

    fs::write(&graph, GRAPH).expect("the export");
    let triggers = folder.path().join("triggers.jsonl");
    fs::write(
        &triggers,
        format!("{TRIGGERS}{{\"id\": \"seven\", \"triggers\": []}}\n"),
    )
    .expect("the triggers");
    let error = FactFile::open(folder.path()).err().expect("a refusal").to_string();
    assert!(error.contains(&format!("{} line 2: ", triggers.display())), "{error}");
}

/// Break: a number outside digits read, or the `F` asked for.
#[test]
fn a_fact_id_reads_with_and_without_its_letter() {
    assert_eq!(" F148 ".parse::<FactId>(), Ok(FactId(148)));
    assert_eq!("148".parse::<FactId>(), Ok(FactId(148)));
    assert!("F".parse::<FactId>().is_err());
    assert!("F14a".parse::<FactId>().is_err());
    assert_eq!(FactId(148).to_string(), "F148");
}

/// Break: a skill name a shell would split, or an empty tool query, read from a fact's line.
#[test]
fn a_facts_load_names_a_skill_or_a_tool_query() {
    let load = |line: &str| serde_json::from_str::<Load>(line);
    assert!(matches!(load(r#"{"skill": "release-notes"}"#), Ok(Load::Skill(_))));
    assert!(matches!(load(r#"{"tool": "select:Read"}"#), Ok(Load::Tool(_))));
    for refused in [r#"{"skill": "release notes"}"#, r#"{"skill": ""}"#, r#"{"tool": " "}"#] {
        assert!(load(refused).is_err(), "{refused}");
    }
}
