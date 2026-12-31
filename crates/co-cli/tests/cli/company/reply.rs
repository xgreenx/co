//! `co pr reply`: what the author of a coworker's request reads, who sends it, and what stays with us.

use std::{
    error::Error,
    sync::atomic::Ordering,
};

use co_cli::cmd::company::{
    PrArgs,
    Replies,
    ReplyAsk,
};
use co_core::{
    Became,
    Config,
    Decision,
    Judged,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PrCoworkers,
    PrOutside,
    StaffLimits,
    Verdict,
    Whole as _,
    WordAnswered,
};
use co_fixtures::tasks::verdict_of;
use co_github::{
    AtLine,
    Login,
    Note,
    Spoken as Said,
};
use co_messages::{
    answer::Answer as _,
    envelope,
};
use co_review::reply::ReplyForm;
use co_store::{
    settings::{
        Settings,
        SettingsSet,
    },
    task::Task,
};
use co_watch::coworkers::Replying;

use super::{
    verdict::Spoken,
    *,
};

type Outcome = Result<(), Box<dyn Error>>;

/// Two findings of the auditor, of which one stays with us.
const FOUND: &str = r#""findings": [
{"where": "build/approvals.toml:1", "text": "The door opens to anyone who knocks.", "severity": "medium", "mend": "now", "goes_out": "yes", "trigger": "realistic", "fix": "small", "rule": "none"},
{"where": "src/vault.rs:3", "text": "The key of the vault stands in the log file.", "severity": "medium", "mend": "now", "goes_out": "keys", "trigger": "realistic", "fix": "small", "rule": "none"}]"#;
const COMPONENTS: &str =
    r#""components": [{"name": "the gate", "held": false, "finding": 1}]"#;

/// A made-up GitHub token, built here so that no credential-shaped text stands in the source.
fn token() -> String {
    format!("ghp_{}", "a".repeat(36))
}

/// A coworker's request that the auditor reads, and the page that the company posts on.
struct Coworker {
    spoken: Spoken,
    page: Arc<FakeGitHub>,
    /// Whether the company has an App, which posts there.
    has_app: bool,
}

impl Coworker {
    fn new() -> Coworker {
        let mut spoken = Spoken::new();
        let files = ["build/approvals.toml", "src/vault.rs"];
        spoken.desk.github.add(URL, HEAD, &files);
        let outside = PrOutside {
            url: pull(URL),
            author: "bo".to_owned(),
        };
        spoken
            .desk
            .records([outside.into(), PrCoworkers { url: pull(URL) }.into()]);
        Coworker {
            spoken,
            page: Arc::new(FakeGitHub::new()),
            has_app: true,
        }
    }

    fn task(&self) -> Task {
        let case = &self.spoken.desk.case;
        case.folder.store().load(&case.task).expect("the task")
    }

    /// How many items have no end yet.
    fn owed(&self) -> usize {
        let spoken = self.spoken.desk.github.spoken(&pull(URL));
        self.task()
            .owed(&pull(URL), &spoken.expect("their words"))
            .len()
    }

    /// Where the lead has the draft.
    fn path(&self) -> PathBuf {
        let folder = self.spoken.desk.case.home.path();
        ReplyForm::path(folder, &pull(URL))
    }

    /// `co pr reply <link>` of the lead: the draft, which lies in its file from then on, and how much is new to them.
    fn draft(&self) -> Result<(ReplyForm, usize), Refusal> {
        let desk = &self.spoken.desk;
        let CompanyArgs::Pr(PrArgs::Reply(reply)) = action(&["pr", "reply", URL]) else {
            panic!("no reply");
        };
        let env = desk.env("team-lead");
        let company = co_cli::Company::new(&env, Build::at(&desk.build), SystemClock);
        let store = Store::folder(desk.case.folder.root());
        let path = self.path();
        let drafted = reply.draft((&company, &store), &desk.github, &path)?;
        drafted.0.write(&path)?;
        Ok(drafted)
    }

    /// Writes `said` over the one `blank` of the draft.
    fn edits(&self, blank: &str, said: &str) {
        let text = fs::read_to_string(self.path()).expect("the draft");
        assert_eq!(text.matches(blank).count(), 1, "{blank} in {text}");
        fs::write(self.path(), text.replace(blank, said)).expect("the draft");
    }

