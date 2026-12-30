//! Code that somebody asks for by its name, as one command prints it: the function or the type whole, then its callers, its
//! types and its tests as far as there is room, and a line for each of the rest.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    mem,
    path::Path,
};

use co_callers::{
    Around,
    Listed,
    NearTests,
};
use co_core::{
    IfThere as _,
    Refusal,
};

use super::{
    Group,
    Head,
    LINES,
    Piece,
    Printed,
    Section,
    Shown,
};

/// The most bytes that one command prints of code: about 30,000 tokens.
const MOST: usize = 75_000;

/// The code of a folder by its names, each line of it told once.
pub struct ByName<'a> {
    folder: &'a Path,
    shown: Shown<'a>,
    /// The bytes that are left.
    left: usize,
}

impl<'a> ByName<'a> {
    /// That of the clone at `folder`, within what is `printed` at once and `taken` is not.
    pub fn of(folder: &'a Path, printed: Printed, taken: usize) -> ByName<'a> {
        ByName {
            folder,
            shown: Shown::of(&[]),
            left: printed.part().min(MOST).saturating_sub(taken),
        }
    }

    /// An item with what stands `around` it, where so many names are `to_come` behind it: each has the same share of the room,
    /// and what one leaves goes to the next.
    pub fn told(&mut self, around: &Around, to_come: usize) -> Result<String, Refusal> {
        let left = self.left / (to_come + 1);
        let reaches = &around.reaches;
        let groups = Group::around(around);
        let lines = Group::in_lines_around(around);
        let pieces = groups.iter().flat_map(|group| &group.pieces);
        let files: BTreeSet<&str> = pieces.map(|piece| &*piece.at.file).collect();
        let texts = self.texts(files)?;
        let mut told: String = Head::unknown(reaches).concat();
        let lines = Group::all_in_lines(&lines, left / LINES);
        let mut lines: String = lines.into_iter().map(|line| line.text).collect();
        let far: usize = reaches
            .steps
            .iter()
            .skip(1)
            .map(|one| one.callers.len())
            .sum();
        if far > 0 {
            lines += &format!("\nFurther up the call stack stand {far} more.\n");
        }
        let room = left.saturating_sub(told.len() + lines.len());
        // One caller of many that has no room leaves it to the others.
        let single = groups.into_iter().flat_map(Group::split).collect();
        let (whole, short) = self.shown.whole(single, &texts, room);
        for group in Group::joined(whole) {
            let stands = group.told(&texts, &mut self.shown);
            // The item itself stands below its own name, and needs no other head.
            let heads = usize::from(group.section == Section::Change);
            told.extend(stands.into_iter().skip(heads));
        }
        let short = Group::joined(short);
        if !short.is_empty() {
            told += "\nNo room is left for the code of these. `co code <name>` prints one by itself, and `co code <file>:<line>` \
                     what stands at a line.\n";
            for group in &short {
                for piece in group
                    .pieces
                    .iter()
                    .filter(|_| group.section == Section::Change)
                {
                    let lines = piece.lines();
                    told += &format!(
                        "`{}` alone is longer than one command prints: read lines {} to {} of {} in parts.\n",
                        piece.name,
                        lines.start,
                        lines.end.saturating_sub(1),
                        piece.at.file
                    );
                }
            }
            // Each kind has its share, so that many callers leave the tests theirs.
            let share = left / LINES / short.len();
            let short = short.iter().flat_map(|group| group.in_lines(share));
            told.extend(short.map(|line| line.text));
        }
        told += &lines;
        self.left = self.left.saturating_sub(told.len());
        Ok(told)
    }

    /// The text of each of `files` that is there. A link that leads out of the folder is no code of it.
    fn texts(&self, files: BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| Refusal::new(format!("{path}: {error}"))
        };
        let top = self.folder.canonicalize().map_err(failed(self.folder))?;
        let mut texts = BTreeMap::new();
        for file in files {
            let path = top.join(file);
            let real = path.canonicalize().if_there().map_err(failed(&path))?;
            if let Some(real) = real.filter(|real| real.starts_with(&top)) {
                let text = fs::read(&real).map_err(failed(&real))?;
                let text = String::from_utf8_lossy(&text).into_owned();
                texts.insert(file.to_owned(), text);
            }
        }
        Ok(texts)
    }
}

impl<'a> Piece<'a> {
    /// `one` by its place alone.
    fn listed(one: &'a Listed) -> Piece<'a> {
        Piece {
            name: &one.name,
            at: &one.at,
            body: &(0..0),
            uses: String::new(),
        }
    }
}

impl<'a> Group<'a> {
    /// What stands with its code as far as there is room, the first of it first.
    fn around(around: &'a Around) -> Vec<Group<'a>> {
        let reaches = &around.reaches;
        let of = |section, title: String, pieces: Vec<Piece<'a>>| Group {
            section,
            title,
            step: None,
            pieces,
        };
        let own = reaches.changed.iter().map(|one| Piece {
            name: &one.name,
            at: &one.at,
            body: &one.body,
            uses: String::new(),
        });
        let callers = reaches.steps.first().into_iter();
        let callers = callers.flat_map(|step| &step.callers).map(Piece::namer);
        let types = reaches.named.iter().filter(|one| one.is_type);
        let NearTests { steps, nearest, .. } = &around.tests;
        let tests = match steps {
            0 | 1 => "Tests that name it, with their helpers".to_owned(),
            steps => format!("No test names it; those nearest to it, {steps} calls up"),
        };
        let mut groups = vec![
            of(Section::Change, "It".to_owned(), own.collect()),
            of(
                Section::Callers,
                "Who calls it".to_owned(),
                callers.collect(),
            ),
            of(
                Section::Types,
                "The types that it names".to_owned(),
                types.map(Piece::named).collect(),
            ),
            of(
                Section::Tests,
                tests,
                nearest.iter().map(Piece::namer).collect(),
            ),
        ];
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }

    /// What a line each is enough for.
    fn in_lines_around(around: &'a Around) -> Vec<Group<'a>> {
        let reaches = &around.reaches;
        let of = |title: &str, pieces: Vec<Piece<'a>>| Group {
            section: Section::Lines,
            title: title.to_owned(),
            step: None,
            pieces,
        };
        let used = reaches.named.iter().filter(|one| !one.is_type);
        let implemented = around.implemented.iter().map(Piece::listed);
        let by_helpers = around.tests.by_helpers.iter().map(Piece::namer);
        let mut groups = vec![
            of("What implements it", implemented.collect()),
            of(
                "What uses it",
                reaches.users.iter().map(Piece::namer).collect(),
            ),
            of("What it calls or reads", used.map(Piece::named).collect()),
            of("Tests by way of these helpers", by_helpers.collect()),
        ];
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }

    /// A group for each of its pieces.
    fn split(self) -> impl Iterator<Item = Group<'a>> {
        let Group {
            section,
            title,
            step,
            pieces,
        } = self;
        pieces.into_iter().map(move |piece| Group {
            section,
            title: title.clone(),
            step,
            pieces: vec![piece],
        })
    }

    /// `groups` with those of one title that follow one another as one.
    fn joined(groups: Vec<Group<'a>>) -> Vec<Group<'a>> {
        let mut joined: Vec<Group<'a>> = Vec::new();
        for mut group in groups {
            match joined.last_mut() {
                Some(last) if last.title == group.title => {
                    last.pieces.append(&mut mem::take(&mut group.pieces));
                }
                _ => joined.push(group),
            }
        }
        joined
    }
}
