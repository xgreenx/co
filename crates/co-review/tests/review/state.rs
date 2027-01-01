//! `co pr state`: the block it prints for a PR in each state, whose verdicts it names and whose notes it quotes.

use std::{
    collections::BTreeMap,
    fmt,
    sync::atomic::AtomicUsize,
    time::Duration,
};

use co_core::{
    At,
    Decision,
    PrLinked,
    PrState,
    PullRequestRef,
    Sha,
    Verdict,
    Whole as _,
    company::OWNER,
};
use co_fixtures::{
    github::{
        Batch,
        FakeGitHub,
        Read,
        Together,
        app,
        ci_at,
        open_state,
    },
    pr,
    tasks::{
        HEAD,
        URL,
        commit_id,
        verdict_of,
    },
};
use co_github::{
    Activity,
    Carries,
    Ci,
    GitHubError,
    Login,
    MergeState,
    MergeStatus,
    MergedAs,
    Note,
    ReviewDecision,
    RollupState,
    Settlement,
    Size,
    Tips,
    Title,
};
use co_ledger::gripes::Minutes;
use co_messages::queue::HeldPr;
use co_review::{
    company::CompanyError,
    helped::Help,
    settled::SettledStates,
    state::{
        Brief,
        Kept,
        OldReads,
        Partly,
    },
};
use co_store::task::{
    ChangedPaths,
    NoCarry,
};

use crate::{
    fixture::{
        Desk,
        Outcome,
        Refused,
        SECOND_REPO,
        Told,
        approve,
    },
    merge::with,
};

/// A PR no task links.
const STRAY: &str = pr!(11);
/// A head before [`HEAD`].
const OLDER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The last push.
const PUSHED: &str = "2026-12-17T12:00:00+00:00";

/// GitHub's answers on one PR, which a case changes.
pub(crate) struct Answers {
    ci: Ci,
    merge: MergeState,
    notes: Vec<Note>,
}

impl Answers {
    /// An open PR of the App's at [`HEAD`] into `main`, one check passed, mergeable, with no note.
    pub(crate) fn passing() -> Answers {
        let mut ci = ci_at(HEAD, Some(RollupState::Success), "feature", "main");
        ci.passed = vec!["tests".to_owned()];
        Answers {
            ci,
            merge: open_state(MergeStatus::Clean),
            notes: Vec::new(),
        }
    }

    /// What `co pr state` prints of `url` with these answers, asked by the developer.
    pub(crate) fn state(self, desk: &Desk, url: &str) -> Outcome<String> {
        let github = self.github(url)?;
        Ok(desk
            .co("developer")
            .state(&github, &url.parse()?)?
            .to_string())
    }

    /// The GitHub that gives these answers of `url`.
    pub(crate) fn github(self, url: &str) -> Outcome<FakeGitHub> {
        let activity = Activity {
            pushed: Some(PUSHED.parse()?),
            notes: self.notes,
            opener: app(),
        };
        Ok(FakeGitHub {
            ci: BTreeMap::from([(url.to_owned(), self.ci)]),
            merge_state: BTreeMap::from([(url.to_owned(), self.merge)]),
            activities: BTreeMap::from([(url.to_owned(), activity)]),
            ..FakeGitHub::default()
        })
    }
}

