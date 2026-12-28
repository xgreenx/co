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
        Mutex,
    },
    time::Duration,
};

/// How long all texts of one request may take: each that ends its reader has another one started. Whoever asks waits a minute
/// in all.
pub const READ: Duration = Duration::from_secs(45);

/// Gives a reader of one request's texts, whose time begins with it.
type Makes = dyn Fn() -> Result<Reader, FenceError> + Send + Sync;

/// Reads the texts of such requests, one request's at a time.
pub struct Guests {
    makes: Box<Makes>,
    turn: Mutex<()>,
}

impl fmt::Debug for Guests {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guests").finish_non_exhaustive()
    }
}

impl Guests {
    /// Those that the readers read which `makes` gives, one for each request.
    pub fn by(
        makes: impl Fn() -> Result<Reader, FenceError> + Send + Sync + 'static,
    ) -> Guests {
        Guests {
            makes: Box::new(makes),
            turn: Mutex::default(),
        }
    }

    /// What `read` gives with the reader of one request, once that of no other reads.
    pub(crate) fn one<T>(
        &self,
        read: impl FnOnce(&Reader) -> T,
    ) -> Result<T, FenceError> {
        let turn = self.turn.lock().whole();
        let read = (self.makes)().map(|reader| read(&reader));
        drop(turn);
        read
    }
}

/// An answer whose texts somebody outside the company may have written.
pub(crate) trait FromOutside {
    /// It with each of them cut: the files, what is found in them, and why one was not read.
    fn cut(self) -> Self;
}

impl FromOutside for Gap {
    fn cut(mut self) -> Gap {
        let (Gap::NotYet(why) | Gap::Tool(why) | Gap::Author(why)) = &mut self;
        why.cut_says();
        self
    }
}

impl FromOutside for Linted {
    fn cut(mut self) -> Linted {
        for found in &mut self.finds {
            found.file.cut();
            found.find.key.cut_says();
            found.find.says.cut_says();
        }
        for line in &mut self.by_hand {
            line.cut_says();
        }
        for gaps in self.looks.values_mut() {
            let mut cut: BTreeMap<String, Gap> = BTreeMap::new();
            for (mut file, gap) in mem::take(gaps) {
                file.cut();
                let gap = gap.cut();
                // Two names may be one once they are cut. The gap stays that nobody lets pass.
                if !matches!(cut.get(&file), Some(Gap::Author(_) | Gap::NotYet(_))) {
                    cut.insert(file, gap);
                }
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
