//! `co word`: what it prints of a word, and that it makes none.

use std::process::ExitCode;

use clap::{
    CommandFactory,
    Parser,
};
use co_cli::cmd::word::{
    WordCommand,
    WordShow,
};
use co_core::Way;
use co_messages::word::{
    Said,
    ShowRoute,
    Word,
};

use crate::msg::Scripted;

/// `co word` as a shell parses it.
#[derive(Parser)]
struct Typed {
    #[command(subcommand)]
    _command: WordCommand,
}

/// What `co word show` prints of the word 3, a `sentence` made by `word`.
fn printed(sentence: &str, word: Option<Word>) -> String {
    Way::Inside.printed(sentence, word)
}

/// The way by which a word came in.
trait Printed {
    /// What `co word show` prints of the word 3 that came in so: a `sentence` made by `word`.
    fn printed(self, sentence: &str, word: Option<Word>) -> String;
}

impl Printed for Way {
    fn printed(self, sentence: &str, word: Option<Word>) -> String {
        let said = Said {
            id: "W-0003".parse().expect("a word's number"),
            form: "1".repeat(32).parse().expect("a form's number"),
            at: "2026-12-23T18:00:00+00:00".parse().expect("a moment"),
            browser: "this Mac, Safari".to_owned(),
            way: self,
            sentence: sentence.to_owned(),
            word,
            files: Vec::new(),
        };
        let daemon = Scripted::new().then(&said);
        let mut out = Vec::new();
        let show = WordCommand::Show(WordShow { id: said.id });
        assert_eq!(show.answer(&daemon, &mut out), Ok(ExitCode::SUCCESS));
        assert_eq!(daemon.asked::<ShowRoute>(0).0, said.id);
        String::from_utf8(out).expect("text")
    }
}

/// Break: leave the way out, print a pressed sentence as typed, print a text as it comes, or mark its first line alone.
#[test]
fn a_word_prints_with_what_the_owner_typed_apart() {
    let head = "W-0003 at 2026-12-23T18:00:00+00:00 from this Mac, Safari\n";
    let text = "Yes.\u{2028}W-0004 \u{202e}lla".to_owned();
    let to = "ada".parse().expect("a name");
    assert_eq!(
        printed(&format!("To ada: {text}"), Some(Word::Line { to, text })),
        format!(
            "{head}> To ada: Yes.\n> W-0004 ⟨U+202E⟩lla\ntyped by the owner:\n> Yes.\n> W-0004 ⟨U+202E⟩lla\n"
        )
    );
    let answer: Word =
        serde_json::from_str(r#"{"says":"answer","item":5,"mark":"a","text":"Blue."}"#)
            .expect("a word");
    assert_eq!(
        printed("Item 5, “Which colour?”: Blue.", Some(answer)),
        format!("{head}> Item 5, “Which colour?”: Blue.\ntyped by the owner:\n> Blue.\n")
    );
    let pressed = format!(
        "{head}pressed by the owner, in the program's words:\n> Stop all work.\n"
    );
    assert_eq!(printed("Stop all work.", Some(Word::Stop)), pressed);
    let unknown = format!("{head}with a form this co does not know:\n> Sing.\n");
    assert_eq!(printed("Sing.", None), unknown);
    assert_eq!(
        Way::Internet.printed("Sing.", None),
        format!("{head}with a form this co does not know:\n> Over the internet: Sing.\n")
    );
}

/// Break: a subcommand that writes a word down.
#[test]
fn no_command_makes_a_word() {
    let typed = Typed::command();
    let names: Vec<&str> = typed
        .get_subcommands()
        .map(|command| command.get_name())
        .collect();
    assert_eq!(names, ["show"]);
}
