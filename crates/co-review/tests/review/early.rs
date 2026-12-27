//! The words of a review on a draft, as the daemon keeps them.

use std::{
    error::Error,
    fs,
};

use co_core::Decision;
use co_review::early::{
    Early,
    EarlyAsk,
    EarlyDoes,
    EarlyWords,
};
use tempfile::TempDir;

/// What `on_behalf` of a position, else the reviewer itself, does with its words on one request.
fn ask(on_behalf: Option<&str>, does: EarlyDoes) -> EarlyAsk {
    EarlyAsk {
        pr: "https://github.com/acme/app/pull/7"
            .parse()
            .expect("a request"),
        on_behalf: on_behalf.map(str::to_owned),
        does,
    }
}

fn words(note: &str) -> Early {
    Early {
        at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
        sha: None,
        decision: Some(Decision::Changes),
        note: note.to_owned(),
        text: None,
        findings: None,
    }
}

/// Breaks: name the file without its reviewer, or without the position.
#[test]
fn each_reviewer_reads_its_own_words_until_its_verdict() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    let kept = EarlyWords::of(state.path());
    kept.does("local_a", &ask(None, EarlyDoes::Keep(words("a race"))))?;
    kept.does(
        "local_a",
        &ask(Some("architect"), EarlyDoes::Keep(words("a second copy"))),
    )?;

    assert_eq!(kept.does("local_b", &ask(None, EarlyDoes::Read))?, None);
    kept.does("local_b", &ask(None, EarlyDoes::Done))?;
    assert_eq!(
        kept.does("local_a", &ask(None, EarlyDoes::Read))?,
        Some(words("a race"))
    );

    kept.does("local_a", &ask(None, EarlyDoes::Done))?;
    assert_eq!(kept.does("local_a", &ask(None, EarlyDoes::Read))?, None);
    let other = kept.does("local_a", &ask(Some("architect"), EarlyDoes::Read))?;
    assert_eq!(other, Some(words("a second copy")));
    Ok(())
}

/// Break: join the reviewer and the position in one name.
#[test]
fn reviewers_whose_names_begin_alike_keep_their_words_apart() -> Result<(), Box<dyn Error>>
{
    let state = TempDir::new()?;
    let kept = EarlyWords::of(state.path());
    kept.does("dev-2", &ask(None, EarlyDoes::Keep(words("a race"))))?;

    kept.does(
        "dev",
        &ask(Some("2"), EarlyDoes::Keep(words("all is well"))),
    )?;
    assert_eq!(
        kept.does("dev-2", &ask(None, EarlyDoes::Read))?,
        Some(words("a race"))
    );
    Ok(())
}

/// Break: read the older folder too.
#[test]
fn words_in_the_folder_of_an_older_version_are_not_read() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    let old = state.path().join("early");
    fs::create_dir(&old)?;
    fs::write(
        old.join("local_a-acme-app-7.json"),
        serde_json::to_vec(&words("from before"))?,
    )?;

    let read =
        EarlyWords::of(state.path()).does("local_a", &ask(None, EarlyDoes::Read))?;
    assert_eq!(read, None);
    Ok(())
}
