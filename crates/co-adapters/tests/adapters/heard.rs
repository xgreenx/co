//! What a launcher hears of a vendor's recorded output.

use std::{
    fs,
    path::Path,
};

use co_adapters::{
    Adapter,
    Counted,
    Ended,
    Heard,
    Output,
};

/// What the launcher heard, as tests compare it.
#[derive(Debug, PartialEq)]
pub(crate) enum Got {
    Started(String),
    Ended(Ended),
    Finished(String),
    SignedOut,
    Unread(String),
    Lost,
}

impl Got {
    /// `heard`, comparable.
    pub(crate) fn of(heard: Heard) -> Got {
        match heard {
            Heard::Started(conversation) => Got::Started(conversation.0),
            Heard::Ended(ended) => Got::Ended(ended),
            Heard::Finished(conversation) => Got::Finished(conversation.0),
            Heard::SignedOut => Got::SignedOut,
            Heard::Unread(line) => Got::Unread(line),
            Heard::Lost => Got::Lost,
        }
    }
}

/// A vendor's adapter that reads its own recordings.
pub(crate) trait Recorded {
    /// Every line of each file of the vendor's folder of recordings, in turn, as the launcher hears it.
    fn hear(&mut self, files: &[(Output, &str)]) -> Vec<Got>;

    /// What the lines of a recorded standard output count.
    fn count(&self, file: &str) -> Vec<Counted>;
}

impl Recorded for dyn Adapter {
    fn hear(&mut self, files: &[(Output, &str)]) -> Vec<Got> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(self.vendor().to_string());
        let mut got = Vec::new();
        for (from, file) in files {
            let text = fs::read_to_string(folder.join(file)).expect("a recording");
            got.extend(
                text.lines()
                    .filter_map(|line| self.heard(*from, line))
                    .map(Got::of),
            );
        }
        got
    }

    fn count(&self, file: &str) -> Vec<Counted> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(self.vendor().to_string())
            .join(file);
        let text = fs::read_to_string(path).expect("a recording");
        text.lines().filter_map(|line| self.counted(line)).collect()
    }
}
