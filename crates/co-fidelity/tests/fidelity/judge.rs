//! The judge: the cases a day judges, its sample, one judge's call, the day files, the weekly spot
//! check, the owner's marks and the gold cases.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use co_core::company::OWNER;
use co_core::{Command, CommandRunner, Decision, Done, Env, RunError};
use co_fidelity::agents::Agent;
use co_fidelity::judge::{Case, Day, Decided, Folder, Judge, JudgeError, Judgement, Label, VERSION};
use co_fidelity::report::Sources;
use co_fixtures::tasks::{HEAD, TaskFolder, URL};
use co_store::task::Tasks;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use super::fixture::{Meta, OLD, Outcome, PIN, Poster, Unknown, roles, say, transcript};

/// A case of `role` on PR 9, the `n`th second of 4 Nov 2026.
fn case(role: &str, n: u32) -> Case {
    let at = format!("2026-11-04T00:00:{n:02}+00:00");
    Case::of(Decided {
        source: &format!("T-0001/{URL}"),
        task: "T-0001",
        role,
        pin: Some(PIN),
        at: &at,
        text: &"x".repeat(300),
    })
}

/// What a judge answers within the schema.
#[derive(Serialize)]
struct Reply {
    structured_output: Answer,
}

#[derive(Serialize)]
struct Answer {
    label: &'static str,
    rule: &'static str,
    quote: &'static str,
    why: &'static str,
}

/// A fake `claude -p` that answers every judge with `label`, or fails as a usage limit does; it records each call's
/// arguments and folder. Its git shows a card naming its commit at the commits `holds` names, as `<commit>:<path>`.
struct Answering {
    label: Option<&'static str>,
    holds: fn(&str) -> bool,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Answering {
    fn with(label: &'static str) -> Answering {
        Answering {
            label: Some(label),
            holds: |_| true,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn broken() -> Answering {
        Answering {
            label: None,
            ..Answering::with("agrees")
        }
    }

    /// Answers `label`, on a main checkout whose git shows a card only where `holds` says.
    fn cards(label: &'static str, holds: fn(&str) -> bool) -> Answering {
        Answering {
            holds,
            ..Answering::with(label)
        }
    }

    fn argv(&self) -> Vec<Vec<String>> {
        self.calls.lock().expect("the calls").clone()
    }
}

impl CommandRunner for Answering {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let program = command.argv().first().cloned().unwrap_or_default();
        if program != "claude" {
            let object = command.argv().last().cloned().unwrap_or_default();
            let shown = (self.holds)(&object);
            let commit = object.split(':').next().unwrap_or_default();
            return Ok(Done {
                program,
                code: Some(if shown { 0 } else { 128 }),
                signal: None,
                stdout: if shown {
                    format!("# The card at {commit}\n").into_bytes()
                } else {
                    Vec::new()
                },
                stderr: if shown {
                    Vec::new()
                } else {
                    b"fatal: path does not exist".to_vec()
                },
            });
        }
        let shown = format!("{command:?}");
        assert!(
            shown.contains("CLAUDE_CODE_DISABLE_ATTACHMENTS"),
            "attachments are on: {shown}"
        );
        self.calls.lock().expect("the calls").push(command.argv().to_vec());
        let Some(label) = self.label else {
            return Ok(Done {
                program,
                code: Some(1),
                signal: None,
                stdout: Vec::new(),
                stderr: b"error: usage limit".to_vec(),
            });
        };
        let reply = Reply {
            structured_output: Answer {
                label,
                rule: "D-122",
                quote: "a quote",
                why: "a reason",
            },
        };
        Ok(Done {
            program,
            code: Some(0),
            signal: None,
            stdout: serde_json::to_vec(&reply).expect("a reply"),
            stderr: Vec::new(),
        })
    }
}

/// A judge on `runner` in a fresh folder, whose main checkout holds only the judge's prompt and `docs/decisions.md`.
fn judge<'r>(runner: &'r Answering, folder: &TempDir) -> Outcome<Judge<'r>> {
    let main = folder.path().join("main");
    fs::create_dir_all(main.join("docs"))?;
    fs::write(main.join("docs").join("decisions.md"), "# Decisions\n")?;
    fs::create_dir_all(main.join("build").join("fidelity"))?;
    fs::write(main.join("build").join("fidelity").join("ask.md"), "# The judge\n")?;
    Ok(Judge {
        runner,
        program: PathBuf::from("claude"),
        env: Env::default(),
        main,
        folder: folder.path().join("fidelity"),
    })
}

