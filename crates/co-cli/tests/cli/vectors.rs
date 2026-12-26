//! Whose model gives a command its vectors.

use std::cell::Cell;
use std::error::Error;
use std::time::Duration;

use co_cli::cmd::ledger::vectors::{Lent, VectorsRoute};
use co_core::daemon::{Daemon, Reply, Route as _, Unanswered};
use co_memory::search::WIDTH;
use co_memory::{Encodes, SearchError};
use serde_json::value::{RawValue, to_raw_value};

/// A model whose every vector is one number over and over; it counts the texts it was given.
struct Same {
    number: f32,
    texts: Cell<usize>,
}

impl Same {
    fn of(number: f32) -> Same {
        Same {
            number,
            texts: Cell::default(),
        }
    }
}

impl Encodes for Same {
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        self.texts.set(self.texts.get() + texts.len());
        Ok(vec![self.number; texts.len() * WIDTH])
    }
}

/// A daemon that gives every ask this answer.
struct Says(Reply<Vec<f32>>);

impl Daemon for Says {
    fn ask_line(&self, route: &str, _: &RawValue, _: Duration) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, VectorsRoute::NAME);
        Ok(to_raw_value(&self.0)?)
    }
}

/// Breaks, each in turn: load the command's own model beside an answer of the daemon; take an answer of another length;
/// or give up where the daemon refuses.
#[test]
fn a_command_reads_texts_itself_only_where_the_daemon_gives_no_vectors() -> Result<(), Box<dyn Error>> {
    let third = 1.0_f32 / 3.0;
    let whole = vec![third; 2 * WIDTH];
    for (reply, number, own) in [
        (Reply::Answer(whole), third, 0),
        (Reply::Answer(vec![third; WIDTH]), 0.5, 2),
        (Reply::Refused("no route notes.vectors".to_owned()), 0.5, 2),
    ] {
        let lent = Lent {
            daemon: &Says(reply),
            own: Same::of(0.5),
        };
        assert_eq!(lent.encode(&["one", "two"])?, vec![number; 2 * WIDTH]);
        assert_eq!(lent.own.texts.get(), own);
    }
    Ok(())
}
