//! What a run that switches the guards of a contract off in turn told of them.

use co_run::{
    Heard,
    InTurn,
    What,
};

/// What the tests noticed of each guard that a run switched off.
#[derive(Debug)]
pub struct TriedGuards<'w> {
    turn: &'w InTurn,
    /// Of each guard, in their order; empty where the run ended before the first.
    pub heard: Vec<Heard>,
    /// Which tests may hold a guard that none misses all the same, a text for each reason.
    pub unheard: Vec<String>,
}

impl TriedGuards<'_> {
    /// By the `log` of the run `what`; none where it had no guards, or told nothing of them.
    pub fn of<'w>(what: &'w What, log: &str) -> Option<TriedGuards<'w>> {
        let turn = what.in_turn.as_ref()?;
        let heard = turn.heard(log)?;
        let left_out = InTurn::left_out(log);
        let sets = turn.sets.iter().map(String::as_str).filter(|path| {
            let file = path
                .strip_prefix(&*what.folder.to_string_lossy())
                .map_or(*path, |file| file.trim_start_matches('/'));
            InTurn::may_have_run(log, file)
        });
        let sets: Vec<&str> = sets.collect();
        let unheard = [
            (left_out.join(", "), "fail with every guard on too"),
            (sets.join(", "), "set the block, where each guard stands"),
        ];
        let unheard = unheard.into_iter().filter(|(tests, _)| !tests.is_empty());
        Some(TriedGuards {
            turn,
            heard,
            unheard: unheard
                .map(|(tests, why)| format!("{tests} {why}"))
                .collect(),
        })
    }

    /// The guards that no test missed, by their names, or by their words in a run that names none.
    pub fn missed(&self) -> impl Iterator<Item = &str> {
        let missed = |(index, heard): (usize, &Heard)| {
            let name = || self.turn.names.get(index).or(self.turn.words.get(index));
            (*heard == Heard::Missed).then(name).flatten()
        };
        self.heard
            .iter()
            .enumerate()
            .filter_map(missed)
            .map(String::as_str)
    }

    /// How many guards were not tried to the end.
    pub fn untried(&self) -> usize {
        self.heard
            .iter()
            .filter(|one| **one == Heard::Unsure)
            .count()
    }
}
