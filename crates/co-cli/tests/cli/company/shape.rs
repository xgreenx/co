//! `co shape` from the question to what becomes of the answer, an `sh` script standing in for claude.

use std::path::Path;

use co_core::{
    TakeSaid,
    Taken,
};
use co_fixtures::Program as _;
use co_roles::roles::{
    EXPORT,
    PROMPTS,
};

use super::*;

const PLAN: &str = "| row | owner | what | gives | state | points |\n|---|---|---|---|---|---|\n\
    | Oven | dry-developer | Bread is baked at any hour. | Fresh bread. | open | 5 |\n";
/// Keeps its arguments and the question, and answers with `answer` beside it.
const CLAUDE: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$@" > "$here/argv"
cat > "$here/asked"
cat "$here/answer"
"#;

/// What claude prints when it answers `text`.
fn printed(text: &str) -> String {
    format!(
        r#"{{"type":"result","is_error":false,"result":"{text}","modelUsage":{{"claude-opus-5-5":{{"inputTokens":2,"outputTokens":40,"cacheReadInputTokens":0,"cacheCreationInputTokens":0,"webSearchRequests":0,"costUSD":0.7}}}},"total_cost_usd":0.7}}"#
    )
}

/// `co <args>` of the row's owner, claude being the script in `bin`.
fn runs(desk: &Desk, bin: &Path, args: &[&str]) -> Result<String, Refusal> {
    let mut env = desk.env("developer");
    let path = format!("{}:/bin:/usr/bin", bin.display());
    env.0.insert("PATH".into(), path.into());
    let mut out = Vec::new();
    let mut ctx = Context {
        company: co_cli::Company::new(&env, Build::at(&desk.build), SystemClock),
        out: &mut out,
    };
    assert_eq!(ctx.run(action(args))?, ExitCode::SUCCESS);
    Ok(String::from_utf8(out).expect("text"))
}

/// The same, of words made here.
fn asks(desk: &Desk, bin: &Path, args: &[String]) -> Result<String, Refusal> {
    runs(
        desk,
        bin,
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
    )
}

/// Breaks: ask with another card than the architect's of main's newest commit, or without saying how it gets there; keep
/// no answer, and the same question is asked again; send the architect the shape without the answer, or somebody else both; or keep silent about a proposal that nobody settled.
#[test]
fn an_owner_asks_about_a_shape_and_says_what_becomes_of_the_answer() {
    let desk = Desk::new();
    desk.plans(PLAN);
    let taken = Taken {
        role: "developer".into(),
        member: "local_developer".into(),
        name: "dry-developer".into(),
        row: "Oven".into(),
        repos: Vec::new(),
        said: TakeSaid::default(),
    };
    let by = session("local_developer");
    let written = desk
        .case
        .folder
        .append(desk.task(), &by, taken.into(), None);
    written.expect("the take");
    let main = desk.case.folder.suite().root();
    git(main, &["init", "-q", "-b", "main"]);
    git(main, &["commit", "-q", "--allow-empty", "-m", "main"]);
    git(main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let bin = desk.case.home.path().join("bin");
    fs::create_dir_all(&bin).expect("a folder");
    bin.join("claude").script(CLAUDE).expect("claude");
    let another =
        "Fine.\\nAnother main object: the fire; falls away: the night rule; costs: a day";
    fs::write(bin.join("answer"), printed(another)).expect("an answer");
    let words = desk.saved("shape.md", "A grate that turns.");
    desk.case.hire("arch-5", "architect");
    let ask = [
        "shape",
        "ask",
        desk.task(),
        "Oven",
        "--body-file",
        &words,
        "--to",
    ];
    let to = |member: &str| -> Vec<String> {
        let ask = ask.iter().map(ToString::to_string);
        ask.chain([member.to_owned()]).collect()
    };
    let nobody = asks(&desk, &bin, &to("dry-developer")).expect_err("a developer");
    assert!(nobody.to_string().contains("is no architect"), "{nobody}");

    let refused = asks(&desk, &bin, &to("arch-5")).expect_err("no card is there");
    assert!(refused.to_string().contains("`co roles card`"), "{refused}");
    let head = fs::read_to_string(main.join(".git/refs/heads/main")).expect("a commit");
    let cards = main.join(EXPORT).join(format!("{}{PROMPTS}", head.trim()));
    fs::create_dir_all(&cards).expect("a folder");
    fs::write(cards.join("architect.md"), "You are an architect.").expect("a card");

    let told = asks(&desk, &bin, &to("arch-5")).expect("an answer");
    assert!(told.contains("**Another main object for"), "{told}");
    let sent = desk.sent.inbox("arch-5").concat();
    assert!(
        sent.starts_with("A grate that turns.\n")
            && sent.contains("**Another main object"),
        "{sent}"
    );
    let noted = |name: &str| fs::read_to_string(bin.join(name)).expect("claude ran");
    assert!(noted("argv").contains("\nYou are an architect.\n"));
    assert!(noted("asked").contains("A grate that turns."));
    let again = asks(&desk, &bin, &to("arch-5")).expect_err("it was asked");
    assert!(again.to_string().contains("it is asked once"), "{again}");

    let not = ["shape", "not", desk.task(), "Oven", "the fire is rented"];
    assert_eq!(
        runs(&desk, &bin, &not).expect("noted"),
        "Noted: not taken.\n"
    );
}
