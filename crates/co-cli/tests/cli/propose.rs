//! `co memory propose`: a member's note is kept once each line it names stands where the member says, and comes back
//! with every line that does not.

use co_fixtures::github::BOT_LOGIN;
use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io,
    path::PathBuf,
    thread,
    time::Duration,
};

use co_cli::cmd::{
    hook::{
        heard::Transcripts,
        workplace::{
            Shown::Named,
            Workplace,
        },
    },
    memory::propose::{
        Answers,
        Checks,
        Desk,
        Field,
        Proposal,
        Reads,
        Sources,
        Steps,
        ToldLine,
        ToldLines,
        When,
        Witness,
    },
};
use co_core::{
    Build,
    ClosedTasks,
    Config,
    Refusal,
    RoleNames,
    daemon::{
        Daemon,
        Unanswered,
    },
};
use co_fixtures::{
    github::{
        FakeGitHub,
        opened,
    },
    tasks::TaskFolder,
};
use co_github::Note;
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        Ledger,
        Unit,
    },
    notes::{
        Needed,
        Notes,
        Place,
        Shown,
        Source,
        State,
        Without,
    },
};
use co_reader::Screen;
use co_store::log::LogRow as _;
use serde_json::value::RawValue;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The writer's session: a search, a push GitHub refuses, a line the writer says themself, and an earlier call of
/// this command.
const SESSION: &str = include_str!("propose/session.jsonl");
/// Its id.
const ID: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
/// A note every line of which stands.
const GOOD: &str = include_str!("propose/good.txt");
/// What the member reads once its first note is kept.
const KEPT: &str = "kept N-0001\nlearned in ada/company, by a call of yours that names it\n\
                    Run `co memory read N-0001` in the background: it tells you what its reader says.\n";
/// The moment each call runs at.
const NOW: &str = "2026-12-22T15:00:00+00:00";

/// A daemon that holds no message.
struct NoMail;

impl Daemon for NoMail {
    fn ask_line(
        &self,
        _: &str,
        _: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        Err(Unanswered::NotRunning)
    }
}

/// A member's session, the store and the places a note may name.
struct Member {
    folder: TaskFolder,
    home: TempDir,
    config: Config,
    closed: ClosedTasks,
    github: FakeGitHub,
    told: ToldLines,
}

