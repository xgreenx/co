//! `co pr hand` as its author runs it, from the blank form to a request that is ready, and `co pr take` as its reviewer does.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
};

use co_callers::{
    Index,
    Shelf,
};
use co_cli::cmd::{
    daemon::opening::Reader,
    hook::{
        NOTED,
        lines::Lines,
        post::Conversation,
    },
};
use co_core::{
    At,
    Build,
    Decision,
    Env,
    Home,
    MergesWithoutOwner,
    PrCoworkers,
    PrOutside,
    PrRow,
    PullRequestRef,
    Refusal,
    Scope,
    Subject,
    Verdict,
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    store::git,
    tasks::{
        REPO,
        pull,
        session,
        takes,
        verdict_of,
    },
};
use co_github::Note;
use co_ledger::decisions::{
    Ends,
    Level,
    Reach,
};
use co_messages::{
    envelope::Received,
    messages::record::{
        ByItself,
        MessageId,
    },
};
use co_review::{
    kept::mark,
    state::{
        Brief,
        Head,
        Remembered,
        StateRoute,
    },
};
use co_store::{
    action::Action,
    assignments::Room,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    store::StoreError,
    task::{
        NoCarry,
        Of,
    },
};
use co_watch::{
    calls::Taken,
    conversations::exchange::{
        self,
        Came,
        Exchange,
        Kept,
        LaidCalls,
        Next,
        Opened,
    },
    duty::{
        Duty as _,
        news::Bell,
    },
};
use jiff::Timestamp;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use super::{
    AsLine as _,
    BRANCH,
    Case,
    Checkout,
    LATER,
    NEW,
    QUESTIONS,
    TAKEN,
    copies_of,
};
use crate::{
    decided::Decides as _,
    ran::Ran,
    stand_in::{
        Answer,
        StandIn,
    },
    wholeway::Unopened,
};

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
    /// The daemon as it takes a review for the chat of the peer.
    fn reader(&self, checkout: &Checkout) -> Reader {
        let call = self.call("peer", &[], &checkout.path());
        let env = call.get_envs();
        let env =
            env.filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
        // The daemon's own names no session.
        let env = env.filter(|(name, _)| !name.to_string_lossy().starts_with("CLAUDE"));
        Reader {
            store: Arc::clone(self.folder.shared()),
            build: Build::compiled(),
            env: Env(env.collect()),
            copies: copies_of(self.home.path(), self.home.path().join("copies")),
        }
    }

    /// Has the stand-in `gh`, as [`Case::gh`] wrote it, tell of these words of `ada` on [`NEW`], the first the oldest.
    fn tells_words(&self, words: &[&str]) -> Result<(), Box<dyn Error>> {
        let gh = self.tools.path().join("gh");
        let script = fs::read_to_string(&gh)?;
        let first = "case \"$*\" in\n";
        assert_eq!(script.matches(first).count(), 1, "{script}");
        let words = (1..).zip(words).map(|(n, text)| {
            format!(
                r#"{{"html_url":"{NEW}#issuecomment-{n}","user":{{"login":"ada","type":"User"}},"created_at":"2026-12-17T10:{n:02}:00Z","updated_at":"2026-12-17T10:{n:02}:00Z","author_association":"MEMBER","body":"{text}"}}"#
            )
        });
        let words = words.collect::<Vec<_>>().join(",");
        let activity = r#"{"data":{"p0":{"pullRequest":{"author":{"login":"ada","__typename":"User"},"authorAssociation":"MEMBER","commits":{"nodes":[]},"comments":{"nodes":[]},"reviews":{"nodes":[]}}}}}"#;
        let more = format!(
            "{first}*\"fragment Activity \"*) echo '{activity}' ;;\n*\"/issues/31/comments\"*) echo '[{words}]' ;;\n*\"/pulls/31/reviews\"*) echo '[]' ;;\n"
        );
        gh.script(&script.replacen(first, &more, 1))?;
        Ok(())
    }

    /// Has the stand-in `gh` tell of [`NEW`] as an open draft without a text, and take its text and that it is ready. Somebody
    /// edits the text as soon as it is written.
    fn tells_of_a_draft(&self) -> Result<(), Box<dyn Error>> {
        let gh = self.tools.path().join("gh");
        let script = fs::read_to_string(&gh)?;
        let first = "case \"$*\" in\n";
        assert_eq!(script.matches(first).count(), 1, "{script}");
        let issue = self.tools.path().join("issue");
        let of = |body: &str| {
            format!(r#"{{"created_at":"2026-01-02T03:04:05Z","body":{body}}}"#)
        };
        fs::write(&issue, of("null"))?;
        let more = format!(
            "{first}\"pr edit {NEW} \"*) cat > '{}'; echo '{}' > '{issue}' ;;\n\"pr ready {NEW}\") ;;\n\"api repos/{REPO}/issues/31\") cat '{issue}' ;;\n",
            self.text().display(),
            of(r#""Edited since.""#),
            issue = issue.display(),
        );
        let script = script.replace(first, &more).replace(
            r#""isDraft":false,"maintainer"#,
            r#""isDraft":true,"maintainer"#,
        );
        fs::write(gh, script)?;
        Ok(())
    }

    /// Its plan has the one row `Lock`, which the developer holds.
    fn plans_a_lock(&self) -> Result<(), Box<dyn Error>> {
        let plan = "| task | owner | state |\n|---|---|---|\n| Lock: one key | dry-developer | open |\n";
        Ok(fs::write(
            self.folder.root().join(&self.task).join("plan.md"),
            plan,
        )?)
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

    /// What `co pr take` prints to the reviewer in `folder`.
    fn takes(&self, folder: &Path) -> String {
        let ran = self.co("peer", &["pr", "take", NEW], folder);
        assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
        assert!(ran.out.contains(TAKEN), "{}", ran.out);
        // Break: say nothing of an ask that the reader before read there, and nobody answers it.
        let asks = format!("{TAKEN}\nAsks at developer/review/");
        assert!(
            ran.out.contains(&asks) && ran.out.contains("> Which base?"),
            "{}",
            ran.out
        );
        ran.out
    }
}

/// Breaks: print the change, or the asks at its review, into the conversation that its reader leaves; say nothing of a command that keeps
/// the chat there; or write down that this one was given the review.
#[test]
fn a_review_that_goes_on_elsewhere_ends_the_turn() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.moves.store(true, Ordering::Relaxed);
    let checkout = Checkout::on(BRANCH);
    checkout.commit("a.txt", "one\n");
    let ran = case.co("peer", &["pr", "take", NEW], &checkout.path());
    let told = ran.out;
    assert_eq!(ran.code, Some(0), "{told}{}", ran.err);
    assert!(told.contains("End your turn now"), "{told}");
    assert!(
        told.contains("TaskStop with task_id `b1` stops it"),
        "{told}"
    );
    for later in ["review's form", "Asks at "] {
        assert!(!told.contains(later), "{told}");
    }
    let roster = case.folder.store().reading().roster()?;
    assert_eq!(roster.given(), BTreeSet::new());
    Ok(())
}

/// Breaks: write to GitHub or into the store while the form has a gap; leave out a step; or open the request to its
/// reviewers before its review and its merge line stand. Of `--last`: end the turn with a call that wrote a form alone or was
/// refused, or let it go on after the hand-in. Of how it stands: tell what the daemon still says of another head or of the draft.
#[test]
fn a_request_is_handed_in_by_its_form_alone() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.plans_a_lock()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    let row = format!("{}/Lock", case.task);
    let hand = || {
        let words = ["pr", "hand", NEW, "--row", &row, "--last"];
        case.co("developer", &words, &checkout.path())
    };
    let request: PullRequestRef = NEW.parse()?;
    let conversation: Conversation = "claude-developer".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    let is_last = || lines.take_last(&conversation, Timestamp::UNIX_EPOCH);
    let nothing_is_written = |ran: &Ran| {
        let told = format!("{}{}", ran.out, ran.err);
        assert!(!case.task().prs.contains_key(&request), "{told}");
        assert_eq!(case.written(), Vec::<String>::new(), "{told}");
        assert!(case.sent.lock().expect("the messages").is_empty(), "{told}");
        assert!(!is_last().expect("the note"), "the turn ends: {told}");
    };

    let first = hand();
    assert_eq!(first.code, Some(0), "{}{}", first.out, first.err);
    let told = first
        .out
        .lines()
        .find_map(|line| line.split_once(" is the form of "));
    let (form, _) = told.ok_or_else(|| format!("no form: {}", first.out))?;
    nothing_is_written(&first);
    for takes in [
        r#"- `findings`: {"where": "path:line", "text": "…", "severity": "low|medium|high", "mend": "now|later|leave""#,
        r#"- `components`: {"name": "…", "held": true, "why": "…", "shown": ["path:line"]}"#,
    ] {
        assert!(first.out.contains(takes), "{takes}: {}", first.out);
    }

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
        handed.out.contains(&format!(
            "{NEW} is handed in at {head} and marked ready for review."
        )),
        "{}",
        handed.out
    );
    assert!(is_last()?, "the turn goes on");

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
    drop(sent);

    let now = format!("now: {NEW}: 1 passed\n");
    for (at, draft, told) in [
        (&base, false, false),
        (&head, true, false),
        (&head, false, true),
    ] {
        *case.briefs.lock().expect("the briefs") = vec![Brief {
            pr: request.clone(),
            head: at.parse()?,
            draft,
            next: None,
            stands: "1 passed".to_owned(),
        }];
        let again = hand();
        assert_eq!(again.code, Some(0), "{}{}", again.out, again.err);
        assert_eq!(
            again.out.contains(&now),
            told,
            "{at}, {draft}: {}",
            again.out
        );
    }
    Ok(())
}

