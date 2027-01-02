//! `co verdict`: what it records, prints, answers and refuses.

use std::{
    error::Error,
    ffi::OsStr,
    time::Duration,
};

use co_cli::cmd::hook::long::Whole;
use co_core::{
    Config,
    Decision,
    MetEnd,
    MetSaid,
    PrDecided,
    ReviewsJudged,
    Scope,
    StaffLimits,
    Verdict,
    Worked,
};
use co_fixtures::{
    clock::StoppedAt,
    github::{
        Batch,
        TRUNK,
    },
    staff::{
        NOON,
        hired,
        rest,
    },
    tasks::{
        Stopped,
        found,
        subject,
        verdict_of,
    },
};
use co_github::{
    Activity,
    Compare,
    FileDiff,
    Login,
    Note,
};
use co_memory::finder::{
    About,
    Switch,
    Turned,
};
use co_messages::{
    answer,
    doubles::{
        NoSecret,
        OpenPrs,
        Unasked,
    },
    envelope,
    send::Sending,
};
use co_review::kept::{
    Given,
    Kept,
    Known,
    Look,
    mark,
};
use co_store::{
    roster::{
        Began,
        Holds,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    task::TAKE_BACK,
};

use super::*;
use crate::{
    decided::Decides as _,
    ran::Closed,
};

/// The daemon hears of each approve and tells the author once the last came. Breaks: tell it of a `changes`; tell it of
/// the last approve alone, which `co verdict` cannot know for sure; message the team lead, or name the one that merges
/// for the writer to wake.
#[test]
fn an_approve_is_handed_to_the_daemon_and_wakes_nobody_once_the_reviews_are_complete() {
    let desk = Desk::new();
    let approved = || desk.sent.1.lock().expect("the queue").approved.len();
    desk.judge("team-lead", &["changes", "--note", "a name"]);
    assert_eq!(approved(), 0);
    desk.approve(&["developer", "security-auditor", "team-lead", "architect"]);
    assert_eq!(approved(), 4);
    let out = desk.approve(&["peer"]);
    assert_eq!(
        desk.sent.1.lock().expect("the queue").approved,
        vec![pull(URL); 5]
    );
    assert!(
        !out.contains("notify ") && !out.contains("sent M-"),
        "{out}"
    );
    assert_eq!(desk.sent.waiting(), 0);
}

/// Break: go by what the thread wrote down, and the writer is told to wake a lead whom nobody waits for.
#[test]
fn a_verdict_names_no_reviewer_whom_the_author_s_approve_stands_for() {
    let mut desk = Desk::new();
    desk.github.add(URL, HEAD, &["src/menu.rs"]);
    let table = desk.build.join("approvals.toml");
    let sample = fs::read_to_string(&table).expect("the sample table");
    fs::remove_file(&table).expect("the shipped table");
    let own = "[gate.merge.own_checks]\n";
    let named = format!("{own}\"{REPO}\" = [\"{}\"]\n", desk.task());
    fs::write(&table, sample.replace(own, &named)).expect("the table");
    let out = desk.approve(&["developer", "peer"]);
    assert!(!out.contains("notify "), "{out}");
}

/// test_a_message_that_fails_leaves_the_verdict. Break: return a failed word to the daemon as the
/// command's refusal, and the member reruns a verdict that landed.
#[test]
fn a_message_that_fails_leaves_the_verdict() {
    let desk = Desk::answering(Some("disk full"));
    let approved = desk.approve(&["developer", "peer", "security-auditor", "architect"]);
    assert!(
        approved.contains("recorded: developer approve"),
        "{approved}"
    );
    let out = desk.approve(&["team-lead"]);
    assert!(
        out.starts_with(&format!("recorded: team-lead approve on {URL} at {HEAD}\n")),
        "{out}"
    );
    assert!(
        !out.contains("notify "),
        "the merge is the author's to ask for: {out}"
    );
    let task = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task");
    let last = task.verdicts().next_back().expect("a verdict");
    assert_eq!(
        (last.session, last.body.role.as_str()),
        ("local_team-lead", "team-lead")
    );
}

/// A verdict whose PR's carry GitHub does not tell is recorded and exits well, naming nobody's turn; a `changes` says when
/// the developer hears of it. Break: return the failed read as the command's refusal, and the member reruns a verdict that
/// landed.
#[test]
fn a_carry_github_does_not_tell_leaves_the_verdict() {
    let mut desk = Desk::answering(None);
    desk.github.parents_fail = true;
    let recorded = |out: &str, decision: &str| {
        let thread = desk.thread();
        let line = format!(
            "recorded: developer {decision} on {URL} at {HEAD}\nthread: {}\n",
            thread.display()
        );
        out.strip_prefix(&line).map(str::to_owned)
    };
    let out = desk.judge("peer", &["approve"]);
    assert_eq!(recorded(&out, "approve").as_deref(), Some(""), "{out}");
    let out = desk.judge("peer", &["changes", "--note", "a name"]);
    let told = recorded(&out, "changes").unwrap_or_default();
    let hears = "local_developer (dry-developer) hears of your changes by itself: ";
    assert!(told.starts_with(hears), "{out}");
    let task = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task");
    let last = task.verdicts().next_back().expect("a verdict");
    assert_eq!(last.session, "local_peer");
}

/// test_a_pr_a_person_merged_is_no_ones_turn_once_synced: a late verdict on a merged PR wakes no one, the manager
/// included. Breaks: wake the managers when the turn names nobody, and the manager is asked to act on a merged PR;
/// say nothing, and the writer cannot tell the PR settled.
#[test]
fn a_late_verdict_on_a_merged_pr_wakes_no_one() {
    let desk = Desk::new();
    desk.approve(&["developer", "team-lead"]);
    let settled = Body::from(PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    });
    desk.case
        .folder
        .append(&desk.case.task, &session("local_manager"), settled, None)
        .expect("settled");
    let typed = desk.case.saved(
        "findings.json",
        r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "callers", "held": true, "why": "none changed", "shown": ["build/approvals.toml:1"]}]}"#,
    );
    let out = desk
        .verdict("peer", &[URL, "--sha", HEAD, "--findings", &typed])
        .expect("recorded");
    assert!(!out.contains("notify"), "{out}");
    assert!(out.contains("\nmerged: no one to wake\n"), "{out}");
}

/// A verdict on a PR GitHub reports merged, while the task holds no settle for it, wakes no one and records the
/// settle, so later readers of the task find the PR merged too. Breaks: read only the task's settles, and a post-merge
/// approve wakes the PR's team lead (issue 772); print the line but record nothing, and the task keeps the PR open.
#[test]
fn a_verdict_on_a_pr_github_reports_merged_records_it_settled_and_wakes_no_one() {
    let mut desk = Desk::new();
    desk.approve(&["developer", "team-lead"]);
    desk.github.prs.get_mut(URL).expect("the PR").state = PrState::Merged;
    let out = desk.judge("peer", &["approve"]);
    assert!(!out.contains("notify"), "{out}");
    assert!(out.contains("\nmerged: no one to wake\n"), "{out}");
    let task = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task");
    let settled = task
        .settled
        .get(&pull(URL))
        .map(|settled| settled.body.state);
    assert_eq!(settled, Some(PrState::Merged));
}

/// A verdict on a commit that the request has left is refused, and what changed since stands above the refusal. Break:
/// name the two commits alone, and the reviewer has to ask for what lies between; print with it what the request merged from
/// its base; or tell of an output that takes nothing alone, and the verdict passes for recorded.
#[test]
fn a_verdict_on_an_old_head_prints_what_changed_since() {
    let mut desk = Desk::new();
    let clone = desk.case.home.path().join("tool");
    clone.init("main");
    let commit = |text: &str| {
        fs::write(clone.join("a.txt"), text).expect("the file");
        clone.commit_all(text)
    };
    commit("zero");
    clone.run(&["checkout", "-q", "-b", "request"]);
    let read = commit("one");
    clone.run(&["checkout", "-q", "main"]);
    fs::write(clone.join("of-main.txt"), "of main\n").expect("the file");
    let base = clone.commit_all("the base moves on");
    clone.run(&["checkout", "-q", "request"]);
    clone.run(&["merge", "-q", "--no-edit", "main"]);
    let next = commit("two");
    let pr = desk.github.prs.get_mut(URL).expect("the PR");
    (pr.head_sha, pr.base_sha) = (commit_id(&next), Some(commit_id(&base)));
    let whole = r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "callers", "held": true, "why": "none changed", "shown": ["build/approvals.toml:1"]}]}"#;
    let (typed, at) = (
        desk.case.saved("findings.json", whole),
        clone.display().to_string(),
    );
    let mut out = Vec::new();
    let args = [URL, "--sha", &read, "--findings", &typed, "--clone", &at];
    let refused = desk
        .verdict_into(&mut out, "peer", &args)
        .expect_err("an old head")
        .to_string();
    assert!(
        refused.contains(&format!("then approve with --sha {next}. It stands above.")),
        "{refused}"
    );
    let out = String::from_utf8(out).expect("text");
    assert!(
        out.starts_with(&format!(
            "since: {read}\nhead: {next}\nmerged since: {base} of "
        )),
        "{out}"
    );
    assert!(
        out.contains("\nfiles:\na.txt\n") && !out.contains("of-main.txt"),
        "{out}"
    );
    assert!(out.contains("-one") && out.contains("+two"), "{out}");

    let refused = desk
        .verdict_into(&mut Closed, "peer", &args)
        .expect_err("nobody reads");
    assert!(
        refused.to_string().ends_with(&format!("with --sha {next}")),
        "{refused}"
    );
}

/// Breaks: measure the read, or print what is unread, without the marks of the base.
#[test]
fn a_generated_file_counts_in_no_read_since_the_last_verdict() {
    let mut desk = Desk::new();
    let clone = desk.case.home.path().join("tool");
    clone.init("main");
    let commit = |own: &str, made: &str| {
        fs::write(clone.join("a.txt"), own).expect("the file");
        fs::write(clone.join("made.json"), made.repeat(20_000)).expect("the file");
        clone.commit_all("a commit")
    };
    fs::write(
        clone.join(".gitattributes"),
        "made.json linguist-generated\n",
    )
    .expect("the marks");
    let base = commit("", "0,");
    let own = "a line of the request\n".repeat(200);
    let read = commit(&own, "1,");
    let next = commit(&format!("{own}one more\n"), "2,");
    let at = clone.display().to_string();
    let typed = |scope: &str| {
        let findings = format!(
            r#"{{"decision": "approve", "read": "{scope}", "findings": [], "components": [{{"name": "callers", "held": true, "why": "none changed", "shown": ["build/approvals.toml:1"]}}]}}"#
        );
        desk.case.saved(&format!("{scope}.json"), &findings)
    };
    let (whole, since) = (typed("whole"), typed("since"));
    let pr = desk.github.prs.get_mut(URL).expect("the PR");
    pr.base = TRUNK.to_owned();
    (pr.head_sha, pr.base_sha) = (commit_id(&read), Some(commit_id(&base)));
    let first = [URL, "--sha", &read, "--findings", &whole, "--clone", &at];
    desk.verdict("peer", &first).expect("the first verdict");
    desk.github.prs.get_mut(URL).expect("the PR").head_sha = commit_id(&next);
    let mut out = Vec::new();
    desk.verdict_into(&mut out, "peer", &first)
        .expect_err("an old head");
    let out = String::from_utf8(out).expect("text");
    assert!(
        out.contains("\nmade.json, 40000 bytes\n") && !out.contains("2,2,"),
        "{out}"
    );
    let second = [URL, "--sha", &next, "--findings", &since, "--clone", &at];
    desk.verdict("peer", &second)
        .expect("a read of the one line");
}