impl Member {
    fn new() -> Result<Member, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        fs::create_dir_all(home.path().join("projects/-w"))?;
        fs::write(home.path().join(format!("projects/-w/{ID}.jsonl")), SESSION)?;
        let mut github = FakeGitHub::new();
        let guide = "Rebase nothing.\nMerge main into\nthe branch instead.".to_owned();
        let place = (
            "ada/company".to_owned(),
            "docs/git.md".to_owned(),
            "HEAD".to_owned(),
        );
        github.texts.insert(place, guide);
        Ok(Member {
            folder: TaskFolder::open(),
            home,
            config: Config::load(&Build::compiled())?,
            closed: Build::compiled().closed_tasks()?,
            github,
            told: ToldLines::default(),
        })
    }

    fn projects(&self) -> PathBuf {
        self.home.path().join("projects")
    }

    fn transcripts(&self) -> Transcripts {
        Transcripts {
            projects: self.projects(),
            stored: self.home.path().join("conversations"),
            members: BTreeSet::from([ID.to_owned()]),
        }
    }

    /// What `co memory propose` answers to `body`, with `--save` when `save`.
    fn propose(&self, body: &str, save: bool) -> Result<String, Refusal> {
        let projects = self.projects();
        let checks = Checks {
            witness: Witness {
                session: ID.to_owned(),
                transcript: projects.join(format!("-w/{ID}.jsonl")),
            },
            sources: Sources {
                decisions: self.decisions(),
                rulings: Unit::of_decisions_md(
                    "- **D-001 Workflows go apart** The manager pushes them.\n",
                ),
                daemon: &NoMail,
                github: &self.github,
            },
            roles: vec!["developer".to_owned(), "team-lead".to_owned()],
            called: RoleNames::default(),
            told: self.told.clone(),
        };
        let transcripts = self.transcripts();
        let desk = Desk {
            store: self.folder.store(),
            screen: Screen {
                approvals: &self.config.approvals,
                closed: &self.closed,
            },
            transcripts: &transcripts,
            folder: self.home.path(),
            workplace: Some(Workplace {
                repository: "ada/company".parse().expect("a repository"),
                by: Named,
            }),
            by: "dev-3".to_owned(),
            now: NOW.parse().expect("a moment"),
        };
        let proposal = Proposal {
            body,
            task: None,
            save,
        };
        proposal.run(&desk, &checks)
    }

    /// A decision that holds, one that is over and one that a closed task keeps, all about workflow files, and one
    /// about something else.
    fn decisions(&self) -> Ledger {
        let said = [
            (
                "the manager pushes each workflow file",
                "who pushes a workflow file",
                None,
            ),
            (
                "push that workflow file yourself",
                "the push of a workflow file",
                None,
            ),
            ("tea at four", "when we drink tea", None),
            (
                "no workflow file for the cellar",
                "the cellar has no workflow file",
                Some("T-0008"),
            ),
        ];
        let added = said.iter().zip(1..).map(|((words, settles, task), n)| {
            let decision = Decision {
                id: format!("P-{n:04}").parse().expect("an id"),
                at: "2026-12-20T10:00:00+00:00".parse().expect("a moment"),
                said: "2026-12-20".parse().expect("a day"),
                words: (*words).to_owned(),
                settles: (*settles).to_owned(),
                task: task.map(str::to_owned),
                source: format!("chat:{n}").parse().expect("a source"),
                supersedes: None,
                reach: None,
                keeps: None,
                wanted: None,
                parts: Default::default(),
                named: Vec::new(),
                word: None,
                message: None,
                question: None,
                by: None,
                asked: None,
            };
            decision.log_line().line().expect("a line") + "\n"
        });
        let log: String = added.collect();
        let ledger: Ledger = log.parse().expect("a ledger");
        let signature = Signature {
            by: "dev-3",
            at: "2026-12-21T12:00:00+00:00".parse().expect("a moment"),
        };
        let over = "P-0002".parse().expect("an id");
        let ended = ledger.end(over, "it was pushed", signature, &self.config.approvals);
        (log + &ended.expect("an end").line().expect("a line"))
            .parse()
            .expect("a ledger")
    }

    fn notes(&self) -> Result<Notes, Box<dyn Error>> {
        Ok(Notes::of(self.folder.store())?)
    }
}

/// `GOOD` with its line `field` answered by `answer`.
fn with(field: &str, answer: &str) -> String {
    let opens = format!("{field}:");
    GOOD.lines()
        .map(|line| match line.starts_with(&opens) {
            true => format!("{field}: {answer}\n"),
            false => format!("{line}\n"),
        })
        .collect()
}

/// What a saved note's answer says after the places its event would have come at.
fn answer(said: &str) -> &str {
    said.find("kept ").map_or(said, |at| &said[at..])
}

fn place(entry: &str, quote: &str) -> Place {
    Place {
        session: ID.to_owned(),
        entry: entry.to_owned(),
        quote: quote.to_owned(),
    }
}

