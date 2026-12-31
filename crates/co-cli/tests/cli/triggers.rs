//! `co hook triggers`: where the plain trigger rules fire in a Claude Code transcript.

use std::{
    fs,
    io::Cursor,
    ops::Range,
};

use co_cli::cmd::hook::triggers::{
    Fact,
    Fire,
    Table,
    TableError,
};
use co_core::Build;
use regex::Regex;

/// The table of a build whose `triggers.toml` holds `text`.
pub(crate) fn read(text: &str) -> Result<Table, TableError> {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("triggers.toml"), text).unwrap();
    Table::of(&Build::at(folder.path()))
}

/// A table of one rule named `rule`, fired by `when` and delivering one fact.
fn table(when: &str) -> Table {
    read(&format!(
        "[[rule]]\nname = \"rule\"\nwhen = [{when}]\ndeliver = [{{ fact = \"Clean up.\", source = \"P-0005\" }}]\n"
    ))
    .unwrap()
}

/// The fire of the one-rule table at `line`, delivered at `delivered`.
fn fire(line: usize, delivered: usize) -> Fire {
    Fire {
        rule: "rule".to_owned(),
        line,
        delivered,
        deliver: vec![Fact {
            fact: "Clean up.".to_owned(),
            source: Some("P-0005".to_owned()),
        }],
    }
}

/// A transcript written line by line, as Claude Code writes one.
#[derive(Default)]
struct Transcript {
    lines: Vec<String>,
}

impl Transcript {
    /// An assistant line calling `tool` with `input`, a JSON object, as call `id`.
    fn call(mut self, id: &str, tool: &str, input: &str) -> Transcript {
        self.lines.push(format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Reading."}},{{"type":"tool_use","id":"{id}","name":"{tool}","input":{input}}}]}}}}"#
        ));
        self
    }

    /// A user line holding call `id`'s result, `text` in a text block.
    fn result(mut self, id: &str, text: &str) -> Transcript {
        self.lines.push(format!(
            r#"{{"type":"user","origin":{{"kind":"human"}},"message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":[{{"type":"text","text":"{text}"}},{{"type":"image","source":{{}}}}]}}]}}}}"#
        ));
        self
    }

    /// A user line holding failed call `id`'s result, `text` as its plain content.
    fn failure(mut self, id: &str, text: &str) -> Transcript {
        self.lines.push(format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"{text}","is_error":true}}]}}}}"#
        ));
        self
    }

    /// A user line from `origin`, `text` as its plain content, with `extra` fields such as `"isMeta":true,`.
    fn prompt(mut self, origin: &str, extra: &str, text: &str) -> Transcript {
        self.lines.push(format!(
            r#"{{"type":"user",{extra}"origin":{{"kind":"{origin}"}},"message":{{"role":"user","content":"{text}"}}}}"#
        ));
        self
    }

    /// Call `id` and its result sent again to the model, as Claude Code records a request's messages after a
    /// compaction: two `api-request-blob` lines.
    fn resent(mut self, id: &str, tool: &str, input: &str) -> Transcript {
        self.lines.push(format!(
            r#"{{"type":"api-request-blob","hash":"h","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"{id}","name":"{tool}","input":{input}}}]}}}}"#
        ));
        self.lines.push(format!(
            r#"{{"type":"api-request-blob","hash":"h","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"code"}}]}}}}"#
        ));
        self
    }

    /// A line of Claude Code's own, or one that is no entry.
    fn raw(mut self, line: &str) -> Transcript {
        self.lines.push(line.to_owned());
        self
    }

    /// The fires of `table` in `lines` of the transcript.
    fn fires(&self, table: &Table, lines: Range<usize>) -> Vec<Fire> {
        table
            .fires(Cursor::new(self.lines.join("\n")), lines)
            .unwrap()
    }
}