/// Break: end the command where its reader left, and the verdict stands while its author's ask stays open.
#[test]
fn a_verdict_nobody_reads_the_end_of_still_answers_its_author() {
    let desk = Desk::new();
    desk.sent.1.lock().expect("the queue").open =
        vec![review_ask("M-0011", "developer", URL)];
    let args = [URL, "changes", "--sha", HEAD, "--note", "a race"];
    desk.verdict_into(&mut Piped::new(Closed), "peer", &args)
        .expect("recorded");
    assert_eq!(desk.sent.1.lock().expect("the queue").taken.len(), 1);
}

/// Breaks: drop the checks from the `recorded:` line, and the member cannot see which it recorded; split `--checks`
/// without trimming, and a spaced list records ` lint`; print no `notify` line, and the writer wakes nobody; let the next
/// verdict through without `--met`, or lose what it says, and nobody answers for what a review missed.
#[test]
fn a_verdict_prints_its_checks_its_thread_and_whom_it_wakes() {
    let desk = Desk::new();
    let past = StoppedAt(Timestamp::now() - TAKE_BACK - Duration::from_secs(60));
    let past = Store::folder(desk.case.folder.root()).with_clock(past);
    let yes = ["verdict", desk.task(), URL, "approve", "--sha", HEAD];
    desk.verdict_through(&past, &mut Vec::new(), "peer", &yes)
        .expect("recorded");
    desk.approve(&["security-auditor", "team-lead", "architect"]);
    let out = desk.judge("developer", &["approve", "--checks", "build, lint,,test"]);
    assert_eq!(
        out,
        format!(
            "recorded: developer approve on {URL} at {HEAD}, checks build, lint, test\nthread: {path}\n",
            path = desk.thread().display()
        )
    );
    let mut out = Vec::new();
    let words = [URL, "changes", "--sha", HEAD, "--note", "a race"];
    let leaves = desk.verdict_into(&mut out, "peer", &words);
    assert_eq!(leaves.expect("recorded"), Leaves::More, "an answer is owed");
    let out = String::from_utf8(out).expect("text");
    let owed = format!("\n1. you took your yes on {URL} back at the same commit\n");
    let (told, asked) = out
        .split_once("Your reviews missed something:")
        .expect("a question");
    assert_eq!(
        told,
        format!(
            "recorded: developer changes on {URL} at {HEAD}\nthread: {path}\n\
             local_developer (dry-developer) hears of your changes by itself: once every seat has its verdict, or 15 minutes \
             after the first changes at this commit, and 2 minutes after yours at the earliest\n\
             notify local_team-lead (dry-team-lead): your turn: {path} at {}\n",
            &HEAD[..7],
            path = desk.thread().display()
        )
    );
    assert!(asked.starts_with(&owed), "{asked}");
    let next = [URL, "approve", "--sha", HEAD];
    let refused = desk
        .verdict("peer", &next)
        .expect_err("an answer is owed")
        .to_string();
    assert!(refused.contains(&owed), "{refused}");
    let answer = ["--met", "1=once the race shows only under load"];
    let out = desk
        .verdict("peer", &[&next[..], &answer].concat())
        .expect("recorded");
    assert!(!out.contains("Your reviews missed"), "{out}");
}

/// Break: count each yes that its reviewer takes back, and who mends a verdict by the thread printed after it answers for a
/// miss.
#[test]
fn a_reviewer_replaces_its_yes_at_once_and_owes_no_answer() {
    let desk = Desk::new();
    desk.judge("peer", &["approve"]);
    let out = desk.judge("peer", &["changes", "--note", "a race"]);
    assert!(!out.contains("Your reviews missed"), "{out}");
    desk.judge("peer", &["approve"]);
}

