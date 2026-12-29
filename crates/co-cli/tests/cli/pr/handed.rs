//! `co pr hand` as its author runs it: from the blank form to a request that is ready.

use std::{
    error::Error,
    fs,
    path::PathBuf,
};

use co_core::{
    Decision,
    PullRequestRef,
};
use co_fixtures::tasks::REPO;
use co_store::task::{
    NoCarry,
    Of,
};

use super::{
    BRANCH,
    Case,
    Checkout,
    NEW,
};
use crate::ran::Ran;

/// What the author writes in place of each blank.
const SAID: &[(&str, &str)] = &[
    (
        r#""text": """#,
        r#""text": "A reader waits for no dead page.""#,
    ),
    (r#""look":"""#, r#""look":"co costs""#),
    (r#""shows":"""#, r#""shows":"a line""#),
    (r#""decision": """#, r#""decision": "approve""#),
    (r#""read": """#, r#""read": "whole""#),
    (r#""passed":null"#, r#""passed":true"#),
    (r#""said":"""#, r#""said":"it passed""#),
    (
        r#""components": []"#,
        r#""components": [{"name": "the page", "held": true, "why": "it has a limit", "shown": ["a.txt:1"]}]"#,
    ),
    (
        r#""what":"""#,
        r#""what":"A reader waits for no dead page.""#,
    ),
    (r#""by_itself":null"#, r#""by_itself":true"#),
];

impl Case {
    /// Has the stand-in `gh` tell of [`NEW`] as an open draft without a text, and take its text and that it is ready.
    fn tells_of_a_draft(&self) -> Result<(), Box<dyn Error>> {
        let gh = self.tools.path().join("gh");
        let script = fs::read_to_string(&gh)?;
        let first = "case \"$*\" in\n";
        assert_eq!(script.matches(first).count(), 1, "{script}");
        let more = format!(
            "{first}\"pr edit {NEW} \"*) cat > '{}' ;;\n\"pr ready {NEW}\") ;;\n\"api repos/{REPO}/issues/31\") echo '{{\"created_at\":\"2026-01-02T03:04:05Z\",\"body\":null}}' ;;\n",
            self.text().display()
        );
        let script = script.replace(first, &more).replace(
            r#""isDraft":false,"maintainer"#,
            r#""isDraft":true,"maintainer"#,
        );
        fs::write(gh, script)?;
        Ok(())
    }

    /// Where the stand-in `gh` keeps the text that it was given.
    fn text(&self) -> PathBuf {
        self.tools.path().join("text")
    }

    /// The calls of `gh` that wrote.
    fn written(&self) -> Vec<String> {
        let calls = self.gh_calls().into_iter();
        let writes = |call: &String| {
            ["pr edit ", "pr ready "]
                .iter()
                .any(|write| call.starts_with(write))
        };
        calls.filter(writes).collect()
    }
}

/// Breaks: write to GitHub or into the store while the form has a gap; leave out a step; or open the request to its
/// reviewers before its review and its merge line stand.
#[test]
fn a_request_is_handed_in_by_its_form_alone() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n| Lock: one key | dry-developer | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    let row = format!("{}/Lock", case.task);
    let hand = || {
        let words = ["pr", "hand", NEW, "--row", &row];
        case.co("developer", &words, &checkout.path())
    };
    let request: PullRequestRef = NEW.parse()?;
    let nothing_is_written = |ran: &Ran| {
        let told = format!("{}{}", ran.out, ran.err);
        assert!(!case.task().prs.contains_key(&request), "{told}");
        assert_eq!(case.written(), Vec::<String>::new(), "{told}");
        assert!(case.sent.lock().expect("the messages").is_empty(), "{told}");
    };

    let first = hand();
    assert_eq!(first.code, Some(0), "{}{}", first.out, first.err);
    let told = first
        .out
        .lines()
        .find_map(|line| line.split_once(" is the form of "));
    let (form, _) = told.ok_or_else(|| format!("no form: {}", first.out))?;
    nothing_is_written(&first);

    let blank = hand();
    assert_ne!(blank.code, Some(0), "{}", blank.out);
    assert!(
        blank.err.contains("nothing is handed in: fill in what "),
        "{}",
        blank.err
    );
    nothing_is_written(&blank);

    let mut text = fs::read_to_string(form)?;
    for (blank, said) in SAID {
        text = text.replace(blank, said);
    }
    fs::write(form, &text)?;
    let handed = hand();
    assert_eq!(handed.code, Some(0), "{}{}\n{text}", handed.out, handed.err);
    assert!(
        handed
            .out
            .contains(&format!("{NEW} is handed in at {head}")),
        "{}",
        handed.out
    );

    assert_eq!(
        fs::read_to_string(case.text())?.trim(),
        "A reader waits for no dead page."
    );
    let task = case.task();
    assert_eq!(task.rows_of(&request, Of::Any), ["Lock"]);
    let look = task.look_of("Lock").ok_or("nobody said how to see it")?;
    assert_eq!(
        (look.how.as_str(), look.shows.as_str()),
        ("co costs", "a line")
    );
    let Ok(own) = task.turns(&mut NoCarry).own(&request, Some(&head.parse()?));
    assert_eq!(own.map(|own| own.decision), Some(Decision::Approve));
    let sent = case.sent.lock().expect("the messages");
    let line = format!("merge {NEW} at {head}\n");
    let mut lines = sent.iter().filter(|sent| sent.text.starts_with(&line));
    let line = lines.next().ok_or("no merge line")?;
    assert_eq!(line.address, "dry-team-lead");
    assert!(
        line.text.contains("What: A reader waits for no dead page."),
        "{}",
        line.text
    );
    assert!(lines.next().is_none(), "one merge line");
    let written = case.written();
    assert_eq!(written.len(), 2, "{written:?}");
    assert!(written[0].starts_with("pr edit "), "{written:?}");
    assert_eq!(written[1], format!("pr ready {NEW}"));
    Ok(())
}