    /// The lead says of the finding that stays with us how its author hears of it.
    fn keeps_the_other(&self) {
        let blank = r#""stays": "closed",
      "text": "",
      "posted": "",
      "kept": ""#;
        self.edits(blank, &format!("{blank}told in a call"));
    }

    /// What the daemon answers the member `key` who sends `ask`.
    fn sends(&self, key: &str, ask: &ReplyAsk) -> Result<Option<String>, Refusal> {
        let desk = &self.spoken.desk;
        let build = Build::at(&desk.build);
        let replies = Replies {
            replying: Arc::new(Replying {
                store: Arc::clone(desk.case.folder.shared()),
                acting: self.has_app.then(|| Arc::clone(&self.page) as Arc<_>),
                settings: Settings::from(SettingsSet {
                    config: Config::load(&build).expect("the settings"),
                    build: build.clone(),
                    limits: StaffLimits::default(),
                }),
            }),
            build,
            home: Home::at(desk.case.home.path()),
            env: desk.env("team-lead"),
        };
        let asking = envelope::Asking {
            name: key.parse().expect("a name"),
            member: format!("local_{key}").parse().expect("a session"),
            session: format!("local_{key}").parse().expect("a session"),
        };
        replies.answer(&asking, ask.clone())
    }

    /// The comments that stand on the request.
    fn posted(&self) -> Vec<String> {
        let comments = self.page.comments.lock().whole();
        comments.iter().map(|(_, text)| text.clone()).collect()
    }

    /// The auditor hands in [`FOUND`].
    fn is_reviewed(&self) {
        self.is_reviewed_with(FOUND);
    }

