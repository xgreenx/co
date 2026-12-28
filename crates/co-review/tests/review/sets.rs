//! `questions.toml` read beside the settings of the calls and the scopes.

use std::fs;

use co_core::Build;
use co_fixtures::Suite;
use co_review::sets::Questions;

use crate::fixture::Outcome;

const SETS: &str = r#"
author = "Show each."
asked_at_once = { small = 3, large = 5, lines = 100 }
closing = { name = "claim", text = "Which claim did you check?", card = "cards/developer.md:9" }
[[set]]
name = "stored"
scopes = ["stored-shape"]
[[set.question]]
name = "old-reader"
text = "Who reads the old shape?"
card = "cards/developer.md:4"
[[set]]
name = "general"
any = true
[[set.question]]
name = "simpler"
text = "Which line can go?"
card = "AGENTS.md:6"
"#;
const SCOPES: &str = r#"
comment = '^//'
[[scope]]
name = "stored-shape"
files = ['\.rs$']
added = ['Serialize']
"#;

/// Break: check no set against the others, and each of these is read.
#[test]
fn sets_that_do_not_fit_together_are_refused() -> Outcome {
    let suite = Suite::open()?;
    let at = suite.root();
    fs::write(at.join("lints.toml"), "asked = false\n")?;
    assert!(
        Questions::of(&Build::at(at))?.is_none(),
        "a company without the file, whose lints ask nobody"
    );
    fs::write(at.join("scopes.toml"), SCOPES)?;
    fs::write(at.join("questions.toml"), SETS)?;
    assert!(Questions::of(&Build::at(at))?.is_some());
    let refused = |from: &str, to: &str| -> Outcome<String> {
        fs::write(at.join("questions.toml"), SETS.replacen(from, to, 1))?;
        Ok(Questions::of(&Build::at(at))
            .expect_err("a refusal")
            .to_string())
    };
    let twice =
        "questions.toml: general asks simpler, whose name or text another question has";
    assert_eq!(
        refused("Which line can go?", "Who reads the old shape?")?,
        twice
    );
    let name = refused("\"simpler\"", "\"old-reader\"")?;
    assert_eq!(name, twice.replace("simpler", "old-reader"));
    assert_eq!(
        refused("\"general\"", "\"calls\"")?,
        "questions.toml: two sets are called calls"
    );
    assert_eq!(
        refused("\"simpler\"", "\"claim\"")?,
        twice.replace("simpler", "claim")
    );
    let when = "questions.toml: general names either scopes or `any = true`";
    assert_eq!(refused("any = true", "any = false")?, when);
    let scope =
        "questions.toml: stored names the scope sql, which scopes.toml does not hold";
    assert_eq!(refused("[\"stored-shape\"]", "[\"sql\"]")?, scope);
    let review = refused("lines = 100", "lines = 100, review = \"most\"")?;
    assert!(
        review.contains("`review` is a number of questions or \"half\""),
        "{review}"
    );
    let card = refused("cards/developer.md:4", "developer.md")?;
    assert!(card.contains("a card's line is `<path>:<line>`"), "{card}");
    Ok(())
}