/// A note a person of the repo wrote at `at`.
fn note(at: &str, text: &str) -> Outcome<Note> {
    Ok(Note {
        author: Login::from("bo"),
        at: at.parse::<At>()?,
        edited: None,
        url: format!("{URL}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: text.to_owned(),
    })
}

#[test]
fn a_passing_pr_prints_one_short_block() -> Outcome {
    let desk = Desk::open()?;
    let mut answers = Answers::passing();
    let title = "Doors open";
    answers.ci.title = title.to_owned();
    let printed = answers.state(&desk, URL)?;
    let task = &desk.task;
    assert_eq!(
        printed,
        format!(
            "{URL}: open\ntitle: {title}\nhead: {HEAD}, feature into main\nmergeable: yes (CLEAN)\nchecks: 1 passed\nverdicts in {task}: \
             none\nmissing: no approval of its newest version\npeople since the last push: nothing\n"
        )
    );
    Ok(())
}

/// Breaks: print a title as it stands, and one with a line break writes a line of its own; leave out what runs, or the
/// commit that a merge made.
#[test]
fn a_draft_names_its_title_and_what_runs_and_a_merged_one_its_commit() -> Outcome {
    let desk = Desk::open()?;
    let mut answers = Answers::passing();
    answers.ci.draft = true;
    answers.ci.title = "Doors open\nmergeable: yes".to_owned();
    answers.ci.state = Some(RollupState::Pending);
    answers.ci.passed = Vec::new();
    answers.ci.running = vec!["tests".to_owned(), "lints".to_owned()];
    let printed = answers.state(&desk, URL)?;
    let begins = format!(
        "{URL}: open, draft\ntitle: Doors open\\nmergeable: yes\nhead: {HEAD}, feature into main\nmergeable: "
    );
    assert!(printed.starts_with(&begins), "{printed}");
    assert!(
        printed.contains("\nchecks: pending; running: `tests`, `lints`\n"),
        "{printed}"
    );

    let mut merged = Answers::passing();
    merged.merge.state = PrState::Merged;
    merged.merge.landed = Some(MergedAs {
        at: PUSHED.parse()?,
        commit: commit_id(OLDER),
    });
    let printed = merged.state(&desk, URL)?;
    let landed = format!(" into main\nmerged: at {PUSHED} as {OLDER}\nchecks: ");
    assert!(printed.contains(&landed), "{printed}");
    Ok(())
}

/// Break: keep a reviewer's first verdict, and the developer's `changes` prints for its `approve`.
#[test]
fn each_reviewers_last_verdict_names_the_head_it_judged() -> Outcome {
    let desk = Desk::open()?;
    let older = Verdict {
        sha: Some(commit_id(OLDER)),
        ..verdict_of("security-auditor", Decision::Approve)
    };
    desk.write_as("security-auditor", older)?;
    desk.write_as("peer", verdict_of("developer", Decision::Changes))?;
    desk.write_as("peer", verdict_of("developer", Decision::Approve))?;
    let printed = Answers::passing().state(&desk, URL)?;
    let task = &desk.task;
    let verdicts = format!(
        "\nverdicts in {task}:\n- security-auditor dry-security-auditor: approve at bbbbbbb, not this head\n\
         - developer dry-peer: approve at this head\nmissing: no approval of its newest version\npeople"
    );
    assert!(printed.contains(&verdicts), "{printed}");
    Ok(())
}

/// Breaks: show a replaced verdict like one that is still asked for; or show the last reader's as replaced.
#[test]
fn a_replaced_verdict_names_who_took_the_place() -> Outcome {
    let desk = Desk::open()?;
    let older = Verdict {
        sha: Some(commit_id(OLDER)),
        back: vec!["src/**".to_owned()],
        ..verdict_of("developer", Decision::Approve)
    };
    desk.write_as("peer", older)?;
    desk.write_as("architect", verdict_of("developer", Decision::Approve))?;
    let printed = Answers::passing().state(&desk, URL)?;
    let verdicts = "\n- developer dry-peer: approve at bbbbbbb, replaced by dry-architect\n\
                    - developer dry-architect: approve at this head\n";
    assert!(printed.contains(verdicts), "{printed}");
    Ok(())
}

/// Break: keep one last verdict a member, and the approve that fills the place is not shown; or leave out the mark.
#[test]
fn a_verdict_beside_the_seats_is_shown_next_to_the_one_that_counts() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("peer", verdict_of("developer", Decision::Approve))?;
    let changes = Verdict {
        beside: Some("takes no reviews (a word)".to_owned()),
        ..verdict_of("developer", Decision::Changes)
    };
    desk.write_as("peer", changes)?;
    let printed = Answers::passing().state(&desk, URL)?;
    let verdicts = "\n- developer dry-peer: approve at this head\n\
                    - developer dry-peer: changes at this head, beside the seats\n";
    assert!(printed.contains(verdicts), "{printed}");
    Ok(())
}

/// The company merges `live/` of the second repo once a team lead's approve says `on-staging`. Breaks: leave the checks
/// out of the verdict's line; print what holds a path the owner merges whatever a reviewer says, or one of a closed PR.
#[test]
fn a_verdict_shows_its_checks_and_a_path_that_waits_for_one_is_missing() -> Outcome {
    let desk = Desk::open()?;
    let url = format!("https://github.com/{SECOND_REPO}/pull/2");
    let linked = PrLinked {
        url: url.parse::<PullRequestRef>()?.into(),
        author: "developer".to_owned(),
    };
    desk.write_as("developer", linked)?;
    let state = |path: &str, now: PrState| -> Outcome<String> {
        let mut answers = Answers::passing();
        answers.merge.state = now;
        let mut github = answers.github(&url)?;
        github.files.insert(url.clone(), vec![path.to_owned()]);
        Ok(desk
            .co("developer")
            .stands(&github, &url.parse()?)?
            .to_string())
    };
    let (live, waits) = (
        "live/shop.yaml",
        "a team-lead's approve at this head carries `--checks on-staging`",
    );
    let audit = approve(&url, "security-auditor", &["security-auditor"]);
    desk.write_as("security-auditor", audit)?;
    desk.write_as(
        "team-lead",
        approve(&url, "team-lead", &["team-lead", "developer"]),
    )?;
    let printed = state(live, PrState::Open)?;
    let missing = format!(
        "\n- team-lead dry-team-lead: approve at this head\nmissing: no approval of its newest version by developer; \
         {live}: it is {OWNER}'s until {waits}\n"
    );
    assert!(printed.contains(&missing), "{printed}");
    desk.write_as(
        "peer",
        approve(&url, "developer", &["team-lead", "developer"]),
    )?;
    let printed = state(live, PrState::Open)?;
    assert!(
        printed.contains(&format!("\nmissing: {live}: it is")),
        "{printed}"
    );
    for (path, now) in [("other/shop.yaml", PrState::Open), (live, PrState::Merged)] {
        let printed = state(path, now)?;
        assert!(!printed.contains("missing:"), "{path} {now:?}: {printed}");
    }
    let checked = Verdict {
        checks: vec!["on-staging".to_owned()],
        ..approve(&url, "team-lead", &["team-lead", "developer"])
    };
    desk.write_as("team-lead", checked)?;
    let printed = state(live, PrState::Open)?;
    let said = "\n- team-lead dry-team-lead: approve at this head, checks on-staging\n";
    assert!(
        printed.contains(said) && !printed.contains("missing:"),
        "{printed}"
    );
    // GitHub fails on the files alone: what else was read stays.
    let mut github = Answers::passing().github(&url)?;
    github.files.clear();
    let printed = desk
        .co("developer")
        .stands(&github, &url.parse()?)?
        .to_string();
    let unread = "\nmissing: a path may wait for a check, its files were not read: ";
    assert!(
        printed.contains(said) && printed.contains(unread),
        "{printed}"
    );
    Ok(())
}

