//! `page.stumble`: the faults that the owner's page met in a browser, told to a member once for each place.

use std::{
    collections::BTreeSet,
    fmt,
    fs,
    io,
    num::NonZeroU32,
    path::{
        Path,
        PathBuf,
    },
    sync::Mutex,
};

use co_core::{
    Build,
    Refusal,
    Replace as _,
    Sha,
    ShortSha as _,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::{
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_shown::PageFile;
use serde::{
    Deserialize,
    Serialize,
};

/// The most places told of one commit's page.
const PLACES: usize = 10;
/// The most of them that are slow presses, so that these leave room for an error.
const SLOW: usize = 2;
/// The file in the daemon's own folder that keeps what was told.
const TOLD: &str = "stumbles-told.json";

/// `page.stumble`: what one browser met.
pub struct StumbleRoute;

impl Route for StumbleRoute {
    const NAME: &'static str = "page.stumble";
    type Ask = Stumbled;
    type Answer = ();
}

/// The faults one browser met in the page of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stumbled {
    /// The commit of the page.
    pub commit: Sha,
    /// What draws pages in that browser; none for one that names none.
    pub engine: Option<Engine>,
    /// Each fault.
    pub stumbles: Vec<Stumble>,
}

/// A fault of the page, counted by its place. No field takes a text of the page's or of the owner's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stumble {
    /// An error that nothing caught.
    Error {
        /// Its name, where it is one of the language's own.
        name: Option<ErrorName>,
        /// Where it was thrown; none outside the page's own scripts.
        at: Option<Spot>,
        /// How often.
        times: NonZeroU32,
    },
    /// A promise that failed and that nothing caught.
    Promise {
        /// The name of its error, where it is one of the language's own.
        name: Option<ErrorName>,
        /// Where that was thrown; none outside the page's own scripts.
        at: Option<Spot>,
        /// How often.
        times: NonZeroU32,
    },
    /// The browser took the space's drawing away.
    Picture {
        /// How often.
        times: NonZeroU32,
    },
    /// A press that waited long for its answer.
    Slow {
        /// Which.
        press: Pressed,
        /// The longest wait, in milliseconds.
        ms: u32,
        /// How often.
        times: NonZeroU32,
    },
    /// A press that got no answer.
    Unanswered {
        /// Which.
        press: Pressed,
        /// The form of its word, for one that holds a word.
        says: Option<Says>,
        /// What came instead.
        why: Why,
        /// How often.
        times: NonZeroU32,
    },
}

/// What came in place of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The server could not read what the page sent.
    Unfit,
    /// The server said that it has none.
    Unserved,
    /// Nothing, for as long as the page waits.
    Late,
    /// Nothing: the connection broke, or none was made.
    Lost,
}

/// A form of a [`Word`](co_messages::word::Word), by its name there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "each is a form of `Word`, described there")]
pub enum Says {
    Answer,
    AskBack,
    Task,
    Line,
    About,
    Staff,
    Assign,
    Free,
    Orbit,
    RowOrbit,
    Cancel,
    PlaceTask,
    PlaceRow,
    SetRow,
    UnsetRow,
    Stop,
    GoOn,
    Later,
    Pause,
    Quiet,
    Undo,
    ToLead,
}

/// A place in a script of the page.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// The script, by its path from the page's folder.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub column: u32,
}

/// The names JavaScript gives its own errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[expect(missing_docs, reason = "each is the language's own name")]
pub enum ErrorName {
    AggregateError,
    Error,
    EvalError,
    RangeError,
    ReferenceError,
    SyntaxError,
    TypeError,
    URIError,
}

/// A press by the word it is sent with: one for each kind of [`Sent`](co_messages::button::Sent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "each is a kind of `Sent`, described there")]
pub enum Pressed {
    Ask,
    Word,
    Press,
    PressList,
    GoOn,
    Skip,
    TakeBack,
    FreeDisk,
    MeasureDisk,
    Docker,
    SelfMerge,
    Seen,
    End,
}

/// What draws pages in a browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    /// Safari's, and every browser's on an iPhone.
    WebKit,
    /// Chrome's, Edge's and Brave's.
    Chromium,
    /// Firefox's.
    Firefox,
}

impl Engine {
    /// The engine a browser names in its `User-Agent`; none where it names none of these.
    pub fn named(agent: &str) -> Option<Engine> {
        // Chromium names WebKit too, so WebKit is what is left.
        [
            ("Firefox/", Engine::Firefox),
            ("Chrome/", Engine::Chromium),
            ("AppleWebKit/", Engine::WebKit),
        ]
        .into_iter()
        .find_map(|(word, engine)| agent.contains(word).then_some(engine))
    }
}

/// What makes two faults the same one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Place {
    Error(Option<ErrorName>, Option<Spot>),
    Promise(Option<ErrorName>, Option<Spot>),
    Picture,
    Slow(Pressed),
    Unanswered(Pressed, Option<Says>, Why),
}