/// Break: end the verdict of a form without how its request stands.
#[test]
fn a_form_of_a_review_ends_with_how_its_request_stands() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.linked(NEW);
    *case.briefs.lock().expect("the briefs") = vec![Brief {
        pr: NEW.parse()?,
        head: head.parse()?,
        draft: false,
        next: None,
        stands: "1 passed".to_owned(),
    }];
    let told = case.takes(&checkout.path());
    let form = told
        .lines()
        .find_map(|line| line.split_once("Your review's form: "));
    let (_, form) = form.ok_or_else(|| format!("no form: {told}"))?;
    let mut text = fs::read_to_string(form)?;
    for (blank, said) in SAID {
        text = text.replace(blank, said);
    }
    fs::write(form, &text)?;
    let judged = case.co("peer", &["verdict", NEW], &checkout.path());
    assert_eq!(judged.code, Some(0), "{}{}\n{text}", judged.out, judged.err);
    let now = format!("now: {NEW}: 1 passed\n");
    assert!(judged.out.contains(&now), "{}", judged.out);
    Ok(())
}

/// Break: end the turn behind a review that asked its author for the owner's decision.
#[test]
fn a_hand_in_that_asks_its_author_for_more_ends_no_turn() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.plans_a_lock()?;
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    let lead = session("local_team-lead");
    case.folder.append(&case.task, &lead, asks.into(), None)?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    let row = format!("{}/Lock", case.task);
    let words = ["pr", "hand", NEW, "--row", &row, "--last"];
    let hand = || case.co("developer", &words, &checkout.path());
    let told = hand().out;
    let form = told
        .lines()
        .find_map(|line| line.split_once(" is the form of "));
    let (form, _) = form.ok_or_else(|| format!("no form: {told}"))?;
    let mut text = fs::read_to_string(form)?;
    for (blank, said) in SAID {
        text = text.replace(blank, said);
    }
    fs::write(form, text)?;
    let handed = hand();
    assert_eq!(handed.code, Some(0), "{}{}", handed.out, handed.err);
    let asked = "Name the decision that it goes by";
    assert!(handed.out.contains(asked), "{}", handed.out);
    let lines = Lines::of(&Home::at(case.home.path()));
    let conversation = "claude-developer".parse()?;
    assert!(!lines.take_last(&conversation, Timestamp::UNIX_EPOCH)?);
    Ok(())
}

/// Breaks: hand the work in from the conversation that was begun for the review of it, where it counts as a peer's review; or
/// refuse it still once the author took the row there again.
#[test]
fn an_author_hands_no_work_in_from_its_review() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.plans_a_lock()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    case.linked(NEW);
    let author = session("local_developer");
    let own = PrRow {
        url: pull(NEW).into(),
        row: "Lock".to_owned(),
        beside: Vec::new(),
    };
    case.folder.append(&case.task, &author, own.into(), None)?;
    let at: At = "2026-12-17T10:00:00+00:00".parse()?;
    let writes = |change: Change| -> Result<(), Box<dyn Error>> {
        let line = change.line()?;
        let store = case.folder.store();
        store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    };
    let review = Action::review("developer", pull(NEW).into());
    let holds = |actions: Vec<Action>, begun| {
        Change::Holds(Holds {
            at,
            session: author.id.clone(),
            conversation: "claude-developer".to_owned(),
            actions,
            begun,
            given: Vec::new(),
        })
    };
    writes(Change::Began(Began {
        at,
        session: author.id.clone(),
        conversation: "claude-developer".to_owned(),
        empty: true,
    }))?;
    writes(holds(vec![review.clone()], true))?;
    let row = format!("{}/Lock", case.task);
    let words = ["pr", "hand", NEW, "--row", &row];
    let refused = case.co("developer", &words, &checkout.path());
    assert_ne!(refused.code, Some(0), "{}", refused.out);
    assert!(
        refused.err.contains("begun for the review of"),
        "{}",
        refused.err
    );
    assert_eq!(case.written(), Vec::<String>::new());

    let work = Action::work("developer", row.parse()?);
    writes(holds(vec![review, work], false))?;
    let hand = case.co("developer", &words, &checkout.path());
    assert_eq!(hand.code, Some(0), "{}{}", hand.out, hand.err);
    assert!(hand.out.contains(" is the form of "), "{}", hand.out);
    Ok(())
}

/// Break: ask only for the rows that a command names, and one that names none links its change to a row of another chat.
#[test]
fn an_act_that_finds_its_row_itself_is_refused_in_another_chat()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let plan = "| task | owner | state |\n|---|---|---|\n\
                | Lock: one key | dry-developer (took; was free (developer)) | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let member = session("local_developer");
    case.folder
        .append(&case.task, &member, takes("Lock"), None)?;
    *case.strange.lock().expect("the row") = Some("Lock".to_owned());
    let checkout = Checkout::on("main");
    checkout.commit("a.txt", "one\n");
    let at = checkout.path();
    at.run(&["switch", "-q", "-c", BRANCH]);
    let origin = format!("https://github.com/{REPO}");
    at.run(&["remote", "add", "origin", &origin]);
    at.holds_origins("main", "main");
    let head = checkout.commit("b.txt", "two\n");
    case.gh(&head, &"b".repeat(40));
    case.tells_of_a_draft()?;
    let said = case.tools.path().join("text.md");
    fs::write(&said, "The brakes hold on a wet road.\n")?;
    let said = said.display().to_string();
    for words in [
        &["pr", "link", &case.task, NEW][..],
        &["change", "open", &case.task, "--body-file", &said],
        &["pr", "hand", NEW],
    ] {
        let before = case.task();
        let ran = case.co("developer", words, &at);
        assert_eq!(ran.code, Some(1), "{words:?}: {}", ran.out);
        let take = format!("`co take {} Lock`", case.task);
        assert!(ran.err.contains(&take), "{words:?}: {}", ran.err);
        let after = case.task();
        assert_eq!(after.prs, before.prs, "{words:?}");
    }
    Ok(())
}

/// Breaks: name the gaps of the form alone, and what else keeps the request back only once they are filled in; or write to
/// GitHub before a row that another member brought says how to see it live.
#[test]
fn a_blank_form_is_told_with_what_else_keeps_the_request_back()
-> Result<(), Box<dyn Error>> {
    let (case, _company) = Case::new().set("questions.toml", QUESTIONS)?;
    case.hires_developers()?;
    let plan = "| task | owner | files it owns | after | state |\n|---|---|---|---|---|\n\
                | Lock. one key | dry-developer (took; was free (developer)) | a.rs | | open |\n\
                | Bread. bake | dry-team-lead (took; was free (developer)) | b.rs | | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    case.linked(NEW);
    let brought = PrRow {
        url: pull(NEW).into(),
        row: "Bread".to_owned(),
        beside: Vec::new(),
    };
    let author = session("local_developer");
    case.folder
        .append(&case.task, &author, brought.into(), None)?;
    let row = format!("{}/Lock", case.task);
    let words = ["pr", "hand", NEW, "--row", &row];
    let hand = || case.co("developer", &words, &checkout.path());
    let first = hand();
    let gaps = ["the form.text: is empty", "- Bread, dry-team-lead's: "];
    for gap in gaps {
        assert!(first.out.contains(gap), "{gap}: {}{}", first.out, first.err);
    }
    let told = first.out.lines();
    let mut told = told.filter_map(|line| line.split_once(" is the form of "));
    let (form, _) = told.next().ok_or("no form")?;
    let mut text = fs::read_to_string(form)?;
    for (blank, said) in SAID {
        text = text.replace(blank, said);
    }
    fs::write(form, text)?;
    let filled = hand();
    assert_ne!(filled.code, Some(0), "{}", filled.out);
    assert!(filled.err.contains(gaps[1]), "{}", filled.err);
    assert_eq!(case.written(), Vec::<String>::new());
    assert!(case.sent.lock().expect("the messages").is_empty());
    Ok(())
}

