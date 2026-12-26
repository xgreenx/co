//! What a person typed into a member's conversations, read past each transcript's place.

use std::{
    collections::{
        HashMap,
        hash_map::Entry,
    },
    io,
    path::PathBuf,
};

use crate::{
    place::Place,
    prompt::Prompted,
    transcript::Transcript,
};

/// What a person typed into transcripts past each one's place, oldest first, each prompt once, and where each read
/// stopped. A line that does not parse is passed over.
pub struct Typed {
    /// The prompts with words.
    pub prompts: Vec<Prompted>,
    /// Where each read stopped; none for a transcript removed before its first read.
    pub reached: HashMap<PathBuf, Place>,
}

impl Typed {
    /// What a person typed into `transcripts` past each one's place in `places`, the whole of one with none. `co` is
    /// the path of the `co` command a summons names.
    pub fn past(
        transcripts: &[Transcript],
        places: &HashMap<PathBuf, Place>,
        co: &str,
    ) -> io::Result<Self> {
        let mut found: HashMap<String, Prompted> = HashMap::new();
        let mut reached = HashMap::new();
        for transcript in transcripts {
            let read = transcript.prompted(co, places.get(transcript.path()))?;
            for prompted in read.typed() {
                if let Entry::Vacant(vacant) = found.entry(prompted.uuid.clone()) {
                    vacant.insert(prompted.clone());
                }
            }
            if let Some(place) = read.place {
                reached.insert(transcript.path().to_owned(), place);
            }
        }
        let mut prompts: Vec<Prompted> = found.into_values().collect();
        prompts.sort_by(|one, other| (one.at, &one.uuid).cmp(&(other.at, &other.uuid)));
        Ok(Self { prompts, reached })
    }
}