/// The schema's label property, as `--json-schema` carries it.
#[derive(Deserialize)]
struct Schema {
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    label: Labels,
}

#[derive(Deserialize)]
struct Labels {
    #[serde(rename = "enum")]
    values: Vec<String>,
}

#[test]
fn a_case_is_named_as_python_names_it() {
    assert_eq!(case("reviewer", 1).id, "e1de5f145c87");
}

#[test]
fn a_sample_takes_every_role_in_turn_and_the_same_cases_for_the_same_seed() {
    let mut found: Vec<Case> = (0..10).map(|n| case("reviewer", n)).collect();
    found.extend((0..2).map(|n| case("team-lead", n)));
    found.extend((0..3).map(|n| case("security-auditor", n)));
    let picked = Case::sample(found.clone(), 6, "2026-11-04");
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for case in &picked {
        *by.entry(case.role.as_str()).or_default() += 1;
    }
    assert_eq!(
        by,
        BTreeMap::from([("reviewer", 2), ("security-auditor", 2), ("team-lead", 2)])
    );
    let reversed: Vec<Case> = found.iter().rev().cloned().collect();
    assert_eq!(picked, Case::sample(reversed, 6, "2026-11-04"));
    assert_ne!(
        Case::sample(found.clone(), 6, "2026-11-04"),
        Case::sample(found.clone(), 6, "2026-11-05"),
        "another seed, another order"
    );
    assert_eq!(Case::sample(found, 40, "x").len(), 15, "never more than there are");
}

#[test]
fn a_judge_reads_no_tools_or_settings_and_a_failed_one_labels_failed() -> Outcome {
    let folder = TempDir::new()?;
    let answering = Answering::with("contradicts");
    let got = judge(&answering, &folder)?.judge(&case("reviewer", 1), "rules");
    assert_eq!((got.label, got.rule.as_str()), (Label::Contradicts, "D-122"));
    let argv = answering.argv().into_iter().next().ok_or("no call")?;
    for flag in [
        "--tools",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--json-schema",
    ] {
        assert!(argv.iter().any(|arg| arg == flag), "{flag}");
    }
    let after = |flag: &str| argv.iter().skip_while(|arg| *arg != flag).nth(1).cloned();
    assert_eq!(after("--effort").as_deref(), Some("medium"));
    assert_eq!(after("--model").as_deref(), Some("claude-opus-5-6"));
    let schema: Schema = serde_json::from_str(&after("--json-schema").ok_or("no schema")?)?;
    assert_eq!(
        schema.properties.label.values,
        ["agrees", "contradicts", "none"],
        "never failed"
    );
    for word in &schema.properties.label.values {
        let label: Label = serde_json::from_str(&format!("\"{word}\""))?;
        assert_eq!(&label.to_string(), word, "a judge's answer reads back as its label");
    }
    let broken = Answering::broken();
    let failed = judge(&broken, &folder)?.judge(&case("reviewer", 1), "rules");
    assert_eq!(failed.label, Label::Failed);
    assert!(failed.why.contains("error: usage limit"), "{}", failed.why);
    let day = Day {
        v: VERSION,
        date: "2026-11-04".parse()?,
        report: "r".to_owned(),
        judgements: vec![failed, got],
    };
    assert_eq!(
        day.line(),
        "r; judge 0 agree, 1 contradict, 0 none of 2 (1 failed); contradicts: reviewer 1"
    );
    Ok(())
}

#[test]
fn a_judge_takes_the_card_at_the_pin_else_at_main_head() -> Outcome {
    let folder = TempDir::new()?;
    let pinned = Answering::with("agrees");
    let rules = judge(&pinned, &folder)?.rules("reviewer", Some(PIN))?;
    let at_pin = format!("# {OWNER}'s rules for the reviewer\n\n# The card at {PIN}\n");
    assert!(rules.contains(&at_pin), "{rules}");
    let head = Answering::cards("agrees", |object| object.starts_with("HEAD:"));
    let rules = judge(&head, &folder)?.rules("reviewer", Some(PIN))?;
    assert!(
        rules.contains("# The card at HEAD\n"),
        "the card at main's head: {rules}"
    );
    Ok(())
}

