//! What went wrong in a running daemon, a typed line each in one file of its state, beside its log for people. A look at
//! a new version reads it.

use std::{
    collections::BTreeSet,
    fmt::{
        self,
        Write as _,
    },
    fs::{
        self,
        File,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    panic,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        LazyLock,
        Mutex,
        OnceLock,
    },
};

use co_core::{
    IfThere as _,
    Replace as _,
    Whole as _,
    pattern,
};
use co_sys::OwnFolder as _;
use co_watch::{
    duty,
    state::{
        StateError,
        UNREAD,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use tracing::{
    Event,
    Level,
    Subscriber,
    field::{
        Field,
        Visit,
    },
};
use tracing_subscriber::{
    Layer,
    filter::{
        LevelFilter,
        Targets,
    },
    layer::Context,
    registry::LookupSpan,
};

/// The file in the daemon's state.
const FILE: &str = "happened.jsonl";
/// How long a line stays: a look reads those of the day before a version too.
const KEPT: SignedDuration = SignedDuration::from_hours(48);

/// A field in a line of the log, such as ` route=msg.post`.
static FIELD: LazyLock<Regex> = pattern!(r" ([a-z_][a-z0-9_.]*)=");

/// The file of this process, once it is a daemon.
static OPEN: OnceLock<Mutex<File>> = OnceLock::new();

/// One thing that happened, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Happened {
    /// When.
    pub at: Timestamp,
    /// What.
    pub what: What,
}

/// A line of the file as an older program sees one of a newer.
#[derive(Deserialize)]
struct Dated {
    at: Timestamp,
}

/// What can happen. A daemon that knows fewer kinds passes over the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// A daemon began: from here on the file holds all that happens to it.
    Begins,
    /// A warning of the log.
    Warning(Words),
    /// An error of the log.
    Error(Words),
    /// A thread panicked.
    Panic {
        /// The source file that it happened in.
        file: String,
        /// The duty whose turn it ended.
        duty: Option<String>,
        /// What it said, for people.
        line: String,
    },
    /// A file of the daemon's state did not read.
    Unread {
        /// The file.
        path: PathBuf,
        /// The duty whose turn read it.
        duty: Option<String>,
    },
}

/// A line of the log by the code that wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    /// The module.
    pub module: String,
    /// The names of the fields.
    pub fields: BTreeSet<String>,
    /// The duty that it is about, or whose turn wrote it.
    pub duty: Option<String>,
    /// The error that it names.
    pub cause: Option<String>,
    /// The whole line, for people.
    pub line: String,
}

impl Happened {
    /// All that the daemon whose state is `state` wrote down, oldest first; nothing where none of this version ran. A line
    /// of a kind that this program does not know is passed over.
    pub fn all(state: &Path) -> io::Result<Vec<Happened>> {
        let text = fs::read(state.join(FILE)).if_there()?.unwrap_or_default();
        let lines = text.split(|byte| *byte == b'\n');
        Ok(lines
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }

    /// What the daemon that began last wrote down in `state`, from its start on; none where none has begun there since
    /// `from`, as one of a version that writes no such file.
    pub fn of_last(state: &Path, from: Timestamp) -> io::Result<Option<Vec<Happened>>> {
        let mut all = Happened::all(state)?;
        let begins = |one: &Happened| one.what == What::Begins && one.at >= from;
        Ok(all.iter().rposition(begins).map(|last| all.split_off(last)))
    }

    /// What a daemon that wrote no such file says in its `log`: each warning, each error, each panic and each state that did not
    /// read. The words between a line's module and its fields are for people alone.
    pub fn of_log(log: &str) -> Vec<Happened> {
        let mut all = Vec::new();
        let mut last = None;
        for line in log.lines() {
            let dated = line.split_once(' ').and_then(|(time, said)| {
                Some((time.parse::<Timestamp>().ok()?, said.trim_start()))
            });
            let Some((at, said)) = dated else {
                // A panic has no time of its own: it is of the line above it.
                let panicked = line.split_once(" panicked at ").zip(last);
                if let Some(((_, place), at)) = panicked {
                    let file = place.split(':').next().unwrap_or(place).to_owned();
                    let line = line.to_owned();
                    let what = What::Panic {
                        file,
                        duty: None,
                        line,
                    };
                    all.push(Happened { at, what });
                }
                continue;
            };
            last = Some(at);
            let what: fn(Words) -> What = match said.split_once(' ') {
                Some(("WARN", _)) => What::Warning,
                Some(("ERROR", _)) => What::Error,
                _ => continue,
            };
            if let Some(path) = StateError::unread(said) {
                let path = path.to_owned();
                let what = What::Unread { path, duty: None };
                all.push(Happened { at, what });
            }
            let what = what(Words::of_line(said));
            all.push(Happened { at, what });
        }
        all
    }

    /// Has this process write down in `state` what happens to it from now on: each warning, each error, each panic and each
    /// state that does not read. The lines of the last [`KEPT`] stay. The process holds the daemon's writer lock: the file is
    /// replaced, and another daemon that wrote it would go on in one without a name.
    pub fn begin(state: &Path) -> io::Result<()> {
        state.make_own()?;
        let path = state.join(FILE);
        let now = Timestamp::now();
        let text = fs::read(&path).if_there()?.unwrap_or_default();
        let kept = text.split_inclusive(|byte| *byte == b'\n').filter(|line| {
            serde_json::from_slice::<Dated>(line)
                .is_ok_and(|line| now.duration_since(line.at) < KEPT)
        });
        path.replace_with(&kept.collect::<Vec<_>>().concat())?;
        let file = OpenOptions::new().append(true).open(&path)?;
        if OPEN.set(Mutex::new(file)).is_err() {
            return Err(io::Error::other("this process writes one already"));
        }
        What::Begins.write();
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |panicked| {
            What::Panic {
                file: panicked
                    .location()
                    .map_or_else(String::new, |at| at.file().to_owned()),
                duty: duty::turning().map(str::to_owned),
                line: panicked.to_string(),
            }
            .write();
            before(panicked);
        }));
        Ok(())
    }
}

