//! The lints over the texts of a request from outside the company, which a fence holds, and their answer without what a text
//! of it could do to its reader.

use co_callers::{
    Alone,
    Bounds,
    Cut as _,
    FenceError,
};
use co_core::{
    Done,
    RunError,
    System,
    Whole as _,
};
use co_lints::{
    Answers,
    Gap,
    LintName,
    Linted,
    Reader,
};
use std::{
    collections::BTreeMap,
    fmt,
    mem,
    path::Path,
    sync::{
        Arc,
        Condvar,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};
use thiserror::Error;

/// How long all texts of one request may take, the wait for their turn counted in: each that ends its reader has another one
/// started. Whoever asks waits a minute in all.
pub const READ: Duration = Duration::from_secs(45);

/// What is said of a file whose path another one may be shown by.
const ANOTHER: &str = "its path has a sign that is left out here, or is too long, so another file may stand under this name: its author gives it a plain one";

/// Gives a reader of one request's texts for so long, which begins with it.
type Makes = dyn Fn(Duration) -> Result<Reader, FenceError> + Send + Sync;

/// Why the texts of a request had no reader.
#[derive(Debug, Error)]
pub(crate) enum NoReader {
    /// Those of others took all of its time.
    #[error("the texts of another change are read first")]
    Waits,
    /// The system starts none.
    #[error(transparent)]
    Fence(#[from] FenceError),
}

/// Reads the texts of such requests, one request's at a time.
pub struct Guests {
    makes: Box<Makes>,
    /// How long each may take, its wait counted in.
    time: Duration,
    /// Whether one's are being read.
    busy: Mutex<bool>,
    /// Told when they no longer are.
    free: Condvar,
}

/// The turn of one request, which ends with it.
struct Turn<'g>(&'g Guests);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.busy.lock().whole() = false;
        self.0.free.notify_one();
    }
}

impl fmt::Debug for Guests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guests").finish_non_exhaustive()
    }
}

impl Guests {
    /// Those that the readers read which `makes` gives, one for each request, which has `time` with its wait.
    pub fn by(
        time: Duration,
        makes: impl Fn(Duration) -> Result<Reader, FenceError> + Send + Sync + 'static,
    ) -> Guests {
        Guests {
            makes: Box::new(makes),
            time,
            busy: Mutex::default(),
            free: Condvar::new(),
        }
    }

    /// The turn of one request, once no other has it, and what is left of its time.
    fn turn(&self) -> Result<(Turn<'_>, Duration), NoReader> {
        let began = Instant::now();
        let busy = self.busy.lock().whole();
        let (mut busy, _) = self
            .free
            .wait_timeout_while(busy, self.time, |busy| *busy)
            .whole();
        let left = self.time.saturating_sub(began.elapsed());
        if *busy || left.is_zero() {
            return Err(NoReader::Waits);
        }
        *busy = true;
        drop(busy);
        Ok((Turn(self), left))
    }

    /// What `read` gives with the reader of one request, once that of no other reads.
    pub(crate) fn one<T>(&self, read: impl FnOnce(&Reader) -> T) -> Result<T, NoReader> {
        let (turn, left) = self.turn()?;
        let read = (self.makes)(left).map(|reader| read(&reader));
        drop(turn);
        Ok(read?)
    }
}

/// How many finds of one lint are kept of a request from outside, and how many lines on what is done by hand: whoever writes
/// the request chooses how many there are, and one is enough to keep its merge.
const KEPT: usize = 20;
/// How many files that one lint did not read are kept by their names. A team lead lets each pass by its name, so an honest
/// large request that does not build in the fence has to fit.
const UNREAD: usize = 1000;
/// What is said of the files past them, which nobody lets pass.
const MANY: &str = "so many of its files were not read that these are not named: its author makes the request smaller";

/// An answer whose texts somebody outside the company may have written.
pub(crate) trait FromOutside {
    /// It with each of them cut: the files, what is found in them, and why one was not read. Nobody lets a file pass that is
    /// not shown by its whole path. Of what each lint finds the first [`KEPT`] stay, and of the files that it did not read the
    /// first [`UNREAD`]: how many more there are is said.
    fn cut(self) -> Self;
}

impl FromOutside for Gap {
    fn cut(mut self) -> Gap {
        let (Gap::NotYet(why) | Gap::Base(why) | Gap::Tool(why) | Gap::Author(why)) =
            &mut self;
        why.cut_says();
        self
    }
}

impl FromOutside for Linted {
    fn cut(mut self) -> Linted {
        let mut found: BTreeMap<LintName, usize> = BTreeMap::new();
        self.finds.retain(|one| {
            let count = found.entry(one.lint.clone()).or_default();
            *count += 1;
            *count <= KEPT
        });
        let lines = self.by_hand.len();
        self.by_hand.truncate(KEPT);
        if lines > KEPT {
            self.by_hand.push(format!(
                "{} more lines like these are not shown",
                lines - KEPT
            ));
        }
        let more = found.into_iter().filter(|(_, count)| *count > KEPT);
        self.by_hand.extend(more.map(|(lint, count)| {
            format!(
                "{lint} finds {} more places, which are not shown",
                count - KEPT
            )
        }));
        for found in &mut self.finds {
            let path = found.file.clone();
            found.file.cut();
            if found.file != path {
                // First, so that the cut of a long sentence leaves it.
                found.find.says.insert_str(0, &format!("{ANOTHER}; "));
            }
            found.find.key.cut_says();
            found.find.says.cut_says();
        }
        for line in &mut self.by_hand {
            line.cut_says();
        }
        for gaps in self.looks.values_mut() {
            let mut cut: BTreeMap<String, Gap> = BTreeMap::new();
            for (path, gap) in mem::take(gaps) {
                let mut file = path.clone();
                file.cut();
                let gap = match gap {
                    Gap::Tool(_) | Gap::Base(_) if file != path => {
                        Gap::Author(ANOTHER.to_owned())
                    }
                    gap => gap.cut(),
                };
                // Two names may be one once they are cut. The gap stays that nobody lets pass.
                if !matches!(cut.get(&file), Some(Gap::Author(_) | Gap::NotYet(_))) {
                    cut.insert(file, gap);
                }
            }
            let first = cut.keys().nth(UNREAD).cloned();
            if let Some(rest) = first.map(|first| cut.split_off(&first)) {
                let name = format!("{} more files", rest.len());
                let all = |is: fn(&Gap) -> bool| rest.values().all(is);
                let gap = if all(|gap| matches!(gap, Gap::NotYet(_))) {
                    Gap::NotYet(MANY.to_owned())
                } else if all(|gap| matches!(gap, Gap::Base(_))) {
                    Gap::Base(MANY.to_owned())
                } else {
                    Gap::Author(MANY.to_owned())
                };
                cut.insert(name, gap);
            }
            *gaps = cut;
        }
        self
    }
}

/// The program that reads them.
#[derive(Debug)]
pub struct GuestTexts(Alone);

impl GuestTexts {
    /// The reader of one request's texts by `program` with its words, for `time` from now on. The fence's own folder is
    /// `folder`, one reader's at a time.
    pub fn reader(
        folder: &Path,
        program: (&Path, Vec<String>),
        time: Duration,
    ) -> Result<Reader, FenceError> {
        let bounds = Bounds {
            time,
            ..Bounds::default()
        };
        let alone = Alone::of(folder, program, bounds, &System::default())?;
        Ok(Reader(Arc::new(GuestTexts(alone))))
    }
}

impl Answers for GuestTexts {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        self.0.run(files, &System::default())
    }
}