/// A member sends the note, gets the questions, answers them, sees where the event would have come, and saves: the
/// note then waits for its reader with the step its event happened at. The decisions near it stand beside the questions,
/// those that are over or stay with a closed task left out. Break: keep it at the second call, or rank the whole ledger.
#[test]
fn a_note_whose_lines_stand_waits_for_its_reader() -> Outcome {
    let member = Member::new()?;
    let asked =
        member.propose("The App can't push a change to a workflow file.", false)?;
    let nearest = "The decisions nearest to it:\n  P-0001 2026-12-20 - \"the manager pushes each workflow file\" — settles: who \
                   pushes a workflow file (chat:1)\n\n";
    assert!(asked.starts_with(nearest), "{asked}");
    assert!(
        asked.contains("text: The App can't push a change to a workflow file."),
        "{asked}"
    );

    let told = member.propose(GOOD, false)?;
    assert!(
        told.starts_with(
            "In the last days it would have come at 1 of 4 calls, in 1 sessions.\n- git push origin lint\n"
        ),
        "{told}"
    );
    assert_eq!(member.notes()?.waiting().count(), 0);

    let saved = member.propose(GOOD, true)?;
    assert!(
        saved.starts_with("In the last days it would have come at 1 of 4 calls"),
        "{saved}"
    );
    assert_eq!(answer(&saved), KEPT);
    let again =
        member.propose("The App can't push a change to a workflow file.", false)?;
    assert!(
        again.starts_with("The notes nearest to it:\n  N-0001: The App can't push"),
        "{again}"
    );
    let notes = member.notes()?;
    let kept = notes.waiting().next().ok_or("no note")?;
    assert_eq!(
        (kept.state, kept.note.by.as_str()),
        (State::Waiting, "dev-3")
    );
    let quote = "[remote rejected] … (refusing to allow a GitHub App";
    let Needed::Event(event) = &kept.note.form.needed else {
        return Err("no event".into());
    };
    assert_eq!(event.seen, Shown::At(place("rejected", quote)));
    assert_eq!(
        kept.note.form.without,
        Without::Harm(place("rejected", quote))
    );
    assert_eq!(
        kept.note.form.source,
        Source::Ruling {
            id: "D-001".to_owned()
        }
    );
    assert_eq!(kept.note.form.learned_in.as_deref(), Some("ada/company"));
    let log = fs::read_to_string(member.home.path().join("proposed.jsonl"))?;
    assert_eq!(log.lines().count(), 4, "{log}");
    assert_eq!(answer(&member.propose(GOOD, true)?), KEPT);
    assert_eq!(
        member.notes()?.waiting().count(),
        1,
        "sent again, kept once"
    );
    Ok(())
}

/// A note without an event is not kept, whatever reason stands in its place, and the member is asked what co could do by
/// itself. Break: take a topic, a message or a form that names nothing for an event.
#[test]
fn a_note_that_no_event_brings_is_not_kept() -> Outcome {
    let member = Member::new()?;
    let bare = with("on", "").replace("on: \n", "");
    let topic = with(
        "on",
        "topic\ntopic: Git\nquestion: Who pushes it?\nunseen: it is a choice while one works",
    );
    for form in [topic, with("on", "message"), with("on", ""), bare] {
        for save in [false, true] {
            let refused = member
                .propose(&form, save)
                .expect_err("no event")
                .to_string();
            assert!(
                refused.contains("Could co do the right thing by itself")
                    && refused.contains("co gripe"),
                "{refused}"
            );
        }
    }
    assert_eq!(member.notes()?.waiting().count(), 0);
    Ok(())
}

/// Each line that stands nowhere sends the note back under its name, and nothing is kept. Break: skip one check.
#[test]
fn a_note_with_a_line_that_stands_nowhere_comes_back() -> Outcome {
    let member = Member::new()?;
    let wrong = [
        ("text", "", "text: "),
        ("on", "later", "on: "),
        ("has", "", "or: no `has` stands above it"),
        ("seen", "! [remote rejected] by the hook", "seen: no step"),
        ("seen", "words that only the note holds", "seen: no step"),
        (
            "seen",
            "docs/a.md:3: a workflow file",
            "seen: the event does not happen at this line: ",
        ),
        ("without", "it took hours", "without: no step"),
        ("source", "P-0007", "source: there is no decision P-0007"),
        ("source", "D-007", "source: docs/decisions.md has no D-007"),
        (
            "source",
            "ada/company/docs/git.md",
            "quote: it has no answer",
        ),
        (
            "touches",
            "repeats N-0001",
            "touches: a note that says the same",
        ),
        ("touches", "replaces F7", "touches: \"F7\" is no N-… id"),
        (
            "roles",
            "developer, plumber",
            "roles: there is no role \"plumber\"",
        ),
        (
            "repositories",
            "company",
            "repositories: \"company\" is no owner/repository",
        ),
    ];
    for (field, answer, said) in wrong {
        let refused = member
            .propose(&with(field, answer), true)
            .expect_err(answer);
        assert!(
            refused.reason().contains(&format!("\n- {said}")),
            "{field}: {answer}: {}",
            refused.reason()
        );
    }
    for (path, said) in [
        (
            "docs/none.md",
            "source: ada/company has no file docs/none.md",
        ),
        ("docs/git.md", "quote: docs/git.md does not hold"),
    ] {
        let other = with("source", &format!("ada/company/{path}"))
            .replace("quote:", "quote: rebase each branch");
        let refused = member.propose(&other, true).expect_err(path);
        assert!(
            refused.reason().contains(&format!("\n- {said}")),
            "{}",
            refused.reason()
        );
    }
    let both = with("roles", "plumber").replace("D-001", "D-007");
    let refused = member.propose(&both, true).expect_err("two wrong lines");
    assert_eq!(
        refused.reason().matches("\n- ").count(),
        2,
        "{}",
        refused.reason()
    );
    assert_eq!(member.notes()?.waiting().count(), 0);
    Ok(())
}

