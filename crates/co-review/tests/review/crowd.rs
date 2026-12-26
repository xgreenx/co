//! One more pull request for the reviewers where they have many already.

use std::collections::BTreeMap;

use co_core::{At, PrLinked};
use co_fixtures::github::{FakeGitHub, ci_at};
use co_fixtures::tasks::{REPO, URL, pull};
use co_github::crowd::{Change, Few};
use co_github::{Ci, MainRow, OpenPull, RollupState};
use co_review::crowd::Crowded;
use co_store::roster::{self, Except};
use jiff::{SignedDuration, Timestamp};

use crate::fixture::{Desk, Outcome};

/// How many may be ready here.
const MOST: usize = 2;

/// The open request `n`, which changes `files`, opened in the order of the numbers.
fn open(n: u64, files: &[&str]) -> OpenPull {
    OpenPull {
        pr: pull(&format!("https://github.com/{REPO}/pull/{n}")),
        title: format!("Change {n}"),
        body: String::new(),
        draft: false,
        opened: At::from(Timestamp::from_second(n.cast_signed()).expect("a time")),
        branch: format!("change-{n}"),
        fork: false,
        files: files.iter().map(|&file| file.to_owned()).collect(),
        passed: None,
    }
}

/// A desk whose staffed task links each of `requests`, all but PR 9 by the team lead.
fn linking(requests: &[OpenPull]) -> Outcome<Desk> {
    let desk = Desk::open()?;
    for one in requests.iter().filter(|one| one.pr.number != 9) {
        let linked = PrLinked {
            url: one.pr.clone(),
            author: String::new(),
        };
        desk.write_as("team-lead", linked)?;
    }
    Ok(desk)
}

/// What a change of `files` with `text` is told beside `others`.
fn told(others: &[OpenPull], files: &[&str], text: &str) -> Outcome<Option<Crowded>> {
    let desk = linking(others)?;
    let files: Vec<String> = files.iter().map(|&file| file.to_owned()).collect();
    let change = Change {
        own: None,
        files: &files,
        text,
    };
    Ok(desk.co("developer").crowded(&change, others, MOST)?)
}

/// Breaks: count a draft whose checks passed not, or just now, or a fork's; pass over one that is finished; refuse at one
/// more than the setting; or take an empty reason for one.
#[test]
fn a_further_request_waits_while_as_many_as_may_be_are_done() -> Outcome {
    let [first, second] = [open(1, &["a.rs"]), open(2, &["b.rs"])];
    let others = [first.clone(), second.clone()];
    let crowded = told(&others, &["b.rs"], "")?.ok_or("two are done")?;
    assert_eq!((crowded.done, crowded.nearest.pr.number), (2, 2));
    assert_eq!(told(&others, &["b.rs"], "Mends it.\nAlone: main is red")?, None);
    assert!(told(&others, &["b.rs"], "Alone: ")?.is_some(), "no reason is given");
    let fork = OpenPull {
        fork: true,
        ..second.clone()
    };
    let draft = OpenPull { draft: true, ..second };
    let passed = |ago: SignedDuration| -> Outcome<OpenPull> {
        let now = Desk::open()?.store().now();
        Ok(OpenPull {
            passed: Some(At::from(now - ago)),
            ..draft.clone()
        })
    };
    let (new, finished) = (
        passed(SignedDuration::from_mins(9))?,
        passed(SignedDuration::from_mins(11))?,
    );
    let refused = |other: OpenPull| -> Outcome<bool> { Ok(told(&[first.clone(), other], &["b.rs"], "")?.is_some()) };
    assert!(!refused(fork)? && !refused(draft.clone())? && !refused(new)?);
    assert!(
        refused(finished)?,
        "nobody pushed for eleven minutes since its checks passed"
    );
    Ok(())
}

/// Breaks: leave a request itself in the count, or name it as the one to join.
#[test]
fn a_draft_is_held_against_the_others_alone() -> Outcome {
    let draft = OpenPull {
        draft: true,
        ..open(1, &["a.rs"])
    };
    let all = [draft, open(2, &["b.rs"]), open(3, &["c.rs"])];
    let desk = linking(&all)?;
    let goes_into = |own: &OpenPull| -> Outcome<Option<u64>> {
        let change = Change {
            own: Some(own),
            files: &own.files,
            text: &own.body,
        };
        let crowded = desk.co("developer").crowded(&change, &all, MOST)?;
        Ok(crowded.map(|crowded| crowded.nearest.pr.number))
    };
    let into: Vec<Option<u64>> = all.iter().map(goes_into).collect::<Outcome<_>>()?;
    assert_eq!(into, [Some(2), None, None]);
    Ok(())
}

/// Breaks: count a request that no open task links, or one whose rows a hold of the owner's stops.
#[test]
fn only_what_a_member_goes_on_with_counts() -> Outcome {
    let all = [open(1, &["a.rs"]), open(2, &["b.rs"])];
    let crowded = |desk: &Desk| -> Outcome<bool> {
        let change = Change {
            own: None,
            files: &[],
            text: "",
        };
        Ok(desk.co("developer").crowded(&change, &all, MOST)?.is_some())
    };
    assert!(!crowded(&linking(&all[..1])?)?, "nobody of ours linked the second");
    let desk = linking(&all)?;
    assert!(crowded(&desk)?);
    desk.staff(roster::Change::Held {
        at: "2026-12-17T08:00:00+00:00".parse()?,
        entry: "the owner's word".to_owned(),
        words: "stop".to_owned(),
        except: Except::default(),
    })?;
    assert!(!crowded(&desk)?, "both rest");
    Ok(())
}

