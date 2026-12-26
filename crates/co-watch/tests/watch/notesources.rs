//! The note sources duty: which shown notes go back to their reader when the file they rest on changes.

use std::{
    error::Error,
    slice,
    sync::Arc,
};

use co_core::{
    Approvals,
    At,
    Build,
    Config,
    NoteId,
    StaffLimits,
    WATCHER,
};
use co_fixtures::{
    github::FakeGitHub,
    settings::settings,
    store::Clones,
};
use co_ledger::{
    Signature,
    notes::{
        Form,
        Move,
        Moving,
        Needed,
        Notes,
        Place,
        Source,
        State,
        Topic,
        Without,
    },
};
use co_store::store::{
    Store,
    Writers,
};
use co_watch::{
    duty::Duty,
    notesources::{
        NoteSources,
        SourcesTold,
    },
};
use jiff::Timestamp;

type Outcome = Result<(), Box<dyn Error>>;

const NOW: &str = "2026-12-22T14:00:00+00:00";
const REPO: &str = "ada/company";
const PATH: &str = "docs/flow.md";
const QUOTE: &str = "a hold is written with what ends it";

/// A store with one shown note on [`QUOTE`] in [`PATH`], and GitHub's files.
struct Desk {
    store: Arc<Store>,
    github: FakeGitHub,
    told: SourcesTold,
    note: NoteId,
    _clones: Clones,
}

impl Desk {
    fn open() -> Result<Desk, Box<dyn Error>> {
        let clones = Clones::open();
        let store = Arc::new(clones.store(&clones.clone("main"), Writers::Any));
        let note = Desk::shown(&store, PATH)?;
        Ok(Desk {
            store,
            github: FakeGitHub::new(),
            told: SourcesTold::default(),
            note,
            _clones: clones,
        })
    }

    fn approvals() -> Result<Approvals, Box<dyn Error>> {
        Ok(Config::load(&Build::compiled())?.approvals)
    }

    /// A shown note on [`QUOTE`] in `path`.
    fn shown(store: &Store, path: &str) -> Result<NoteId, Box<dyn Error>> {
        let form = Form {
            text: "Write what ends a hold.".parse()?,
            needed: Needed::Topic(Topic {
                topic: "holds".into(),
                question: "What does a hold need?".into(),
            }),
            program: None,
            without: Without::Harm(Place {
                session: "local_dev".into(),
                entry: "e1".into(),
                quote: "waited".into(),
            }),
            source: Source::File {
                repository: REPO.parse().expect("a repo"),
                path: path.into(),
                quote: QUOTE.into(),
            },
            touches: Vec::new(),
            roles: vec!["developer".into()],
            repositories: Vec::new(),
            learned_in: None,
        };
        let now: At = NOW.parse()?;
        let (added, line) = Notes::of(store)?.add(
            form.checked(&Desk::approvals()?)?,
            "dev-1",
            None,
            now,
        )?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Desk::moved(
            store,
            added.note.id,
            Move::Live {
                topic: None,
                found: None,
                text: None,
            },
        )?;
        Ok(added.note.id)
    }

    fn moved(store: &Store, id: NoteId, to: Move) -> Outcome {
        let (_, line) = Notes::of(store)?.move_to(
            id,
            Moving {
                to,
                because: "read",
            },
            Signature {
                by: "reader",
                at: NOW.parse()?,
            },
            &Desk::approvals()?,
        )?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Ok(())
    }

    /// The file holds `text` from now on, or is gone.
    fn file(&mut self, text: Option<&str>) {
        let at = (REPO.to_owned(), PATH.to_owned(), "HEAD".to_owned());
        match text {
            Some(text) => self.github.texts.insert(at, text.to_owned()),
            None => self.github.texts.remove(&at),
        };
    }

    /// One pass, which tells nobody; where the note stands after it.
    fn pass(&mut self) -> Result<State, Box<dyn Error>> {
        let mut duty = NoteSources {
            store: Arc::clone(&self.store),
            github: Arc::new(std::mem::take(&mut self.github)),
            settings: settings(StaffLimits::default()),
        };
        let tells = duty.pass(&mut self.told, NOW.parse::<Timestamp>()?);
        self.github = Arc::into_inner(duty.github).expect("the duty's GitHub");
        assert!(tells?.is_empty(), "the reader finds the note by itself");
        Ok(Notes::of(&*self.store)?.note(self.note)?.state)
    }
}

/// Breaks: compare the words with their line breaks, and a rewrapped file sends every note back; move none, and a note
/// on words its file dropped is shown on.
#[test]
fn a_note_goes_back_once_its_words_left_the_file() -> Outcome {
    let mut desk = Desk::open()?;
    desk.file(Some("Rules.\nA hold is written\n  with what ends it."));
    assert_eq!(desk.pass()?, State::Live);
    desk.file(Some("A hold needs no end."));
    assert_eq!(desk.pass()?, State::Waiting);
    let notes = Notes::of(&*desk.store)?;
    let moved = notes.note(desk.note)?.moved.as_ref().expect("a move");
    assert_eq!(
        (moved.by.as_str(), moved.because.as_str()),
        (
            WATCHER,
            "docs/flow.md in ada/company no longer holds the words it quotes"
        )
    );
    Ok(())
}

/// Break: a file that is gone taken for one that does not read.
#[test]
fn a_note_goes_back_once_its_file_is_gone() -> Outcome {
    let mut desk = Desk::open()?;
    desk.file(None);
    assert_eq!(desk.pass()?, State::Waiting);
    Ok(())
}

/// Break: a read that failed taken for a file that is gone, and a GitHub outage sends every note back.
#[test]
fn a_file_that_does_not_read_moves_nothing() -> Outcome {
    let mut desk = Desk::open()?;
    desk.github.fail_after = Some(0);
    assert_eq!(desk.pass()?, State::Live);
    assert_eq!(desk.told, SourcesTold::default());
    Ok(())
}

/// Breaks: send a note back at every pass, and it never stays with the members its reader shows it to; never forget
/// it, and the next loss goes unseen.
#[test]
fn a_note_its_reader_kept_goes_back_only_at_the_next_loss() -> Outcome {
    let mut desk = Desk::open()?;
    desk.file(None);
    desk.pass()?;
    Desk::moved(
        &desk.store,
        desk.note,
        Move::Live {
            topic: None,
            found: None,
            text: None,
        },
    )?;
    assert_eq!(desk.pass()?, State::Live);
    desk.file(Some(QUOTE));
    assert_eq!(desk.pass()?, State::Live);
    desk.file(None);
    assert_eq!(desk.pass()?, State::Waiting);
    Ok(())
}