/// Words in a pull request carry a note where the repository's own people or our App wrote them; a stranger's send it
/// back, as do a member's in another account's repository and a pull request GitHub doesn't give. Break: look the quote
/// up in every comment alike, or in any repository.
#[test]
fn a_strangers_words_in_a_pull_request_carry_no_note() -> Outcome {
    let link = "https://github.com/ada/company/pull/7";
    let quoted = |link: &str| {
        with("source", link).replace("quote:", "quote: the hook refuses a rebase")
    };
    let by = |author: &str, bot: bool, member: bool| Note {
        author: author.into(),
        at: NOW.parse().expect("a moment"),
        edited: None,
        url: format!("{link}#issuecomment-1"),
        bot,
        says: true,
        agent: false,
        member,
        commit: false,
        text: "Mind that the hook refuses a rebase.".to_owned(),
    };
    let sent = |link: &str, note: Note| -> Result<String, Refusal> {
        let mut member = Member::new().expect("a member");
        let pull = opened(link.parse().expect("a link"), "a1");
        member.github.prs.insert(link.to_owned(), pull);
        member.github.say(link, note);
        member.propose(&quoted(link), true)
    };
    let refused = sent(link, by("eve", false, false)).expect_err("a stranger's words");
    let said = "\n- source: no owner, member or collaborator of ada/company wrote these words, nor our App: check it in \
                the code and name the file";
    assert!(refused.reason().contains(said), "{}", refused.reason());
    let elsewhere = sent(
        "https://github.com/eve/company/pull/7",
        by("eve", false, true),
    )
    .expect_err("eve's own");
    let said = "\n- source: eve/company is no repository of ours: check it in the code and name the file";
    assert!(elsewhere.reason().contains(said), "{}", elsewhere.reason());
    assert_eq!(answer(&sent(link, by("bo", false, true))?), KEPT);
    let ours = sent("https://github.com/acme/site/pull/7", by("bo", false, true))?;
    assert_eq!(answer(&ours), KEPT);
    assert_eq!(answer(&sent(link, by(BOT_LOGIN, true, false))?), KEPT);
    let silent = Member::new()?
        .propose(&quoted(link), true)
        .expect_err("no such pull request");
    let said = format!("{link} could not be read, so nothing is kept yet");
    assert!(silent.reason().contains(&said), "{}", silent.reason());
    Ok(())
}

/// Members who save at once each get a note of their own. Break: read the log in front of the store's write.
#[test]
fn notes_saved_at_once_are_all_kept() -> Outcome {
    let member = Member::new()?;
    thread::scope(|scope| {
        for writer in 0..8 {
            let member = &member;
            scope.spawn(move || {
                member
                    .propose(&with("text", &format!("Lesson {writer}.")), true)
                    .expect("kept")
            });
        }
    });
    let notes = member.notes()?;
    let texts: BTreeSet<_> = notes
        .waiting()
        .map(|standing| standing.note.form.text.to_string())
        .collect();
    assert_eq!(texts.len(), 8, "{texts:?}");
    Ok(())
}