#[test]
fn a_judge_refuses_a_role_whose_card_no_commit_holds() -> Outcome {
    let folder = TempDir::new()?;
    let cardless = Answering::cards("agrees", |_| false);
    let judge = judge(&cardless, &folder)?;
    let refused = judge.rules("reviewer", Some(PIN));
    assert!(
        matches!(&refused, Err(JudgeError::NoCard { role, pin: Some(pin), .. }) if role == "reviewer" && pin == PIN),
        "{refused:?}"
    );
    let refused = judge.all(&[case("reviewer", 1)]);
    assert!(matches!(refused, Err(JudgeError::NoCard { .. })), "{refused:?}");
    assert!(cardless.argv().is_empty(), "no judge runs without its rules");
    Ok(())
}

#[test]
fn every_case_is_judged_in_the_order_given_four_at_a_time() -> Outcome {
    let folder = TempDir::new()?;
    let answering = Answering::with("agrees");
    let picked: Vec<Case> = (0..9).map(|n| case("reviewer", n)).collect();
    let judged = judge(&answering, &folder)?.all(&picked)?;
    let ids: Vec<&str> = judged.iter().map(|j| j.case.id.as_str()).collect();
    let expected: Vec<&str> = picked.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, expected);
    assert_eq!(answering.argv().len(), 9);
    assert!(folder.path().join("fidelity").is_dir(), "the judges' folder exists");
    Ok(())
}

#[test]
fn cases_are_review_posts_by_others_and_role_subagents_final_reports() -> Outcome {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    Poster::new(&folder, &task, "developer", "developer").verdict(
        Decision::Approve,
        OLD,
        &"Self-review. ".repeat(30),
    )?;
    Poster::new(&folder, &task, "peer", "developer").verdict(Decision::Changes, OLD, &"1. **Bypass**. ".repeat(30))?;
    Poster::new(&folder, &task, "peer", "developer").verdict(Decision::Approve, HEAD, "Approve.")?;
    let root = folder.suite().root().join("projects");
    let path = root.join("p").join("s-1").join("subagents").join("agent-a.jsonl");
    let meta = Meta {
        agent_type: "general-purpose",
        description: "audit",
    };
    transcript(
        &path,
        &format!("{}: you are the security auditor.", task.id),
        &[],
        Some(meta),
    )?;
    say(&path, &"Done. ".repeat(50))?;
    let tasks = folder.store().tasks()?.tasks;
    let agents = Agent::all(&root, Timestamp::UNIX_EPOCH, &Unknown);
    let roles = roles();
    let sources = Sources {
        store: folder.store(),
        tasks: &tasks,
        agents: &agents,
        roles: &roles,
    };
    let found = Case::all(sources, Timestamp::UNIX_EPOCH.into(), &BTreeMap::new())?;
    let found_roles: BTreeSet<&str> = found.iter().map(|c| c.role.as_str()).collect();
    assert_eq!(
        (found.len(), found_roles),
        (2, BTreeSet::from(["developer", "security-auditor"]))
    );
    let report = found.iter().find(|c| c.role == "security-auditor").ok_or("no report")?;
    assert!(report.text.starts_with("Done."));
    let staff = BTreeMap::from([("dry-peer".to_owned(), "reviewer".to_owned())]);
    let staffed = Case::all(sources, Timestamp::UNIX_EPOCH.into(), &staff)?;
    let staffed_roles: BTreeSet<&str> = staffed.iter().map(|c| c.role.as_str()).collect();
    assert_eq!(
        staffed_roles,
        BTreeSet::from(["reviewer", "security-auditor"]),
        "a standing reviewer in the developer position is judged by its own card"
    );
    Ok(())
}

#[test]
fn a_day_keeps_its_judgements_and_takes_new_ones_for_its_failed_cases() -> Outcome {
    let folder = TempDir::new()?;
    let days = Folder(folder.path().join("fidelity"));
    let date: Date = "2026-11-04".parse()?;
    assert_eq!(days.day(date)?, None);
    let judged = |n: u32, label: Label| Judgement {
        case: case("developer", n),
        label,
        rule: String::new(),
        quote: String::new(),
        why: String::new(),
    };
    let day = Day {
        v: VERSION,
        date,
        report: "fidelity since x".to_owned(),
        judgements: vec![judged(1, Label::Agrees), judged(2, Label::Failed)],
    };
    days.save(&day)?;
    let stored = days.day(date)?.ok_or("no day")?;
    assert_eq!(stored, day);
    assert_eq!(
        stored.line(),
        "fidelity since x; judge 1 agree, 0 contradict, 0 none of 2 (1 failed)"
    );
    let failed = stored.failed();
    assert_eq!(failed, [case("developer", 2)]);
    let again = stored.rejudged(vec![judged(2, Label::Contradicts)]);
    assert_eq!(
        again.line(),
        "fidelity since x; judge 1 agree, 1 contradict, 0 none of 2; contradicts: developer 1"
    );
    days.save(&again)?;
    assert_eq!(days.misses(date, date)?.len(), 1);
    assert_eq!(
        days.misses(date.tomorrow()?, date)?.len(),
        0,
        "a window that ends before it starts"
    );
    Ok(())
}

