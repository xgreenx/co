//! Card reads and agents: which card reads count as whole, and an agent's role, load and issues.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use co_core::company::CHECKOUT;
use co_fidelity::agents::{Agent, CardRead, Load};
use co_fixtures::tasks::URL;
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

use super::fixture::{Call, Counted, Meta, Outcome, PIN, Unknown, bash, call, card, compact, read, roles, transcript};

/// A subagent of type `agent_type` briefed with `brief` that made `calls`, read back over all time.
fn subagent(root: &Path, brief: &str, calls: &[Call], agent_type: &str) -> Outcome<Agent> {
    let path = written(root, brief, calls, agent_type)?;
    Ok(Agent::read(&path, Timestamp::UNIX_EPOCH, &Unknown)?)
}

/// The transcript of a subagent of type `agent_type` briefed with `brief` that made `calls`.
fn written(root: &Path, brief: &str, calls: &[Call], agent_type: &str) -> Outcome<PathBuf> {
    let path = root.join("p").join("s-1").join("subagents").join("agent-a.jsonl");
    let meta = Meta {
        agent_type,
        description: "PR 9 review",
    };
    transcript(&path, brief, calls, Some(meta))
}

#[test]
fn a_read_counts_whole_only_without_offset_or_limit() {
    let path = format!("/x/{}", card());
    let expected = CardRead {
        role: "security-auditor".to_owned(),
        pin: Some(PIN.to_owned()),
        whole: true,
    };
    assert_eq!(
        CardRead::of_tool("Read", &read(&path, None, None), &Unknown),
        Some(expected)
    );
    let part = CardRead::of_tool("Read", &read(&path, None, Some(80)), &Unknown);
    assert_eq!(part.map(|read| read.whole), Some(false));
}

#[test]
fn a_shell_read_is_judged_on_the_step_that_names_the_card() {
    let card = card();
    for (command, whole) in [
        (
            format!("cd ~/{CHECKOUT} && cat {card}; echo ====; cat .tasks/T-0005/intake.md"),
            true,
        ),
        (format!("sed -n 1,80p {card}"), false),
        (format!("cat {card} | head -40"), false),
        (format!("head {card}"), false),
    ] {
        let found = CardRead::of_tool("Bash", &bash(&command), &Unknown);
        assert_eq!(found.map(|read| read.whole), Some(whole), "{command}");
    }
}

#[test]
fn a_line_range_reads_the_card_whole_when_it_spans_every_line() {
    let card = card();
    let reviewer = card.replace("security-auditor", "reviewer");
    for (name, input, whole) in [
        ("Bash", bash(&format!("sed -n 1,348p {card}")), true),
        ("Bash", bash(&format!("sed -n '1,400p' {card}")), true),
        ("Bash", bash(&format!("head -n 400 {card}")), true),
        ("Bash", bash(&format!("sed -n 1,200p {card}")), false),
        ("Bash", bash(&format!("sed -n 2,348p {card}")), false),
        ("Bash", bash(&format!("tail -n 400 {card}")), false),
        ("Read", read(&card, None, Some(2000)), true),
        ("Read", read(&card, Some(40), Some(2000)), false),
        ("Read", read(&reviewer, None, Some(2000)), false),
    ] {
        let found = CardRead::of_tool(name, &input, &Counted);
        assert_eq!(found.map(|read| read.whole), Some(whole), "{name} {input:?}");
    }
}

#[test]
fn a_path_in_a_grep_or_a_diff_reads_no_card() {
    let card = card();
    for command in [format!("grep -n LN-09 {card}"), format!("git diff main -- {card}")] {
        assert_eq!(CardRead::of_tool("Bash", &bash(&command), &Unknown), None, "{command}");
    }
    assert_eq!(CardRead::of_tool("Grep", &read(&card, None, None), &Unknown), None);
}

#[test]
fn a_card_from_before_d013_has_no_pin_of_ours() {
    let old = "c".repeat(40);
    let found = CardRead::of_tool(
        "Read",
        &read(&format!("personality/{old}/agents/reviewer.md"), None, None),
        &Unknown,
    );
    assert_eq!(
        found.map(|read| (read.role, read.pin)),
        Some(("reviewer".to_owned(), Some(old)))
    );
}

