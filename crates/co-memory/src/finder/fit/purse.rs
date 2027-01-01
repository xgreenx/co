//! What the looks of a day cost, and the most that they may.

use std::{
    fs,
    io,
    path::PathBuf,
    sync::Mutex,
};

use co_core::{
    IfThere as _,
    Replace as _,
    Whole as _,
};
use co_sys::OwnFolder as _;
use jiff::civil::Date;
use serde::{
    Deserialize,
    Serialize,
};

/// What was paid on a day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Paid {
    day: Date,
    dollars: f64,
}

/// The dollars of the day's looks, in a file that outlives the daemon.
#[derive(Debug)]
pub struct Purse {
    path: PathBuf,
    turn: Mutex<()>,
}

impl Purse {
    /// The file's name in the daemon's state folder.
    pub const FILE: &str = "memory-looks-paid.json";

    /// That of the file at `path`.
    pub fn at(path: PathBuf) -> Purse {
        Purse {
            path,
            turn: Mutex::default(),
        }
    }

    /// Takes `dollars` for a look that begins on `day`, where the day's looks with it cost no more than `most`. Whether it did. What
    /// a look did not spend comes back by [`Purse::returns`]; one that never tells has spent all of it.
    pub fn takes(&self, day: Date, dollars: f64, most: f64) -> io::Result<bool> {
        let turn = self.turn.lock().whole();
        let paid = self.paid(day)? + dollars;
        if paid > most {
            return Ok(false);
        }
        self.keep(Paid { day, dollars: paid })?;
        drop(turn);
        Ok(true)
    }

    /// Gives back `dollars` of what was taken on `day`, or takes more where a look cost more; nothing once another day began.
    pub fn returns(&self, day: Date, dollars: f64) -> io::Result<()> {
        let turn = self.turn.lock().whole();
        let Some(paid) = self.read()?.filter(|paid| paid.day == day) else {
            return Ok(());
        };
        let dollars = (paid.dollars - dollars).max(0.0);
        let kept = self.keep(Paid { day, dollars });
        drop(turn);
        kept
    }

    /// What the looks of `day` cost so far.
    fn paid(&self, day: Date) -> io::Result<f64> {
        let paid = self.read()?.filter(|paid| paid.day == day);
        Ok(paid.map_or(0.0, |paid| paid.dollars))
    }

    fn read(&self) -> io::Result<Option<Paid>> {
        let held = fs::read(&self.path).if_there()?;
        let paid = held.map(|bytes| serde_json::from_slice(&bytes));
        paid.transpose().map_err(io::Error::other)
    }

    fn keep(&self, paid: Paid) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            folder.make_own()?;
        }
        self.path.replace_with(&serde_json::to_vec(&paid)?)
    }
}