#[test]
fn a_call_that_touches_rust_fires_at_its_result() {
    let transcript = Transcript::default()
        .call("a", "Read", r#"{"file_path":"/repo/README.md"}"#)
        .result("a", "words")
        .call("b", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#)
        .raw(r#"{"type":"progress","data":{}}"#)
        .result("b", "code");
    assert_eq!(
        transcript.fires(&table(r#""rust""#), 0..usize::MAX),
        vec![fire(2, 4)]
    );
}

#[test]
fn a_call_pattern_finds_the_tool_s_name_or_its_search() {
    let named = Transcript::default()
        .call("a", "mcp__docs__read", "{}")
        .result("a", "text");
    let searched = Transcript::default()
        .call("a", "ToolSearch", r#"{"query":"Claude Docs read"}"#)
        .result("a", "text");
    let rule = table(r#"{ call = "(?i)claude docs|^mcp__docs__" }"#);
    assert_eq!(named.fires(&rule, 0..usize::MAX), vec![fire(0, 1)]);
    assert_eq!(searched.fires(&rule, 0..usize::MAX), vec![fire(0, 1)]);
}

#[test]
fn a_call_pattern_finds_a_command_line() {
    let transcript = Transcript::default()
        .call(
            "a",
            "Bash",
            r#"{"command":"ls ~/.claude/projects/x/memory/ | grep disk"}"#,
        )
        .result("a", "disk.md");
    let rule = table(r#"{ call = "/\\.claude/projects/[^/\\s]+/memory/" }"#);
    assert_eq!(transcript.fires(&rule, 0..usize::MAX), vec![fire(0, 1)]);
}

#[test]
fn an_output_pattern_fires_on_the_result_s_text() {
    let transcript = Transcript::default()
        .call("a", "Bash", r#"{"command":"co msg inbox"}"#)
        .result("a", "https://github.com/o/r/pull/876 merged at 5f0c1d2.");
    let rule = table(r#"{ output = "pull/\\d+ merged at" }"#);
    assert_eq!(transcript.fires(&rule, 0..usize::MAX), vec![fire(0, 1)]);
}

/// Breaks: take a word that a match can do without for one it holds, as that of one way of several, of a part that may be
/// missing or of one in any letters; or look for the words of the first part alone.
#[test]
fn a_pattern_fires_at_each_text_that_its_expression_matches() {
    let expressions = [
        "merged",
        "(?i)merged",
        "merged|closed",
        "merged|\\d+",
        "(?:re)?open",
        "(?:re)*open",
        "(?:re)+open",
        "(?:re){0,2}open",
        "(re|un)open(ed)?",
        "pull/\\d+ (?:merged|closed) at",
        "^merged",
        "(?m)^merged$",
        "[a-c]losed",
        "clos(?:ed|es)",
        "gr(?:ü|ö)n",
        "a?",
        "",
    ];
    let texts = [
        "merged",
        "MERGED",
        "it is merged",
        "closed",
        "it closes",
        "open",
        "reopened",
        "unopen",
        "pull/7 closed at",
        "pull/7 opened at",
        "grün",
        "GRÖN",
        "7",
        "nothing",
    ];
    for expression in expressions {
        let written = expression.replace('\\', r"\\");
        let rule = table(&format!("{{ output = \"{written}\" }}"));
        let built = Regex::new(expression).expect("an expression");
        for text in texts {
            let transcript = Transcript::default()
                .call("a", "Bash", r#"{"command":"ls"}"#)
                .result("a", text);
            let fires = !transcript.fires(&rule, 0..usize::MAX).is_empty();
            assert_eq!(fires, built.is_match(text), "{expression:?} {text:?}");
        }
    }
}

/// Break: read a failed call as one that passed; its `Exit code` line stands before the text.
#[test]
fn an_output_pattern_fires_on_a_failed_call_s_text() {
    let transcript = Transcript::default()
        .call("a", "Bash", r#"{"command":"git merge origin/main"}"#)
        .failure("a", "Exit code 1\\nAutomatic merge failed");
    let fires = |when: &str| transcript.fires(&table(when), 0..usize::MAX);
    assert_eq!(
        fires(r#"{ output = "\\AAutomatic merge failed" }"#),
        vec![fire(0, 1)]
    );
    assert_eq!(fires(r#"{ output = "Exit code" }"#), vec![]);
}

#[test]
fn a_prompt_pattern_fires_on_a_person_s_prompt_at_its_own_line() {
    let transcript =
        Transcript::default().prompt("human", "", "Update the doc and send its link");
    let rule = table(r#"{ prompt = "(?i)\\bdoc\\b" }"#);
    assert_eq!(transcript.fires(&rule, 0..usize::MAX), vec![fire(0, 0)]);
}

#[test]
fn a_prompt_pattern_skips_notifications_hook_text_summaries_and_reminders() {
    let transcript = Transcript::default()
        .prompt("task-notification", "", "a doc changed")
        .prompt("human", r#""isMeta":true,"#, "Stop hook feedback: a doc")
        .prompt(
            "human",
            r#""isCompactSummary":true,"#,
            "The doc was summarized",
        )
        .prompt("human", "", "<system-reminder>a doc</system-reminder>")
        .call("a", "Bash", r#"{"command":"echo doc"}"#)
        .result("a", "doc");
    let rule = table(r#"{ prompt = "(?i)\\bdoc\\b" }"#);
    assert_eq!(transcript.fires(&rule, 0..usize::MAX), Vec::new());
}

/// Break: read no attachment; the message a hook brought fires nothing.
#[test]
fn a_message_pattern_fires_on_a_message_a_hook_brought_and_on_one_a_command_printed() {
    let message = "M-7 from lead-2 to dev-13 (dev-13) at 2026-12-22T13:56:33+00:00\\n> Take the row.";
    let brought = format!(
        r#"{{"type":"attachment","attachment":{{"type":"hook_additional_context","content":["{message}"],"hookName":"PostToolUse:Bash"}}}}"#
    );
    let rule = table(r#"{ message = "\\nTake the row" }"#);
    assert_eq!(
        Transcript::default()
            .raw(&brought)
            .fires(&rule, 0..usize::MAX),
        vec![fire(0, 0)]
    );
    let printed = Transcript::default()
        .call("a", "Bash", r#"{"command":"co msg inbox"}"#)
        .result("a", message);
    assert_eq!(printed.fires(&rule, 0..usize::MAX), vec![fire(1, 1)]);
    let file = r#"{"type":"attachment","attachment":{"type":"file","content":{"file":{"content":"Take the row"}}}}"#;
    assert_eq!(
        Transcript::default().raw(file).fires(&rule, 0..usize::MAX),
        vec![]
    );
}

/// Breaks: read the code that `co` put behind an output as the command's words, also where the Read tool's numbers stand before
/// its lines; or lose what stands before or behind it.
#[test]
fn an_output_pattern_skips_what_co_put_behind_the_output() {
    let printed = "before\\n\\n[co adds the lines from here on, the command did not print them]\\nadded\\n[co's lines end here]\\nbehind";
    let numbered = "8\\tbefore\\n9\\t\\n10\\t[co adds the lines from here on, the command did not print them]\\n11\\tadded\\n12\\t[co's lines end here]\\nbehind";
    for (tool, input, output) in [
        ("Bash", r#"{"command":"ls"}"#, printed),
        ("Read", r#"{"file_path":"/repo/src/lib.rs"}"#, numbered),
    ] {
        for (word, fires) in [("before", true), ("added", false), ("behind", true)] {
            let transcript = Transcript::default()
                .call("a", tool, input)
                .result("a", output);
            let rule = table(&format!("{{ output = \"{word}\" }}"));
            let fired = transcript.fires(&rule, 0..usize::MAX);
            assert_eq!(!fired.is_empty(), fires, "{tool} {word}: {fired:?}");
        }
    }
}

/// Break: let every rule that says a line speak at one result; both fire at the first.
#[test]
fn a_replay_says_one_line_a_result() {
    let rules = ["first", "second"]
        .map(|name| {
            format!(
                "[[rule]]\nname = \"{name}\"\nwhen = [{{ output = \"x\" }}]\nsay = {{ live = true, line = \"l\" }}\n"
            )
        })
        .concat();
    let table = read(&rules).unwrap();
    let transcript = Transcript::default()
        .call("a", "Bash", r#"{"command":"ls"}"#)
        .result("a", "x")
        .call("b", "Bash", r#"{"command":"ls"}"#)
        .result("b", "x");
    let fires = transcript.fires(&table, 0..usize::MAX);
    let at: Vec<(&str, usize)> = fires
        .iter()
        .map(|fire| (fire.rule.as_str(), fire.line))
        .collect();
    assert_eq!(at, [("first", 0), ("second", 2)]);
}

#[test]
fn a_rule_fires_once_at_its_first_fire() {
    let transcript = Transcript::default()
        .prompt("human", "", "first")
        .prompt("human", "", "second");
    assert_eq!(
        transcript.fires(&table(r#"{ prompt = "\\S" }"#), 0..usize::MAX),
        vec![fire(0, 0)]
    );
}

#[test]
fn a_call_made_before_the_range_fires_nothing_at_its_result_inside() {
    let transcript = Transcript::default()
        .call("a", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#)
        .result("a", "code");
    assert_eq!(
        transcript.fires(&table(r#""rust""#), 1..usize::MAX),
        Vec::new()
    );
}

#[test]
fn a_call_sent_again_to_the_model_inside_the_range_fires_nothing() {
    let transcript = Transcript::default()
        .call("a", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#)
        .result("a", "code")
        .prompt("human", "", "go on")
        .resent("a", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#);
    assert_eq!(
        transcript.fires(&table(r#""rust""#), 2..usize::MAX),
        Vec::new()
    );
    assert_eq!(
        transcript.fires(&table(r#""rust""#), 0..usize::MAX),
        vec![fire(0, 1)]
    );
}

#[test]
fn a_call_whose_result_comes_at_the_range_s_end_fires_nothing() {
    let transcript = Transcript::default()
        .call("a", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#)
        .result("a", "code");
    assert_eq!(transcript.fires(&table(r#""rust""#), 0..1), Vec::new());
    assert_eq!(
        transcript.fires(&table(r#""rust""#), 0..2),
        vec![fire(0, 1)]
    );
}

#[test]
fn a_line_that_is_no_entry_fires_nothing_and_the_next_one_still_fires() {
    let transcript = Transcript::default()
        .raw("not json")
        .raw(r#"{"type":"user","message":{"content":"#)
        .prompt("human", "", "words");
    assert_eq!(
        transcript.fires(&table(r#"{ prompt = "\\S" }"#), 0..usize::MAX),
        vec![fire(2, 2)]
    );
}

#[test]
fn a_pattern_that_is_no_regular_expression_refuses_the_table_naming_the_file() {
    let refused = read(
        "[[rule]]\nname = \"rule\"\nwhen = [{ call = \"(unclosed\" }]\ndeliver = []\n",
    )
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with("triggers.toml does not parse: "),
        "{refused}"
    );
}

#[test]
fn the_build_s_table_loads() {
    let table = Table::of(&Build::compiled()).unwrap();
    let transcript = Transcript::default()
        .call("a", "Read", r#"{"file_path":"/repo/src/lib.rs"}"#)
        .result("a", "code");
    let fired = transcript.fires(&table, 0..usize::MAX);
    assert!(fired.iter().any(|fire| fire.rule == "rust"), "{fired:?}");
}

#[test]
fn the_build_s_task_rule_fires_on_co_s_merge_notice_to_the_pr_s_author() {
    let table = Table::of(&Build::compiled()).unwrap();
    let merged = "https://github.com/o/r/pull/876 merged at 5d6395c4db721eeb22837cd9eb4f2b3072f7acde";
    let another_head = " from head 8bd703318f4182bba17bd3cc2bebd6f545510869, not \
                        e30e155b3c0dba3eb7446f2edf914e7b403ec725 as the merge line M-0012 named: check what merged.";
    for rest in [".", another_head] {
        let transcript = Transcript::default()
            .call("a", "Bash", r#"{"command":"co msg inbox"}"#)
            .result("a", &format!("{merged}{rest}"));
        let fired = transcript.fires(&table, 0..usize::MAX);
        assert!(
            fired.iter().any(|fire| fire.rule == "task-finished"),
            "{fired:?}"
        );
    }
}

#[test]
fn the_build_s_task_rule_skips_a_merge_notice_that_names_a_time() {
    let table = Table::of(&Build::compiled()).unwrap();
    let transcript = Transcript::default()
        .call("a", "Bash", r#"{"command":"co msg inbox"}"#)
        .result(
            "a",
            "T-0003: https://github.com/o/r/pull/33 merged at 2026-12-11T19:41:58Z by a-bot.",
        );
    let fired = transcript.fires(&table, 0..usize::MAX);
    assert!(
        !fired.iter().any(|fire| fire.rule == "task-finished"),
        "{fired:?}"
    );
}
