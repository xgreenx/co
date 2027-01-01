//! The judge of a reply, run against an `sh` script standing in for claude: what it is given, what it can reach, and
//! which of the sentences it names count.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    Env,
    Home,
    System,
};
use co_fixtures::Program;
use co_staff::{
    agent::AgentError,
    judge::{
        Judged,
        Verdict,
    },
};
use tempfile::TempDir;

/// The reply the judge reads.
const REPLY: &str = "The bakery page is live.\nWhich of the two should deliver from Monday,\nthe mill or the farm?";

/// A home whose claude notes what it is given and prints a result.
struct Room {
    root: TempDir,
}

impl Room {
    /// A room whose claude answers with `result`, a JSON string's inside, as an error where `failed`.
    fn answering(result: &str, failed: bool) -> Room {
        let root = tempfile::tempdir().expect("a temp folder");
        let printed = format!(
            r#"{{"type":"result","is_error":{failed},"result":"{result}","modelUsage":{{"claude-opus-5-6":{{"inputTokens":2,"outputTokens":40,"cacheReadInputTokens":0,"cacheCreationInputTokens":900,"webSearchRequests":0,"costUSD":0.0108}}}},"total_cost_usd":0.0108}}"#
        );
        fs::write(root.path().join("printed"), printed).expect("printed");
        root.path()
            .join("claude")
            .script("#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/argv\"\ncat > \"$HOME/stdin\"\ncat \"$HOME/printed\"\n")
            .expect("the claude script");
        Room { root }
    }

    fn verdict(&self) -> Result<Verdict, AgentError> {
        let home = self.root.path();
        let path = format!("{}:/bin:/usr/bin", home.display());
        let parent = Env(BTreeMap::from([
            ("HOME".into(), home.into()),
            ("PATH".into(), path.into()),
        ]));
        let judged = Judged {
            reply: REPLY,
            open: &[
                "12: Merge the new menu".to_owned(),
                "14: Say whether the shop opens on Sundays".to_owned(),
            ],
        };
        judged.verdict(&System::default(), &Home::at(home), &parent, home)
    }

    fn noted(&self, file: &str) -> String {
        fs::read_to_string(self.root.path().join(file)).expect("claude ran")
    }
}

/// A quoted stranger's text can steer the judge, so it holds nothing to act with. Break: give it `Read`.
#[test]
fn the_judge_gets_the_reply_and_the_list_and_no_tool() {
    let room = Room::answering("NONE", false);

    let verdict = room.verdict().expect("a verdict");

    assert_eq!(verdict.asked, Vec::<String>::new());
    let argv = room.noted("argv");
    assert!(argv.contains("--tools\n\n--setting-sources\n\n"), "{argv}");
    assert_eq!(
        room.noted("stdin"),
        format!(
            "<list>\n12: Merge the new menu\n14: Say whether the shop opens on Sundays\n</list>\n<reply>\n{REPLY}\n</reply>\n"
        )
    );
}

/// Break: keep a sentence that the reply does not hold.
#[test]
fn only_a_sentence_of_the_reply_counts() {
    let room = Room::answering(
        "ASK: Which of the two should deliver from Monday, the mill or the farm?\\nASK: Should the shop close?\\nThe rest is fine.",
        false,
    );

    let verdict = room.verdict().expect("a verdict");

    assert_eq!(
        verdict.asked,
        ["Which of the two should deliver from Monday, the mill or the farm?"]
    );
    assert_eq!(verdict.spent.tokens.usd, 0.0108);
}

/// Breaks: take a number that no open item has, or a sentence that the reply does not hold.
#[test]
fn a_sentence_that_an_open_item_covers_is_given_with_its_number() {
    let sentence = "Which of the two should deliver from Monday, the mill or the farm?";
    let answer =
        format!("ON 14: {sentence}\\nON 15: {sentence}\\nON 12: Should the shop close?");
    let verdict = Room::answering(&answer, false)
        .verdict()
        .expect("a verdict");
    assert_eq!(verdict.asked, Vec::<String>::new());
    assert_eq!(verdict.listed, [("14".to_owned(), sentence.to_owned())]);
}

#[test]
fn a_judge_that_fails_says_so_with_what_it_spent() {
    let failed = Room::answering("the limit is reached", true).verdict();

    let Err(AgentError::Failed { said, spent, .. }) = failed else {
        panic!("not a failed judge: {failed:?}");
    };
    assert_eq!(
        (said.as_str(), spent.tokens.usd),
        ("the limit is reached", 0.0108)
    );
}