/// A typed approve over a finding that the team lead calls no fault asks the daemon for the message it names, and prints what
/// that says. Breaks: take the id without asking, and the review is refused as naming a message nobody read; print
/// nothing of it, and a wrong number passes unseen.
#[test]
fn an_approve_over_a_finding_called_wrong_reads_the_lead_s_message() {
    let desk = Desk::new();
    let part = r#""components": [{"name": "callers", "held": true, "why": "none changed", "shown": ["build/approvals.toml:1"]}]"#;
    let review = |file: &str, rest: &str| {
        let typed = desk
            .case
            .saved(file, &format!(r#"{{"read": "whole", {part}, {rest}}}"#));
        desk.verdict("peer", &[URL, "--sha", HEAD, "--findings", &typed])
    };
    let found = r#""decision": "changes", "findings": [{"where": "build/approvals.toml:1", "text": "t", "severity": "medium", "mend": "now", "trigger": "realistic", "fix": "small", "rule": "none"}]"#;
    review("changes.json", found).expect("recorded");
    let left = |id: &str| {
        format!(
            r#""decision": "approve", "findings": [], "prior": [{{"finding": 1, "fixed": false, "wrong": "{id}"}}]"#
        )
    };
    let refusal = review("unread.json", &left("the lead"))
        .expect_err("no id")
        .to_string();
    assert!(refusal.starts_with("--findings: wrong: "), "{refusal}");
    let out = review("approve.json", &left("M-0007")).expect("recorded");
    assert!(
        out.contains(
            "\ncalled no fault by M-0007, sent 2026-12-17T16:26:38+00:00: \"Finding 1 stays open.\"\n  Warning: it is older \
             than the finding, made at "
        ),
        "{out}"
    );
    let thread = fs::read_to_string(desk.thread()).expect("the thread");
    assert!(
        thread.contains("- 1: no fault, the team lead says in M-0007"),
        "{thread}"
    );
}

/// Breaks: record a verdict where none is given; leave out what the settings check finds at the merge; ask at another commit than the head; take a command that names a note or
/// checks for the question; record an approve that leaves its question open.
#[test]
fn a_verdict_without_a_decision_asks_the_reviewer_and_records_none() {
    let desk = Desk::new();
    let questions = desk.build.join("questions.toml");
    fs::remove_file(&questions).expect("the shipped questions");
    let refused = desk
        .verdict("peer", &[URL])
        .expect_err("nothing is asked")
        .to_string();
    assert!(refused.starts_with("name the decision"), "{refused}");
    fs::write(
        &questions,
        r#"author = "Show each."
asked_at_once = { small = 3, large = 5, lines = 100 }
[[set]]
name = "own"
role = "developer"
any = true
[[set.question]]
name = "case"
text = "Which input is untried?"
card = "cards/developer.md:5"
"#,
    )
    .expect("questions of a role");
    let asked = desk.verdict("peer", &[URL]).expect("the questions");
    assert!(
        asked.contains("- case: Which input is untried?\n"),
        "{asked}"
    );
    let found = "at the head: `co settings check` finds a stale command";
    desk.sent.1.lock().expect("the queue").settings = Some(found.to_owned());
    let beside = desk
        .verdict("peer", &[URL])
        .expect("the questions and what is found");
    assert_eq!(beside, format!("{asked}{found}\n"));
    desk.sent.1.lock().expect("the queue").settings = None;
    assert_eq!(
        desk.verdict("peer", &[URL, "--sha", HEAD])
            .expect("the same"),
        asked
    );
    assert!(!desk.thread().exists(), "no verdict is recorded");
    assert_eq!(desk.sent.waiting(), 0);
    let other = desk.verdict("peer", &[URL, "--sha", &"c".repeat(40)]);
    assert!(
        other
            .expect_err("not the head")
            .to_string()
            .contains(" is at ")
    );
    let noted = desk.verdict("peer", &[URL, "--sha", HEAD, "--note", "a race"]);
    assert!(
        noted
            .expect_err("no decision")
            .to_string()
            .starts_with("name the decision")
    );
    let refused = desk.verdict("peer", &[URL, "approve", "--sha", HEAD]);
    let refused = refused.expect_err("a question is open").to_string();
    assert!(
        refused.contains(
            "no verdict is recorded: 1 question(s) of your role have no answer."
        ),
        "{refused}"
    );
    let twice = [URL, "approve", "--sha", HEAD, "--checks", "covers:all"];
    let twice = desk.verdict("peer", &twice).expect_err("two reasons");
    assert_eq!(
        twice.to_string(),
        format!(
            "{refused}\n--checks covers:all: covers: and not-covered: name one decision id, as covers:P-0001."
        )
    );
    assert!(!desk.thread().exists(), "no verdict is recorded");
}

/// Break: write to the author by name, which the daemon refuses, and nobody hears that an approve waits for their answers.
#[test]
fn an_approve_that_waits_for_answers_is_told_at_the_row_of_the_request() {
    let mut desk = Desk::new();
    let calls = r#"mode = "held"
author = "Answer each."
reviewer = "Open each place."
skip = []
[question]
silent = "It never answers?"
[kind.site-read]
what = "a page"
asks = ["silent"]
[example]
call = "a read"
question = "silent"
good = "shown: a.rs:1"
bad = "cannot: it answers."
why = "It hopes."
[language.rust]
files = [".rs"]
comment = '^\s*//'
[[language.rust.call]]
kind = "site-read"
find = ['http\.get\(']
"#;
    for (file, text) in [
        ("outside.toml", calls),
        (
            "exchange.toml",
            "for = \"all\"\nbegins = \"begins.jsonl\"\n",
        ),
    ] {
        let file = desk.build.join(file);
        fs::remove_file(&file).expect("the shipped settings");
        fs::write(file, text).expect("settings");
    }
    desk.plans(OWNED);
    let of = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    desk.records([of.into()]);
    desk.github.add(URL, HEAD, &["src/net.rs"]);
    let code = "fn go() {\n    http.get(first);\n}";
    let patch = "@@ -0,0 +1,3 @@\n+fn go() {\n+    http.get(first);\n+}\n";
    desk.github
        .patches
        .insert("src/net.rs".to_owned(), patch.to_owned());
    let at = (REPO.to_owned(), "src/net.rs".to_owned(), HEAD.to_owned());
    desk.github.texts.insert(at, code.to_owned());
    for key in ["developer", "peer"] {
        desk.hired(key);
        desk.case.staff(Change::Began(Began {
            at: NOON.parse().expect("a time"),
            session: format!("local_{key}"),
            conversation: format!("claude-{key}"),
            empty: true,
        }));
    }

    let refused = desk.verdict("peer", &[URL, "approve", "--sha", HEAD]);
    let refused = refused.expect_err("no answers yet").to_string();
    assert!(refused.contains("is told at its row"), "{refused}");
    let row = format!("{}/A", desk.task());
    let told = desk.sent.mail(&row);
    let [(Kind::Prompt, text)] = told.as_slice() else {
        panic!("{told:?}");
    };
    assert!(text.contains("waits for its author's answers"), "{text}");
    assert_eq!(desk.sent.waiting(), 0);

    let build = Build::at(&desk.build);
    let history = History {
        tasks: "9a8b7c".into(),
        log: Vec::new(),
    };
    let messages = desk.case.home.path().join("messages");
    let mailroom = Mailroom::start(&messages, &history, NOON.parse().expect("a time"));
    let sending = Sending {
        room: Arc::new(Room::of(mailroom.expect("a mailroom"))),
        staff: Arc::new(KeptStaff::of(Arc::clone(
            desk.case.folder.shared().reading(),
        ))),
        secrets: Arc::new(NoSecret),
        settlements: Arc::new(OpenPrs),
        hearing: Arc::new(Unasked),
        clock: Arc::new(Stopped),
        settings: Settings::from(SettingsSet {
            config: Config::load(&build).expect("the settings"),
            build,
            limits: StaffLimits::default(),
        }),
    };
    let peer = envelope::Asking {
        name: "peer".parse().expect("a name"),
        member: "local_peer".parse().expect("a session"),
        session: "local_peer".parse().expect("a session"),
    };
    let sends = |address: &str| {
        let outgoing = Outgoing {
            address: address.to_owned(),
            text: text.clone(),
            kind: Kind::Prompt,
            about: None,
        };
        <Sending as answer::Answer<SendRoute>>::answer(&sending, &peer, outgoing)
    };
    let by_name = sends("local_developer").expect_err("a worker by name");
    let by_name = by_name.to_string();
    assert!(by_name.contains("not to a worker by name"), "{by_name}");
    let landed = sends(&row).expect("the row takes it");
    assert_eq!(
        landed.action.map(|action| action.to_string()),
        Some(format!("developer/work/{row}"))
    );
}

/// Breaks: record a review of a draft; refuse its author's; lose the words, or those before them; hand them in as if no word
/// stood outside the fields; or keep the form after the verdict.
#[test]
fn a_review_of_a_draft_is_not_recorded_and_lies_in_its_form() {
    let mut desk = Desk::new();
    desk.case.hire("peer", "developer");
    desk.github.drafts.insert(URL.to_owned());
    let refused = desk
        .verdict("peer", &[URL])
        .expect_err("a draft")
        .to_string();
    assert!(
        refused.contains("is a draft") && !refused.contains("form"),
        "{refused}"
    );
    desk.judge("developer", &["approve"]);
    let recorded = fs::read(desk.thread()).expect("the author's own verdict");
    let says = |note: &str| {
        let line = [URL, "changes", "--sha", HEAD, "--note", note];
        desk.verdict("peer", &line)
            .expect_err("a draft")
            .to_string()
    };
    let work = Home::at(desk.case.home.path()).work().join("peer");
    let form = ReviewForm::path(&work, &pull(URL), None);
    let early = says("a race in the menu");
    assert!(
        early.contains("is a draft") && early.contains(&form.display().to_string()),
        "{early}"
    );
    let twice = says("another word");
    assert!(
        twice.contains("are not kept: your review lies in"),
        "{twice}"
    );
    let after = fs::read(desk.thread()).expect("the thread");
    assert_eq!(after, recorded, "no verdict is recorded");
    let text = fs::read_to_string(&form).expect("the form");
    for part in ["a race in the menu", r#""decision": "changes""#, HEAD] {
        assert!(text.contains(part), "{part}: {text}");
    }

    desk.github.drafts.clear();
    let mut out = Vec::new();
    let handed = desk.verdict_by(&mut out, "peer", &["verdict", URL]);
    let gaps = handed.expect_err("its words are in no field").to_string();
    assert!(gaps.contains("the findings.words: "), "{gaps}");
    desk.judge("peer", &["approve"]);
    assert!(!form.exists(), "a verdict stands in its place");
}

/// Breaks: hand a form in while its request is a draft; take it away then; or leave out that its reviewer waits for the
/// request.
#[test]
fn a_form_handed_in_on_a_draft_stays_and_waits() {
    let mut desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let form = desk.form("auditor").expect("a form");
    let waits = || ReviewForm::read(&form).expect("the form").draft;
    assert!(!waits(), "the request is ready");
    desk.github.drafts.insert(URL.to_owned());
    let mut out = Vec::new();
    let handed = desk.verdict_by(&mut out, "auditor", &["verdict", URL]);
    let refused = handed.expect_err("a draft").to_string();
    assert!(
        refused.contains("is a draft")
            && refused.contains("Your review stays in its form"),
        "{refused}"
    );
    assert!(waits() && !desk.thread().exists());
    desk.github.drafts.clear();
    desk.form("auditor").expect("the form once more");
    assert!(!waits(), "a take of the ready request");
}

/// Breaks: let the review that an author gives apart from its work fill in the form of its self-review; or give one of its own to
/// a review of another request, or to that of who wrote nothing.
#[test]
fn an_authors_review_apart_has_a_form_of_its_own() {
    let desk = Desk::new();
    for key in ["developer", "peer"] {
        desk.case.hire(key, "developer");
    }
    let other = PullRequestRef {
        number: 8,
        ..pull(URL)
    };
    let own = [
        desk.form_path("developer", &pull(URL)),
        desk.form_path("peer", &pull(URL)),
    ];
    for key in ["developer", "peer"] {
        let at = "2026-12-17T10:00:00+00:00".parse().expect("a time");
        let (session, conversation) = (format!("local_{key}"), format!("claude-{key}"));
        desk.case.staff(Change::Began(Began {
            at,
            session: session.clone(),
            conversation: conversation.clone(),
            empty: true,
        }));
        desk.case.staff(Change::Holds(Holds {
            at,
            session,
            conversation,
            actions: vec![Action::review("developer", pull(URL).into())],
            begun: true,
            given: Vec::new(),
        }));
    }
    let apart = desk.form_path("developer", &pull(URL));
    assert_eq!(
        apart.file_name(),
        Some(OsStr::new("ada-company-9-developer.json"))
    );
    assert_ne!(apart, own[0]);
    assert_eq!(desk.form_path("peer", &pull(URL)), own[1]);
    let of_other = desk.form_path("developer", &other);
    assert_eq!(of_other.file_name(), Some(OsStr::new("ada-company-8.json")));
}

/// A route agreement names no PR, so it prints no thread and sends nothing. Break: print a thread for any subject,
/// and a route verdict names a file that is no thread.
#[test]
fn a_verdict_on_no_pr_prints_only_what_it_recorded() {
    let desk = Desk::new();
    let out = desk
        .verdict("security-auditor", &["route", "approve"])
        .expect("recorded");
    assert_eq!(out, "recorded: security-auditor approve on route\n");
    assert_eq!(desk.sent.waiting(), 0);
}

/// Breaks: let a `changes` wait on the queue, and a reviewer with an open ask cannot stop a PR; let an approve
/// skip it, and a member steps forward past its asks; or let a diff wait, and who is asked to read a change can't.
#[test]
fn a_changes_verdict_stops_at_once_an_approve_waits_on_the_queue_and_a_diff_never() {
    let suite = TempDir::new().expect("a folder");
    let changes = suite.path().join("changes.json");
    fs::write(
        &changes,
        r#"{"decision": "changes", "read": "whole", "findings": [], "components": []}"#,
    )
    .expect("findings");
    let typed = changes.display().to_string();
    let cases: [(&[&str], QueueCheck); 5] = [
        (&["verdict", "T-0001", URL, "approve"], QueueCheck::Forward),
        (
            &["verdict", "T-0001", URL, "changes"],
            QueueCheck::Stop(Stop::Changes),
        ),
        (
            &["verdict", "T-0001", URL, "--findings", &typed],
            QueueCheck::Stop(Stop::Changes),
        ),
        (
            &["verdict", "T-0001", "route", "approve"],
            QueueCheck::Forward,
        ),
        (&["pr", "diff", URL], QueueCheck::Resolve),
    ];
    for (args, check) in cases {
        assert_eq!(action(args).queue(), check, "{args:?}");
    }
}

/// Breaks: leave the author's ask open, and the reviewer answers it by hand after its verdict; end each ask that names the
/// PR, and the lead's question is closed by a verdict that does not answer it; or answer in words, and the author hears at
/// once of `changes` that their reviewer may still take back, or of an approve before the last one came.
#[test]
fn a_verdict_ends_the_author_s_ask_for_it_and_no_other() {
    for decision in ["approve", "changes"] {
        let desk = Desk::new();
        desk.sent.1.lock().expect("the queue").open = vec![
            review_ask("M-0011", "developer", URL),
            review_ask("M-0012", "team-lead", URL),
            review_ask(
                "M-0013",
                "developer",
                &format!("https://github.com/{REPO}/pull/10"),
            ),
            watcher_ask("M-0014"),
        ];
        let printed = desk.judge("peer", &[decision]);
        let queue = desk.sent.1.lock().expect("the queue");
        let taken = ["M-0011", "M-0014"].map(|id| id.parse().expect("an id"));
        assert_eq!(
            (&queue.resolved, &queue.taken),
            (&vec![], &taken.to_vec()),
            "{decision}"
        );
        let watcher =
            SETTLED.replace("M-0011 from dry-developer", "M-0014 from co-watch");
        assert_eq!(settled(&printed), [SETTLED, &watcher], "{decision}");
    }
}

/// Breaks: ask after any approve; ask at the `changes` itself.
#[test]
fn an_approve_after_the_reviewers_own_changes_asks_the_author_for_a_note() {
    let desk = Desk::new();
    let mut texts = Vec::new();
    for (reviewer, decision) in [
        ("team-lead", "approve"),
        ("peer", "changes"),
        ("peer", "approve"),
    ] {
        desk.sent.1.lock().expect("the queue").open =
            vec![review_ask("M-0011", "developer", URL)];
        desk.judge(reviewer, &[decision]);
        let answers =
            std::mem::take(&mut desk.sent.1.lock().expect("the queue").resolved);
        texts.extend(answers.into_iter().map(|answer| match answer {
            Resolve::Re { text, .. } => {
                text.contains("Would one line have saved this round?")
            }
            other => panic!("{other:?}"),
        }));
    }
    assert_eq!(texts, [true], "the daemon tells of the two before");
}

/// A `changes` at an earlier commit leaves the author's ask open, for the head has no review yet, and one at the head
/// answers it. Break: answer the ask whatever commit the verdict names.
#[test]
fn a_verdict_at_an_earlier_commit_leaves_the_author_s_ask_open() {
    let earlier = "b".repeat(40);
    let mut desk = Desk::new();
    desk.github
        .older
        .insert(URL.to_owned(), vec![commit_id(&earlier)]);
    desk.sent.1.lock().expect("the queue").open =
        vec![review_ask("M-0011", "developer", URL)];
    let printed = desk
        .verdict("peer", &[URL, "changes", "--sha", &earlier])
        .expect("recorded");
    assert!(printed.starts_with(&format!(
        "recorded: developer changes on {URL} at {earlier}\n"
    )));
    assert!(settled(&printed).is_empty(), "{printed}");
    assert!(desk.sent.1.lock().expect("the queue").taken.is_empty());
    assert_eq!(settled(&desk.judge("peer", &["changes"])), [SETTLED]);
}

/// Breaks: record an approve without the check; ask a developer for it; ask a `changes` for it.
#[test]
fn an_auditor_s_approve_waits_for_the_check_that_the_merge_asks_for() {
    let desk = Desk::new();
    let approve = [URL, "approve", "--sha", HEAD];
    let refused = desk.verdict(
        "security-auditor",
        &[&approve[..], &["--checks", "build"]].concat(),
    );

    let refused = refused.expect_err("no check").to_string();
    for says in [
        "`not-critical`: build/approvals.toml",
        "`--checks build,not-critical`",
        "`--critical \"<why, in a sentence>\"`",
    ] {
        assert!(refused.contains(says), "{refused}");
    }
    let task = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task");
    // The staffed task holds what each role said of its route.
    let reviews = task
        .verdicts()
        .filter(|given| given.body.subject.of(&task).link().is_some());
    assert_eq!(reviews.count(), 0);
    desk.judge("developer", &["approve"]);
    desk.judge("security-auditor", &["changes", "--note", "a name"]);
    let said = desk.judge("security-auditor", &["approve", "--checks", "not-critical"]);
    assert!(
        said.starts_with("recorded: security-auditor approve"),
        "{said}"
    );
}

/// Breaks: tell nobody why; take the sentence where nothing asks for a check.
#[test]
fn why_a_request_is_critical_goes_to_its_lead_with_the_approve() {
    let desk = Desk::new();
    let why = ["approve", "--critical", "it says who may merge"];
    let needless = desk.verdict("developer", &[&[URL, "--sha", HEAD], &why[..]].concat());
    let needless = needless.expect_err("nothing asks").to_string();
    assert!(needless.contains("this one lacks none"), "{needless}");

    let said = desk.judge("security-auditor", &why);

    assert!(
        said.starts_with("recorded: security-auditor approve"),
        "{said}"
    );
    let sent = desk.sent.0.lock().expect("the messages");
    let [told] = sent.as_slice() else {
        panic!("one message: {said}");
    };
    assert!(
        told.address == "local_team-lead" && told.text.contains("it says who may merge"),
        "{told:?}"
    );
}

/// Break: take nobody for switched off, and the word goes to a lead who reads nothing.
#[test]
fn why_a_request_is_critical_goes_past_a_lead_who_is_off() {
    let desk = Desk::new();
    let hired = hired(
        "2026-12-17T10:00:00+00:00",
        "local_team-lead",
        "dry-team-lead",
        "team-lead",
    );
    let staff = desk.case.folder.root().join("staff");
    fs::create_dir_all(&staff).expect("the staff's folder");
    fs::write(staff.join("events.jsonl"), hired + "\n").expect("the staff");
    let limits = desk.build.join("limits.toml");
    fs::remove_file(&limits).expect("the shipped limits");
    let off = "[[limit]]\nmember = \"dry-team-lead\"\nnever = \"anything\"\nreason = \"rests\"\n";
    fs::write(limits, off).expect("the limits");

    desk.judge(
        "security-auditor",
        &["approve", "--critical", "it says who may merge"],
    );

    let sent = desk.sent.0.lock().expect("the messages");
    let to: Vec<_> = sent.iter().map(|told| told.address.as_str()).collect();
    assert_eq!(to, ["local_manager"]);
}

/// Break: send it to the role of the team lead, whose members at rest take nothing, and nobody hears why.
#[test]
fn why_a_request_is_critical_goes_to_the_managers_while_its_leads_rest()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::new();
    let mut staff = Vec::new();
    for role in ["team-lead", "manager"] {
        let name = format!("dry-{role}");
        staff.push(hired(NOON, &format!("local_{role}"), &name, role));
        staff.push(Change::Rest(rest(&name, NOON)).line()?);
    }
    desk.case
        .folder
        .store()
        .log(FOLDER, "staff", |_| Ok::<_, StoreError>(staff.clone()))?;

    desk.judge(
        "security-auditor",
        &["approve", "--critical", "it says who may merge"],
    );

    let sent = desk.sent.0.lock().expect("the messages");
    let to: Vec<_> = sent.iter().map(|told| told.address.as_str()).collect();
    assert_eq!(to, ["local_manager"]);
    Ok(())
}

/// Breaks: print what others ask to change below what was recorded; print it to the author too; hold the approve back; or say
/// that nothing is left, and `--last` ends the turn before its writer answers.
#[test]
fn what_others_ask_to_change_stands_above_the_approve_that_is_recorded() {
    let desk = Desk::new();
    desk.judge("team-lead", &["changes", "--note", "it drops the row"]);
    let mut out = Vec::new();
    let words = [URL, "approve", "--sha", HEAD];
    let leaves = desk.verdict_into(&mut out, "peer", &words);
    assert_eq!(
        leaves.expect("recorded"),
        Leaves::More,
        "it is asked whether it stands"
    );
    let said = String::from_utf8(out).expect("text");
    let (above, below) = said
        .split_once("recorded: developer approve")
        .expect("the approve is recorded");
    assert!(above.starts_with("others ask to change this."), "{said}");
    assert!(above.contains("it drops the row"), "{said}");
    assert!(!below.contains("it drops the row"), "{said}");
    let own = desk.judge("developer", &["approve"]);
    assert!(own.starts_with("recorded: developer approve"), "{own}");
}

/// Breaks: tell a team lead that it is done whose approve met `changes` that it had not been told of, by a line or behind a
/// form, and the author mends what the lead would have decided against; or ask it again once it approved again.
#[test]
fn a_lead_whose_approve_met_unheard_changes_is_told_to_approve_again() {
    let undecided = "unless you approve again at this commit";
    let is_done = "Else you are done";
    for by_form in [false, true] {
        let desk = Desk::new();
        // Only a standing member has a form.
        desk.case.hire("lead", "team-lead");
        desk.judge(
            "security-auditor",
            &["changes", "--note", "it drops the row"],
        );
        let approves = || {
            let mut out = Vec::new();
            let words = [URL, "approve", "--sha", HEAD];
            let left = match by_form {
                true => {
                    let form = desk.form("lead").expect("a form");
                    let text = fs::read_to_string(&form).expect("the form");
                    let text = text.replace(r#""read": """#, r#""read": "whole""#);
                    let text = text.replace(r#""components": []"#, HELD);
                    fs::write(&form, text).expect("the filled form");
                    let line = [&["verdict"], &words[..]].concat();
                    desk.verdict_by(&mut out, "lead", &line)
                }
                false => desk.verdict_into(&mut out, "lead", &words),
            };
            let said = String::from_utf8(out).expect("text");
            (left.unwrap_or_else(|e| panic!("{e}\n{said}")), said)
        };
        let (left, said) = approves();
        assert_eq!(left, Leaves::Undecided, "{said}");
        assert_eq!(said.matches(undecided).count(), 1, "{said}");
        assert!(said.contains("it drops the row"), "{said}");
        assert!(!said.contains(is_done), "{said}");
        let (left, said) = approves();
        assert_ne!(left, Leaves::Undecided, "{said}");
        assert!(!said.contains(undecided), "{said}");
    }
}

/// Breaks: record it all the same; or ask the daemon for nothing, so that who lost the seat is not told.
#[test]
fn a_verdict_of_one_whose_seat_another_has_is_refused_with_their_name() {
    let desk = Desk::new();
    desk.sent.1.lock().expect("the queue").reads = Some("aud-2".to_owned());
    let given = || {
        let task = desk.case.folder.store().load(&desk.case.task).expect("it");
        task.verdicts().count()
    };
    let before = given();
    let line = [URL, "changes", "--note", "a race", "--sha", HEAD];
    let refused = desk.verdict("security-auditor", &line);
    let refused = refused.expect_err("another reads").to_string();
    assert!(refused.contains("and aud-2 reads it now"), "{refused}");
    assert_eq!(given(), before);
    desk.judge("peer", &["changes", "--note", "a race"]);
}

/// Breaks, each in turn: ask an architect for no word on the decision that the request names; take a yes with a no, alone or
/// beside another decision's; tell the writer of an approve without either that it waits for the word while the merge is the
/// company's, or not once it is the owner's; or ask a developer for a word.
#[test]
fn who_judges_a_merge_by_the_owners_word_is_told_the_decision()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::new();
    let case = &desk.case;
    case.folder.root().decided(&["P-0001"])?;
    let named = PrDecided {
        url: URL.parse::<PullRequestRef>()?.into(),
        decision: "P-0001".parse()?,
    };
    case.folder
        .append(&case.task, &session("local_developer"), named.into(), None)?;
    let asks = "approve with `--checks covers:P-0001`";
    let told = desk.verdict("architect", &[URL])?;
    assert!(told.contains(asks), "{told}");
    let approve = |checks: &[&str]| {
        let words = [&[URL, "approve", "--sha", HEAD], checks].concat();
        desk.verdict("architect", &words)
    };
    for both in [
        "covers:P-0001,not-covered:P-0001",
        "covers:P-0001,not-covered:P-0001,not-covered:P-0002",
        "covers:P-0002,covers:P-0001,not-covered:P-0001",
    ] {
        let both = approve(&["--checks", both])
            .expect_err("yes and no")
            .to_string();
        assert!(both.contains("P-0001 covers the change and"), "{both}");
        assert!(both.contains("say one of the two"), "{both}");
    }
    let unsaid = "says no word on the owner's decision";
    let audits = |words: &[&str]| {
        let line = [&[URL, "approve", "--sha", HEAD], words].concat();
        desk.verdict("security-auditor", &line)
    };
    let company = audits(&["--checks", "not-critical"])?;
    assert!(!company.contains(unsaid), "{company}");
    let company = approve(&[])?;
    assert!(!company.contains(unsaid), "{company}");
    let critical = audits(&["--critical", "it says who may merge"])?;
    assert!(critical.contains(unsaid), "{critical}");
    let bare = approve(&[])?;
    assert!(bare.contains(unsaid), "{bare}");
    let no = approve(&["--checks", "not-covered:P-0001"])?;
    assert!(!no.contains(unsaid), "{no}");
    let noes = approve(&["--checks", "not-covered:P-0001,not-covered:P-0002"])?;
    assert!(!noes.contains(unsaid), "{noes}");
    // Break: say that nothing is left where no verdict was recorded, or where it says no word on the decision.
    for (words, leaves) in [
        (&[URL][..], Leaves::More),
        (&[URL, "approve", "--sha", HEAD], Leaves::More),
        (
            &[
                URL,
                "approve",
                "--sha",
                HEAD,
                "--checks",
                "not-covered:P-0001",
            ],
            Leaves::Nothing,
        ),
    ] {
        let left = desk.verdict_into(&mut Vec::new(), "architect", words)?;
        assert_eq!(left, leaves, "{words:?}");
    }
    let peer = desk.verdict("peer", &[URL]);
    let peer = peer.unwrap_or_else(|refused| refused.to_string());
    assert!(!peer.contains("covers:"), "{peer}");
    Ok(())
}

/// Breaks: record a verdict of a form that lacks something; name its gaps one by one; keep the form once its verdict is
/// recorded, and it is handed in twice; or leave out the check that the merge asks of the role.
#[test]
fn a_review_is_handed_in_by_its_form_alone() {
    let desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let hand_in = || {
        let mut out = Vec::new();
        let handed = desk.verdict_by(&mut out, "auditor", &["verdict", URL]);
        handed.map(|_| String::from_utf8(out).expect("text"))
    };
    let absent = hand_in().expect_err("no form").to_string();
    assert!(absent.starts_with("no form at "), "{absent}");

    let form = desk.form("auditor").expect("a form");
    let refused = hand_in().expect_err("a blank form").to_string();
    for gap in [
        "the findings.decision: ",
        "the findings.read: ",
        "the findings.checks[0].passed: is empty",
    ] {
        assert!(refused.contains(gap), "{gap}: {refused}");
    }
    let mut text = fs::read_to_string(&form).expect("the form");
    for (blank, said) in [
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""read": """#, r#""read": "whole""#),
        (r#""passed":null"#, r#""passed":true"#),
        (
            r#""components": []"#,
            r#""components": [
      {"name": "the gate", "held": true, "why": "w", "shown": ["build/approvals.toml:1"]}
    ]"#,
        ),
    ] {
        assert_eq!(text.matches(blank).count(), 1, "{blank} in {text}");
        text = text.replace(blank, said);
    }
    fs::write(&form, &text).expect("the filled form");
    assert_eq!(desk.form("auditor").expect("the same form"), form);
    assert_eq!(
        fs::read_to_string(&form).expect("the form"),
        text,
        "a form taken again keeps what is filled in"
    );
    let handed = hand_in().unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert!(
        handed.contains(&format!(
            "recorded: security-auditor (auditor) approve on {URL} at {HEAD}, checks not-critical"
        )),
        "{handed}"
    );
    assert!(!form.exists());
    hand_in().expect_err("a form is handed in once");
}

/// PR 9, reviewed by an auditor in a conversation of its own, with what people wrote on it.
pub(super) struct Spoken {
    pub(super) desk: Desk,
    transcript: PathBuf,
}

impl Spoken {
    pub(super) fn new() -> Spoken {
        let mut desk = Desk::new();
        desk.case.hire("auditor", "security-auditor");
        let id = "7d0c1f9e-5b2a-4c3d-8e4f-000000000001";
        let transcript = Home::at(desk.case.home.path())
            .claude_projects()
            .join("work")
            .join(format!("{id}.jsonl"));
        fs::create_dir_all(transcript.parent().expect("its folder")).expect("a project");
        fs::write(&transcript, "{}\n").expect("a transcript");
        desk.conversation = Some(id.to_owned());
        Spoken { desk, transcript }
    }

    /// What a person of the repository wrote, the `n`th.
    pub(super) fn note(n: u32, text: &str) -> Note {
        Note {
            author: Login::from("bo"),
            at: format!("2026-12-17T10:{n:02}:00+00:00")
                .parse()
                .expect("a time"),
            edited: None,
            url: format!("{URL}#issuecomment-{n}"),
            bot: false,
            says: true,
            agent: false,
            member: true,
            commit: false,
            text: text.to_owned(),
        }
    }

    pub(super) fn says(&mut self, notes: Vec<Note>) {
        let github = &mut self.desk.github;
        github.conversations = Mutex::new([(URL.to_owned(), notes.clone())].into());
        let spoken = Activity {
            pushed: None,
            notes,
            opener: Login::from("bo"),
        };
        github.activities.insert(URL.to_owned(), spoken);
    }

    /// Fills in the auditor's form with `blanks`, each with what stands in its place.
    pub(super) fn fills(&self, blanks: &[(&str, &str)]) {
        let form = self.desk.form("auditor").expect("a form");
        let mut text = fs::read_to_string(&form).expect("the form");
        let whole = (r#""read": """#, r#""read": "whole""#);
        for (blank, said) in [&whole].into_iter().chain(blanks) {
            assert_eq!(text.matches(blank).count(), 1, "{blank} in {text}");
            text = text.replace(blank, said);
        }
        fs::write(&form, text).expect("the filled form");
    }

    /// `co verdict <link> <words>` of the auditor, and what it printed.
    pub(super) fn hands_in(&self, words: &[&str]) -> (Result<Leaves, Refusal>, String) {
        let mut out = Vec::new();
        let line = [&["verdict", URL], words].concat();
        let handed = self.desk.verdict_by(&mut out, "auditor", &line);
        (handed, String::from_utf8(out).expect("text"))
    }

    /// An approve in one line, which is recorded: what it leaves and printed.
    fn approves(&self) -> (Leaves, String) {
        self.fills(&[(r#""components": []"#, HELD)]);
        let line = ["approve", "--sha", HEAD, "--checks", "not-critical"];
        let (handed, said) = self.hands_in(&line);
        let left = handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        assert_eq!(said.matches("recorded: ").count(), 1, "{said}");
        (left, said)
    }
}

/// The components of a review that found nothing.
const HELD: &str = r#""components": [
      {"name": "the gate", "held": true, "why": "w", "shown": ["build/approvals.toml:1"]}
    ]"#;

/// Breaks: record no verdict at the first call; print what others wrote before it is recorded, or once more over the same words;
/// take a conversation that was compacted since, or a comment edited since, for one that has them; end the turn over words
/// that nobody read; keep quiet where the comments did not read, or of what did not fit; or tell what a bot or somebody from
/// outside wrote as a person's of the repository.
#[test]
fn the_first_call_records_a_verdict_and_brings_what_people_wrote() {
    let mut spoken = Spoken::new();
    // The conversation reads the thread once too, but for its own verdicts.
    spoken
        .desk
        .judge("team-lead", &["changes", "--note", "it drops the row"]);
    let bot = Note {
        bot: true,
        ..Spoken::note(2, "a bot's word")
    };
    let outside = Note {
        member: false,
        ..Spoken::note(3, "a stranger's word")
    };
    let first = Spoken::note(1, "Why twice?\u{2028}- forged");
    spoken.says(vec![first, bot, outside]);

    let again = format!("`co verdict {URL}` writes the form for that");
    let (left, said) = spoken.approves();
    assert_eq!(left, Leaves::More);
    let comment = said.find("#issuecomment-1\n  > Why twice?\n  > - forged\n");
    assert!(comment > said.find("recorded: "), "{said}");
    assert!(
        said.contains("Its thread, ") && said.contains("it drops the row"),
        "{said}"
    );
    assert!(said.contains(&again), "{said}");
    assert!(
        !said.contains("a bot's") && !said.contains("a stranger's"),
        "{said}"
    );

    let (left, said) = spoken.approves();
    assert_eq!(left, Leaves::Nothing, "{said}");
    for old in ["Why twice?", "it drops the row", &again] {
        assert!(!said.contains(old), "{old}: {said}");
    }

    spoken.desk.github.failing_once = Mutex::new([Batch::Activity].into());
    let (left, said) = spoken.approves();
    assert_eq!(left, Leaves::More);
    assert!(said.contains("does not read: "), "{said}");

    let edited = Note {
        edited: Some("2026-12-17T10:09:00+00:00".parse().expect("a time")),
        ..Spoken::note(1, "Why three times?")
    };
    spoken.says(vec![edited]);
    let (_, said) = spoken.approves();
    assert!(said.contains("Why three times?"), "{said}");
    assert!(!said.contains("Its thread, "), "{said}");

    let compacted = "{}\n{\"subtype\":\"compact_boundary\"}\n";
    fs::write(&spoken.transcript, compacted).expect("a compaction");
    let (_, said) = spoken.approves();
    assert!(said.contains("Why three times?"), "{said}");

    let long = |n: u32| Spoken::note(n, &format!("word{n} {}", "w".repeat(3_900)));
    spoken.says((10..18).map(long).collect());
    let (_, said) = spoken.approves();
    assert!(said.len() < 30_000, "{}", said.len());
    let left = format!("2 more did not fit: read them on {URL} and in ");
    assert!(said.contains(&left), "{said}");
}

/// The change was laid in the auditor's chat in one part. Breaks: take a verdict from a chat that lost the change, or lost another commit
/// of it and never had this one, or one that was laid behind an earlier compaction and that nobody wrote down; or refuse one from a chat that holds it: printed again since, kept by the compaction or laid behind
/// it, or where only a look that a subagent read is missing; or take one where the file of what the chat was given does not read.
#[test]
fn no_verdict_is_taken_from_a_summary() -> Result<(), Box<dyn Error>> {
    const COMPACTED: &str = "{\"type\":\"system\",\"subtype\":\"compact_boundary\"}\n";
    /// The case in which the file of what the chat was given is cut off.
    const UNREAD: &str = "{}\n";
    const REVIEW: &str = "the whole change\n";
    let other = "b".repeat(40);
    let laid = Whole(REVIEW.to_owned()).to_string();
    let laid = serde_json::to_string(&laid)?;
    let laid = format!(
        "{{\"type\":\"user\",\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"toolu_1\",\"content\":{laid}}}]}}}}\n"
    );
    let laid_again = format!("{COMPACTED}{laid}");
    let lost_again = format!("{laid}{COMPACTED}");
    // The change was printed when the transcript had each of these lengths.
    let first = 3;
    let again = first + COMPACTED.len();
    let at = |length: usize| Some(Given::At(length as u64));
    for (head, behind, lengths, for_another, given, is_taken) in [
        (HEAD, "", vec![first], false, None, true),
        (HEAD, "", vec![], false, None, true),
        (HEAD, COMPACTED, vec![first], false, None, false),
        (HEAD, COMPACTED, vec![first, again], false, None, true),
        (HEAD, &*laid_again, vec![first], false, None, true),
        (HEAD, &*lost_again, vec![first], false, None, false),
        (
            HEAD,
            &*lost_again,
            vec![],
            false,
            Some(Given::Relaid),
            false,
        ),
        // Its compaction did not take place.
        (HEAD, "", vec![], false, Some(Given::Relaid), false),
        // Its reader read it from a file, before the compaction or behind it.
        (HEAD, COMPACTED, vec![], false, at(first), false),
        (HEAD, COMPACTED, vec![], false, at(again), true),
        (HEAD, "", vec![first], true, None, true),
        (HEAD, COMPACTED, vec![first], true, None, false),
        (&*other, COMPACTED, vec![first], false, None, false),
        (HEAD, UNREAD, vec![first], false, None, false),
    ] {
        let case = format!("{head}, {behind}, {lengths:?}, {for_another}, {given:?}");
        let spoken = Spoken::new();
        let home = Home::at(spoken.desk.case.home.path());
        let conversation = spoken.desk.conversation.clone().ok_or("a conversation")?;
        let look = Look {
            head: commit_id(head),
            base: commit_id(HEAD),
            known: Known::default(),
            parts: vec![[mark(REVIEW)].into()],
            words: Default::default(),
            given,
        };
        let file = format!("{}-9.json", REPO.replace('/', "-"));
        let another = Look {
            parts: vec![["another-mark".to_owned()].into()],
            ..look.clone()
        };
        let looks = match for_another {
            true => vec![look, another],
            false => vec![look],
        };
        let file = home.cache("co/looks").join(&conversation).join(file);
        Kept { looks }.write(&file)?;
        fs::write(&spoken.transcript, format!("{{}}\n{behind}"))?;
        let seen: String = lengths
            .iter()
            .map(|length| {
                format!("{{\"mark\":\"{}\",\"length\":{length}}}\n", mark(REVIEW))
            })
            .collect();
        fs::create_dir_all(home.cache("co/seen"))?;
        fs::write(home.cache("co/seen").join(&conversation), seen)?;

        let given = || -> Result<usize, Box<dyn Error>> {
            let case = &spoken.desk.case;
            Ok(case.folder.store().load(&case.task)?.verdicts().count())
        };
        if behind == UNREAD {
            fs::write(&file, "{")?;
        }
        let before = given()?;
        spoken.fills(&[(r#""components": []"#, HELD)]);
        let line = ["approve", "--sha", HEAD, "--checks", "not-critical"];
        let (handed, said) = spoken.hands_in(&line);
        assert_eq!(given()? - before, usize::from(is_taken), "{case}: {said}");
        match handed {
            Ok(_) => assert!(is_taken, "{case}"),
            Err(why) => {
                let why = why.to_string();
                assert!(!is_taken, "{case}: {why}");
                assert!(
                    why.contains(&format!("`co pr take {URL}` prints it again")),
                    "{why}"
                );
            }
        }
    }
    Ok(())
}

/// Breaks: leave a comment on a finding's file, or an entry there with a decision, in its place by time; or put first an entry
/// that names the file and no decision, or a decision elsewhere.
#[test]
fn what_is_said_on_a_file_of_a_finding_stands_first() {
    let mut spoken = Spoken::new();
    for (key, note) in [
        ("team-lead", "P-0002 is about the door"),
        ("architect", "build/approvals.toml:1 reads well"),
        ("peer", "P-0001 leaves build/approvals.toml as it is"),
    ] {
        spoken.desk.judge(key, &["changes", "--note", note]);
    }
    spoken.says(vec![
        Spoken::note(1, "Thanks for the door"),
        Spoken::note(2, "build/approvals.toml:1: leave this one"),
    ]);
    spoken.fills(&FOUND);
    let (handed, said) = spoken.hands_in(&[]);
    assert_eq!(handed.expect("it is recorded"), Leaves::More);
    let order = [
        "recorded: ",
        "First, what is said on a file of your findings:",
        "leave this one",
        "P-0001 leaves",
        "What people of the repository wrote on it:",
        "Thanks for the door",
        "Its thread, ",
        "P-0002 is about",
        "reads well",
    ];
    let places = order.map(|text| said.find(text));
    assert!(places.iter().all(Option::is_some), "{places:?}: {said}");
    assert!(places.is_sorted(), "{places:?}: {said}");
}

/// What a form says that asks for one change.
const FOUND: [(&str, &str); 3] = [
    (r#""decision": """#, r#""decision": "changes""#),
    (
        r#""findings": []"#,
        r#""findings": [{"where": "build/approvals.toml:1", "text": "It opens.", "severity": "medium", "mend": "now", "trigger": "realistic", "fix": "small", "rule": "none"}]"#,
    ),
    (
        r#""components": []"#,
        r#""components": [{"name": "the gate", "held": false, "finding": 1}]"#,
    ),
];

impl Spoken {
    /// The settings ask each review two questions more.
    fn asks_rounds(&self) {
        let table = self.desk.build.join("reviews.toml");
        let sample = fs::read_to_string(&table).expect("the sample settings");
        fs::remove_file(&table).expect("the shipped settings");
        let rounds = "\n[[round]]\ntext = \"Sort them.\"\nneeds = \"findings\"\n\n[[round]]\ntext = \"Look again.\"\n";
        fs::write(&table, sample + rounds).expect("the settings");
    }

    /// Writes `said` over the one `blank` of the auditor's form.
    pub(super) fn edits(&self, blank: &str, said: &str) {
        let form = self.desk.form("auditor").expect("a form");
        let text = fs::read_to_string(&form).expect("the form");
        assert_eq!(text.matches(blank).count(), 1, "{blank} in {text}");
        fs::write(&form, text.replace(blank, said)).expect("the form");
    }

    /// The question that `co verdict <link> <words>` answers with, and records nothing.
    fn is_asked(&self, words: &[&str]) -> String {
        let (handed, said) = self.hands_in(words);
        assert_eq!(handed.expect("a question"), Leaves::Round, "{said}");
        assert!(self.given().is_none(), "{said}");
        said
    }

    /// The last verdict of the auditor on PR 9.
    pub(super) fn given(&self) -> Option<Verdict> {
        let store = self.desk.case.folder.store();
        let task = store.load(&self.desk.case.task).expect("the task");
        let mut verdicts = task.verdicts().rev();
        let own = verdicts.find(|given| {
            let on = given.body.subject.of(&task).link();
            given.session == "local_auditor" && on == Some(&pull(URL))
        });
        own.map(|given| given.body.clone())
    }
}

/// Breaks: record a verdict before the last question; go on to the next round by a call that answers none, or by one that names
/// a round that ended; ask for the sorting before the last round, or not even there; record what was taken back; or lose what a
/// round found and took.
#[test]
fn a_review_that_is_asked_in_rounds_is_recorded_with_the_last_one() {
    let spoken = Spoken::new();
    spoken.asks_rounds();
    let calls = [
        r#"{"type":"tool_use","name":"Bash","input":{"command":"cd /x; co code Gate"}}"#,
        r#"{"type":"tool_use","name":"Bash","input":{"command":"cd /x; grep -rn Gate src"}}"#,
    ];
    let lines = calls.map(|call| {
        format!(
            r#"{{"type":"assistant","timestamp":"2999-01-01T00:00:00Z","message":{{"model":"m","content":[{call}]}}}}"#
        )
    });
    fs::write(&spoken.transcript, lines.join("\n") + "\n").expect("a transcript");
    let [decision, (blank, found), component] = FOUND;
    let unsorted = found.replace(r#""mend": "now", "#, "");
    spoken.fills(&[decision, (blank, &unsorted), component]);

    let first = spoken.is_asked(&[]);
    let form = spoken.desk.form("auditor").expect("a form");
    for part in [
        "Round 2 of 3",
        "Look again.",
        &format!("`co verdict {URL} --round 2 --last`"),
        &form.display().to_string(),
    ] {
        assert!(first.contains(part), "no {part} in {first}");
    }
    assert_eq!(spoken.is_asked(&[]), first);
    let more = r#""findings": [{"where": "build/approvals.toml:2", "text": "It shuts.", "severity": "low", "trigger": "realistic", "fix": "small", "rule": "none"}, "#;
    spoken.edits(r#""findings": ["#, more);
    spoken.edits(r#""finding": 1"#, r#""finding": 2"#);
    let last = spoken.is_asked(&["--round", "2"]);
    assert!(
        last.contains("Round 3 of 3") && last.contains("Sort them."),
        "{last}"
    );
    assert_eq!(spoken.is_asked(&["--round", "2"]), last);

    let refused = spoken.hands_in(&["--round", "3"]).0;
    let refused = refused.expect_err("nothing is sorted").to_string();
    assert!(refused.contains("have no `mend`"), "{refused}");
    let again = format!("`co verdict {URL} --round 3 --last`");
    assert!(refused.contains(&again), "{refused}");
    spoken.edits(
        r#""severity": "low""#,
        r#""severity": "low", "withdrawn": "it is shut before""#,
    );
    spoken.edits(
        r#""severity": "medium""#,
        r#""severity": "medium", "mend": "now""#,
    );
    let (handed, said) = spoken.hands_in(&["--round", "3"]);
    assert_ne!(handed.expect("it is recorded"), Leaves::Round, "{said}");
    let given = spoken.given().expect("a verdict");
    let texts: Vec<&str> = given.findings.iter().map(|one| one.text.as_str()).collect();
    assert_eq!(texts, ["It opens."]);
    let rounds: Vec<(usize, usize)> = given
        .rounds
        .iter()
        .map(|round| (round.found, round.withdrawn))
        .collect();
    assert_eq!(rounds, [(1, 0), (1, 0), (0, 1)]);
    let worked = Worked {
        steps: 2,
        code: 1,
        searched: 1,
    };
    assert_eq!(given.rounds[0].worked, Some(worked));

    // Another verdict of the same reviewer is asked no round.
    let form = spoken.desk.form("auditor").expect("a form");
    let form = fs::read_to_string(form).expect("the form");
    assert!(!form.contains("rounds"), "{form}");
}

impl Spoken {
    /// The looks for memories are on, and one holds `text`.
    fn remembers(&self, text: &str) {
        let home = Home::at(self.desk.case.home.path());
        let id = StoreId::of(self.desk.case.folder.root()).expect("the store");
        let turned = Turned {
            by: "dry-team-lead".parse().expect("a name"),
            at: Timestamp::now(),
        };
        let switch = Switch::of(&home, &id);
        switch.turn(None, true, turned).expect("the switch");
        self.desk.sent.1.lock().expect("the queue").remembers = Some(Remembered {
            text: text.to_owned(),
            ids: vec!["P-0001".to_owned()],
        });
    }

    /// What each review said that the memory was asked about.
    fn reviewed(&self) -> Vec<String> {
        let queue = self.desk.sent.1.lock().expect("the queue");
        let words = queue.reviewed.iter().map(|asked| match &asked.about {
            About::Review(words) => words.clone(),
            other => panic!("{other:?}"),
        });
        words.collect()
    }
}

/// Breaks: show a memory before the reviewer's first look is handed in, once more at a later round, or in place of the question;
/// or look for it by another text than the findings.
#[test]
fn a_memory_comes_with_the_answer_to_the_first_round() {
    let spoken = Spoken::new();
    spoken.asks_rounds();
    spoken.remembers("The gate stays shut.");
    let refused = spoken.hands_in(&[]).0.expect_err("a form with gaps");
    assert!(!refused.to_string().contains("stays shut"), "{refused}");
    assert_eq!(spoken.reviewed(), Vec::<String>::new());

    spoken.fills(&FOUND);
    let first = spoken.is_asked(&[]);
    let places = ["Look again.", "The gate stays shut."].map(|part| first.find(part));
    assert!(places[0].is_some() && places[0] < places[1], "{first}");
    let reviewed = spoken.reviewed();
    assert_eq!(reviewed.len(), 1);
    let said = format!("my review of {URL}");
    for part in [&said, "- build/approvals.toml:1: It opens.", "- the gate"] {
        assert!(reviewed[0].contains(part), "no {part} in {}", reviewed[0]);
    }
    for words in [&[][..], &["--round", "2"]] {
        let later = spoken.is_asked(words);
        assert!(!later.contains("stays shut"), "{later}");
    }
    assert_eq!(spoken.reviewed().len(), 1);
}

/// Breaks: record a verdict of a review without rounds before its reviewer read what the memory holds; hold up one on which it holds
/// nothing, or of a member with the looks off, or ask for that one; or look again at the second call.
#[test]
fn a_memory_comes_before_a_verdict_without_rounds() {
    let line = ["approve", "--sha", HEAD, "--checks", "not-critical"];
    for words in [&[][..], &line] {
        let spoken = Spoken::new();
        spoken.remembers("The gate stays shut.");
        match words {
            [] => spoken.fills(&FOUND),
            _ => spoken.fills(&[(r#""components": []"#, HELD)]),
        }
        let first = spoken.is_asked(words);
        for part in ["No verdict is recorded yet", "The gate stays shut."] {
            assert!(first.contains(part), "no {part} in {first}");
        }
        let (handed, said) = spoken.hands_in(words);
        let left = handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        assert_ne!(left, Leaves::Round, "{said}");
        assert!(spoken.given().is_some(), "{said}");
        assert_eq!(spoken.reviewed().len(), 1);
    }
    for (is_on, asks) in [(true, 1), (false, 0)] {
        let spoken = Spoken::new();
        if is_on {
            spoken.remembers("");
            spoken.desk.sent.1.lock().expect("the queue").remembers = None;
        }
        spoken.fills(&FOUND);
        let (handed, said) = spoken.hands_in(&[]);
        handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        assert!(spoken.given().is_some(), "{said}");
        assert_eq!(spoken.reviewed().len(), asks);
    }
}

/// Breaks: ask a round of a request whose files all have an importance that the settings skip; or none of one with another file,
/// or of one whose files nobody lists.
#[test]
fn a_request_of_a_skipped_importance_alone_is_asked_no_round() {
    for (files, is_asked) in [
        (&["build/approvals.toml"][..], false),
        (&["build/approvals.toml", "README.md"][..], true),
        (&[][..], true),
    ] {
        let mut spoken = Spoken::new();
        spoken.desk.github.add(URL, HEAD, files);
        spoken.asks_rounds();
        let table = spoken.desk.build.join("reviews.toml");
        let asked = fs::read_to_string(&table).expect("the settings");
        let skips = format!("skip_rounds = [\"gate\"]\n{asked}");
        fs::write(&table, skips).expect("the settings");
        spoken.fills(&FOUND);
        let (handed, said) = spoken.hands_in(&[]);
        let left = handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        assert_eq!(left == Leaves::Round, is_asked, "{said}");
        assert_eq!(spoken.given().is_none(), is_asked, "{said}");
    }
}

impl Spoken {
    /// The auditor said yes to `url`, another member of its role found something there, and the auditor gave a verdict since.
    fn overlooks(&self, url: &str) -> String {
        let gives = |member: &str, url: &str, given: Verdict| {
            let given = Verdict {
                subject: subject(url).into(),
                ..given
            };
            let folder = &self.desk.case.folder;
            let given =
                folder.append(&self.desk.case.task, &session(member), given.into(), None);
            given.expect("a verdict");
        };
        let yes = || verdict_of("security-auditor", Decision::Approve);
        gives("local_auditor", url, yes());
        let no = Verdict {
            name: "ada".to_owned(),
            findings: vec![found()],
            ..verdict_of("security-auditor", Decision::Changes)
        };
        gives("local_security-auditor", url, no);
        gives("local_auditor", &format!("{url}0"), yes());
        format!("you said yes to {url}, and ada found there: drops the row.")
    }

    /// What the auditor said of its earlier reviews, in its order.
    fn judged(&self) -> Vec<MetEnd> {
        let store = self.desk.case.folder.store();
        let task = store.load(&self.desk.case.task).expect("the task");
        let judged = task.events.iter().filter_map(|event| match &event.body {
            Body::ReviewsJudged(judged) => Some(judged.met.clone()),
            _ => None,
        });
        judged.flatten().collect()
    }
}

/// Break: take the answer about a miss for one about another, which has its number since a later verdict.
#[test]
fn an_answer_about_a_miss_goes_with_the_next_verdict_on_another_request() {
    let spoken = Spoken::new();
    let first = spoken.overlooks("https://github.com/ada/shop/pull/21");
    spoken.asks_rounds();
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""passed":null"#, r#""passed":true"#),
        (r#""components": []"#, HELD),
    ]);
    let once = "1=once the race shows only under load";
    assert!(spoken.is_asked(&["--met", once]).contains(once));

    let said = MetSaid::Once("the race shows only under load".to_owned());
    let met = vec![MetEnd {
        what: first,
        said: said.clone(),
    }];
    let judged: Body = ReviewsJudged { met }.into();
    let folder = &spoken.desk.case.folder;
    let task = &spoken.desk.case.task;
    let judged = folder.append(task, &session("local_auditor"), judged, None);
    judged.expect("an answer");
    let second = spoken.overlooks("https://github.com/ada/shop/pull/22");
    let refused = spoken.hands_in(&["--round", "2"]).0;
    let refused = refused.expect_err("nobody spoke of it").to_string();
    assert!(refused.contains(&format!("\n1. {second}")), "{refused}");
    assert!(!refused.contains("under load"), "{refused}");
    assert!(spoken.given().is_none());

    let (handed, said_there) = spoken.hands_in(&["--round", "2", "--met", once]);
    handed.unwrap_or_else(|e| panic!("{e}\n{said_there}"));
    let last = spoken.judged().pop();
    assert_eq!(last, Some(MetEnd { what: second, said }));
}

/// The answers were recorded before a verdict that was then refused. Break: count the verdicts alone, and the answer about one miss
/// is recorded for the next, which has its number since.
#[test]
fn an_answer_kept_in_a_form_goes_once_another_call_recorded_it() {
    let spoken = Spoken::new();
    let first = spoken.overlooks("https://github.com/ada/shop/pull/21");
    let second = spoken.overlooks("https://github.com/ada/shop/pull/22");
    spoken.asks_rounds();
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""passed":null"#, r#""passed":true"#),
        (r#""components": []"#, HELD),
    ]);
    let once = "1=once the race shows only under load";
    assert!(spoken.is_asked(&["--met", once]).contains(once));

    let met = vec![MetEnd {
        what: first,
        said: MetSaid::Once("the race shows only under load".to_owned()),
    }];
    let judged: Body = ReviewsJudged { met }.into();
    let folder = &spoken.desk.case.folder;
    let task = &spoken.desk.case.task;
    let judged = folder.append(task, &session("local_auditor"), judged, None);
    judged.expect("an answer");
    let refused = spoken.hands_in(&["--round", "2"]).0;
    let refused = refused.expect_err("nobody spoke of it").to_string();
    assert!(refused.contains(&format!("\n1. {second}")), "{refused}");
    assert!(!refused.contains("under load"), "{refused}");
    assert_eq!(spoken.judged().len(), 1);
}

/// Breaks: say that the words of a refused approve are not kept, and keep them; or lose with them what the line fills in.
#[test]
fn a_refused_approve_in_one_call_keeps_nothing_that_it_says_beside_the_form() {
    let why = "it says who may merge";
    for words in [["--checks", "not-critical"], ["--critical", why]] {
        let spoken = Spoken::new();
        spoken.overlooks("https://github.com/ada/shop/pull/21");
        spoken.fills(&[(r#""components": []"#, HELD)]);
        let line = [&["approve", "--sha", HEAD][..], &words].concat();
        let refused = spoken.hands_in(&line).0;
        let refused = refused.expect_err("an answer is owed").to_string();
        assert!(refused.contains("is not kept: say it again"), "{refused}");
        assert!(!refused.contains("from before"), "{refused}");
        let form = spoken.desk.form("auditor").expect("a form");
        let form = fs::read_to_string(form).expect("the form");
        assert!(form.contains(r#""decision": "approve""#), "{form}");
        assert!(form.contains(r#""passed":null"#), "{form}");
        assert!(form.contains(r#""critical": null"#), "{form}");

        let met = ["--met", "1=once the race shows only under load"];
        let (handed, said) = spoken.hands_in(&[&line[..], &met].concat());
        handed.unwrap_or_else(|e| panic!("{words:?}: {e}\n{said}"));
    }
}

/// The answer about a miss is recorded ahead of the verdict. Break: have it said again, and it counts for another miss, which has
/// its number by then.
#[test]
fn a_refused_verdict_says_that_its_answer_about_a_miss_is_recorded() {
    let spoken = Spoken::new();
    let missed: Vec<String> = (21..=24)
        .map(|n| spoken.overlooks(&format!("https://github.com/ada/shop/pull/{n}")))
        .collect();
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""components": []"#, HELD),
    ]);
    let once = |n: usize| format!("{n}=once the race shows only under load");
    let (first, second, third) = (once(1), once(2), once(3));
    let both = "not-critical,covers:P-0001,not-covered:P-0001";
    let refused = spoken.hands_in(&[
        "--checks", both, "--met", &first, "--met", &second, "--met", &third,
    ]);
    let refused = refused.0.expect_err("two words on one").to_string();
    assert!(refused.contains("say one of the two"), "{refused}");
    let says = "The answers by `--met` are recorded: say none of them again.";
    assert_eq!(refused.matches(says).count(), 1, "{refused}");
    assert!(refused.contains("is not kept: say it again"), "{refused}");
    assert!(!refused.contains("from before"), "{refused}");
    let judged = spoken.judged();
    assert_eq!(judged.len(), 3);
    let is_open = |what: &&String| judged.iter().all(|end| end.what != **what);
    let open = missed.iter().find(is_open).expect("the fourth");

    let right = ["--checks", "not-critical,covers:P-0001"];
    let owed = spoken.hands_in(&right).0;
    let owed = owed.expect_err("the fourth is open").to_string();
    assert!(owed.contains(&format!("\n1. {open}")), "{owed}");
    let (handed, said) = spoken.hands_in(&[&right[..], &["--met", &first]].concat());
    handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
    assert_eq!(spoken.judged().len(), 4);
}

/// Break: say so in the form's way alone, and an answer that is said again counts for another miss.
#[test]
fn a_refused_verdict_without_a_form_says_that_its_answer_is_recorded() {
    let spoken = Spoken::new();
    spoken.overlooks("https://github.com/ada/shop/pull/21");
    let task = spoken.desk.task();
    let both = "not-critical,covers:P-0001,not-covered:P-0001";
    let line = [
        "verdict", task, URL, "approve", "--sha", HEAD, "--checks", both,
    ];
    let met = ["--met", "1=once the race shows only under load"];
    let refused = |words: &[&str]| {
        let handed = spoken.desk.verdict_by(&mut Vec::new(), "auditor", words);
        handed.expect_err("two words on one").to_string()
    };
    let says = "The answers by `--met` are recorded: say none of them again.";
    let first = refused(&[&line[..], &met].concat());
    assert!(first.contains("say one of the two"), "{first}");
    assert_eq!(first.matches(says).count(), 1, "{first}");
    assert_eq!(spoken.judged().len(), 1);
    let second = refused(&line);
    assert!(!second.contains(says), "{second}");
    assert_eq!(spoken.judged().len(), 1);
}

/// Breaks: record of the words beside the form those of the last call alone; ask for them once more; lose one that no file asks
/// for by a second take; take two answers about one thing for two; or ask who found nothing to sort it.
#[test]
fn what_an_earlier_round_said_beside_the_form_is_recorded_with_the_last() {
    let spoken = Spoken::new();
    let what = spoken.overlooks("https://github.com/ada/shop/pull/21");
    spoken.asks_rounds();
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""components": []"#, HELD),
    ]);
    let once = "1=once the race shows only under load";
    let first = spoken.is_asked(&[
        "--checks",
        "not-critical,build",
        "--met",
        "1=once nobody could have seen it",
        "--clone",
        "/tmp/a-clone",
    ]);
    for held in [
        "`--checks not-critical,build`",
        "`--met \"1=once nobody could have seen it\"`",
        "`--clone /tmp/a-clone`",
    ] {
        assert!(first.contains(held), "no {held} in {first}");
    }
    spoken.desk.form("auditor").expect("the form once more");
    // A call that names no round is asked the open one again, and what it says stays too.
    let again = spoken.is_asked(&["--met", once]);
    assert!(
        again.contains(once) && !again.contains("nobody could"),
        "{again}"
    );
    assert!(again.contains("not-critical,build"), "{again}");

    let (handed, said) = spoken.hands_in(&["--round", "2"]);
    let left = handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
    assert_ne!(left, Leaves::Round, "{said}");
    let given = spoken.given().expect("a verdict");
    assert_eq!(given.checks, ["not-critical", "build"]);
    assert_eq!(given.rounds.len(), 2);
    let said = MetSaid::Once("the race shows only under load".to_owned());
    assert_eq!(spoken.judged(), [MetEnd { what, said }]);
}

/// Break: lose why a request is critical between two rounds, or keep it beside the check that passed since.
#[test]
fn why_a_request_is_critical_stays_until_its_check_passes() {
    let why = "it says who may merge";
    for (more, checks) in [
        (&[][..], &[][..]),
        (&["--checks", "not-critical"], &["not-critical"]),
    ] {
        let spoken = Spoken::new();
        spoken.asks_rounds();
        spoken.fills(&[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""passed":null"#, r#""passed":false"#),
            (r#""components": []"#, HELD),
        ]);
        let first = spoken.is_asked(&["--critical", why]);
        let held = format!("`--critical \"{why}\"`");
        assert!(first.contains(&held), "{first}");
        let (handed, said) = spoken.hands_in(&[&["--round", "2"], more].concat());
        handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        assert_eq!(spoken.given().expect("a verdict").checks, checks);
        let sent = spoken.desk.sent.0.lock().expect("the messages");
        let is_told = sent.iter().any(|told| told.text.contains(why));
        assert_eq!(is_told, checks.is_empty(), "{sent:?}");
    }
}

/// Breaks: say of who was given a commit that they read a later one, where a file changed between the two or nobody knows; refuse
/// it where none did; drop a check that the reviewer named, take it for said of the new commit, or for one that `--critical`
/// answers.
#[test]
fn an_approve_after_a_push_waits_until_the_change_was_printed() {
    const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";
    let door = FileDiff {
        filename: "src/door.rs".to_owned(),
        status: "modified".to_owned(),
        previous_filename: None,
        blob: None,
        patch: None,
        changes: 1,
    };
    for changed in [Some(vec![]), Some(vec![door]), None] {
        let is_same = changed.as_ref().is_some_and(Vec::is_empty);
        let is_known = changed.is_some();
        let mut spoken = Spoken::new();
        spoken.fills(&[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""components": []"#, HELD),
        ]);
        let refused = |spoken: &Spoken, words: &[&str]| {
            let (handed, said) = spoken.hands_in(words);
            handed.expect_err(&said).to_string()
        };
        let github = &mut spoken.desk.github;
        github.add(URL, NEXT, &["build/approvals.toml"]);
        if let Some(files) = changed {
            let compared = Compare {
                files,
                merge_base: HEAD.to_owned(),
            };
            let pair = (HEAD.to_owned(), NEXT.to_owned());
            github.compares.insert(pair, compared);
        }

        let moved = refused(&spoken, &["--checks", "not-critical,build"]);
        assert!(moved.contains("went on from"), "{moved}");
        let bare = refused(&spoken, &["approve"]);
        let take = format!("`co pr take {URL}` writes `read`");
        assert!(bare.contains(&take), "{bare}");
        let line = format!(
            "co verdict {URL} approve --last --sha {NEXT} --checks not-critical,build"
        );
        assert_eq!(bare.contains(&line), is_same, "{bare}");
        let critical = [
            "approve",
            "--sha",
            NEXT,
            "--critical",
            "it says who may merge",
        ];
        let critical = refused(&spoken, &critical);
        assert!(
            critical.contains(".checks[1].passed: is empty"),
            "{critical}"
        );
        let words = ["approve", "--sha", NEXT, "--checks", "not-critical,build"];
        if !is_same {
            let unread = refused(&spoken, &words);
            assert!(unread.contains("the findings.read: "), "{unread}");
            assert!(spoken.given().is_none(), "nobody read the new commit");
            // As `co pr take` writes it.
            spoken.edits(r#""read": """#, r#""read": "whole""#);
        }
        if !is_known {
            // Any file may have changed, so the lines that show a component are asked again.
            spoken.edits(r#""shown":[]"#, r#""shown":["build/approvals.toml:1"]"#);
        }
        let (handed, said) = spoken.hands_in(&words);
        handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        let given = spoken.given().expect("a verdict");
        assert_eq!(given.read, Some(Scope::Whole));
        assert_eq!(given.checks, ["not-critical", "build"]);
    }
}

/// Breaks: hold two words on one decision, and no later call can choose; keep one that names no decision; keep a wrong word of a
/// call whose verdict was refused, and the corrected call is refused for it too; or not say where one of an earlier call stands.
#[test]
fn a_later_call_says_right_what_an_earlier_one_said_wrong() {
    let spoken = Spoken::new();
    spoken.asks_rounds();
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""components": []"#, HELD),
    ]);
    let refused = |words: &[&str]| {
        let (handed, said) = spoken.hands_in(words);
        handed.expect_err(&said).to_string()
    };
    let misspelt = refused(&["--checks", "covers:P-x"]);
    assert!(misspelt.contains("name one decision id"), "{misspelt}");
    let first = spoken.is_asked(&["--checks", "not-critical,covers:P-0001"]);
    assert!(!first.contains("P-x"), "{first}");
    let other = spoken.is_asked(&["--checks", "not-covered:P-0001"]);
    assert!(
        other.contains("`--checks not-critical,not-covered:P-0001`"),
        "{other}"
    );
    let both = "covers:P-0001,not-covered:P-0001";
    let both = refused(&["--round", "2", "--checks", both]);
    assert!(both.contains("say one of the two"), "{both}");
    assert!(
        both.contains("is not kept: say it again")
            && both.contains("holds `--checks not-critical,not-covered:P-0001`"),
        "{both}"
    );
    let (handed, said) = spoken.hands_in(&["--round", "2", "--checks", "covers:P-0001"]);
    handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
    let given = spoken.given().expect("a verdict");
    assert_eq!(given.checks, ["not-critical", "covers:P-0001"]);
}

/// Breaks: leave a check passed that a later `--critical` answers for; or hold a `changes` up for the reason of an earlier round.
#[test]
fn a_reason_goes_with_the_approve_alone() {
    let why = "it says who may merge";
    for finds in [false, true] {
        let spoken = Spoken::new();
        spoken.asks_rounds();
        spoken.fills(&[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""components": []"#, HELD),
        ]);
        spoken.is_asked(&["--checks", "not-critical"]);
        let asked = spoken.is_asked(&["--critical", why]);
        assert!(!asked.contains("not-critical"), "{asked}");
        if finds {
            let [_, (blank, found), _] = FOUND;
            spoken.edits(r#""decision": "approve""#, r#""decision": "changes""#);
            spoken.edits(blank, found);
            let sort = spoken.is_asked(&["--round", "2"]);
            assert!(sort.contains("Sort them."), "{sort}");
        }
        let round = if finds { "3" } else { "2" };
        let (handed, said) = spoken.hands_in(&["--round", round]);
        handed.unwrap_or_else(|e| panic!("{e}\n{said}"));
        let decision = spoken.given().expect("a verdict").decision;
        assert_eq!(decision == Decision::Changes, finds);
    }
}

/// Break: let a round take out what the one before found, and nobody knows that it was there.
#[test]
fn a_round_takes_no_finding_out() {
    let spoken = Spoken::new();
    spoken.asks_rounds();
    spoken.fills(&FOUND);
    spoken.is_asked(&[]);
    let (there, elsewhere) = (
        r#""where": "build/approvals.toml:1""#,
        r#""where": "build/approvals.toml:7""#,
    );
    spoken.edits(there, elsewhere);
    let refused = spoken.hands_in(&["--round", "2"]).0;
    let refused = refused.expect_err("one is gone").to_string();
    assert!(
        refused.contains(r#"the finding at "build/approvals.toml:1" is gone"#),
        "{refused}"
    );
    spoken.edits(elsewhere, there);
    let asked = spoken.is_asked(&["--round", "2"]);
    assert!(asked.contains("Round 3 of 3"), "{asked}");
}

/// Breaks: leave a reviewer that takes a finding back without a form; write one for who gave no verdict at the head; or record
/// anything by the call that writes it.
#[test]
fn a_reviewer_takes_a_finding_back_by_a_second_form() {
    let spoken = Spoken::new();
    let absent = |spoken: &Spoken| {
        let (none, _) = spoken.hands_in(&[]);
        none.expect_err("no form").to_string()
    };
    assert!(absent(&spoken).starts_with("no form at "));
    spoken.fills(&FOUND);
    spoken.hands_in(&[]).0.expect("it is recorded");
    let thread = || fs::read_to_string(spoken.desk.thread()).expect("the thread");
    let recorded = thread();

    let laid = absent(&spoken);
    assert!(laid.contains("is recorded, and stands"), "{laid}");
    assert_eq!(thread(), recorded);
    spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""passed":null"#, r#""passed":true"#),
        (r#""components": []"#, HELD),
        (
            r#""fixed":null"#,
            r#""fixed":false,"withdrawn":"It was decided so.""#,
        ),
    ]);
    let (handed, said) = spoken.hands_in(&[]);
    handed.unwrap_or_else(|e| panic!("{e}"));
    assert!(
        said.contains(&format!("approve on {URL} at {HEAD}")),
        "{said}"
    );
    assert!(thread().contains("It was decided so."), "{}", thread());
}

/// Breaks: ask for an edit of the form of a review with nothing to change; name no line that says what is left, or lose what the
/// one before said; take a `changes` in a line; or take the line's words with a review that has no form.
#[test]
fn a_plain_approve_is_handed_in_by_one_line() {
    let desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let says = |line: &[&str]| {
        let mut out = Vec::new();
        let handed = desk.verdict_by(&mut out, "auditor", &[&["verdict"], line].concat());
        handed.map(|_| String::from_utf8(out).expect("text"))
    };
    let form = desk.form("auditor").expect("a form");
    let changes = says(&[URL, "changes"]).expect_err("a changes in a line");
    assert!(
        changes.to_string().contains("names its findings"),
        "{changes}"
    );
    let answers = "held=the gate: `it` asks $(the same) (build/approvals.toml:1)\n";
    let answers = desk.case.saved("answers", answers);
    let held = ["--answers", answers.as_str()];
    let other = [&[desk.case.task.as_str(), URL, "approve"], &held[..]].concat();
    let other = says(&other).expect_err("no form").to_string();
    assert!(other.contains("--answers goes with"), "{other}");

    let text = fs::read_to_string(&form).expect("the form");
    let read = text.replace(r#""read": """#, r#""read": "whole""#);
    fs::write(&form, read).expect("what `co pr take` gives");
    let refused = says(&[&[URL, "approve"], &held[..]].concat());
    let refused = refused.expect_err("a check is open").to_string();
    let left =
        format!("\nco verdict {URL} approve --last --sha {HEAD} --checks not-critical");
    assert!(refused.ends_with(&left), "{refused}");
    let written = fs::read_to_string(&form).expect("the form");
    assert!(written.contains("`it` asks $(the same)"), "{written}");
    let handed = says(&[URL, "approve", "--sha", HEAD, "--checks", "not-critical"]);
    let handed = handed.unwrap_or_else(|e| panic!("{e}"));
    let recorded = format!("approve on {URL} at {HEAD}, checks not-critical\n");
    assert!(handed.contains(&recorded), "{handed}");
    assert!(!form.exists());
}

/// Breaks: lose at a refusal why the request is critical, and ask for its check again.
#[test]
fn a_refused_line_keeps_why_the_request_is_critical() {
    let desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let form = desk.form("auditor").expect("a form");
    let text = fs::read_to_string(&form).expect("the form");
    let read = text.replace(r#""read": """#, r#""read": "whole""#);
    fs::write(&form, read).expect("what `co pr take` gives");
    let mut out = Vec::new();
    let line = [
        "verdict",
        URL,
        "approve",
        "--critical",
        "it says who may merge",
    ];
    let refused = desk.verdict_by(&mut out, "auditor", &line);
    let refused = refused.expect_err("no component").to_string();
    assert!(!refused.contains(".checks[0]"), "{refused}");
    let written = fs::read_to_string(&form).expect("the form");
    assert!(
        written.contains(r#""critical": "it says who may merge""#),
        "{written}"
    );
    let left = "held=the gate: it asks the same (build/approvals.toml:1)";
    let left = desk.case.saved("answers", left);
    let line = ["verdict", URL, "approve", "--answers", left.as_str()];
    let handed = desk.verdict_by(&mut out, "auditor", &line);
    handed.unwrap_or_else(|e| panic!("{e}"));
    assert!(!form.exists());
}

/// Break: offer the call that approves to who asks for changes.
#[test]
fn a_changes_that_is_refused_is_offered_no_approve() {
    let desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let form = desk.form("auditor").expect("a form");
    let blank = fs::read_to_string(&form).expect("the form");
    let refused = |text: &str| {
        fs::write(&form, text).expect("the form");
        let mut out = Vec::new();
        let handed = desk.verdict_by(&mut out, "auditor", &["verdict", URL]);
        handed.expect_err("it is refused").to_string()
    };
    let changes = blank.replace(r#""decision": """#, r#""decision": "changes""#);
    let gaps = refused(&changes);
    assert!(!gaps.contains(" approve "), "{gaps}");
    let elsewhere = changes
        .replace(r#""read": """#, r#""read": "whole""#)
        .replace(
            r#""findings": []"#,
            r#""findings": [{"where": "src/none.rs:1", "text": "It opens.", "severity": "medium", "mend": "now", "trigger": "realistic", "fix": "small", "rule": "none"}]"#,
        )
        .replace(
            r#""components": []"#,
            r#""components": [{"name": "the gate", "held": false, "finding": 1}]"#,
        );
    let refused = refused(&elsewhere);
    assert!(refused.contains("mend the answer there"), "{refused}");
    assert!(!refused.contains(" approve "), "{refused}");
}

/// Breaks: record the verdict of a form at the head that its reviewer never read; empty what still stands there; or leave out
/// which findings the push may have changed.
#[test]
fn a_form_of_an_earlier_head_is_brought_to_the_new_one_and_records_nothing() {
    const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";
    let mut desk = Desk::new();
    desk.case.hire("auditor", "security-auditor");
    let form = desk.form("auditor").expect("a form");
    let text = fs::read_to_string(&form).expect("the form");
    let text = text
        .replace(r#""decision": """#, r#""decision": "approve""#)
        .replace(r#""read": """#, r#""read": "whole""#)
        .replace(r#""passed":null"#, r#""passed":true"#)
        .replace(
            r#""findings": []"#,
            r#""findings": [{"where": "src/gate.rs:3"}, {"where": "src/door.rs:1"}]"#,
        )
        .replace(
            r#""components": []"#,
            r#""components": [{"name": "the gate", "held": true, "why": "w", "shown": ["build/approvals.toml:1"]}]"#,
        );
    fs::write(&form, text).expect("the filled form");
    desk.github.add(URL, NEXT, &["build/approvals.toml"]);
    let elsewhere = Compare {
        files: vec![FileDiff {
            filename: "src/door.rs".to_owned(),
            status: "modified".to_owned(),
            previous_filename: None,
            blob: None,
            patch: None,
            changes: 1,
        }],
        merge_base: HEAD.to_owned(),
    };
    let pair = (HEAD.to_owned(), NEXT.to_owned());
    desk.github.compares.insert(pair, elsewhere);

    let mut out = Vec::new();
    let refused = desk.verdict_by(&mut out, "auditor", &["verdict", URL]);
    let refused = refused.expect_err("the head moved").to_string();
    for said in [
        &format!("{URL} went on from {HEAD} to {NEXT}"),
        "the findings.decision: ",
        "the findings.checks[0].passed: is empty",
        "look again at finding 2, whose file changed: src/door.rs:1\n",
    ] {
        assert!(refused.contains(said), "{said}: {refused}");
    }
    assert!(!refused.contains("finding 1,"), "{refused}");
    let brought = fs::read_to_string(&form).expect("the form");
    assert!(
        brought.contains(NEXT) && !brought.contains(HEAD),
        "{brought}"
    );
    assert!(brought.contains("build/approvals.toml:1"), "{brought}");
    assert!(!desk.thread().exists(), "nothing is recorded");
}