/// A credential of any kind stops the call before a word of it is written, the log too. Break: check the form alone.
#[test]
fn a_credential_is_written_nowhere() -> Outcome {
    let member = Member::new()?;
    let some = |length: usize| "a1B2c3D4e5F6".repeat(4)[..length].to_owned();
    let tokens = [
        format!("npm_{}", some(36)),
        format!("made-up-token={}", some(20)),
    ];
    for token in tokens {
        let refused = member
            .propose(&format!("{GOOD}unclear: {token}\n"), true)
            .expect_err(&token);
        assert!(
            refused.reason().contains("holds a credential"),
            "{token}: {}",
            refused.reason()
        );
        assert!(!refused.reason().contains(&token));
    }
    assert!(!member.home.path().join("proposed.jsonl").exists());
    Ok(())
}

/// A file's words, a search's two ends and a line the writer can't show are kept as they are; the writer's own words give
/// way to the ruling they name. Break: quote the call as if it had answered.
#[test]
fn each_kind_of_line_is_kept() -> Outcome {
    let member = Member::new()?;
    let search = with("source", "ada/company/docs/git.md")
        .replace("quote:", "quote: merge main into the branch")
        .replace(
            "without: [remote rejected] … (refusing to allow a GitHub App",
            "without: a workflow file\nwithout: refusing to allow",
        );
    member.propose(&search, true)?;
    let own = with("source", "session").replace("quote:", "quote: as D-001 says");
    member.propose(&own, true)?;
    let ran = with("source", "session")
        .replace("quote:", "quote: a workflow file")
        .replace(
            "without: [",
            "without: can't show it: it was in another session [",
        );
    member.propose(&ran, true)?;
    let notes = member.notes()?;
    let forms: Vec<_> = notes
        .waiting()
        .map(|standing| &standing.note.form)
        .collect();
    assert!(
        matches!(&forms[0].without, Without::Steps { count: 2, .. }),
        "{:?}",
        forms[0].without
    );
    assert!(
        matches!(&forms[0].source, Source::File { path, .. } if path == "docs/git.md")
    );
    assert_eq!(
        forms[1].source,
        Source::Ruling {
            id: "D-001".to_owned()
        }
    );
    assert_eq!(
        forms[2].source,
        Source::Session(place("searched", "a workflow file"))
    );
    assert!(
        matches!(&forms[2].without, Without::Unshown { why } if why.starts_with("it was in another session"))
    );
    Ok(())
}

/// The lines members read without any note stand beside the questions, and beside a form sent at once: those of its
/// roles alone. `--save` repeats none. Break: search every role's lines for a form that names two.
#[test]
fn a_note_is_held_against_what_members_read_already() -> Outcome {
    let line = |place: &str, text: &str, roles: &[&str]| ToldLine {
        place: place.to_owned(),
        text: text.to_owned(),
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
    };
    let pushes = "The manager pushes a workflow file; the App can't.";
    let member = Member {
        told: ToldLines::from_iter([
            line("docs/rules.md:7", "Production waits for Ada.", &[]),
            line(
                "MANAGER.md:4",
                "You push each workflow file the App can't.",
                &["manager"],
            ),
            line(".claude/agents/developer.md:30", pushes, &["developer"]),
            line(".claude/agents/team-lead.md:30", pushes, &["team-lead"]),
        ]),
        ..Member::new()?
    };
    let of_developers = format!("  .claude/agents/developer.md:30: {pushes}\n");

    let asked =
        member.propose("The App can't push a change to a workflow file.", false)?;
    assert!(asked.contains(&of_developers), "{asked}");
    assert!(asked.contains("  MANAGER.md:4: "), "{asked}");

    let told = member.propose(GOOD, false)?;
    assert!(told.contains(&of_developers), "{told}");
    assert!(
        !told.contains("MANAGER.md") && !told.contains("team-lead.md"),
        "{told}"
    );
    assert_eq!(answer(&member.propose(GOOD, true)?), KEPT);
    Ok(())
}

/// A role whose brief is a template.
const DEVELOPER: Reads<'static> = Reads {
    role: "developer",
    briefed: false,
};