#[test]
fn the_role_comes_from_the_type_then_the_card_or_brief_file_then_the_brief_never_a_possessive() -> Outcome {
    let root = TempDir::new()?;
    let card = card();
    let cases = [
        ("anything".to_owned(), "reviewer", Some("reviewer")),
        (
            format!("Read {card} in full. You are the manager's subagent."),
            "general-purpose",
            Some("security-auditor"),
        ),
        (
            "Read scratchpad/brief-58r-security-auditor.md. You are the manager's subagent.".to_owned(),
            "general-purpose",
            Some("security-auditor"),
        ),
        (
            "You are the security auditor on PR 9.".to_owned(),
            "general-purpose",
            Some("security-auditor"),
        ),
        (
            "You are the manager's subagent: record every verdict for the reviewer.".to_owned(),
            "general-purpose",
            None,
        ),
    ];
    for (brief, agent_type, role) in cases {
        let agent = subagent(root.path(), &brief, &[], agent_type)?;
        assert_eq!(agent.role(&roles(), None).as_deref(), role, "{brief}");
    }
    let member = subagent(root.path(), "anything", &[], "general-purpose")?;
    assert_eq!(
        member.role(&roles(), Some("developer")).as_deref(),
        Some("developer"),
        "a member's role wins"
    );
    Ok(())
}

/// "assistant" is plain English. Break: match a role with no title by its key in the brief.
#[test]
fn a_company_brief_role_is_named_by_its_type_or_brief_file_never_by_its_name_in_a_sentence() -> Outcome {
    let root = TempDir::new()?;
    let sentence = subagent(
        root.path(),
        "You are an assistant that summarises PR 9.",
        &[],
        "general-purpose",
    )?;
    assert_eq!(sentence.role(&roles(), None), None);
    let typed = subagent(root.path(), "anything", &[], "assistant")?;
    assert_eq!(typed.role(&roles(), None).as_deref(), Some("assistant"));
    let briefed = subagent(
        root.path(),
        "Read scratchpad/brief-t9-assistant.md.",
        &[],
        "general-purpose",
    )?;
    assert_eq!(briefed.role(&roles(), None).as_deref(), Some("assistant"));
    Ok(())
}

#[test]
fn the_load_is_judged_against_the_pin_the_agent_synced_to_else_its_tasks() -> Outcome {
    let root = TempDir::new()?;
    let card = card();
    let sync = || Call::bash(&format!("bin/roles sync --pin {PIN} --task r9-security-auditor"), "ok");
    let whole = || Call::read(&card, None);
    let part = || Call::bash(&format!("sed -n 1,80p {card}"), "card");
    let role = "security-auditor";
    let pins = |pin: &str| BTreeSet::from([pin.to_owned()]);
    let other = "b".repeat(40);
    let typed = subagent(root.path(), "x", &[], role)?;
    assert_eq!(typed.load(role, &BTreeSet::new()), Load::System);
    let synced = subagent(root.path(), "x", &[sync(), whole()], "general-purpose")?;
    assert_eq!(synced.load(role, &pins(&other)), Load::Pinned);
    let read = subagent(root.path(), "x", &[whole()], "general-purpose")?;
    assert_eq!(read.load(role, &pins(PIN)), Load::Pinned, "no sync: its task's pin");
    assert_eq!(read.load(role, &pins(&other)), Load::Whole);
    let partly = subagent(root.path(), "x", &[part()], "general-purpose")?;
    assert_eq!(partly.load(role, &pins(PIN)), Load::Part);
    let none = subagent(root.path(), "x", &[Call::read("README.md", None)], "general-purpose")?;
    assert_eq!(none.load(role, &pins(PIN)), Load::Unread);
    Ok(())
}

/// The window the compaction tests read from.
const SINCE: &str = "2026-11-04T03:00:00Z";

#[test]
fn a_card_read_after_the_last_compaction_before_since_counts() -> Outcome {
    let root = TempDir::new()?;
    let path = written(root.path(), "x", &[], "general-purpose")?;
    compact(&path, "2026-11-04T01:00:00Z")?;
    call(&path, &[Call::read(&card(), None).at("2026-11-04T02:00:00Z")])?;
    compact(&path, "2026-11-04T04:00:00Z")?;
    call(&path, &[Call::bash("ls", "").at("2026-11-04T05:00:00Z")])?;
    let agent = Agent::read(&path, SINCE.parse()?, &Unknown)?;
    let pins = BTreeSet::from([PIN.to_owned()]);
    assert_eq!(
        agent.load("security-auditor", &pins),
        Load::Pinned,
        "read before the window, in the context it opened with"
    );
    Ok(())
}