/// Break: read the state of a draft's checks alone, and a workflow that leaves drafts out makes each one finished.
#[test]
fn a_draft_whose_tests_did_not_run_is_not_finished() -> Outcome {
    let draft = OpenPull {
        draft: true,
        passed: Some("2026-12-17T08:00:00+00:00".parse()?),
        ..open(1, &["a.rs"])
    };
    let read = |tested: &[&str]| -> Outcome<bool> {
        let ci = Ci {
            tests: vec!["ci".to_owned()],
            passed: tested.iter().map(|&name| name.to_owned()).collect(),
            ..ci_at("a".repeat(40), Some(RollupState::Success), "change-1", "main")
        };
        let github = FakeGitHub {
            open_in: BTreeMap::from([(REPO.to_owned(), vec![draft.clone()])]),
            ci: BTreeMap::from([(draft.pr.to_string(), ci)]),
            ..FakeGitHub::default()
        };
        let [read] = OpenPull::of(&github, &REPO.parse()?)?
            .try_into()
            .map_err(|_| "one request")?;
        let read: OpenPull = read;
        Ok(read.passed.is_some())
    };
    assert!(!read(&["a draft is not tested"])?);
    assert!(read(&["ci"])?);
    Ok(())
}

/// Breaks, one for each line: go by folders before files; pass over the folders; name a draft before a request
/// that is ready; or name a fork's.
#[test]
fn the_nearest_shares_files_then_folders_and_is_ready() -> Outcome {
    let nearest = |others: &[OpenPull], files: &[&str]| -> Outcome<u64> {
        let crowded = told(others, files, "")?.ok_or("enough are ready")?;
        Ok(crowded.nearest.pr.number)
    };
    let mine = ["net/a.rs", "disk/b.rs", "page/c.rs"];
    let folders = open(1, &["net/x.rs", "disk/x.rs", "page/x.rs"]);
    let file = open(2, &["net/a.rs"]);
    let none = open(3, &["elsewhere.rs"]);
    assert_eq!(nearest(&[folders.clone(), file.clone(), none.clone()], &mine)?, 2);
    assert_eq!(nearest(&[open(0, &["elsewhere.rs"]), folders, none], &mine)?, 1);
    let draft = OpenPull {
        draft: true,
        ..open(0, &["net/a.rs"])
    };
    let last = open(4, &["net/a.rs"]);
    assert_eq!(nearest(&[draft, file.clone(), last.clone()], &mine)?, 2);
    let fork = OpenPull {
        fork: true,
        ..open(0, &["net/a.rs"])
    };
    assert_eq!(nearest(&[fork, file, last], &mine)?, 2);
    Ok(())
}

/// Breaks: name one that stands alone as the one to join, or count it not.
#[test]
fn a_request_that_stands_alone_counts_and_takes_nothing_in() -> Outcome {
    let alone = |n: u64| OpenPull {
        body: "Alone: main is red".to_owned(),
        ..open(n, &["a.rs"])
    };
    let crowded = told(&[alone(1), open(2, &["b.rs"])], &["a.rs"], "")?.ok_or("two are ready")?;
    assert_eq!((crowded.done, crowded.nearest.pr.number), (2, 2));
    assert_eq!(told(&[alone(1), alone(2)], &["a.rs"], "")?, None, "none takes it in");
    Ok(())
}

/// Break: leave out the author, the link, the shared file or the command.
#[test]
fn the_refusal_names_the_request_its_author_and_the_command() -> Outcome {
    let others = [open(9, &["a.rs", "b.rs"]), open(10, &["c.rs"])];
    let crowded = told(&others, &["a.rs", "b.rs"], "")?.ok_or("two are done")?;
    assert_eq!(
        crowded.to_string(),
        format!(
            "{REPO} has 2 open requests that are ready or finished, and at most 2 may be. Yours goes into another: \
             nearest is {URL} (Change 9), dry-developer's, which changes a.rs and 1 more of your files. `co pr join \
             {URL}`, from the folder of your branch, puts your commits onto its branch and tells its author. What is not \
             finished stays on your branch, without a request. One that mends a gap or a standstill, a version, or a \
             file that the manager alone pushes stands alone: say why in a line of its text, `Alone: <why>`"
        )
    );
    Ok(())
}

/// Break: read the number of another repository's row, or none where the settings name none.
#[test]
fn a_repository_s_row_says_how_many_may_be_ready() -> Outcome {
    let row = |repo: &str, most: &str| {
        format!("[[main]]\nrepo = \"{repo}\"\nbranch = \"trunk\"\nworkflows = {{}}\nrepair = \"30m\"\n{most}\n")
    };
    let rows = MainRow::read(&[row("acme/shop", "most_ready = 9"), row("acme/bank", "")].concat())?;
    let few = |repo: &str| {
        let Few { base, most } = Few::of(&rows, repo);
        (base, most)
    };
    assert_eq!(few("Acme/shop"), ("trunk".to_owned(), 9));
    assert_eq!(few("acme/bank"), ("trunk".to_owned(), 5));
    assert_eq!(few("acme/elsewhere"), ("main".to_owned(), 5));
    Ok(())
}
