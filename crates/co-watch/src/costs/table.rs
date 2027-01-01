//! A stretch as `co costs` prints it.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
};

use super::{
    Compared,
    Cost,
    Stretch,
    compared::Middle,
};

/// The stretch, what costs the most first, and what costs clearly more than in the versions before.
pub struct Table {
    /// The stretch.
    pub stretch: Stretch,
    /// The version's first full stretch and those of the versions before, once there are some.
    pub compared: Option<Compared>,
}

/// A line of a part.
struct Line<'c>(&'c str, &'c Cost);

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Line(name, cost) = self;
        writeln!(
            f,
            "{name:<34} {:>8} {:>9.1} {:>9.1} {:>8.1} {:>9}",
            cost.turns,
            cost.own_us as f64 / 1e6,
            cost.children_us as f64 / 1e6,
            cost.read as f64 / 1e6,
            cost.programs
        )
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Stretch {
            version,
            began,
            served_ms,
            whole,
            parts,
            commands,
            refused,
            ..
        } = &self.stretch;
        writeln!(
            f,
            "co {version}, {} min from {began:.0}\n",
            served_ms / 60_000
        )?;
        writeln!(
            f,
            "{:<34} {:>8} {:>9} {:>9} {:>8} {:>9}",
            "part of the daemon", "turns", "own s", "programs s", "read MB", "programs"
        )?;
        write!(f, "{}", Line("the whole daemon", whole))?;
        write!(f, "{}", Line("of it in no part", &self.stretch.unnamed()))?;
        let mut parts: Vec<_> = parts.iter().collect();
        parts.sort_by_key(|(_, cost)| Reverse(cost.core_us()));
        for (part, cost) in parts {
            write!(f, "{}", Line(part, cost))?;
        }
        writeln!(
            f,
            "\n{:<34} {:>8} {:>9} {:>10} {:>8}",
            "command", "runs", "middle ms", "slowest ms", "refused"
        )?;
        let names: BTreeSet<&String> = commands.keys().chain(refused.keys()).collect();
        let mut commands: Vec<_> = names
            .into_iter()
            .map(|name| {
                let done = commands.get(name).map_or(&[][..], Vec::as_slice);
                let refused = refused.get(name).map_or(0, Vec::len);
                (name, done.len(), refused, Middle::of(done))
            })
            .collect();
        commands.sort_by_key(|(.., times)| Reverse((times.middle, times.slowest)));
        for (name, runs, refused, Middle { middle, slowest }) in commands {
            writeln!(
                f,
                "{name:<34} {runs:>8} {middle:>9} {slowest:>10} {refused:>8}"
            )?;
        }
        let Some(compared) = &self.compared else {
            return writeln!(
                f,
                "\nNo version before this one has eight minutes to compare with."
            );
        };
        let costlier = compared.costlier();
        let (now, before) = (&compared.now.version, compared.earlier());
        if costlier.is_empty() {
            return writeln!(
                f,
                "\nIn its first eight minutes {now} costs nowhere clearly more than each of {before}."
            );
        }
        writeln!(
            f,
            "\nIn its first eight minutes {now} costs clearly more than each of {before}:"
        )?;
        for one in costlier {
            writeln!(f, "{one}")?;
        }
        if let Some(aside) = compared.aside() {
            writeln!(f, "{aside}")?;
        }
        Ok(())
    }
}