impl From<&Stumble> for Place {
    fn from(stumble: &Stumble) -> Place {
        match stumble {
            Stumble::Error { name, at, .. } => Place::Error(*name, at.clone()),
            Stumble::Promise { name, at, .. } => Place::Promise(*name, at.clone()),
            Stumble::Picture { .. } => Place::Picture,
            Stumble::Slow { press, .. } => Place::Slow(*press),
            Stumble::Unanswered {
                press, says, why, ..
            } => Place::Unanswered(*press, *says, *why),
        }
    }
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Spot { file, line, column } = self;
        write!(f, "{file}:{line}:{column}")
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::Unfit => "the server could not read it",
            Why::Unserved => "the server had none",
            Why::Late => "none came in time",
            Why::Lost => "the connection broke",
        })
    }
}

impl fmt::Display for Stumble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let times = match self {
            Stumble::Error { name, at, times } | Stumble::Promise { name, at, times } => {
                f.write_str(match self {
                    Stumble::Promise { .. } => "failed promise",
                    _ => "error",
                })?;
                if let Some(name) = name {
                    write!(f, " {name:?}")?;
                }
                if let Some(at) = at {
                    write!(f, " at {at}")?;
                }
                times
            }
            Stumble::Picture { times } => {
                f.write_str("lost drawing of the space")?;
                times
            }
            Stumble::Slow { press, ms, times } => {
                write!(f, "slow answer to {press:?}, up to {ms} ms")?;
                times
            }
            Stumble::Unanswered {
                press,
                says,
                why,
                times,
            } => {
                write!(f, "no answer to {press:?}")?;
                if let Some(says) = says {
                    write!(f, " of {says:?}")?;
                }
                write!(f, ", {why}")?;
                times
            }
        };
        write!(f, " ×{times}")
    }
}

/// The places told of a commit's page.
#[derive(Clone, Serialize, Deserialize)]
struct Told {
    commit: Sha,
    places: BTreeSet<Place>,
}

impl Told {
    /// Adds the place of `stumble`; false where it stands there already or no more are told.
    fn adds(&mut self, stumble: &Stumble) -> bool {
        let place = Place::from(stumble);
        let slow = |place: &Place| matches!(place, Place::Slow(_));
        let slows = self.places.iter().filter(|told| slow(told)).count();
        let room = self.places.len() < PLACES && (!slow(&place) || slows < SLOW);
        room && self.places.insert(place)
    }
}

/// The `page.stumble` route's handler: the watcher's notice to whom `page.toml` names, for each place of a commit's page
/// that was not told before. It keeps them in a file of the daemon's own, so a restarted daemon tells none again.
pub struct Stumbles {
    build: Build,
    sends: WatcherSends,
    path: PathBuf,
    told: Mutex<Option<Told>>,
}

impl Stumbles {
    /// The handler that reads whom to tell from `build` at each ask, sends by `sends` and keeps what it told in the folder
    /// `state`.
    pub fn of(build: Build, sends: WatcherSends, state: &Path) -> Stumbles {
        let path = state.join(TOLD);
        let told = fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        Stumbles {
            build,
            sends,
            path,
            told: Mutex::new(told),
        }
    }

    fn keep(&self, told: &Told) -> io::Result<()> {
        self.path.replace_with(&serde_json::to_vec(told)?)
    }
}

impl Serves for Stumbles {
    type Route = StumbleRoute;
    type Error = Refusal;

    fn serve(&self, stumbled: Stumbled) -> Result<(), Refusal> {
        let Some(address) = PageFile::stumbles(&self.build)? else {
            return Ok(());
        };
        let Stumbled {
            commit,
            engine,
            stumbles,
        } = stumbled;
        let mut held = self.told.lock().whole();
        let mut told = held
            .clone()
            .filter(|told| told.commit == commit)
            .unwrap_or_else(|| Told {
                commit: commit.clone(),
                places: BTreeSet::new(),
            });
        let new: Vec<String> = stumbles
            .iter()
            .filter(|stumble| told.adds(stumble))
            .map(|stumble| format!("\n- {stumble}"))
            .collect();
        if new.is_empty() {
            return Ok(());
        }
        let engine = engine
            .map(|engine| format!(" in {engine}"))
            .unwrap_or_default();
        let last = match told.places.len() {
            PLACES => "\nNo further place of this commit is told.",
            _ => "",
        };
        let text = format!(
            "The owner's page of commit {} stumbled{engine} where it had not before:{}\nThe log of `co page` has every report.{last}",
            commit.short_sha(),
            new.concat()
        );
        self.sends.send(&address, &text, true, Wake::Now)?;
        if let Err(error) = self.keep(&told) {
            tracing::warn!(path = %self.path.display(), %error, "co daemon: page.stumble: a restarted daemon tells it again");
        }
        *held = Some(told);
        Ok(())
    }
}