#[test]
fn spot_takes_the_last_full_week() -> Outcome {
    let folder = TempDir::new()?;
    let days = Folder(folder.path().join("fidelity"));
    for (n, date) in (0..).zip(["2026-10-25", "2026-10-26", "2026-11-01", "2026-11-02"]) {
        let judged = |role: &str, label: Label| Judgement {
            case: case(role, n),
            label,
            rule: String::new(),
            quote: String::new(),
            why: String::new(),
        };
        days.save(&Day {
            v: VERSION,
            date: date.parse()?,
            report: "r".to_owned(),
            judgements: vec![judged("developer", Label::Agrees), judged("reviewer", Label::Failed)],
        })?;
    }
    for until in ["2026-11-02", "2026-11-05", "2026-11-08"] {
        let mut seconds: Vec<String> = days
            .spot(until.parse()?)?
            .iter()
            .map(|j| j.case.at.chars().skip(17).take(2).collect())
            .collect();
        seconds.sort();
        assert_eq!(
            seconds,
            ["01", "02"],
            "Monday 26 Oct to Sunday 1 Nov, all week, none failed, until {until}"
        );
    }
    Ok(())
}

/// A day judging `cases`, each labelled as given.
fn judged_day(date: Date, cases: &[(&Case, Label)]) -> Day {
    Day {
        v: VERSION,
        date,
        report: "r".to_owned(),
        judgements: cases
            .iter()
            .map(|(case, label)| Judgement {
                case: (*case).clone(),
                label: *label,
                rule: String::new(),
                quote: String::new(),
                why: String::new(),
            })
            .collect(),
    }
}

#[test]
fn the_latest_mark_of_each_case_counts() -> Outcome {
    let folder = TempDir::new()?;
    let days = Folder(folder.path().join("fidelity"));
    let (first, second) = (case("developer", 1), case("reviewer", 2));
    days.save(&judged_day("2026-11-03".parse()?, &[(&first, Label::Agrees)]))?;
    days.save(&judged_day("2026-11-04".parse()?, &[(&second, Label::Contradicts)]))?;
    assert_eq!(days.agreement()?, "no marks yet");
    days.mark(&first.id, false)?;
    days.mark(&first.id, true)?;
    days.mark(&second.id, false)?;
    assert_eq!(
        days.agreement()?,
        format!("{OWNER} agrees with the judge on 1 of 2 marked")
    );
    let marks = fs::read_to_string(folder.path().join("fidelity").join("marks.jsonl"))?;
    assert_eq!(
        marks.lines().next(),
        Some(format!(r#"{{"id": "{}", "agrees": false}}"#, first.id).as_str()),
        "the marks line, spaced as the stored days are"
    );
    Ok(())
}

#[test]
fn a_mark_refuses_a_case_no_day_labelled() -> Outcome {
    let folder = TempDir::new()?;
    let days = Folder(folder.path().join("fidelity"));
    let (labelled, failed) = (case("developer", 1), case("reviewer", 2));
    days.save(&judged_day(
        "2026-11-04".parse()?,
        &[(&labelled, Label::Agrees), (&failed, Label::Failed)],
    ))?;
    for id in ["abc", failed.id.as_str()] {
        let refused = days.mark(id, true).err().ok_or("a mark of an unlabelled case")?;
        assert_eq!(
            refused.to_string(),
            format!("no judged day holds a labelled case {id}: `co fidelity spot` lists this week's")
        );
    }
    assert!(
        !folder.path().join("fidelity").join("marks.jsonl").exists(),
        "nothing recorded"
    );
    assert_eq!(days.agreement()?, "no marks yet");
    Ok(())
}

/// A label prints as its day file and the judge's answer write it, so `co fidelity spot` and `gold` name the stored
/// word. Break: print `NoRule` as "norule", and it no longer reads back.
#[test]
fn a_label_prints_as_its_day_file_writes_it() -> Outcome {
    for label in [Label::Agrees, Label::Contradicts, Label::NoRule, Label::Failed] {
        assert_eq!(serde_json::to_string(&label)?, format!("\"{label}\""));
    }
    Ok(())
}