/// Break: read a template for the role with a brief of its own too: each look then warns that the file is missing.
#[test]
fn a_brief_that_a_card_holds_is_not_looked_for_among_the_templates() -> Outcome {
    let checkout = tempfile::tempdir()?;
    for (name, text) in [
        (".claude/agents/smith.md", "Push nothing: hand it over."),
        (
            "build/templates/brief/smith.md",
            "Push nothing: an old copy.",
        ),
        (
            "build/templates/brief/developer.md",
            "Push what you tested.",
        ),
    ] {
        let path = checkout.path().join(name);
        fs::create_dir_all(path.parent().unwrap_or(checkout.path()))?;
        fs::write(path, text)?;
    }
    let smith = Reads {
        role: "smith",
        briefed: true,
    };

    let told = ToldLines::of(
        &Build::at(checkout.path().join("build")),
        [DEVELOPER, smith],
    );

    let near = told.nearest("push", &[]);
    let places: BTreeSet<&str> = near.lines().map(|line| line.place.as_str()).collect();
    let read = [
        ".claude/agents/smith.md:1",
        "build/templates/brief/developer.md:1",
    ];
    assert_eq!(places, BTreeSet::from(read));
    Ok(())
}

/// A role's prompt, its brief, the documents that this and the cards name, and the lines the live triggers say are what
/// members read; a file that is missing leaves the others.
#[test]
fn members_read_their_prompts_the_rules_and_the_live_triggers() -> Outcome {
    let checkout = tempfile::tempdir()?;
    let write = |name: &str, text: &str| -> io::Result<()> {
        let path = checkout.path().join(name);
        fs::create_dir_all(path.parent().unwrap_or(checkout.path()))?;
        fs::write(path, text)
    };
    write(
        ".claude/agents/developer.md",
        "# Developer\n\nPush the branch once.\n",
    )?;
    write("docs/rules.md", "- Push nothing on a Friday.\n")?;
    write(
        "build/templates/agent.md",
        "Read `docs/rules.md` and `docs/gone.md`.\n",
    )?;
    write("build/templates/brief/developer.md", "Read `START.md`.\n")?;
    write("START.md", "Read the plan first.\n")?;
    let rule = |name: &str, live: bool| {
        format!(
            "[[rule]]\nname = \"{name}\"\nwhen = [{{ call = \"git push\" }}]\n\
             say = {{ live = {live}, line = \"Push by its full name: {name}.\" }}\n"
        )
    };
    write(
        "build/triggers.toml",
        &format!("{}{}", rule("on", true), rule("off", false)),
    )?;

    let told = ToldLines::of(&Build::at(checkout.path().join("build")), [DEVELOPER]);
    let shown = told.nearest("push", &[]).to_string();
    let mut places: Vec<&str> = shown.lines().skip(1).collect();
    places.sort_unstable();
    assert_eq!(
        places,
        [
            "  .claude/agents/developer.md:3: Push the branch once.",
            "  build/triggers.toml, rule on: Push by its full name: on.",
            "  docs/rules.md:1: - Push nothing on a Friday.",
        ]
    );
    let start = told.nearest("plan", &[]);
    let start: Vec<&str> = start.lines().map(|line| line.place.as_str()).collect();
    assert_eq!(start, ["START.md:1"]);
    Ok(())
}

/// `or` gives the word above it another form, and a line without a name goes on with the answer before it. Break: hold
/// each `or` for a word of its own.
#[test]
fn a_word_has_the_forms_its_or_lines_give() -> Outcome {
    let answers = Answers::from(
        "on: answer\nhas: a GitHub App\nor: an OAuth\n  App\nhas: workflow\nseen: x\n",
    );
    let When { event, .. } = answers.when().map_err(|wrong| wrong.to_string())?;
    let forms: Vec<_> = event.has.iter().map(|any| any.forms().join("|")).collect();
    assert_eq!(forms, ["a GitHub App|an OAuth App", "workflow"]);
    let alone = Answers::from("on: answer\nhas:\nor: x\nseen: x").when();
    assert_eq!(alone.map_err(|wrong| wrong.field), Err(Field::Or));
    Ok(())
}

