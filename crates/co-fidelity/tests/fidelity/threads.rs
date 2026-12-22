//! PR threads: a PR thread's posts and counters, how a post's findings are read, and the report.

use co_core::{At, Decision, SessionRecord};
use co_fidelity::agents::{Agent, Load, Roles};
use co_fidelity::report::{Report, Sources};
use co_fidelity::threads::{Post, PrCount};
use co_fixtures::tasks::{AT, HEAD, TaskFolder, URL};
use co_store::roster::{Change, Roster};
use co_store::task::{Task, Tasks};
use jiff::Timestamp;
use serde::Deserialize;

use super::fixture::{Call, Meta, OLD, Outcome, Poster, Unknown, card, roles, transcript};

/// What fidelity reads from `folder`'s store, `tasks` and `agents`.
fn sources<'a>(folder: &'a TaskFolder, tasks: &'a [Task], agents: &'a [Agent], roles: &'a Roles) -> Sources<'a> {
    Sources {
        store: folder.store(),
        tasks,
        agents,
        roles,
    }
}

/// The first post on PR 9: `local_peer`'s `decision` in the developer position with `text`.
fn peer_post(decision: Decision, text: &str) -> Outcome<Post> {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    Poster::new(&folder, &task, "peer", "developer").verdict(decision, OLD, text)?;
    let task = folder.store().load(&task.id)?;
    let posts = Post::of_thread(folder.store(), &task, URL)?;
    Ok(posts.into_iter().next().ok_or("no post")?)
}

#[test]
fn counters_leave_out_the_self_review_and_count_a_blocker_only_on_a_crafted_costly_finding() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    Poster::new(&folder, &task, "developer", "developer").verdict(Decision::Approve, OLD, "Self-review, LN-09.")?;
    let peer = "1. **Bypass** (`x.py:3`).\n   - Trigger: crafted\n   - Fix: costly\n   - Rule: LN-09";
    Poster::new(&folder, &task, "peer", "developer").verdict(Decision::Changes, OLD, peer)?;
    let lead =
        "1. **Nit**.\n   - Trigger: crafted\n   - Fix: small\n2. **Leak**.\n   - Trigger: realistic\n   - Fix: costly";
    Poster::new(&folder, &task, "team-lead", "team-lead").verdict(Decision::Changes, OLD, lead)?;
    Poster::new(&folder, &task, "architect", "architect").verdict(Decision::Approve, HEAD, "")?;
    let leak = "A realistic leak; the word crafted is not a trigger line.";
    Poster::new(&folder, &task, "security-auditor", "security-auditor").verdict(Decision::Changes, HEAD, leak)?;
    Poster::new(&folder, &task, "security-auditor", "security-auditor").message("Holds: TH§3.4 and D-122.")?;
    let task = folder.store().load(&task.id)?;
    let posts = Post::of_thread(folder.store(), &task, URL)?;
    let roles: Vec<&str> = posts.iter().map(|post| post.role.as_str()).collect();
    assert_eq!(
        roles,
        [
            "developer",
            "developer",
            "team-lead",
            "architect",
            "security-auditor",
            "security-auditor"
        ]
    );
    let count = PrCount::of(&task, URL, &posts, Timestamp::UNIX_EPOCH.into()).ok_or("no count")?;
    assert_eq!((count.rounds, count.posts, count.citing, count.crafted), (2, 4, 2, 1));
    assert_eq!(
        PrCount::of(&task, URL, &posts, "9999-01-01T00:00:00+00:00".parse()?),
        None,
        "nothing in the window"
    );
    Ok(())
}

/// V7 R14: a window holds a post by its instant, not by how its time is spelled. Break: compare the times as text, and
/// 14:00 at -02:00 falls before 15:00 UTC.
#[test]
fn a_post_is_in_the_window_by_its_instant_whatever_its_offset() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let post = Post {
        at: "2026-11-01T14:00:00-02:00".parse()?,
        ..peer_post(Decision::Changes, "Holds: LN-09.")?
    };
    let count = PrCount::of(&task, URL, &[post], "2026-11-01T15:00:00+00:00".parse()?).ok_or("no count")?;
    assert_eq!(count.posts, 1, "16:00 UTC is after 15:00 UTC");
    Ok(())
}

#[test]
fn a_post_cites_each_rule_id_once_and_no_id_inside_a_longer_word() -> Outcome {
    let text = "LN-09, TH§3.21x and TH:Z4; XLN-10, LN-0912, LT-15,LS-48, D-122 and LN-09 again.";
    let post = peer_post(Decision::Changes, text)?;
    assert_eq!(post.rules(), ["LN-09", "TH§3", "TH:Z4", "LT-15", "LS-48", "D-122"]);
    Ok(())
}