#[test]
fn a_card_read_only_before_the_last_compaction_before_since_does_not_count() -> Outcome {
    let root = TempDir::new()?;
    let early = Call::read(&card(), None).at("2026-11-04T00:30:00Z");
    let path = written(root.path(), "x", &[early], "general-purpose")?;
    compact(&path, "2026-11-04T01:00:00Z")?;
    call(&path, &[Call::bash("ls", "").at("2026-11-04T05:00:00Z")])?;
    let agent = Agent::read(&path, SINCE.parse()?, &Unknown)?;
    let pins = BTreeSet::from([PIN.to_owned()]);
    assert_eq!(agent.load("security-auditor", &pins), Load::Unread);
    assert_eq!(
        Agent::read(&path, Timestamp::UNIX_EPOCH, &Unknown)?.load("security-auditor", &pins),
        Load::Pinned,
        "a window from before the compaction holds the read"
    );
    Ok(())
}

#[test]
fn an_issue_filed_before_since_is_not_counted() -> Outcome {
    let root = TempDir::new()?;
    let calls = [
        Call::bash("gh issue create --title a --body b", "https://github.com/o/r/issues/7").at("2026-11-04T02:00:00Z"),
        Call::bash("gh issue create --title c --body d", "https://github.com/o/r/issues/8").at("2026-11-04T04:00:00Z"),
    ];
    let path = written(root.path(), "x", &calls, "general-purpose")?;
    let agent = Agent::read(&path, SINCE.parse()?, &Unknown)?;
    assert_eq!(agent.issues.as_slice(), ["https://github.com/o/r/issues/8"].as_slice());
    Ok(())
}

#[test]
fn an_issue_counts_once_github_answered_with_its_url() -> Outcome {
    let root = TempDir::new()?;
    let calls = [
        Call::bash(
            "gh issue create --repo o/r --title a --body b",
            "https://github.com/o/r/issues/7\n",
        ),
        Call::bash("gh issue create --repo o/r --title c --body d", "HTTP 403: forbidden"),
        Call::bash("gh issue view 7", "https://github.com/o/r/issues/8"),
    ];
    let agent = subagent(root.path(), &format!("T-0006: review {URL}"), &calls, "general-purpose")?;
    assert_eq!(agent.issues.as_slice(), ["https://github.com/o/r/issues/7"].as_slice());
    assert_eq!(
        (agent.tasks(), agent.prs()),
        (vec!["T-0006".to_owned()], vec![URL.to_owned()])
    );
    Ok(())
}

/// Transcripts are `*/*.jsonl`, then `*/*/subagents/*.jsonl`: a name starting with a dot matches neither.
#[test]
fn the_walk_reads_main_sessions_then_subagents_and_skips_hidden_names() -> Outcome {
    let folder = TempDir::new()?;
    let root = folder.path();
    for path in [
        root.join("p").join("s-2").join("subagents").join("agent-a.jsonl"),
        root.join("p").join("s-1.jsonl"),
        root.join("p").join(".s-0.jsonl"),
        root.join(".hidden").join("s-3.jsonl"),
        root.join("p").join("s-2").join("subagents").join(".agent-b.jsonl"),
        root.join("p").join("s-2").join("notes.txt"),
    ] {
        transcript(&path, "You are the security auditor.", &[], None)?;
    }
    let agents = Agent::all(root, Timestamp::UNIX_EPOCH, &Unknown);
    let found = agents
        .iter()
        .map(|agent| agent.path.strip_prefix(root))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        found,
        [Path::new("p/s-1.jsonl"), Path::new("p/s-2/subagents/agent-a.jsonl")]
    );
    let later = Timestamp::now() + SignedDuration::from_hours(1);
    assert!(
        Agent::all(root, later, &Unknown).is_empty(),
        "nothing written since an hour from now"
    );
    Ok(())
}
