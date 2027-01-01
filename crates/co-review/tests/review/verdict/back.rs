//! The files that bring a request back to its reviewer: asked of each approve, offered by co, kept with the verdict.

use jiff::Timestamp;

use super::*;

const TASK: &str = "build/co/task.py";
const PAGE: &str = "web/page.ts";

/// PR 9 changes [`TASK`] and [`PAGE`], and `co` calls its reviewers.
fn called(seats: &[&str]) -> Outcome<Bench> {
    let mut bench = Bench::seated(seats)?;
    bench.github.add(URL, HEAD, &[TASK, PAGE]);
    bench.config.routing.reviewers_called = Some(Timestamp::UNIX_EPOCH.into());
    Ok(bench)
}

impl Bench {
    /// `key`'s typed review of PR 9 at [`HEAD`].
    fn reviews_as(
        &self,
        key: &str,
        doc: &Doc<'_>,
    ) -> Outcome<Result<Task, CompanyError>> {
        let typed = self.typed(doc)?;
        Ok(self.verdict(
            key,
            Judgment {
                typed: Some(&typed),
                ..self.ask()
            },
        ))
    }

    /// What co says to `key`'s approve that names no file.
    fn asked_back(&self, key: &str) -> Outcome<String> {
        match self.reviews_as(key, &Doc::of("approve", &[]))? {
            Ok(_) => Err("an approve that names no file was recorded".into()),
            Err(why) => Ok(why.to_string()),
        }
    }
}

/// Breaks: refuse an approve that names none where co has none to offer, ask it of a request whose reviewers co does not call, drop the globs from
/// the verdict, or leave them out of the thread.
#[test]
fn an_approve_names_the_files_that_bring_the_request_back() -> Outcome {
    let mut bench = called(&["developer"])?;
    let task = bench.reviews_as("peer", &Doc::of("approve", &[]))??;
    assert_eq!(task.on_pr().last().map(|last| last.back.len()), Some(0));
    let doc = Doc {
        back: vec!["web/**", TASK],
        ..Doc::of("approve", &[])
    };
    let task = bench.reviews_as("peer", &doc)??;
    let on_pr = task.on_pr();
    let verdict = on_pr.last().ok_or("a verdict")?;
    assert_eq!(verdict.back, ["web/**", TASK]);
    let line = format!("Back to me when one of these changes: `web/**`, `{TASK}`");
    assert!(bench.thread().contains(&line), "{}", bench.thread());
    bench.config.routing.reviewers_called = None;
    let task = bench.reviews_as("peer", &Doc::of("approve", &[]))??;
    assert_eq!(task.on_pr().last().map(|last| last.back.len()), Some(0));
    Ok(())
}

/// Breaks: leave out the files of its findings, the globs that ask for its role, or what its last approve named; offer a
/// file that this holds already, or the glob of a rule that no file of the change matches.
#[test]
fn co_offers_the_files_of_its_findings_and_of_its_role() -> Outcome {
    let mut bench = called(&["architect"])?;
    bench.config.routing.paths = vec![PathRule {
        repo: "*".to_owned(),
        globs: Globs::new(vec!["web/**".to_owned(), "docs/**".to_owned()])?,
        importance: "design".to_owned(),
    }];
    let offered = |globs: &[&str]| format!("\"back\": {globs:?}. That is what co offers");
    let asked = bench.asked_back("architect")?;
    assert!(asked.contains(&offered(&["web/**"])), "{asked}");
    bench.reviews_as("architect", &Doc::of("changes", &[KEPT]))??;
    let judged = Doc::of("approve", &[]).after(&[FIXED]);
    let asked = match bench.reviews_as("architect", &judged)? {
        Ok(_) => return Err("recorded".into()),
        Err(why) => why.to_string(),
    };
    assert!(asked.contains(&offered(&[TASK, "web/**"])), "{asked}");
    let named = Doc {
        back: vec!["src/**"],
        ..judged
    };
    bench.reviews_as("architect", &named)??;
    let asked = bench.asked_back("architect")?;
    assert!(
        asked.contains(&offered(&["src/**", TASK, "web/**"])),
        "{asked}"
    );
    let wide = Doc {
        back: vec!["build/**"],
        ..Doc::of("approve", &[])
    };
    bench.reviews_as("architect", &wide)??;
    let asked = bench.asked_back("architect")?;
    assert!(asked.contains(&offered(&["build/**", "web/**"])), "{asked}");
    Ok(())
}

/// A tag names no path, so the whole request is its reviewer's. Break: offer a tagged role the files of its findings.
#[test]
fn a_role_that_a_tag_asks_for_is_offered_every_file() -> Outcome {
    let bench = called(&["security-auditor"])?;
    bench.by_manager(co_core::PrTagged {
        url: pr().into(),
        importance: "security".to_owned(),
        groups: vec![vec!["security-auditor".to_owned()]],
        holds: co_core::ScopePlaces::default(),
        without: Vec::new(),
    })?;
    let task = bench.load()?;
    assert_eq!(task.tagged_groups(&pr()).len(), 1);
    let asked = bench.asked_back("security-auditor")?;
    assert!(asked.contains("\"back\": [\"**\"]"), "{asked}");
    Ok(())
}

/// Breaks: take an empty list, a blank one, a pattern that is none, or one that breaks the thread's line.
#[test]
fn a_list_that_names_no_file_is_refused() -> Outcome {
    let bench = called(&[])?;
    for (globs, why) in [
        (r#"[]"#, "is empty"),
        (r#"[" "]"#, "is no path"),
        (r#"["a`b"]"#, "is no path"),
        (r#"["a\nb"]"#, "is no path"),
        (r#"["a[b"]"#, "error parsing glob"),
    ] {
        let path = bench.folder.suite().root().join("back.json");
        let held = r#"[{"name": "n", "held": true, "why": "w", "shown": ["a.txt:1"]}]"#;
        let text = format!(
            r#"{{"decision": "approve", "read": "whole", "findings": [], "components": {held}, "back": {globs}}}"#
        );
        fs::write(&path, text)?;
        let refused = match Findings::load(&path) {
            Ok(_) => return Err(format!("{globs} was taken").into()),
            Err(refused) => refused.to_string(),
        };
        assert!(refused.contains(why), "{globs}: {refused}");
    }
    Ok(())
}