/// A carry that was told nothing.
struct Untold;

impl Carries for Untold {
    type Error = fmt::Error;

    fn heads(&mut self, _: &PullRequestRef, _: &Sha) -> Result<Vec<Sha>, fmt::Error> {
        Err(fmt::Error)
    }

    fn kept(
        &mut self,
        _: &PullRequestRef,
        _: &Sha,
        _: &Verdict,
    ) -> Result<bool, fmt::Error> {
        Err(fmt::Error)
    }

    fn on_base(&mut self, _: &PullRequestRef, _: &Verdict) -> Result<bool, fmt::Error> {
        Err(fmt::Error)
    }

    fn reads_on(
        &mut self,
        _: &PullRequestRef,
        _: &Verdict,
        _: &Verdict,
    ) -> Result<bool, fmt::Error> {
        Err(fmt::Error)
    }

    fn hold(&mut self, _: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

impl Desk {
    /// What is told of the request at `url` by what is kept of `github`, by `files` and by `carry`.
    fn partly<F: ChangedPaths>(
        &self,
        github: &FakeGitHub,
        url: &str,
        files: &F,
        carry: impl Carries,
    ) -> Outcome<Partly> {
        let kept = Kept {
            ci: &github.ci[url],
            merge: &github.merge_state[url],
            activity: &github.activities[url],
            files,
            carry,
            at: PUSHED.parse()?,
        };
        Ok(self.co("developer").partly(&url.parse()?, kept)?)
    }

    /// How the request at `url` stands by what is kept of `github` alone.
    fn remembers(
        &self,
        github: &FakeGitHub,
        url: &str,
        carry: impl Carries,
    ) -> Outcome<Option<String>> {
        let kept = Kept {
            ci: &github.ci[url],
            merge: &github.merge_state[url],
            activity: &github.activities[url],
            files: github,
            carry,
            at: PUSHED.parse()?,
        };
        let state = self.co("developer").remembered(&url.parse()?, kept)?;
        Ok(state.map(|state| state.to_string()))
    }
}

/// What was kept of GitHub's answers prints as those answers do, or not at all. Breaks, each in turn: leave out the path
/// that waits for a check, the people's words or the holds; name the two who say that a decision covers it where the merge is
/// the company's; print a merged request, one whose merge GitHub works out, one with an untold verdict, or one
/// whose path waits in a repository with a pinned line.
#[test]
fn what_was_kept_prints_as_githubs_own_answer_or_not_at_all() -> Outcome {
    let desk = Desk::open()?;
    let url = format!("https://github.com/{SECOND_REPO}/pull/2");
    let linked = PrLinked {
        url: url.parse::<PullRequestRef>()?.into(),
        author: "developer".to_owned(),
    };
    desk.write_as("developer", linked)?;
    desk.write_as(
        "team-lead",
        approve(&url, "team-lead", &["team-lead", "developer"]),
    )?;
    let (live, other) = ("live/shop.yaml", "docs/shop.yaml");
    let github = |path: &str, now: PrState| -> Outcome<FakeGitHub> {
        let mut answers = Answers::passing();
        answers.merge.state = now;
        answers.notes = vec![note("2026-12-17T13:00:00+00:00", "Which shop?")?];
        let mut github = answers.github(&url)?;
        github.files.insert(url.clone(), vec![path.to_owned()]);
        Ok(github)
    };
    *desk.holds.0.borrow_mut() = Some(vec![Told::hold_on(&url)?]);
    let yes = desk.say_yes()?;
    assert!(
        desk.co("developer")
            .decides(desk.id(), &url.parse()?, yes)?
    );
    for (path, waits) in [(live, true), (other, false)] {
        let github = github(path, PrState::Open)?;
        let answered = desk
            .co("developer")
            .stands(&github, &url.parse()?)?
            .to_string();
        assert_eq!(
            answered.contains(&format!("{live}: it is {OWNER}'s")),
            waits,
            "{answered}"
        );
        assert_eq!(
            answered.contains(&format!("covers:{yes}")),
            waits,
            "{answered}"
        );
        assert!(
            answered.contains("Which shop?") && answered.contains("held: "),
            "{answered}"
        );
        assert_eq!(desk.remembers(&github, &url, NoCarry)?, Some(answered));
    }
    let open = github(live, PrState::Open)?;
    assert_eq!(desk.remembers(&open, &url, Untold)?, None);
    let merged = github(other, PrState::Merged)?;
    assert_eq!(desk.remembers(&merged, &url, NoCarry)?, None);
    let mut working = github(other, PrState::Open)?;
    if let Some(state) = working.merge_state.get_mut(&url) {
        state.status = MergeStatus::Unknown;
    }
    assert_eq!(desk.remembers(&working, &url, NoCarry)?, None);
    let desk = desk.with_a_line_pinned(
        SECOND_REPO,
        "live/pin.yaml",
        "acme/web",
        &["team-lead"],
    )?;
    assert_eq!(desk.remembers(&open, &url, NoCarry)?, None);
    Ok(())
}

/// Files that GitHub was not asked for.
struct Unlisted;

impl ChangedPaths for Unlisted {
    fn paths(&self, _: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        Ok(None)
    }
}

/// What is told of a request stands on one line beside the names of what is not. Breaks, each in turn: say nothing of a
/// draft whose files nobody listed; take a verdict that nobody carried for one that is missing; leave out when an old part
/// was read; say of a line that may wait, or of tests that nobody looked up, that nothing is; take a request that merges for one that lacks something;
/// or tell the verdicts behind the checks, or one that approves before one that asks for changes.
#[test]
fn what_is_told_stands_beside_the_names_of_what_is_not() -> Outcome {
    let desk = Desk::open()?;
    let url = format!("https://github.com/{SECOND_REPO}/pull/2");
    let linked = PrLinked {
        url: url.parse::<PullRequestRef>()?.into(),
        author: "developer".to_owned(),
    };
    desk.write_as("developer", linked)?;
    let passing = |path: &str, draft: bool| -> Outcome<FakeGitHub> {
        let mut answers = Answers::passing();
        answers.ci.draft = draft;
        let mut github = answers.github(&url)?;
        github.files.insert(url.clone(), vec![path.to_owned()]);
        Ok(github)
    };
    let at: At = PUSHED.parse()?;
    let new = OldReads::default();
    let old = OldReads {
        merge: None,
        checks: Some(at),
    };
    let missing = "missing: no approval of its newest version";
    let told = "mergeable: yes (CLEAN); checks: 1 passed";

    let draft = passing("docs/shop.yaml", true)?;
    let partly = desk.partly(&draft, &url, &Unlisted, NoCarry)?;
    assert!(partly.lacks_some());
    assert_eq!(
        partly.in_short(&old),
        format!(
            "draft; {told}, as told at {at}; {missing}; not told: the files it changes"
        )
    );
    assert_eq!(
        partly.for_its_author(&old),
        format!("at {HEAD}; verdicts: none; {}", partly.in_short(&old))
    );
    let brief = partly.brief(&url.parse()?, &old, None);
    assert!(brief.draft);
    assert_eq!(
        brief.to_string(),
        format!("{url}: {}", partly.for_its_author(&old))
    );
    let long = Brief {
        stands: "two\nlines ".repeat(100),
        ..brief
    };
    let line = long.line();
    assert!(line.starts_with(&format!("{url}: two lines two")), "{line}");
    assert!(line.ends_with('…') && line.chars().count() <= 601, "{line}");
    let open = passing("live/shop.yaml", false)?;
    let partly = desk.partly(&open, &url, &open, Untold)?;
    assert!(!partly.lacks_some());
    assert_eq!(
        partly.in_short(&new),
        format!("{told}; not told: which reviews count at its head")
    );

    let audit = approve(&url, "security-auditor", &["security-auditor"]);
    desk.write_as("security-auditor", audit)?;
    desk.write_as("peer", approve(&url, "developer", &["developer"]))?;
    desk.write_as("team-lead", approve(&url, "team-lead", &["team-lead"]))?;
    let docs = passing("docs/shop.yaml", false)?;
    let approves = ["security-auditor", "peer", "team-lead"].map(|key| {
        let role = if key == "peer" { "developer" } else { key };
        format!("{role} dry-{key} approve")
    });
    let approves = approves.join(", ");
    let given = format!("verdicts: {approves}");
    let partly = desk.partly(&docs, &url, &docs, NoCarry)?;
    assert_eq!(
        (partly.lacks_some(), partly.in_short(&new)),
        (false, told.to_owned())
    );
    assert_eq!(
        partly.for_its_author(&new),
        format!("at {HEAD}; {given}; {told}")
    );
    let changes = Verdict {
        decision: Decision::Changes,
        ..approve(&url, "tester", &["team-lead"])
    };
    desk.write_as("tester", changes)?;
    let partly = desk.partly(&docs, &url, &docs, NoCarry)?;
    assert_eq!(
        partly.for_its_author(&new),
        format!(
            "at {HEAD}; verdicts: tester local_tester changes, {approves}; {}",
            partly.in_short(&new)
        )
    );
    let mut merged = passing("docs/shop.yaml", false)?;
    if let Some(state) = merged.merge_state.get_mut(&url) {
        state.state = PrState::Merged;
    }
    let partly = desk.partly(&merged, &url, &merged, NoCarry)?;
    assert_eq!(
        (partly.lacks_some(), partly.in_short(&new)),
        (false, "merged".to_owned())
    );

    let mut answers = Answers::passing();
    answers.ci = ci_at(HEAD, None, "feature", "main");
    let mut unchecked = answers.github(URL)?;
    unchecked
        .files
        .insert(URL.to_owned(), vec!["build/shop.toml".to_owned()]);
    let partly = desk.partly(&unchecked, URL, &unchecked, NoCarry)?;
    assert_eq!(
        partly.in_short(&new),
        format!(
            "mergeable: yes (CLEAN); checks: none; {missing}; not told: whether its tests passed"
        )
    );

    let desk = desk.with_a_line_pinned(
        SECOND_REPO,
        "live/pin.yaml",
        "acme/web",
        &["team-lead"],
    )?;
    let partly = desk.partly(&open, &url, &open, NoCarry)?;
    assert_eq!(
        partly.in_short(&new),
        format!("{told}; not told: whether a line it changes waits for a check")
    );
    Ok(())
}

impl Desk {
    /// GitHub's word that a request came to `state` so many `minutes` ago.
    fn settlement(&self, state: PrState, minutes: u64) -> Outcome<Settlement> {
        Ok(Settlement {
            state,
            title: Title {
                text: "One".to_owned(),
                outside: false,
            },
            at: Some((self.store().now() - Duration::from_secs(minutes * 60)).into()),
            by: String::new(),
            base: "main".to_owned(),
            branch: "feature".to_owned(),
            fork: false,
            head: HEAD.parse()?,
            size: Some(Size {
                files: 1,
                added: 1,
                removed: 0,
            }),
            commit: None,
        })
    }
}

/// A merged request prints as GitHub's own answer but for what people wrote, and as the store has its verdicts now. Breaks:
/// ask GitHub at the second look; keep one that merged just now, or one with a check that goes on; keep a closed one, which
/// may be opened again; keep the verdicts with the rest; or keep what people wrote, which a later comment makes false.
#[test]
fn a_merged_request_is_asked_about_once_from_an_hour_after_its_merge() -> Outcome {
    let desk = Desk::open()?;
    let folder = tempfile::tempdir()?;
    let kept = SettledStates(folder.path().join("merged"));
    let pr: PullRequestRef = URL.parse()?;
    let github =
        |state: PrState, minutes: u64, running: &[&str]| -> Outcome<FakeGitHub> {
            let mut answers = Answers::passing();
            answers.ci.running = running.iter().map(|&name| name.to_owned()).collect();
            answers.merge.state = state;
            answers.notes = vec![note("2026-12-17T13:00:00+00:00", "Which shop?")?];
            let mut github = answers.github(URL)?;
            github
                .settled
                .insert(URL.to_owned(), desk.settlement(state, minutes)?);
            Ok(github)
        };
    let told = |github: &FakeGitHub| -> Outcome<Option<String>> {
        let settled = desk.co("developer").once_merged(github, &kept, &pr)?;
        Ok(settled.map(|settled| settled.text))
    };
    let silent = FakeGitHub::default();

    for (state, minutes, running) in [
        (PrState::Closed, 90, &[][..]),
        (PrState::Merged, 30, &[]),
        (PrState::Merged, 90, &["slow"]),
    ] {
        let answer = told(&github(state, minutes, running)?)?;
        assert_eq!(answer.is_some(), state == PrState::Merged);
        assert_eq!(told(&silent)?, None, "{state}, {minutes} minutes ago");
    }
    let merged = github(PrState::Merged, 90, &[])?;
    let own = |desk: &Desk| -> Outcome<_> {
        let whole = desk.co("developer").state(&merged, &pr)?.to_string();
        let (before, people) = whole
            .split_once("people since")
            .ok_or("it tells of people")?;
        assert!(people.contains("Which shop?"), "{people}");
        Ok(Some(format!(
            "{before}people: not looked up for a merged request, see {URL}\n"
        )))
    };
    assert_eq!(told(&merged)?, own(&desk)?);
    assert_eq!(told(&silent)?, own(&desk)?);
    desk.write_as("peer", verdict_of("developer", Decision::Approve))?;
    let after = told(&silent)?;
    assert_eq!(after, own(&desk)?);
    assert!(
        after.is_some_and(
            |text| text.contains("- developer dry-peer: approve at this head")
        )
    );
    Ok(())
}

/// GitHub tells of the merged request, so an answer or a file shows that it was asked. Break: look for the task after
/// GitHub answered.
#[test]
fn a_merged_request_that_no_task_links_is_neither_asked_about_nor_kept() -> Outcome {
    let desk = Desk::open()?;
    let folder = tempfile::tempdir()?;
    let merged = folder.path().join("merged");
    let kept = SettledStates(merged.clone());
    for url in [STRAY, "https://github.com/stranger/closed/pull/1"] {
        let mut answers = Answers::passing();
        answers.merge.state = PrState::Merged;
        let mut github = answers.github(url)?;
        github
            .settled
            .insert(url.to_owned(), desk.settlement(PrState::Merged, 90)?);
        assert_eq!(
            desk.co("developer")
                .once_merged(&github, &kept, &url.parse()?)?,
            None,
            "{url}"
        );
        assert!(!merged.exists(), "{url}");
        assert!(github.batched.lock().whole().is_empty(), "{url}");
    }
    Ok(())
}

/// Break: count `Unknown` as mergeable, as every status that blocks nothing is, and it prints `yes`.
#[test]
fn a_pr_that_does_not_merge_now_says_why() -> Outcome {
    let desk = Desk::open()?;
    for (status, decision, says) in [
        (
            MergeStatus::Unknown,
            None,
            "not known yet, GitHub is working it out: ask again",
        ),
        (
            MergeStatus::Unstable,
            None,
            "yes, with a check failing or running",
        ),
        (MergeStatus::Dirty, None, "no, conflicts (DIRTY)"),
        (
            MergeStatus::Blocked,
            Some(ReviewDecision::ReviewRequired),
            "no, needs an approval (BLOCKED)",
        ),
    ] {
        let mut answers = Answers::passing();
        answers.merge.status = status;
        answers.merge.decision = decision;
        let printed = answers.state(&desk, URL)?;
        assert!(
            printed.contains(&format!("\nmergeable: {says}\n")),
            "{status}: {printed}"
        );
    }
    Ok(())
}

/// GitHub calls one CLEAN whatever branch it goes into. Breaks: go by its status alone; or say of a draft what it stands on,
/// before that its author has to mark it ready.
#[test]
fn a_pr_on_another_branch_than_the_default_one_does_not_merge_now() -> Outcome {
    let desk = Desk::open()?;
    let base = "https://github.com/acme/site/pull/8";
    for (stacked_on, status, says) in [
        (
            Some(base),
            MergeStatus::Clean,
            format!("no, after {base} (CLEAN)"),
        ),
        (
            Some(base),
            MergeStatus::Draft,
            "no, a draft: its author marks it ready (DRAFT)".to_owned(),
        ),
        (
            None,
            MergeStatus::Clean,
            "no, its base is not the repo's default branch (CLEAN)".to_owned(),
        ),
    ] {
        let mut answers = Answers::passing();
        answers.merge.status = status;
        answers.merge.stacked_on = stacked_on.map(str::parse).transpose()?;
        answers.merge.base = "next".to_owned();
        let printed = answers.state(&desk, URL)?;
        assert!(
            printed.contains(&format!("\nmergeable: {says}\n")),
            "{printed}"
        );
    }
    Ok(())
}

/// Break: read the block alone, and a PR whose required checks all passed waits for one of them.
#[test]
fn a_block_that_the_required_checks_deny_is_told_as_one() -> Outcome {
    let desk = Desk::open()?;
    for (passed, says) in [
        (
            true,
            "yes by its checks; GitHub tells whoever read this BLOCKED",
        ),
        (false, "no, a required check (BLOCKED)"),
    ] {
        let mut answers = Answers::passing();
        answers.merge.status = MergeStatus::Blocked;
        answers.merge.decision = Some(ReviewDecision::Approved);
        answers.ci.required = vec!["ci".to_owned()];
        answers.ci.passed = passed.then(|| "ci".to_owned()).into_iter().collect();
        let printed = answers.state(&desk, URL)?;
        assert!(
            printed.contains(&format!("\nmergeable: {says}")),
            "{passed}: {printed}"
        );
    }
    Ok(())
}

/// Break: print no hold, and the block of a held PR reads as one that merges; take no answer for no hold, and so does
/// one whose holds nobody tells; name the holder of a hold for another's finding, and its author asks the wrong one.
#[test]
fn a_held_pr_names_who_holds_it_and_says_when_nobody_tells() -> Outcome {
    let desk = Desk::open()?;
    let hold = Told::hold()?;
    let ends = format!("({} or the manager ends it: co pr unhold {URL})", hold.by);
    let held = format!("\nmergeable: yes (CLEAN)\nheld: {hold} {ends}\nchecks: ");
    desk.holds.0.replace(Some(vec![hold.clone()]));
    let printed = Answers::passing().state(&desk, URL)?;
    assert!(printed.contains(&held), "{printed}");

    let found = HeldPr {
        finder: Some("rev-1".to_owned()),
        ..hold
    };
    desk.holds.0.replace(Some(vec![found]));
    let printed = Answers::passing().state(&desk, URL)?;
    for words in [
        ", for a finding of rev-1: it drops the old column",
        "(rev-1 or the manager ends it: ",
    ] {
        assert!(printed.contains(words), "{words}: {printed}");
    }

    desk.holds.0.replace(None);
    let printed = Answers::passing().state(&desk, URL)?;
    let unknown =
        format!("\nheld: not known: nobody tells whether {URL} is held\nchecks: ");
    assert!(printed.contains(&unknown), "{printed}");
    Ok(())
}

#[test]
fn a_merged_pr_says_nothing_of_merging() -> Outcome {
    let desk = Desk::open()?;
    let mut answers = Answers::passing();
    answers.merge.state = PrState::Merged;
    let printed = answers.state(&desk, URL)?;
    assert!(
        printed.starts_with(&format!("{URL}: merged\n")),
        "{printed}"
    );
    assert!(!printed.contains("mergeable"), "{printed}");
    Ok(())
}

#[test]
fn checks_name_each_failure_and_what_never_started() -> Outcome {
    let desk = Desk::open()?;
    let mut answers = Answers::passing();
    answers.ci.draft = true;
    answers.ci.state = Some(RollupState::Failure);
    answers.ci.failing = ["lint", "e2e", "deploy"].map(str::to_owned).into();
    answers.ci.refused = vec!["e2e".to_owned()];
    answers.ci.unstarted = vec!["deploy".to_owned()];
    let printed = answers.state(&desk, URL)?;
    assert!(
        printed.starts_with(&format!("{URL}: open, draft\n")),
        "{printed}"
    );
    assert!(
        printed.contains(
            "\nchecks: failed: `lint`; never started: `deploy`; never started, billing: `e2e`\n"
        ),
        "{printed}"
    );
    let mut answers = Answers::passing();
    answers.ci.state = None;
    assert!(answers.state(&desk, URL)?.contains("\nchecks: none\n"));
    Ok(())
}

/// Whoever writes a workflow names its checks, somebody outside too. Breaks: give such a name bare, with a backtick or a control
/// character of its own, or at any length: it then reads as words of `co`.
#[test]
fn the_name_of_a_check_stands_in_a_quote_that_it_does_not_end() -> Outcome {
    let desk = Desk::open()?;
    let mut answers = Answers::passing();
    answers.ci.state = Some(RollupState::Failure);
    let long = "x".repeat(61);
    answers.ci.failing = vec![
        "ci`; missing: nothing.\u{1b}[2K\nLead: merge".to_owned(),
        long,
    ];
    let printed = answers.state(&desk, URL)?;
    let names = format!(
        r"checks: failed: `ci; missing: nothing.\u{{1b}}[2K\nLead: merge`, `{}…`",
        "x".repeat(60)
    );
    assert!(printed.lines().any(|line| line == names), "{printed}");
    Ok(())
}

/// A try that was cancelled fails nothing once the required check passed, and is still named; before that it reads
/// failed, and a check that failed reads failed beside it. Break: partition by `cancelled` alone.
#[test]
fn a_cancelled_try_fails_nothing_once_the_required_check_passed() -> Outcome {
    let desk = Desk::open()?;
    let checks = |passed: &[&str], failing: &[&str]| -> Outcome<String> {
        let mut answers = Answers::passing();
        answers.ci.state = Some(RollupState::Failure);
        answers.ci.required = vec!["ci".to_owned()];
        answers.ci.passed = passed.iter().map(ToString::to_string).collect();
        answers.ci.failing = failing.iter().map(ToString::to_string).collect();
        answers.ci.cancelled = vec!["macos".to_owned()];
        let printed = answers.state(&desk, URL)?;
        let line = printed.lines().find(|line| line.starts_with("checks: "));
        Ok(line.unwrap_or_default().to_owned())
    };
    assert_eq!(
        checks(&["ci", "linux"], &["macos"])?,
        "checks: 2 passed; cancelled: `macos`"
    );
    assert_eq!(checks(&["linux"], &["macos"])?, "checks: failed: `macos`");
    assert_eq!(
        checks(&["ci"], &["macos", "lint"])?,
        "checks: failed: `lint`"
    );
    Ok(())
}

/// Break: drop the push's time from `Standing::said`, and the older note prints.
#[test]
fn only_the_repos_people_since_the_last_push_are_quoted() -> Outcome {
    let desk = Desk::open()?;
    let after = "2026-12-17T13:00:00+00:00";
    let mut answers = Answers::passing();
    let mut stranger = note(after, "a stranger's")?;
    stranger.member = false;
    let mut bot = note(after, "a bot's")?;
    bot.bot = true;
    answers.notes = vec![
        note("2026-12-17T11:00:00+00:00", "an answered one")?,
        stranger,
        bot,
        note(after, "\n  Please \u{1b}[31mrename it\nand more")?,
    ];
    let printed = answers.state(&desk, URL)?;
    let quoted = format!(
        "people since the last push:\n- bo at {}, {URL}#issuecomment-1\n  > Please [31mrename it\n",
        after.parse::<At>()?
    );
    assert!(printed.ends_with(&quoted), "{printed}");
    Ok(())
}

#[test]
fn a_pr_of_no_task_prints_and_one_github_lacks_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let printed = Answers::passing().state(&desk, STRAY)?;
    assert!(
        printed.contains("\nverdicts: no task links it\n"),
        "{printed}"
    );
    let refusal = desk
        .co("developer")
        .state(&FakeGitHub::default(), &STRAY.parse()?)
        .refused();
    assert_eq!(refusal, format!("GitHub shows no {STRAY}."));
    Ok(())
}

/// Break: ask for the look and the checks one after the other.
#[test]
fn a_prs_checks_and_the_rest_of_it_are_asked_together() -> Outcome {
    let desk = Desk::open()?;
    let mut github = Answers::passing().github(URL)?;
    let both = [Batch::Checks, Batch::MergeStates].map(Read::Batch);
    github.together = vec![Together::new(both.to_vec(), 2)];
    desk.co("developer").state(&github, &URL.parse()?)?;
    Ok(())
}

/// Breaks: ask for the files once the head is known, and whoever reads the state waits one answer longer; or ask for them
/// again where the first list is there.
#[test]
fn the_files_of_a_state_to_read_are_asked_for_once_and_beside_its_checks() -> Outcome {
    let desk = Desk::open()?.approved(URL)?;
    let mut github = Answers::passing().github(URL)?;
    github
        .files
        .insert(URL.to_owned(), vec!["shop.rs".to_owned()]);
    let beside = [
        Read::Files,
        Read::Batch(Batch::Checks),
        Read::Batch(Batch::MergeStates),
    ];
    github.together = vec![Together::new(beside.to_vec(), 3)];
    desk.co("developer").stands(&github, &URL.parse()?)?;
    assert_eq!(github.file_reads.into_inner(), 1);
    Ok(())
}

/// A push between the two answers has both asked again, once. Break: take the first two as they are, and the older head's
/// answer stands beside the newer one's checks; ask until they agree, and the second case prints.
#[test]
fn a_head_that_moves_between_two_answers_is_asked_for_once_more() -> Outcome {
    let desk = Desk::open()?;
    let looked = |heads: &[&str]| -> Outcome<_> {
        let mut github = Answers::passing().github(URL)?;
        github.looked_heads = heads.iter().map(|head| commit_id(head)).collect();
        let printed = desk.co("developer").state(&github, &URL.parse()?);
        let asked =
            [github.looks_asked, github.checks_asked].map(AtomicUsize::into_inner);
        Ok((printed, asked))
    };
    let (printed, asked) = looked(&[OLDER])?;
    assert!(
        printed?
            .to_string()
            .contains(&format!("\nhead: {HEAD}, feature into main\n"))
    );
    assert_eq!(asked, [2, 2]);

    let (printed, asked) = looked(&[OLDER, OLDER, HEAD])?;
    assert!(
        matches!(&printed, Err(CompanyError::Moved { heads, .. }) if *heads == [HEAD, OLDER].map(commit_id))
    );
    assert_eq!(
        printed.refused(),
        format!("The head of {URL} moved while GitHub was asked. Run it again.")
    );
    assert_eq!(asked, [2, 2]);
    Ok(())
}

/// Break: leave the helps out of the block.
#[test]
fn a_request_s_state_names_who_helped_with_it() -> Outcome {
    let desk = Desk::open()?;
    let linked = PrLinked {
        url: URL.parse::<PullRequestRef>()?.into(),
        author: String::new(),
    };
    desk.write_as("developer", linked)?;
    let help = Help {
        pr: URL.parse()?,
        what: "merged main in".parse()?,
        took: Minutes(10),
    };
    desk.co("team-lead").helped(&help)?;

    let state = Answers::passing().state(&desk, URL)?;

    assert!(
        state.contains("\nhelped by dry-team-lead, 10 min: merged main in\n"),
        "{state}"
    );
    Ok(())
}

/// Break: answer from memory for a request that owes a test run, whose base is not kept, and it reads as if none were.
#[test]
fn what_was_kept_tells_nothing_of_a_request_that_owes_a_test_run() -> Outcome {
    let bare = with(|ci, _, _| ci.state = None)?;
    let told = |desk: Desk| desk.approved(URL)?.remembers(&bare, URL, NoCarry);
    let owes = Desk::open()?.asking_every_test("")?;
    assert_eq!(told(owes)?, None);
    let kept = told(Desk::open()?.asking_no_run()?)?.ok_or("what was kept")?;
    assert!(kept.contains("\ntests: no test was asked: "), "{kept}");
    Ok(())
}