/// An approve that names a crafted, costly finding blocks nothing: only a change request can.
#[test]
fn an_approve_with_a_crafted_costly_finding_blocks_nothing() -> Outcome {
    let text = "**Bypass** (`x.py:3`).\n- Trigger: crafted\n- Fix: costly\n- Rule: LN-09";
    assert!(!peer_post(Decision::Approve, text)?.crafted());
    Ok(())
}

/// Fidelity reads a post's findings as `co verdict` does. Break: split the post on every numbered line,
/// and the Components bullet turns the crafted nit into a crafted costly blocker.
#[test]
fn a_list_after_the_findings_lends_the_last_finding_no_fix_line() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "1. **Nit**.\n   - Trigger: crafted\n   - Fix: small\n   - Rule: none\n\n\
         Components:\n- Fix: costly rework of the callers: held.",
    )?;
    assert!(!post.crafted());
    Ok(())
}

/// A quoted ```` ``` ```` block holding a `~~~` line keeps each finding its own
/// lines. Break: end a fenced block at any fence, and finding 2 joins finding 1.
#[test]
fn a_quoted_block_holding_the_other_fence_ends_no_finding_early() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "1. **Doc**.\n   ```markdown\n   ~~~\n   ```\n   - Trigger: crafted\n   - Fix: small\n   - Rule: none\n\
         2. **Leak**.\n   - Trigger: realistic\n   - Fix: costly\n   - Rule: LN-09",
    )?;
    assert!(!post.crafted());
    Ok(())
}

/// A typed review's one tagged finding may stand alone. Break: read only
/// numbered findings.
#[test]
fn a_post_with_no_numbered_finding_is_one_finding() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "**Bypass** (`x.py:3`).\n- Trigger: crafted\n- Fix: costly\n- Rule: LN-09",
    )?;
    assert!(post.crafted());
    Ok(())
}

/// The text before a post's first numbered line is a finding too.
#[test]
fn a_typed_finding_before_a_numbered_components_list_counts() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "**Bypass** (`x.py:3`).\n- Trigger: crafted\n- Fix: costly\n- Rule: LN-09\n\n\
         Components:\n1. `x.py`'s callers: finding above.\n2. The stored rows: held.",
    )?;
    assert!(post.crafted());
    Ok(())
}

/// A post that numbers no finding is read whole.
#[test]
fn a_typed_finding_after_its_components_list_counts() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "Components:\n- `x.py`'s callers: the finding below.\n\n\
         **Bypass** (`x.py:3`).\n- Trigger: crafted\n- Fix: costly\n- Rule: LN-09",
    )?;
    assert!(post.crafted());
    Ok(())
}

/// A typed finding after a components list counts after numbered ones.
#[test]
fn a_typed_finding_under_a_heading_after_numbered_findings_counts() -> Outcome {
    let post = peer_post(
        Decision::Changes,
        "1. nit (`y.py:1`).\n- Trigger: realistic\n- Fix: small\n- Rule: none\n\n\
         Components:\n- callers: held\n\n\
         **Bypass** (`x.py:3`).\n- Trigger: crafted\n- Fix: costly\n- Rule: LN-09",
    )?;
    assert!(post.crafted());
    Ok(())
}

/// The report's JSON, the fields this test reads.
#[derive(Deserialize)]
struct Written {
    v: u32,
    agents: Vec<WrittenAgent>,
}

#[derive(Deserialize)]
struct WrittenAgent {
    role: String,
    load: String,
}