impl What {
    /// Whose turn it was, at the start of a line for people.
    pub(crate) fn turn(duty: Option<&str>) -> String {
        duty.map_or_else(String::new, |duty| format!("in the turn of {duty}: "))
    }

    /// The line for people of a state that did not read; none of anything else.
    pub(crate) fn unread(&self) -> Option<String> {
        let What::Unread { path, duty } = self else {
            return None;
        };
        let turn = What::turn(duty.as_deref());
        Some(format!("{turn}the state {} did not read", path.display()))
    }

    /// Adds it to this process's file, where it has one. A line that can't be written goes to standard error: a warning of
    /// it would come back here.
    fn write(self) {
        let Some(file) = OPEN.get() else { return };
        let at = Timestamp::now();
        let written = serde_json::to_vec(&Happened { at, what: self })
            .map_err(io::Error::other)
            .and_then(|mut line| {
                line.push(b'\n');
                file.lock().whole().write_all(&line)
            });
        if let Err(error) = written {
            writeln!(io::stderr(), "co daemon: {FILE} lacks a line: {error}").ok();
        }
    }
}

impl Words {
    /// Those of `line`, a level and what follows it.
    fn of_line(line: &str) -> Words {
        let (_, said) = line.split_once(' ').unwrap_or_default();
        let module = said.split_once(": ").map_or("", |(module, _)| module);
        let mut words = Words {
            module: module.to_owned(),
            line: line.to_owned(),
            ..Words::default()
        };
        let mut fields = FIELD.captures_iter(said).peekable();
        while let Some(field) = fields.next() {
            let (whole, [name]) = field.extract();
            let from = field.get_match().start() + whole.len();
            let to = fields
                .peek()
                .map_or(said.len(), |next| next.get_match().start());
            let value = || Some(said[from..to].to_owned());
            match name {
                "duty" => words.duty = value(),
                "error" => words.cause = value(),
                _ => {}
            }
            words.fields.insert(name.to_owned());
        }
        words
    }
}

/// Hands the daemon's file each warning, each error and each state that did not read, whatever `RUST_LOG` lets into the log.
pub fn layer<S: Subscriber + for<'a> LookupSpan<'a>>() -> impl Layer<S> {
    Writes.with_filter(
        Targets::new()
            .with_default(LevelFilter::WARN)
            .with_target(UNREAD, LevelFilter::DEBUG),
    )
}

struct Writes;

impl<S: Subscriber> Layer<S> for Writes {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if OPEN.get().is_none() {
            return;
        }
        let said = event.metadata();
        let mut read = Read::default();
        event.record(&mut read);
        let duty = read.duty.or_else(|| duty::turning().map(str::to_owned));
        let what = if said.target() == UNREAD {
            What::Unread {
                path: read.path.unwrap_or_default().into(),
                duty,
            }
        } else {
            let words = Words {
                module: said.target().to_owned(),
                fields: read.fields,
                duty,
                cause: read.cause,
                line: format!(
                    "{} {}: {}{}",
                    said.level(),
                    said.target(),
                    read.message,
                    read.rest
                ),
            };
            match *said.level() {
                Level::ERROR => What::Error(words),
                _ => What::Warning(words),
            }
        };
        what.write();
    }
}

/// The fields of an event.
#[derive(Default)]
struct Read {
    message: String,
    fields: BTreeSet<String>,
    duty: Option<String>,
    cause: Option<String>,
    path: Option<String>,
    /// Each field with its value, as a line of the log has them.
    rest: String,
}

impl Read {
    fn takes(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
            return;
        }
        self.fields.insert(field.name().to_owned());
        // A `String` takes each write.
        write!(self.rest, " {}={value}", field.name()).ok();
        match field.name() {
            "duty" => self.duty = Some(value),
            "error" => self.cause = Some(value),
            "path" => self.path = Some(value),
            _ => {}
        }
    }
}

impl Visit for Read {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.takes(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.takes(field, value.to_owned());
    }
}