/// Breaks: hand a request in at the head before a push to its branch whose checks go on.
#[test]
fn a_hand_in_waits_for_a_push_to_its_branch() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.plans_a_lock()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    let push = case.pushes_to(checkout.path(), BRANCH);
    let row = format!("{}/Lock", case.task);
    let words = ["pr", "hand", NEW, "--row", &row];
    let call = case.call("developer", &words, &checkout.path());
    let mut pushed = String::new();
    let ran = case.waited(call, push, || {
        pushed = checkout.commit("a.txt", "three\n");
        case.gh(&pushed, &base);
        case.tells_of_a_draft().expect("the draft at its new head");
    });
    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    let told = ran.out.lines();
    let mut told = told.filter_map(|line| line.split_once(" is the form of "));
    let (form, _) = told.next().ok_or("no form")?;
    assert!(fs::read_to_string(form)?.contains(&pushed), "the old head");
    Ok(())
}

/// Breaks: write the form's text over one that was edited on GitHub since; send a merge line twice; or keep the first line
/// where its author changed what the merge waits for, who merges it or what it is good for, at the same head; or keep the
/// first review or how to see the row live where its author changed that, or write one of them twice; put the form's words on
/// how to see the row live over newer ones; or write a review again for a finding that it leaves open.
#[test]
fn a_second_call_hands_in_what_changed_in_the_form() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    case.plans_a_lock()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.tells_of_a_draft()?;
    let row = format!("{}/Lock", case.task);
    let hand = || {
        let words = ["pr", "hand", NEW, "--row", &row];
        let ran = case.co("developer", &words, &checkout.path());
        assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
        ran.out
    };
    let told = hand();
    let form = told
        .lines()
        .find_map(|line| line.split_once(" is the form of "));
    let (form, _) = form.ok_or_else(|| format!("no form: {told}"))?;
    let writes = |pairs: &[(&str, &str)]| -> Result<(), Box<dyn Error>> {
        let mut text = fs::read_to_string(form)?;
        for (was, now) in pairs {
            text = text.replace(was, now);
        }
        Ok(fs::write(form, text)?)
    };
    let lines = || {
        let sent = case.sent.lock().expect("the messages");
        let lines = sent.iter().enumerate();
        lines
            .filter_map(|(at, sent)| Some((sent.line(at)?.by_itself, sent.text.clone())))
            .collect::<Vec<_>>()
    };
    writes(SAID)?;
    hand();
    assert_eq!(lines().len(), 1);
    hand();
    assert_eq!(lines().len(), 1, "nothing changed");
    let edits = case.written();
    let edits = edits.iter().filter(|call| call.starts_with("pr edit "));
    assert_eq!(edits.count(), 1, "the text is another one's now");

    let after = format!(r#""after":["{LATER}"]"#);
    let by_itself = |after: &[&str]| -> Result<_, Box<dyn Error>> {
        let after = after.iter().map(|url| url.parse());
        Ok(Some(ByItself {
            after: after.collect::<Result<_, _>>()?,
        }))
    };
    let changes = [
        ((r#""after":[]"#, after.as_str()), by_itself(&[LATER])?),
        ((after.as_str(), r#""after":[]"#), by_itself(&[])?),
        ((r#""by_itself":true"#, r#""by_itself":false"#), None),
        (("no dead page.", "no page at all."), None),
    ];
    for (count, (change, wants)) in (2..).zip(changes) {
        writes(&[change])?;
        hand();
        let lines = lines();
        assert_eq!(lines.len(), count, "{change:?}: {lines:?}");
        let last = lines.last().map(|(by_itself, _)| by_itself);
        assert_eq!(last, Some(&wants), "{change:?}");
    }
    assert!(
        lines()
            .last()
            .is_some_and(|(_, text)| text.contains("no page at all."))
    );

    let reviews = || case.task().verdicts().count();
    let first = reviews();
    writes(&[("it has a limit", "it has a limit of a second")])?;
    for call in ["changed", "handed in"] {
        hand();
        assert_eq!(reviews(), first + 1, "{call}");
    }
    writes(&[("co costs", "co costs --all")])?;
    for call in ["changed", "handed in"] {
        hand();
        let task = case.task();
        let look = task.look_of("Lock").ok_or("nobody said how to see it")?;
        assert_eq!(look.how, "co costs --all", "{call}");
    }
    assert_eq!(reviews(), first + 1, "the review is the same");

    let newer = [
        "pr", "link", &case.task, NEW, "--row", "Lock", "--look", "co usage", "--shows",
        "a sum",
    ];
    let ran = case.co("developer", &newer, &checkout.path());
    assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
    let left: &[(&str, &str)] = &[];
    let emptied = [
        (r#""look":"co usage""#, r#""look":"""#),
        (r#""shows":"a sum""#, r#""shows":"""#),
    ];
    let changed = [("co usage", "co usage --all")];
    for (change, how) in [
        (left, "co usage"),
        (&emptied, "co usage"),
        (&changed, "co usage --all"),
    ] {
        writes(change)?;
        hand();
        let task = case.task();
        let look = task.look_of("Lock").ok_or("nobody said how to see it")?;
        let said = (look.how.as_str(), look.shows.as_str());
        assert_eq!(said, (how, "a sum"), "{change:?}");
    }

    let found = r#""findings": [{"where": "docs/flow.md:1", "text": "a typo that a crafted case meets, a small fix", "severity": "low", "mend": "later", "trigger": "crafted", "fix": "small", "rule": "RC-01"}]"#;
    writes(&[(r#""findings": []"#, found)])?;
    hand();
    assert_eq!(reviews(), first + 2, "with a finding");
    let words = ["pr", "hand", NEW, "--row", &row];
    let asked = case.co("developer", &words, &checkout.path());
    assert_ne!(asked.code, Some(0), "is it mended? {}", asked.out);
    writes(&[(r#""fixed":null"#, r#""fixed":false"#)])?;
    for call in ["answered", "handed in"] {
        hand();
        assert_eq!(reviews(), first + 2, "{call}");
    }
    Ok(())
}

/// Breaks: give a review without its change or its form; name a file to open in the place of either; print a part that
/// is not there; empty what its reviewer filled in at a second take; bring the form to a new head without naming the
/// findings to look at again; keep a folder that is no clone of the request's repository as the one it was read in; or
/// refuse the review, whose seat is taken, where GitHub does not answer; print the whole change again to who asks for
/// longer; or say that one was printed which did not read.
#[test]
fn a_review_is_taken_with_its_change_and_its_form() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.linked(NEW);

    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let unread = case.takes(case.tools.path());
    assert!(unread.contains("The change does not read: "), "{unread}");
    let told = case.takes(&checkout.path());
    let again = case.takes(&checkout.path());
    // Twice taken, and one line says who holds it: its conversation is the same.
    let staff = case.folder.store().read_log("staff")?;
    let holds: Vec<&str> = staff
        .lines()
        .filter(|line| line.contains(r#""kind": "holds""#))
        .collect();
    let [holds] = holds[..] else {
        return Err(format!("{holds:?}").into());
    };
    let action = format!(
        r#""session": "local_peer", "conversation": "claude-peer", "actions": ["developer/review/{}"]"#,
        NEW.replacen("https://github.com/", "", 1)
            .replacen("/pull/", "#", 1)
    );
    assert!(holds.contains(&action), "{holds}");
    assert!(
        again.contains(&format!("`co pr take {NEW} --part 1` prints it again")),
        "{again}"
    );
    assert!(!again.contains("-one\n1+two"), "{again}");
    assert!(told.contains(&format!("head: {head}")), "{told}");
    assert!(told.contains("-one\n1+two"), "{told}");
    assert!(!told.contains("of-the-change"), "{told}");
    let (whole, review) = told.split_once('\n').ok_or("no line")?;
    let long = review.trim_end().chars().count();
    assert_eq!(
        whole,
        format!("co prints the next {long} characters whole"),
        "{told}"
    );
    let size = format!("The review of {NEW}: ");
    assert!(
        review.starts_with(&size) && told.contains(" tokens, all of them here.\n"),
        "{told}"
    );
    let part = |number: &str| {
        let words = ["pr", "take", NEW, "--part", number];
        case.co("peer", &words, &checkout.path())
    };
    let printed = part("1").out;
    assert!(printed.contains("-one\n1+two"), "{printed}");
    assert!(
        printed.contains("as you left it") && !printed.contains(r#""decision""#),
        "{printed}"
    );
    let none = part("2");
    assert_ne!(none.code, Some(0));
    assert!(none.err.contains("there is no part 2"), "{}", none.err);
    let own = format!("Type it in a clone of {REPO}, of which there is no copy here.\n");
    assert_eq!(told.matches(&own).count(), 2, "{told}");
    let form = |told: &str| {
        let mut lines = told.lines();
        let form = lines.find_map(|line| line.strip_prefix("Your review's form: "));
        form.map(PathBuf::from)
            .ok_or_else(|| format!("no form: {told}"))
    };
    let path = form(&told)?;
    let blank = fs::read_to_string(&path)?;
    assert_eq!(form(&again)?, path);
    assert!(again.contains(&blank), "{again}");
    assert!(blank.contains(&head), "{blank}");
    assert!(blank.contains(r#""read": "whole""#), "{blank}");
    let elsewhere = case.tools.path().display().to_string();
    assert!(!blank.contains(&elsewhere), "{blank}");
    let read_in = checkout.path().canonicalize()?.display().to_string();
    assert!(blank.contains(&read_in), "{blank}");
    let filled = blank.replace(r#""decision": """#, r#""decision": "approve""#);
    assert_ne!(filled, blank);
    fs::write(&path, &filled)?;
    assert_eq!(form(&case.takes(&checkout.path()))?, path);
    assert_eq!(fs::read_to_string(&path)?, filled);

    let found =
        filled.replace(r#""findings": []"#, r#""findings": [{"where": "a.txt:1"}]"#);
    assert_ne!(found, filled);
    fs::write(&path, found)?;
    let look = "look again at finding 1, whose file changed: a.txt:1\n";
    assert!(!case.takes(&checkout.path()).contains(look));
    case.gh(&checkout.commit("a.txt", "three\n"), &base);
    let told = case.takes(&checkout.path());
    assert!(told.contains(look) && told.contains("+three"), "{told}");
    let filled = fs::read_to_string(&path)?;

    fs::write(case.tools.path().join("gh"), "#!/bin/sh\nexit 1\n")?;
    let told = case.takes(&checkout.path());
    assert!(
        told.contains("The change and its form are not here: "),
        "{told}"
    );
    assert_eq!(fs::read_to_string(&path)?, filled);
    Ok(())
}

/// Breaks: leave out the merge and the checks at the commit under review, or tell those of another commit; show what others say of
/// it, which its reader has after the code; say that the checks of a push did not read, as the daemon's copy is a bare
/// repository; name no command that a reader without a clone can type, or not at the start, or not at a file that is left out; leave
/// a commit that was pushed since the copy was fetched out of it; or send the reader of a repository without an index to git.
#[test]
fn a_review_tells_its_checks_and_where_its_code_lies() -> Result<(), Box<dyn Error>> {
    let taken = |told: &dyn Fn(&str) -> String,
                 unread: Option<&str>|
     -> Result<(String, String), Box<dyn Error>> {
        let bare = |from: &Path, to: &Path| -> Result<(), Box<dyn Error>> {
            fs::create_dir_all(to.parent().ok_or("a folder")?)?;
            let [from, to] = [from, to].map(|path| path.display().to_string());
            git(Path::new("/"), &["clone", "-q", "--bare", &from, &to]);
            Ok(())
        };
        let is_indexed = unread == Some("");
        let case = Case::alone();
        case.hires_developers()?;
        let checkout = Checkout::on(BRANCH);
        checkout.commit("long.txt", &"line\n".repeat(5000));
        let base = checkout.commit("a.txt", "one\n");
        let id = StoreId::of(case.folder.root())?;
        let state = Home::at(case.home.path()).state_dir(&id);
        let origin = case.home.path().join("origin");
        let served = origin.join(format!("{REPO}.git"));
        bare(&checkout.path(), &served)?;
        let copies = copies_of(&origin, state.join("copies/callers"));
        copies
            .of(&REPO.parse()?)
            .fetch(&[BRANCH.to_owned()].into(), &[].into())?;
        if let Some(unread) = unread {
            let index = format!(r#"{{"commit":"{base}","items":[]{unread}}}"#);
            Shelf::of(&state, &REPO.parse()?)
                .keep(&Index::read(index.as_bytes())?, None)?;
        }
        let head = checkout.commit("a.txt", "two long.txt\n");
        fs::remove_dir_all(&served)?;
        bare(&checkout.path(), &served)?;
        case.gh(&head, &base);
        case.linked(NEW);
        let kept = Remembered {
            next: None,
            text: format!("{NEW}: open\ntitle: It is safe\n"),
            at: "2026-12-17T10:00:00+00:00".parse()?,
            head: Some(Head {
                sha: told(&head).parse()?,
                branch: BRANCH.to_owned(),
            }),
            facts: Some("mergeable: yes (CLEAN)\nchecks: 9 passed\n".to_owned()),
        };

        let call = case.call("peer", &[], case.tools.path());
        let env = call.get_envs();
        let env =
            env.filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
        let reader = Reader {
            store: Arc::clone(case.folder.shared()),
            build: Build::compiled(),
            env: Env(env.collect()),
            copies,
        };
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        stand_in.serve(move |asked: Request<IgnoredAny>| {
            match asked.route == StateRoute::NAME {
                true => Answer::of(&Some(&kept)),
                false => Answer::refused("nobody knows"),
            }
        });
        let action = Action::review("developer", pull(NEW).into());
        let heard = Heard::peer(&case);
        let session = heard.session();
        let folder = case.tools.path().to_str().ok_or("a path")?.to_owned();
        let came = Came {
            session: &session,
            conversation: heard.conversation,
            folder: &folder,
            action: &action,
        };
        let taken = Taken {
            change: pull(NEW).into(),
            said: TAKEN.to_owned(),
            reads: Scope::Whole,
            action: Some(action.clone()),
            moves: false,
        };
        let Opened { calls, marks, .. } = reader.takes(came, taken, (&[], None))?.0;
        assert_eq!(marks.head.is_some(), is_indexed);
        let printed: String = calls.iter().map(|call| call.printed.as_str()).collect();
        let left_out =
            format!("- long.txt, 25000 bytes: `co code --at {REPO}@{head} long.txt`\n");
        assert!(printed.contains(&left_out), "{left_out}: {printed}");
        let line = format!(
            "Code is searched and read with `co code --at {REPO}@{head} <name, file:lines or text>…`, in any folder, several at \
             once. Do not use `git grep`, `git show` or `sed` for it.\nIt lists a folder by its path with a `/` behind it, reads \
             files that are no code too, and `--history <what>` tells which commits changed a name, a file or a text.\n"
        );
        Ok((printed, line))
    };

    let (told, line) = taken(&str::to_owned, Some(""))?;
    let facts = "mergeable: yes (CLEAN)\nchecks: 9 passed\nas GitHub told it at 2026-12-17T10:00:00+00:00\n";
    assert!(told.contains(facts), "{told}");
    assert!(!told.contains("It is safe"), "{told}");
    let places: Vec<usize> = told.match_indices(&line).map(|(at, _)| at).collect();
    let [first, last] = places[..] else {
        return Err(format!("{line}: {told}").into());
    };
    let of = |text: &str| told.find(text).ok_or_else(|| format!("{text}: {told}"));
    assert!(
        first < of(TAKEN)? && last > of("Your review's form: ")?,
        "{told}"
    );
    assert!(!told.contains("did not read"), "{told}");
    // An index of code that was not read names nobody.
    let unread = r#","unread":{"src":"it does not compile"}"#;
    for unread in [None, Some(unread)] {
        let (older, line) = taken(&|_| "c".repeat(40), unread)?;
        assert_eq!(older.matches(&line).count(), 2, "{line}: {older}");
        assert!(!older.contains("git show '"), "{older}");
        assert!(!older.contains("checks: 9 passed"), "{older}");
    }
    Ok(())
}

/// Break: ask the copy for the history of a head that it lacks, and a member who takes a review soon after its push is sent to a
/// clone, though `co code` would fetch the commit.
#[test]
fn a_head_that_the_copy_lacks_is_read_by_the_index_before_it()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let origin = case.home.path().join("origin");
    let served = origin.join(format!("{REPO}.git"));
    fs::create_dir_all(served.parent().ok_or("a folder")?)?;
    let [from, to] = [checkout.path(), served].map(|path| path.display().to_string());
    git(Path::new("/"), &["clone", "-q", "--bare", &from, &to]);
    let id = StoreId::of(case.folder.root())?;
    let state = Home::at(case.home.path()).state_dir(&id);
    copies_of(&origin, state.join("copies/callers"))
        .of(&REPO.parse()?)
        .fetch(&[BRANCH.to_owned()].into(), &[].into())?;
    let index = format!(r#"{{"commit":"{base}","items":[]}}"#);
    Shelf::of(&state, &REPO.parse()?).keep(&Index::read(index.as_bytes())?, None)?;
    let head = checkout.commit("a.txt", "two\n");
    case.gh(&head, &base);
    case.linked(NEW);
    let github = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &github]);
    let told = case.takes(&checkout.path());
    let command = format!("Code is searched and read with `co code --at {REPO}@{head} ");
    assert_eq!(told.matches(&command).count(), 2, "{told}");
    Ok(())
}

/// Breaks: print a changed function whole where that is longer than a review; keep silent that it is not whole, or of what prints
/// it; or print one that fits by its changed lines alone.
#[test]
fn a_function_too_long_for_one_review_stands_by_its_changed_lines()
-> Result<(), Box<dyn Error>> {
    const FAR: &str = "    let first = 1;\n";
    for (lines, is_cut) in [(20, false), (20_000, true)] {
        let case = Case::new();
        case.hires_developers()?;
        let checkout = Checkout::on(BRANCH);
        let body = "    step(\"a step that stays as it is\");\n".repeat(lines);
        let code =
            |last: &str| format!("fn long() {{\n{FAR}{body}    end({last});\n}}\n");
        let base = checkout.commit("a.rs", &code("1"));
        let head = checkout.commit("a.rs", &code("2"));
        case.gh(&head, &base);
        case.linked(NEW);
        let told = case.takes(&checkout.path());
        assert!(
            told.contains(&format!("-    end(1);\n{}+    end(2);", lines + 3)),
            "{lines} lines"
        );
        assert_eq!(told.contains(FAR), !is_cut, "{lines} lines");
        assert_eq!(
            told.contains("stand here by their changed lines alone"),
            is_cut,
            "{lines} lines"
        );
        assert_eq!(
            told.contains(&format!("… in part: `co code --at {REPO}@{head} a.rs:")),
            is_cut,
            "{lines} lines"
        );
        assert!(
            told.contains(" tokens, all of them here.\n"),
            "{lines} lines"
        );
        assert!(told.contains(r#""read": "whole""#), "{lines} lines");
    }
    Ok(())
}

/// A chat of a reviewer, as its commands and the hook after each of them see it.
#[derive(Clone, Copy)]
struct Heard<'c> {
    case: &'c Case,
    /// Its member.
    key: &'static str,
    /// The name of its conversation, which stays when another one is laid there.
    conversation: &'static str,
}

impl<'c> Heard<'c> {
    /// That of the peer.
    fn peer(case: &'c Case) -> Heard<'c> {
        Heard {
            case,
            key: "peer",
            conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000a",
        }
    }

    /// The session of its member.
    fn session(&self) -> String {
        format!("local_{}", self.key)
    }

    /// Where its conversation lies.
    fn transcript(&self) -> PathBuf {
        let projects = Home::at(self.case.home.path()).claude_projects();
        projects
            .join(format!("-{}", self.key))
            .join(format!("{}.jsonl", self.conversation))
    }

    /// `co <args>` run in its conversation from `folder`.
    fn co(&self, args: &[&str], folder: &Path) -> Ran {
        let mut call = self.case.call(self.key, args, folder);
        Ran::of(call.env("CLAUDE_CODE_SESSION_ID", self.conversation))
    }

    /// What `co pr take` prints to it in `folder`.
    fn takes(&self, folder: &Path) -> String {
        let ran = self.co(&["pr", "take", NEW], folder);
        assert_eq!(ran.code, Some(0), "{}{}", ran.out, ran.err);
        ran.out
    }

    /// The conversation got `output` as the answer of `co pr take`.
    fn hears(&self, output: &str) -> Result<(), Box<dyn Error>> {
        let input = format!(
            r#"{{"session_id":"{}","transcript_path":"{}","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"toolu_1","tool_input":{{"command":"co pr take 31"}},"tool_response":{{"stdout":{}}}}}"#,
            self.conversation,
            self.transcript().display(),
            serde_json::to_string(output.trim_end())?,
        );
        let mut hook = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "post"])
            .env("HOME", self.case.home.path())
            .env("CO_STORE", self.case.folder.root())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = hook.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        assert!(hook.wait()?.success());
        Ok(())
    }

    /// It begins empty at `at`, as the staff log has it.
    fn begins(&self, at: &str) -> Result<(), Box<dyn Error>> {
        self.goes_on("{}")?;
        let began = Change::Began(Began {
            at: at.parse()?,
            session: self.session(),
            conversation: self.conversation.to_owned(),
            empty: true,
        });
        let line = began.line()?;
        let store = self.case.folder.store();
        store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// Its transcript goes on with `line`.
    fn goes_on(&self, line: &str) -> Result<(), Box<dyn Error>> {
        let path = self.transcript();
        fs::create_dir_all(path.parent().ok_or("no project")?)?;
        let mut transcript = OpenOptions::new().append(true).create(true).open(path)?;
        Ok(writeln!(transcript, "{line}")?)
    }
}

/// What Claude Code writes into a transcript that it compacts.
const COMPACTED: &str = r#"{"type":"system","subtype":"compact_boundary"}"#;

/// Breaks: take what was printed for read, where it went through a pipe or into a file; tell the whole to who has the look
/// before; leave a subagent without a way to the whole, or take what it read for read by its session; count that look as a read of a step alone; or tell only what is new to a conversation that was compacted since,
/// print again what the owner said, or hold it back after a compaction;
/// or fail where git lost the commit, and not say why the whole stands there.
#[test]
fn a_later_take_prints_what_is_new_to_its_conversation() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let mut text = String::new();
    let mut push = |line: &str| {
        text += line;
        let head = checkout.commit("a.txt", &text);
        case.gh(&head, &base);
        head
    };
    push("first\n");
    case.linked(NEW);
    let level = Level::Task {
        task: case.task.parse()?,
        rows: Vec::new(),
    };
    let order = Reach::of(level, Ends::Task)?;
    case.folder.root().decided_for(vec![("P-0001", order)])?;
    let order = "  > Doors open.\n";
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    // Without a transcript nothing tells of a compaction, so nothing counts as read.
    heard.hears(&heard.takes(&checkout.path()))?;
    push("0\n");
    let told = heard.takes(&checkout.path());
    assert!(told.contains("a part of it never stood whole"), "{told}");
    // A text that quotes such a line is none.
    let quoted = serde_json::to_string(COMPACTED)?;
    heard.goes_on(&format!(r#"{{"type":"user","text":{quoted}}}"#))?;

    let words = ["pr", "take", NEW, "--part", "1"];
    let told = heard.co(&words, &checkout.path()).out;
    let half: String = told.chars().take(told.chars().count() / 2).collect();
    heard.hears(&half)?;
    let head = push("second\n");
    let told = heard.takes(&checkout.path());
    assert!(told.contains("a part of it never stood whole"), "{told}");
    assert!(told.contains("1+first\n2+0\n3+second\n"), "{told}");

    heard.hears(&told)?;
    heard.goes_on(&format!(r#"{{"type":"user","text":{quoted}}}"#))?;
    let third = push("third\n");
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {head}: ")),
        "{told}"
    );
    assert!(told.contains("     4 +third\n"), "{told}");
    assert!(!told.contains("second\n"), "{told}");
    assert!(
        told.contains("in this conversation already: P-0001\n"),
        "{told}"
    );
    assert!(!told.contains(order), "{told}");
    assert!(told.contains(r#""read": "whole""#), "{told}");

    // A subagent has the conversation of its session and none of its reading.
    let whole = format!("co pr take {NEW} --whole");
    assert!(told.contains(&format!("`{whole}` prints all")), "{told}");
    let again = heard.takes(&checkout.path());
    assert!(again.contains(&format!("`{whole}` all of")), "{again}");
    let words = ["pr", "take", NEW, "--whole"];
    let told = heard.co(&words, &checkout.path()).out;
    assert!(!told.contains("your look at"), "{told}");
    assert!(told.contains("1+first\n2+0\n3+second\n4+third\n"), "{told}");

    // It was not read, so the look before it still counts.
    push("fourth\n");
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {head}: ")),
        "{told}"
    );
    assert!(told.contains("     4 +third\n     5 +fourth\n"), "{told}");
    assert!(!told.contains(&third), "{told}");

    heard.hears(&told)?;
    heard.goes_on(COMPACTED)?;
    let fifth = push("fifth\n");
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains("this conversation was compacted since"),
        "{told}"
    );
    assert!(told.contains(order), "{told}");
    assert!(told.contains("+first\n"), "{told}");

    // As after a push that rewrites the branch, once git has thrown the old commit away.
    heard.hears(&told)?;
    let looks = Home::at(case.home.path()).cache("co/looks");
    let mut looks = fs::read_dir(looks.join(heard.conversation))?;
    let kept = looks.next().ok_or("no look")??.path();
    let of_fifth = fs::read_to_string(&kept)?;
    fs::write(&kept, of_fifth.replace(&fifth, &"b".repeat(40)))?;
    push("sixth\n");
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains("git does not tell what changed since then"),
        "{told}"
    );
    assert!(told.contains("+first\n"), "{told}");
    Ok(())
}

/// The daemon takes a review for the chat that came to it. Breaks: print another text than the member's own take; leave a part
/// out; count what was not laid as printed to the chat, or what was as new to it; take the daemon for the reader; or say that a review stands there whose change could not be read.
#[test]
fn a_review_is_opened_as_its_reader_would_take_it() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let long: String = (0..9_000)
        .map(|line| format!("line {line} of it\n"))
        .collect();
    let had = checkout.commit("a.txt", &long);
    case.gh(&had, &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    heard.goes_on("{}")?;
    let reader = case.reader(&checkout);
    let action = Action::review("developer", pull(NEW).into());
    let folder = checkout.path();
    let session = heard.session();
    let came = |folder| Came {
        session: &session,
        conversation: heard.conversation,
        folder,
        action: &action,
    };
    let taken = Taken {
        change: pull(NEW).into(),
        said: TAKEN.to_owned(),
        reads: Scope::Whole,
        action: Some(action.clone()),
        moves: false,
    };
    let folder = folder.to_str().ok_or("a path")?;
    let opened = reader.takes(came(folder), taken.clone(), (&[], None))?.0;
    let calls = opened.calls;
    let [first, .., last] = &calls[..] else {
        return Err(format!("{} calls", calls.len()).into());
    };
    assert_eq!(first.command, format!("co pr take {NEW}"));
    assert_eq!(
        last.command,
        format!("{} --part {}", first.command, calls.len())
    );
    assert!(first.printed.contains(TAKEN), "{}", first.printed);
    assert!(
        last.printed.contains("Your review's form: "),
        "{}",
        last.printed
    );
    let all: String = calls.iter().map(|call| call.printed.as_str()).collect();
    assert!(all.contains("+line 0 of it\n") && all.contains("+line 8999 of it\n"));

    // A team lead gets the change alone, but for a level that they ask for.
    let leads = Action::review("team-lead", pull(NEW).into());
    let led = Taken {
        action: Some(leads.clone()),
        ..taken.clone()
    };
    let came_to_lead = Came {
        action: &leads,
        ..came(folder)
    };
    let led = reader.takes(came_to_lead, led, (&[], None))?.0.calls;
    let led: String = led.iter().map(|call| call.printed.as_str()).collect();
    let alone = "The change stands here without the code around it: `co code --at ";
    assert!(led.contains(alone) && led.contains("+line 8999 of it\n"));
    assert!(led.contains("Your review's form: ") && !led.contains("not known here"));
    assert!(!all.contains(alone) && all.contains("not known here"));

    // Nothing was laid: the reader's own take and another one of the daemon print all of it.
    let own = heard.takes(&checkout.path());
    assert!(own.contains("+line 0 of it\n"), "{own}");
    let Opened {
        calls: more, marks, ..
    } = reader.takes(came(folder), taken.clone(), (&[], None))?.0;
    let again: String = more.iter().map(|call| call.printed.as_str()).collect();
    assert!(again.contains("+line 0 of it\n") && again.contains("+line 8999 of it\n"));

    // Once the chat holds it, a take tells only what is new.
    heard.goes_on("{}")?;
    let laid = LaidCalls {
        marks,
        length: fs::metadata(heard.transcript())?.len(),
        commands: Vec::new(),
        left: Vec::new(),
        crowded: None,
    };
    reader.lands(came(folder), &laid)?;
    let own = heard.takes(&checkout.path());
    assert!(own.contains("was printed to you before"), "{own}");
    let level = ["pr", "take", NEW, "--callers", "0"];
    let own = heard.co(&level, &checkout.path()).out;
    assert!(own.contains("+line 0 of it\n"), "{own}");
    case.gh(
        &checkout.commit("a.txt", &format!("{long}the last\n")),
        &base,
    );
    let own = heard.takes(&checkout.path());
    assert!(
        own.contains(&format!("Since your look at {had}: ")),
        "{own}"
    );
    assert!(
        own.contains("+the last\n") && !own.contains("line 0 of it"),
        "{own}"
    );

    fs::write(case.tools.path().join("gh"), "#!/bin/sh\nexit 1\n")?;
    assert_eq!(reader.takes(came(folder), taken, (&[], None))?.0.calls, []);
    Ok(())
}

/// A chat is compacted in the middle of its review: while Claude Code does that, nothing in the transcript says so yet. Breaks: say of
/// a change that the summary takes away that it was printed before, or tell only what is new since it; or lay the whole again
/// beside a look that the chat keeps.
#[test]
fn a_review_is_laid_again_by_what_its_chat_keeps() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    case.gh(&checkout.commit("a.txt", "one\ntwo\n"), &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    heard.goes_on("{}")?;
    let reader = case.reader(&checkout);
    let action = Action::review("developer", pull(NEW).into());
    let (session, path) = (heard.session(), checkout.path());
    let came = Came {
        session: &session,
        conversation: heard.conversation,
        folder: path.to_str().ok_or("a path")?,
        action: &action,
    };
    let lays = |stays: Option<&BTreeSet<String>>| -> Result<_, Box<dyn Error>> {
        let taken = Taken {
            change: pull(NEW).into(),
            said: TAKEN.to_owned(),
            reads: Scope::Whole,
            action: Some(action.clone()),
            moves: false,
        };
        let (opened, rests) = reader.takes(came, taken, (&[], stays))?;
        let calls = opened.calls.iter();
        let text: String = calls.map(|call| call.printed.as_str()).collect();
        Ok((text, rests, opened.marks))
    };
    let lands = |marks| -> Result<(), Box<dyn Error>> {
        heard.goes_on("{}")?;
        let laid = LaidCalls {
            marks,
            length: fs::metadata(heard.transcript())?.len(),
            commands: Vec::new(),
            left: Vec::new(),
            crowded: None,
        };
        Ok(reader.lands(came, &laid)?)
    };
    let (_, _, marks) = lays(None)?;
    let start: BTreeSet<String> = marks.parts.iter().cloned().collect();
    lands(marks)?;
    let nothing = BTreeSet::new();
    for push in [None, Some("one\ntwo\nthree\n")] {
        if let Some(text) = push {
            case.gh(&checkout.commit("a.txt", text), &base);
            // It had this commit too, which the summary takes away.
            let (_, rests, marks) = lays(None)?;
            assert!(rests);
            lands(marks)?;
        }
        let (kept, rests, _) = lays(Some(&start))?;
        assert!(rests, "{kept}");
        assert!(!kept.contains("+two"), "{kept}");
        assert_eq!(kept.contains("+three"), push.is_some(), "{kept}");
        let (whole, rests, _) = lays(Some(&nothing))?;
        assert!(!rests, "{whole}");
        assert!(whole.contains("+two"), "{whole}");
        assert_eq!(whole.contains("three"), push.is_some(), "{whole}");
        assert!(!whole.contains("printed to you before"), "{whole}");
        assert!(whole.contains("Your review's form: "), "{whole}");
    }
    // The chat was compacted, and what was laid for it never got there: its own take tells the whole.
    let mut transcript = fs::read_to_string(heard.transcript())?;
    transcript.push_str("{\"type\":\"system\",\"subtype\":\"compact_boundary\"}\n");
    fs::write(heard.transcript(), transcript)?;
    let (whole, rests, _) = lays(None)?;
    assert!(!rests, "{whole}");
    assert!(whole.contains("+two"), "{whole}");
    Ok(())
}

/// Breaks: lay a coworker's words into the first look, where they would lead its reader; leave them out of the next one, or stand them behind
/// the change; count them as read though the chat never got them; or tell them once more.
#[test]
fn a_coworkers_new_words_stand_before_the_change_once_it_is_read_again()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    case.gh(&checkout.commit("a.txt", "two\n"), &base);
    case.tells_words(&["Shall we reuse the lock?"])?;
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    heard.goes_on("{}")?;
    let outside = PrOutside {
        url: pull(NEW),
        author: "ada".to_owned(),
    };
    let theirs = PrCoworkers { url: pull(NEW) };
    let watcher = session("co-watch");
    let folder = &case.folder;
    folder.append(&case.task, &watcher, outside.into(), None)?;
    folder.append(&case.task, &watcher, theirs.into(), None)?;

    let reader = case.reader(&checkout);
    let action = Action::review("developer", pull(NEW).into());
    let (member, path) = (heard.session(), checkout.path());
    let came = Came {
        session: &member,
        conversation: heard.conversation,
        folder: path.to_str().ok_or("a path")?,
        action: &action,
    };
    let taken = || Taken {
        change: pull(NEW).into(),
        said: TAKEN.to_owned(),
        reads: Scope::Whole,
        action: Some(action.clone()),
        moves: false,
    };
    let laid = |opened: &Opened| -> String {
        opened
            .calls
            .iter()
            .map(|call| call.printed.as_str())
            .collect()
    };
    let lands = |opened: Opened| -> Result<(), Box<dyn Error>> {
        heard.goes_on("{}")?;
        let calls = LaidCalls {
            marks: opened.marks,
            length: fs::metadata(heard.transcript())?.len(),
            commands: Vec::new(),
            left: Vec::new(),
            crowded: None,
        };
        Ok(reader.lands(came, &calls)?)
    };
    let first = reader.takes(came, taken(), (&[], None))?.0;
    let text = laid(&first);
    assert!(text.contains("1+two"), "{text}{:?}", case.gh_calls());
    assert!(!text.contains("Shall we reuse the lock?"), "{text}");
    assert!(text.contains("Each says `goes_out`"), "{text}");
    lands(first)?;
    let changes = Verdict {
        subject: Subject::from(&pull(NEW)).into(),
        ..verdict_of("developer", Decision::Changes)
    };
    folder.append(&case.task, &session(&member), changes.into(), None)?;

    case.gh(&checkout.commit("a.txt", "two\nthree\n"), &base);
    case.tells_words(&["Shall we reuse the lock?", "It is mended now."])?;
    let again = reader.takes(came, taken(), (&[], None))?.0;
    let text = laid(&again);
    let new = text.find("## What is new on the request");
    let [asked, mended, change] =
        ["Shall we reuse the lock?", "It is mended now.", "+three"]
            .map(|words| text.find(words));
    assert!(new.is_some() && new < asked, "{text}");
    assert!(asked < mended && mended < change, "{text}");

    let unlaid = laid(&reader.takes(came, taken(), (&[], None))?.0);
    assert!(unlaid.contains("It is mended now."), "{unlaid}");
    lands(again)?;
    // The chat is compacted, whose transcript shows all that was laid: what it keeps of them is not laid again, and all else is.
    let line = format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_1","content":{}}}]}}}}"#,
        serde_json::to_string(&text)?
    );
    let mut transcript = fs::read_to_string(heard.transcript())?;
    transcript.push_str(&line);
    transcript.push('\n');
    fs::write(heard.transcript(), &transcript)?;
    let kept: BTreeSet<String> = Note::headings(&text).map(mark).collect();
    for (stays, stands) in [(BTreeSet::new(), false), (kept, true)] {
        let (relaid, _) = reader.takes(came, taken(), (&[], Some(&stays)))?;
        let relaid = laid(&relaid);
        for words in ["Shall we reuse the lock?", "It is mended now."] {
            assert_eq!(relaid.contains(words), !stands, "{relaid}");
        }
    }
    let own = heard.takes(&checkout.path());
    assert!(!own.contains("It is mended now."), "{own}");
    assert!(!own.contains("## What is new on the request"), "{own}");
    Ok(())
}

/// Breaks: tell a new conversation that its member read the change before; print the summary to one that has the look still;
/// leave it out for one that has nothing else;
/// or say that a commit was printed to one which the other alone has.
#[test]
fn a_new_conversation_gets_the_summary_and_the_whole_change() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    case.gh(&checkout.commit("a.txt", "two\n"), &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    heard.goes_on("{}")?;
    heard.hears(&heard.takes(&checkout.path()))?;
    let review = format!("{NEW}#developer");
    let writes = ["summary", &review, "--body-file", "-"];
    let mut call = case.call("peer", &writes, &checkout.path());
    call.env("CLAUDE_CODE_SESSION_ID", heard.conversation);
    let mut writing = call
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut text = writing.stdin.take().ok_or("no standard input")?;
    text.write_all(b"The lock is read.\n")?;
    drop(text);
    let wrote = writing.wait_with_output()?;
    let err = String::from_utf8_lossy(&wrote.stderr);
    assert!(wrote.status.success(), "{err}");

    let same = heard.takes(&checkout.path());
    assert!(same.contains("was printed to you before"), "{same}");
    assert!(!same.contains("The lock is read."), "{same}");
    let new = Heard {
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000b",
        ..Heard::peer(&case)
    };
    let anew = new.takes(&checkout.path());
    assert!(anew.contains("How far it was, developer/review/"), "{anew}");
    assert!(anew.contains(":\nThe lock is read.\n"), "{anew}");
    assert!(anew.contains("-one\n1+two"), "{anew}");
    assert!(!anew.contains("you read it at"), "{anew}");

    // Both are of one member, whose form the new one brought to this commit.
    let head = checkout.commit("a.txt", "two\nthree\n");
    case.gh(&head, &base);
    new.takes(&checkout.path());
    let same = heard.takes(&checkout.path());
    assert!(same.contains("Since your look at "), "{same}");
    assert!(same.contains("+three\n"), "{same}");
    Ok(())
}

/// Breaks: look for a compaction behind the last part alone, and the parts before it count as read.
#[test]
fn a_compaction_between_two_parts_ends_the_look() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let long: String = (0..4000).map(|line| format!("line {line}\n")).collect();
    case.gh(&checkout.commit("a.txt", &long), &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let heard = Heard::peer(&case);
    heard.goes_on("{}")?;
    let reads = |between: &str| -> Result<(), Box<dyn Error>> {
        heard.hears(&heard.takes(&checkout.path()))?;
        heard.goes_on(between)?;
        for number in 2_usize.. {
            let part = number.to_string();
            let words = ["pr", "take", NEW, "--part", &part];
            let part = heard.co(&words, &checkout.path());
            if part.code != Some(0) {
                assert!(number > 2, "{}", part.err);
                break;
            }
            heard.hears(&part.out)?;
        }
        Ok(())
    };
    // Where the old results of tools alone are cleared, the review goes too.
    reads(&COMPACTED.replace("compact_", "microcompact_"))?;
    let head = checkout.commit("a.txt", &(long.clone() + "more\n"));
    case.gh(&head, &base);
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains("this conversation was compacted since"),
        "{told}"
    );

    // The same without one: nothing of the long text comes again.
    checkout.commit("a.txt", &(long.clone() + "more\nand more\n"));
    let head = checkout.commit("a.txt", &(long.clone() + "more\nand more\nstill\n"));
    case.gh(&head, &base);
    reads("{}")?;
    let last = checkout.commit("a.txt", &(long + "more\nand more\nstill\nlast\n"));
    case.gh(&last, &base);
    let told = heard.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {head}: ")),
        "{told}"
    );
    assert!(
        told.contains("  4004 +last\n") && !told.contains("line 7\n"),
        "{told}"
    );
    Ok(())
}

/// The chats as the exchange sees them: `next` is the one that goes on with another action.
struct Chats {
    next: Next,
    /// The conversation of each, by its session.
    conversations: BTreeMap<String, String>,
    up: AtomicBool,
}

impl exchange::Chats for Chats {
    fn next(
        &self,
        _: &BTreeMap<String, Action>,
        _: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        Ok(vec![self.next.clone()])
    }

    fn keeps(&self, _: &str) -> Result<Option<Kept>, Refusal> {
        Ok(None)
    }

    fn awaits(&self, _: &str) -> Result<(), Refusal> {
        Ok(())
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        Ok(self.conversations.get(session).cloned())
    }

    fn folder(&self, _: &str) -> Result<Option<String>, Refusal> {
        Ok(Some("/work".to_owned()))
    }

    fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        Ok(self.conversations.values().any(|one| one == conversation))
    }

    fn free(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn read_since(&self, _: &str, _: At) -> Result<Vec<MessageId>, Refusal> {
        Ok(Vec::new())
    }

    fn messages(&self, _: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        Ok(Vec::new())
    }

    fn runs(&self, _: &str) -> Result<bool, Refusal> {
        Ok(self.up.load(Ordering::Relaxed))
    }

    fn end(&self, _: &str) -> Result<(), Refusal> {
        self.up.store(false, Ordering::Relaxed);
        Ok(())
    }
}

/// What the daemon runs to exchange the conversations of chats.
struct Daemon {
    build: TempDir,
    told: exchange::Told,
}

impl Daemon {
    fn open() -> Result<Daemon, Box<dyn Error>> {
        let build = TempDir::new()?;
        let set = "for = [\"developer\"]\nbegins = \"begins.jsonl\"\n";
        fs::write(build.path().join("exchange.toml"), set)?;
        let begins = r#"{"type":"user","sessionId":"{conversation}","cwd":"{cwd}"}"#;
        fs::write(build.path().join("begins.jsonl"), format!("{begins}\n"))?;
        Ok(Daemon {
            build,
            told: exchange::Told::default(),
        })
    }

    /// The first of `chats` goes on with `action` at `at`: its conversation goes for the one that knows that, or for a new one.
    fn exchanges(
        &mut self,
        chats: [&Heard<'_>; 2],
        action: &Action,
        at: &str,
    ) -> Result<(), Box<dyn Error>> {
        let [chat, _] = chats;
        let home = Home::at(chat.case.home.path());
        let conversations =
            chats.map(|chat| (chat.session(), chat.conversation.to_owned()));
        let mut duty = Exchange {
            store: Arc::clone(chat.case.folder.shared()),
            id: StoreId::of(home.path())?,
            home,
            build: Build::at(self.build.path()),
            chats: Chats {
                next: Next {
                    session: chat.session(),
                    action: action.clone(),
                    room: Room::Any,
                    read: Vec::new(),
                },
                conversations: conversations.into(),
                up: AtomicBool::new(true),
            },
            opens: Box::new(Unopened),
            noted: NOTED.to_vec(),
            rung: Bell::hung().1,
            waits: false,
            looks_at: None,
        };
        let tells = duty.pass(&mut self.told, at.parse()?)?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, chat.session(), "{}", tell.text);
        Ok(())
    }
}

/// A review is read in one chat and goes on in that of another reviewer, while the first chat goes on with a row. Breaks: tell a
/// new conversation that the change was printed to it, since the one before it had its name; tell the whole again to the one
/// that knows it, since another member's chat runs it now; or look for its compaction in the chat that it left.
#[test]
fn what_a_conversation_read_goes_with_it_into_another_chat() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    case.hires(&["developer", "peer", "second"])?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let mut text = String::new();
    let mut push = |line: &str| {
        text += line;
        let head = checkout.commit("a.txt", &text);
        case.gh(&head, &base);
        head
    };
    let first = push("first\n");
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let peer = Heard::peer(&case);
    let second = Heard {
        key: "second",
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000b",
        ..peer
    };
    for chat in [&peer, &second] {
        chat.begins("2026-12-17T10:00:00+00:00")?;
    }
    let review = Action::review("developer", pull(NEW).into());
    let row = Action::work("developer", format!("{}/Bell", case.task).parse()?);
    let mut daemon = Daemon::open()?;

    peer.hears(&peer.takes(&checkout.path()))?;
    daemon.exchanges([&peer, &second], &row, "2126-12-17T12:00:00Z")?;
    let anew = peer.takes(&checkout.path());
    assert!(anew.contains("-one\n1+first\n"), "{anew}");
    assert!(!anew.contains("printed to you before"), "{anew}");

    let next = push("second\n");
    daemon.exchanges([&second, &peer], &review, "2126-12-17T12:10:00Z")?;
    let told = second.takes(&checkout.path());
    let since = format!("Since your look at {first}: ");
    assert!(told.contains(&since), "{told}");
    assert!(told.contains("     2 +second\n"), "{told}");
    assert!(!told.contains("first\n"), "{told}");
    let anew = peer.takes(&checkout.path());
    assert!(anew.contains("1+first\n2+second\n"), "{anew}");

    second.hears(&told)?;
    push("third\n");
    let told = second.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {next}: ")),
        "{told}"
    );
    second.hears(&told)?;
    second.goes_on(COMPACTED)?;
    push("fourth\n");
    let told = second.takes(&checkout.path());
    assert!(
        told.contains("this conversation was compacted since"),
        "{told}"
    );
    assert!(told.contains("+first\n"), "{told}");
    Ok(())
}

/// The author of a part reviews the request in a conversation that was begun for that alone, and a peer goes on in it. Break:
/// name the look by what its reader is to the request, and the peer gets the whole change again.
#[test]
fn an_authors_look_goes_with_its_review_to_a_peer() -> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let first = checkout.commit("a.txt", "first\n");
    case.gh(&first, &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let peer = Heard::peer(&case);
    let author = Heard {
        key: "developer",
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000c",
        ..peer
    };
    for chat in [&peer, &author] {
        chat.begins("2026-12-17T10:00:00+00:00")?;
    }
    let review = Action::review("developer", pull(NEW).into());
    let row = Action::work("developer", format!("{}/Bell", case.task).parse()?);
    let mut daemon = Daemon::open()?;

    daemon.exchanges([&author, &peer], &review, "2126-12-17T12:00:00Z")?;
    author.hears(&author.takes(&checkout.path()))?;
    daemon.exchanges([&author, &peer], &row, "2126-12-17T12:10:00Z")?;
    case.gh(&checkout.commit("a.txt", "first\nsecond\n"), &base);
    daemon.exchanges([&peer, &author], &review, "2126-12-17T12:20:00Z")?;
    let told = peer.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {first}: ")),
        "{told}"
    );
    Ok(())
}

/// A chat left the conversation of its review for an empty one, and goes back to it. Break: look for what the hooks know of it
/// beside its transcript alone, and the whole change is printed again.
#[test]
fn a_look_comes_back_with_a_conversation_that_its_chat_left() -> Result<(), Box<dyn Error>>
{
    let case = Case::new();
    case.hires_developers()?;
    let checkout = Checkout::on(BRANCH);
    let base = checkout.commit("a.txt", "one\n");
    let first = checkout.commit("a.txt", "first\n");
    case.gh(&first, &base);
    case.linked(NEW);
    let origin = format!("https://github.com/{REPO}.git");
    git(&checkout.path(), &["remote", "add", "origin", &origin]);
    let before = Heard::peer(&case);
    let now = Heard {
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000d",
        ..before
    };
    let other = Heard {
        key: "developer",
        conversation: "7d0c1f9e-5b2a-4c3d-8e4f-00000000000c",
        ..before
    };
    before.begins("2026-12-17T10:00:00+00:00")?;
    before.hears(&before.takes(&checkout.path()))?;
    now.begins("2126-12-17T11:00:00+00:00")?;
    let review = Action::review("developer", pull(NEW).into());
    Daemon::open()?.exchanges([&now, &other], &review, "2126-12-17T12:00:00Z")?;
    assert!(
        !before.transcript().exists(),
        "it goes on in the one it left"
    );
    case.gh(&checkout.commit("a.txt", "first\nsecond\n"), &base);
    let told = now.takes(&checkout.path());
    assert!(
        told.contains(&format!("Since your look at {first}: ")),
        "{told}"
    );
    Ok(())
}