#[test]
fn the_report_joins_loads_counters_and_issues_in_one_line() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    Poster::new(&folder, &task, "peer", "developer").verdict(Decision::Changes, HEAD, "Rule: LN-09")?;
    let root = folder.suite().root().join("projects");
    let calls = [
        Call::read(&card(), None),
        Call::bash("gh issue create --title a", "https://github.com/o/r/issues/7"),
    ];
    let security = Meta {
        agent_type: "general-purpose",
        description: "PR 9 security",
    };
    let audit = root.join("p").join("s-1").join("subagents").join("agent-a.jsonl");
    transcript(
        &audit,
        &format!("You are the security auditor on {URL}."),
        &calls,
        Some(security),
    )?;
    let logs = Meta {
        agent_type: "general-purpose",
        description: "logs",
    };
    let summary = root.join("p").join("s-2").join("subagents").join("agent-b.jsonl");
    transcript(&summary, "Summarize the logs.", &[], Some(logs))?;
    let tasks = folder.store().tasks()?.tasks;
    let roles = roles();
    let agents = Agent::all(&root, Timestamp::UNIX_EPOCH, &Unknown);
    let roster = Roster::of(folder.store())?;
    let report = Report::of(
        sources(&folder, &tasks, &agents, &roles),
        Timestamp::UNIX_EPOCH,
        &[],
        &roster,
    )?;
    let loads: Vec<(&str, Load)> = report.agents.iter().map(|a| (a.role.as_str(), a.load)).collect();
    assert_eq!(loads, [("security-auditor", Load::Whole)]);
    let issues: Vec<(&str, Vec<&str>)> = report
        .issues
        .iter()
        .map(|(under, urls)| (under.as_str(), urls.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(issues, [(URL, vec!["https://github.com/o/r/issues/7"])]);
    assert_eq!(
        report.summary(),
        "fidelity since 1970-01-01T00:00Z, each agent from its context then: cards 1/1 role agents (0 part, 0 none, 1 off-pin); 1 PRs, 0 past 3 rounds, \
         0 blocked on crafted+costly, rule ids in 100% of 1 review posts; 1 issues filed"
    );
    let written: Written = serde_json::from_str(&report.to_json()?)?;
    let agent = written.agents.first().ok_or("no agent")?;
    assert_eq!(
        (written.v, agent.role.as_str(), agent.load.as_str()),
        (2, "security-auditor", "whole")
    );
    Ok(())
}

#[test]
fn a_share_rounds_half_to_even_as_python_does() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    for (n, text) in ["LN-09 cited.", "none", "none", "none", "none", "none", "none", "none"]
        .iter()
        .enumerate()
    {
        let sha = format!("{n:0>40}");
        Poster::new(&folder, &task, "peer", "developer").verdict(Decision::Approve, &sha, text)?;
    }
    let tasks = folder.store().tasks()?.tasks;
    let roles = roles();
    let roster = Roster::of(folder.store())?;
    let report = Report::of(
        sources(&folder, &tasks, &[], &roles),
        Timestamp::UNIX_EPOCH,
        &[],
        &roster,
    )?;
    assert!(
        report.summary().contains("rule ids in 12% of 8 review posts"),
        "{}",
        report.summary()
    );
    Ok(())
}

#[test]
fn a_main_session_takes_the_role_its_member_holds_on_its_tasks() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let root = folder.suite().root().join("projects");
    transcript(&root.join("p").join("s-1.jsonl"), "anything", &[], None)?;
    let tasks = folder.store().tasks()?.tasks;
    let roles = roles();
    let agents = Agent::all(&root, Timestamp::UNIX_EPOCH, &Unknown);
    let roster = Roster::of(folder.store())?;
    let unrecorded = Report::of(
        sources(&folder, &tasks, &agents, &roles),
        Timestamp::UNIX_EPOCH,
        &[],
        &roster,
    )?;
    assert_eq!(unrecorded.agents, [], "no record ties the session to a member");
    let record = SessionRecord {
        host_session_id: Some("local_peer".to_owned()),
        session_id: Some("s-1".to_owned()),
        ..SessionRecord::default()
    };
    let report = Report::of(
        sources(&folder, &tasks, &agents, &roles),
        Timestamp::UNIX_EPOCH,
        &[record],
        &roster,
    )?;
    let loads: Vec<(&str, &[String], Load)> = report
        .agents
        .iter()
        .map(|a| (a.role.as_str(), a.tasks.as_slice(), a.load))
        .collect();
    assert_eq!(loads, [("developer", [task.id].as_slice(), Load::Unread)]);
    let written: Written = serde_json::from_str(&report.to_json()?)?;
    let load = written.agents.first().map(|agent| agent.load.as_str());
    assert_eq!(load, Some("none"), "the word the morning report reads");
    Ok(())
}

/// A standing member's role wins over the role it holds on tasks, and an empty one
/// reads as none.
#[test]
fn a_standing_role_wins_and_an_empty_one_reads_as_none() -> Outcome {
    for (standing, expected) in [("reviewer", "reviewer"), ("", "developer")] {
        let folder = TaskFolder::open();
        folder.staffed();
        let hired = Change::Hired {
            at: AT.parse::<At>()?,
            session: "local_peer".to_owned(),
            name: "dry-peer".to_owned(),
            role: standing.to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line()?;
        folder
            .store()
            .write(|write| write.add_lines("staff", &[line], "hire"))?;
        let root = folder.suite().root().join("projects");
        transcript(&root.join("p").join("s-1.jsonl"), "anything", &[], None)?;
        let tasks = folder.store().tasks()?.tasks;
        let agents = Agent::all(&root, Timestamp::UNIX_EPOCH, &Unknown);
        let roles = roles();
        let roster = Roster::of(folder.store())?;
        let record = SessionRecord {
            host_session_id: Some("local_peer".to_owned()),
            session_id: Some("s-1".to_owned()),
            ..SessionRecord::default()
        };
        let report = Report::of(
            sources(&folder, &tasks, &agents, &roles),
            Timestamp::UNIX_EPOCH,
            &[record],
            &roster,
        )?;
        let found: Vec<&str> = report.agents.iter().map(|agent| agent.role.as_str()).collect();
        assert_eq!(found, [expected], "standing role {standing:?}");
    }
    Ok(())
}