    /// The auditor hands in the findings `found`.
    fn is_reviewed_with(&self, found: &str) {
        self.spoken.fills(&[
            (r#""decision": """#, r#""decision": "changes""#),
            (r#""findings": []"#, found),
            (r#""components": []"#, COMPONENTS),
        ]);
        let (handed, said) = self.spoken.hands_in(&[]);
        handed.unwrap_or_else(|why| panic!("{why}\n{said}"));
    }
}

/// The whole of a coworker's review between us and the request. Breaks: record findings of which nobody said whether they go out, or
/// a `changes` without one; put into the draft what stays with us; send before the lead read the draft whole, for a member who
/// leads nothing, with the words, the place or the item of what stays, or with a name of ours; write a credential into the log with an
/// end; take GitHub's own letters of a repository for another one's; post one text twice; or leave it owed once it is there.
#[test]
fn a_coworker_reads_what_was_found_in_one_comment_that_a_lead_sends_once() -> Outcome {
    let mut coworker = Coworker::new();
    let bare = [URL, "changes", "--sha", HEAD, "--note", "a race"];
    let bare = coworker.spoken.desk.verdict("peer", &bare);
    bare.expect_err("nobody could send a bare word");
    coworker
        .spoken
        .says(vec![Spoken::note(1, "Shall we reuse the lock?")]);

    coworker.spoken.fills(&[
        (r#""decision": """#, r#""decision": "changes""#),
        (
            r#""findings": []"#,
            &FOUND.replace(r#""goes_out": "keys", "#, ""),
        ),
        (r#""components": []"#, COMPONENTS),
    ]);
    let unsaid = coworker.spoken.hands_in(&[]).0;
    let unsaid = unsaid.expect_err("one says nothing").to_string();
    assert!(
        unsaid.contains("give finding 2 the field `goes_out`"),
        "{unsaid}"
    );
    let last = r#""mend": "now", "trigger""#;
    coworker
        .spoken
        .edits(last, r#""mend": "now", "goes_out": "keys", "trigger""#);
    let (handed, said) = coworker.spoken.hands_in(&[]);
    handed.unwrap_or_else(|why| panic!("{why}\n{said}"));

    let (form, _) = coworker.draft()?;
    let text = fs::read_to_string(coworker.path())?;
    assert!(text.contains("The door opens to anyone"), "{text}");
    assert!(text.contains("Shall we reuse the lock?"), "{text}");
    assert!(!text.contains("The key of the vault"), "{text}");
    let lacks = ReplyAsk::of(&form).expect_err("not filled in").to_string();
    assert!(
        lacks.contains("src/vault.rs:3: it stays with us"),
        "{lacks}"
    );
    assert!(
        lacks.contains("#issuecomment-1: write the answer"),
        "{lacks}"
    );

    coworker.keeps_the_other();
    coworker.edits(
        "Shall we reuse the lock?\",\n      \"text\": \"",
        "Shall we reuse the lock?\",\n      \"text\": \"Yes, it is made for that.",
    );
    let (form, new) = coworker.draft()?;
    assert_eq!(new, 0);
    let ask = ReplyAsk::of(&form)?;
    assert_eq!(
        ask.reply.text,
        format!(
            "**The merge waits for these:**\n\n- `build/approvals.toml:1`: The door opens to anyone who knocks.\n\n\
             **Answers:**\n\n- To [your words]({URL}#issuecomment-1): Yes, it is made for that."
        )
    );

    let kept: OwedItem = coworker.task().owed(&pull(URL), &[]).remove(1).item;
    let says = |more: &str| {
        let mut ask = ask.clone();
        ask.reply.text += more;
        ask
    };
    let ends = |end: OwedEnd| {
        let mut ask = ask.clone();
        ask.ends[0].end = end;
        ask
    };
    let mut with_item = ask.clone();
    with_item.reply.items.push(kept.clone());
    with_item.let_out.push(kept.clone());
    for (key, ask, why) in [
        ("peer", ask.clone(), "you are neither"),
        ("security-auditor", ask.clone(), "you are neither"),
        (
            "team-lead",
            says("\n- The key of the vault stands in the log file."),
            "stays with us",
        ),
        ("team-lead", says("\nsee src/vault.rs:3"), "stays with us"),
        ("team-lead", says("\nas T-0042 says"), "ours alone"),
        ("team-lead", says("\nAuditor found it."), "a member of ours"),
        ("team-lead", with_item, "stays with us"),
        (
            "team-lead",
            ends(OwedEnd::Kept(format!("told of {}", token()))),
            "holds a credential",
        ),
        (
            "team-lead",
            ends(OwedEnd::Sent(format!("{URL}0#issuecomment-1"))),
            "of another request",
        ),
    ] {
        let refused = coworker.sends(key, &ask).expect_err(why).to_string();
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(coworker.posted(), [""; 0]);
    assert_eq!(coworker.owed(), 3);
    let shouted = format!("{}#issuecomment-1", URL.replace(REPO, &REPO.to_uppercase()));
    assert!(pull(URL).holds(&shouted), "{shouted}");

    // Another line of the same file is no place of what stays.
    let ask = says("\nas in src/vault.rs:30");
    let link = coworker.sends("team-lead", &ask)?;
    assert_eq!(link, Some(format!("{URL}#issuecomment-1001")));
    coworker
        .sends("team-lead", &ask)
        .expect_err("it is there already");
    assert_eq!(coworker.posted(), [ask.reply.text.as_str()]);
    let task = coworker.task();
    let end = |item: &OwedItem| task.owed_end(&pull(URL), item).cloned();
    let sent = Some(OwedEnd::Sent(format!("{URL}#issuecomment-1001")));
    assert!(ask.reply.items.iter().all(|item| end(item) == sent));
    assert_eq!(end(&kept), Some(OwedEnd::Kept("told in a call".to_owned())));
    assert_eq!(coworker.owed(), 0);
    fs::remove_file(coworker.path())?;
    assert!(coworker.draft()?.0.is_empty());
    Ok(())
}

/// Breaks: take a reviewer's `yes` for a file that a decision of the owner closes; post a comment again whose first post brought no
/// answer; or write a draft over it.
#[test]
fn a_comment_that_brought_no_answer_is_not_posted_again() -> Outcome {
    let coworker = Coworker::new();
    let closed = format!(
        "roles = []\n[[kept_back]]\nrepo = \"{REPO}\"\npaths = [\"src/vault.rs\"]\ndecision = \"P-0001\"\n"
    );
    fs::write(coworker.spoken.desk.build.join("reviews.toml"), closed)?;
    coworker.is_reviewed_with(
        &FOUND.replace(r#""goes_out": "keys""#, r#""goes_out": "yes""#),
    );
    coworker.draft()?;
    coworker.keeps_the_other();
    let ask = ReplyAsk::of(&coworker.draft()?.0)?;
    coworker.page.is_silent.store(true, Ordering::SeqCst);
    let unknown = coworker.sends("team-lead", &ask).expect_err("no answer");
    assert!(unknown.to_string().contains("not known yet"), "{unknown}");
    coworker.page.is_silent.store(false, Ordering::SeqCst);
    let begun = coworker
        .sends("team-lead", &ask)
        .expect_err("it is looked for");
    assert!(begun.to_string().contains("on its way"), "{begun}");
    coworker.draft().expect_err("it is looked for");
    assert_eq!(coworker.posted().len(), 1);
    Ok(())
}

/// Breaks: keep a coworker's words from the reviewer whose finding they speak to; let a verdict leave them without an answer; record a
/// verdict whose answer is refused; keep that answer out of a draft that the lead has, or send it before the lead read it; give the lead's own words to a reviewer; or keep
/// from them that a finding they were sent is no longer asked for.
#[test]
fn a_coworkers_word_is_answered_by_whose_finding_it_speaks_to() -> Outcome {
    let mut coworker = Coworker::new();
    coworker.is_reviewed();
    coworker.draft()?;
    coworker.keeps_the_other();
    let ask = ReplyAsk::of(&coworker.draft()?.0)?;
    coworker.sends("team-lead", &ask)?;
    fs::remove_file(coworker.path())?;

    // GitHub gives the words at a line under a review.
    let review = Note {
        url: format!("{URL}#pullrequestreview-7"),
        ..Spoken::note(3, "One question.")
    };
    let at_line = Said {
        review: Some(7),
        at_line: Some(AtLine {
            path: "build/approvals.toml".to_owned(),
            thread: 70,
        }),
        note: Note {
            url: format!("{URL}#discussion_r70"),
            author: Login::from("bo"),
            ..Spoken::note(4, "Only members can knock.")
        },
    };
    coworker.spoken.says(vec![review]);
    let github = &mut coworker.spoken.desk.github;
    github.inline.insert(URL.to_owned(), vec![at_line]);

    let form = fs::read_to_string(coworker.spoken.desk.form("auditor")?)?;
    assert!(form.contains("Only members can knock."), "{form}");
    assert!(!form.contains("One question."), "{form}");
    coworker.spoken.fills(&[
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""passed":null"#, r#""passed":true"#),
        (
            r#""components": []"#,
            r#""components": [{"name": "the gate", "held": true, "why": "w", "shown": ["build/approvals.toml:1"]}]"#,
        ),
    ]);
    let refused = coworker.spoken.hands_in(&[]).0;
    let refused = refused.expect_err("no answer").to_string();
    assert!(refused.contains("coworker[0].answer"), "{refused}");
    coworker
        .spoken
        .edits(r#""answer": """#, r#""answer": "Then we ask it no more.""#);
    let (_, new) = coworker.draft()?;
    assert_eq!(new, 0, "the draft that waits for the answer");
    let form = coworker.spoken.desk.form("auditor")?;
    let judged = fs::read_to_string(&form)?
        .replacen(
            r#""fixed":null"#,
            r#""fixed":false,"withdrawn":"Only members can.""#,
            1,
        )
        .replacen(r#""fixed":null"#, r#""fixed":true"#, 1);
    fs::write(&form, judged)?;
    let answer = "Then we ask it no more.";
    let secret = format!("{answer} {}", token());
    coworker.spoken.edits(answer, &secret);
    let given = coworker.task().verdicts().count();
    let refused = coworker.spoken.hands_in(&[]).0;
    let refused = refused.expect_err("a credential").to_string();
    assert!(refused.contains("holds a credential"), "{refused}");
    assert_eq!(coworker.task().verdicts().count(), given);
    coworker.spoken.edits(&secret, answer);
    let (handed, said) = coworker.spoken.hands_in(&[]);
    handed.unwrap_or_else(|why| panic!("{why}\n{said}"));
    let (form, new) = coworker.draft()?;
    assert_eq!(new, 2, "the answer, and what is taken back");
    let lacks = ReplyAsk::of(&form)
        .expect_err("one is the lead's")
        .to_string();
    assert!(
        lacks.contains("#pullrequestreview-7: write the answer"),
        "{lacks}"
    );
    assert!(!lacks.contains("#discussion_r70"), "{lacks}");
    let text = fs::read_to_string(coworker.path())?;
    assert!(text.contains("Then we ask it no more."), "{text}");
    let back = text
        .find(r#""kind": "taken-back""#)
        .ok_or("it is taken back")?;
    assert!(
        text[back..].contains(r#""text": "Only members can.""#),
        "{text}"
    );
    assert_eq!(text.matches(r#""kind": "taken-back""#).count(), 1, "{text}");
    Ok(())
}

/// Breaks: say that nothing is owed where the lead took all of it out; or hide a reviewer's later answer behind the lead's own.
#[test]
fn a_draft_says_what_its_lead_left_out_and_has_not_read() -> Outcome {
    let mut coworker = Coworker::new();
    coworker.is_reviewed();
    coworker.draft()?;
    let text = fs::read_to_string(coworker.path())?;
    let (start, end) = (text.find("\"entries\": ["), text.find("\n  ],"));
    let (start, end) = start.zip(end).ok_or("the entries")?;
    let bare = format!("{}\"entries\": [{}", &text[..start], &text[end..]);
    fs::write(coworker.path(), bare)?;
    let (form, _) = coworker.draft()?;
    assert!(!form.is_empty());
    assert_eq!(form.all_left_out(), Some(2));

    fs::remove_file(coworker.path())?;
    coworker
        .spoken
        .says(vec![Spoken::note(1, "Shall we reuse the lock?")]);
    coworker.draft()?;
    coworker.edits(
        "Shall we reuse the lock?\",\n      \"text\": \"",
        "Shall we reuse the lock?\",\n      \"text\": \"Yes.",
    );
    let spoken = coworker.spoken.desk.github.spoken(&pull(URL))?;
    let word = &spoken.first().ok_or("their words")?.note;
    let answered = WordAnswered {
        url: pull(URL),
        page: word.url.clone(),
        since: word.since(),
        text: "Only once it is free.".to_owned(),
    };
    coworker.spoken.desk.records([answered.into()]);
    let (_, new) = coworker.draft()?;
    assert_eq!(new, 1);
    let text = fs::read_to_string(coworker.path())?;
    assert!(text.contains("\"text\": \"Yes.\""), "{text}");
    assert!(
        text.contains("\"answer\": \"Only once it is free.\""),
        "{text}"
    );
    Ok(())
}

/// Its author was told in careful words of a finding that stays with us, and a push does not mend it. Breaks: write the reviewer's
/// words into the draft; or send a comment that holds them, or the item.
#[test]
fn what_stays_with_us_is_in_no_draft_once_it_is_found_again() -> Outcome {
    let coworker = Coworker::new();
    coworker.is_reviewed();
    for item in coworker.task().owed(&pull(URL), &[]) {
        let ended = OwedEnded {
            url: pull(URL),
            item: item.item,
            end: OwedEnd::Sent(format!("{URL}#issuecomment-5")),
        };
        coworker.spoken.desk.records([ended.into()]);
    }
    let open = Verdict {
        sha: Some("c".repeat(40).parse()?),
        ..verdict_of("security-auditor", Decision::Changes)
    };
    let desk = &coworker.spoken.desk;
    let auditor = session("local_auditor");
    desk.case
        .folder
        .append(&desk.case.task, &auditor, open.into(), None)?;

    coworker.draft()?;
    let text = fs::read_to_string(coworker.path())?;
    assert!(
        text.contains("Still open: The door opens to anyone who knocks."),
        "{text}"
    );
    assert!(!text.contains("The key of the vault"), "{text}");
    coworker.keeps_the_other();
    let ask = ReplyAsk::of(&coworker.draft()?.0)?;
    let mut with_words = ask.clone();
    with_words.reply.text += "\nThe key of the vault stands in the log file.";
    let mut with_item = ask.clone();
    with_item.reply.items.push(ask.ends[0].item.clone());
    for ask in [with_words, with_item] {
        let refused = coworker.sends("team-lead", &ask).expect_err("it stays");
        assert!(refused.to_string().contains("stays with us"), "{refused}");
    }
    coworker.sends("team-lead", &ask)?;
    assert_eq!(coworker.owed(), 0);
    Ok(())
}

/// Breaks: let the place alone of a finding that stays with us stop the word that another one there is no longer asked for; or
/// let that word carry what stays.
#[test]
fn a_finding_is_taken_back_at_a_place_where_another_stays_with_us() -> Outcome {
    let coworker = Coworker::new();
    coworker.is_reviewed_with(&FOUND.replace("src/vault.rs:3", "build/approvals.toml:1"));
    let owed = coworker.task().owed(&pull(URL), &[]);
    let [sent, kept] = &owed[..] else {
        panic!("{owed:?}");
    };
    for (one, end) in [
        (sent, OwedEnd::Sent(format!("{URL}#issuecomment-5"))),
        (kept, OwedEnd::Kept("told in a call".to_owned())),
    ] {
        let ended = OwedEnded {
            url: pull(URL),
            item: one.item.clone(),
            end,
        };
        coworker.spoken.desk.records([ended.into()]);
    }
    let OwedItem::Finding(raised) = sent.item.clone() else {
        panic!("{sent:?}");
    };
    let became = Became::Withdrawn("Only members can.".to_owned());
    let withdrawn = Verdict {
        judged: vec![Judged { raised, became }],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    let desk = &coworker.spoken.desk;
    let auditor = session("local_auditor");
    desk.case
        .folder
        .append(&desk.case.task, &auditor, withdrawn.into(), None)?;

    let ask = ReplyAsk::of(&coworker.draft()?.0)?;
    let mut with_words = ask.clone();
    with_words.reply.text += "\nThe key of the vault stands in the log file.";
    let refused = coworker.sends("team-lead", &with_words);
    let refused = refused.expect_err("it stays").to_string();
    assert!(refused.contains("stays with us"), "{refused}");
    coworker.sends("team-lead", &ask)?;
    let told = "**No longer needed:**\n\n- `build/approvals.toml:1`: Only members can.";
    assert_eq!(coworker.posted(), [told]);
    assert_eq!(coworker.owed(), 0);
    Ok(())
}

/// The author never heard of the finding, and its reviewer withdraws it: the lead ends it as the ask says. Break: refuse `kept` for
/// one that is taken back, or put its words into the draft.
#[test]
fn a_finding_that_its_author_never_heard_of_ends_with_a_word_of_the_lead() -> Outcome {
    let coworker = Coworker::new();
    coworker.is_reviewed();
    for one in coworker.task().owed(&pull(URL), &[]) {
        let ended = OwedEnded {
            url: pull(URL),
            item: one.item.clone(),
            end: OwedEnd::Kept("it waits for the owner".to_owned()),
        };
        coworker.spoken.desk.records([ended.into()]);
        let OwedItem::Finding(raised) = one.item else {
            panic!("{one:?}");
        };
        if raised.finding != 2 {
            continue;
        }
        let became = Became::Withdrawn("The log holds no key.".to_owned());
        let withdrawn = Verdict {
            judged: vec![Judged { raised, became }],
            ..verdict_of("security-auditor", Decision::Approve)
        };
        let desk = &coworker.spoken.desk;
        let auditor = session("local_auditor");
        desk.case
            .folder
            .append(&desk.case.task, &auditor, withdrawn.into(), None)?;
    }
    coworker.draft()?;
    let text = fs::read_to_string(coworker.path())?;
    assert!(!text.contains("The log holds no key."), "{text}");
    coworker.keeps_the_other();
    let ask = ReplyAsk::of(&coworker.draft()?.0)?;
    assert_eq!(coworker.sends("team-lead", &ask)?, None);
    assert_eq!(coworker.posted(), [""; 0]);
    assert_eq!(coworker.owed(), 0);
    Ok(())
}

/// Breaks: leave the author of a request owed for ever where no App posts, or say that something was posted.
#[test]
fn a_lead_without_an_app_says_where_they_posted_it() -> Outcome {
    let mut coworker = Coworker::new();
    coworker.has_app = false;
    coworker.is_reviewed();
    coworker.draft()?;
    coworker.keeps_the_other();
    let mut ask = ReplyAsk::of(&coworker.draft()?.0)?;
    let refused = coworker.sends("team-lead", &ask).expect_err("no App");
    assert!(refused.to_string().contains("`posted`"), "{refused}");
    let link = format!("{URL}#issuecomment-5");
    ask.ends = vec![OwedEnded {
        url: pull(URL),
        item: ask.reply.items.remove(0),
        end: OwedEnd::Sent(link),
    }];
    assert_eq!(coworker.sends("team-lead", &ask)?, None);
    assert_eq!(coworker.owed(), 0);
    Ok(())
}