/// A step is read with the one before it and the one after it. Break: give the last step read.
#[test]
fn a_step_is_read_with_its_neighbours() -> Outcome {
    let member = Member::new()?;
    let steps = Steps::of(&member.transcripts(), [(ID, "rejected"), (ID, "gone")])?;
    let read = steps.at(ID, "rejected").ok_or("no step")?.to_string();
    let lines: Vec<_> = read.lines().filter(|line| line.starts_with('[')).collect();
    assert_eq!(lines.len(), 6, "{read}");
    assert_eq!(lines[0], "[before] grep -rn workflow docs");
    assert_eq!(lines[2], "[there] git push origin lint");
    assert_eq!(lines[5], "[after] done");
    assert_eq!(steps.at(ID, "gone"), None);
    Ok(())
}

/// Breaks: look for a step in the session's own transcript alone, which another conversation took the place of, or which is
/// gone; or give each of several steps, sought at once, what stands around another.
#[test]
fn a_step_is_found_in_a_conversation_that_no_chat_holds() -> Outcome {
    let member = Member::new()?;
    let transcripts = member.transcripts();
    let own = member.projects().join(format!("-w/{ID}.jsonl"));
    let row = transcripts.stored.join("developer/work/T-0001");
    fs::create_dir_all(&row)?;
    let bell = SESSION.replace("rejected", "other");
    fs::write(
        row.join("Bell.jsonl"),
        bell.replace("origin lint", "origin bell"),
    )?;
    fs::rename(&own, row.join("Menu.jsonl"))?;
    for text in [None, Some(SESSION.replace("rejected", "newer"))] {
        if let Some(text) = text {
            fs::write(&own, text)?;
        }
        let sought = ["rejected", "other", "echoed", "gone"].map(|entry| (ID, entry));
        let steps = Steps::of(&transcripts, sought)?;
        for (entry, there) in [("rejected", "lint"), ("other", "bell")] {
            let read = steps.at(ID, entry).ok_or("no step")?.to_string();
            let there = format!("[there] git push origin {there}");
            assert!(read.contains(&there), "{read}");
        }
        assert!(steps.at(ID, "echoed").is_some());
        assert_eq!(steps.at(ID, "gone"), None);
    }
    Ok(())
}

/// What another call held that the member may not see is left out, at the place itself and beside it: the event's words
/// come in lower case, so the whole text is asked.
#[test]
fn a_place_with_a_credential_or_a_closed_task_is_left_out() -> Outcome {
    let member = Member::new()?;
    let token = format!("ghp_{}", "a1B2c3D4e5F6".repeat(3));
    for (held, why) in [
        (token.as_str(), "credential"),
        (concat!("AKIA", "IOSFODNN7EXAMPLE"), "credential"),
        ("/work/.tasks/T-0008/plan.md", "names T-0008"),
    ] {
        for before in ["git push origin lint", "[remote rejected] lint"] {
            let session = SESSION.replace(before, &format!("{before} {held}"));
            assert!(session.contains(held), "{before}");
            fs::write(
                member.home.path().join(format!("projects/-w/{ID}.jsonl")),
                session,
            )?;
            let told = member.propose(GOOD, false)?;
            assert!(
                !told.to_lowercase().contains(&held.to_lowercase()),
                "{told}"
            );
            assert!(told.contains(why) && told.contains("at 1 of"), "{told}");
        }
    }
    Ok(())
}

/// One entry holds the answers of calls made at once: each of them is read.
#[test]
fn a_step_holds_every_answer_of_its_entry() -> Outcome {
    let member = Member::new()?;
    let session = SESSION.replace(r#""uuid":"echoed""#, r#""uuid":"rejected""#);
    fs::write(
        member.home.path().join(format!("projects/-w/{ID}.jsonl")),
        session,
    )?;
    let steps = Steps::of(&member.transcripts(), [(ID, "rejected")])?;
    let said = steps.at(ID, "rejected").ok_or("no step")?.to_string();
    assert!(
        said.contains("remote rejected") && said.contains("the workflow goes apart"),
        "{said}"
    );
    Ok(())
}
