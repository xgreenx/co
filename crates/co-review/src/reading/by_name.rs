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
    /// The bytes of all.
    room: usize,
    /// The bytes that are left.
    left: usize,
}

/// An item that is asked for.
struct Asked<'a> {
    head: &'a str,
    around: &'a Around,
    /// The code of its files.
    texts: BTreeMap<String, String>,
    /// The bytes of its own code.
    size: usize,
    /// Whether that stands whole.
    stands: bool,
}

impl<'a> ByName<'a> {
    /// That of the clone at `folder`, within what is `printed` at once and `taken` is not.
    pub fn of(folder: &'a Path, printed: Printed, taken: usize) -> ByName<'a> {
        let room = printed.part().min(MOST).saturating_sub(taken);
        ByName {
            folder,
            shown: Shown::of(&[]),
            room,
            left: room,
        }
    }

    /// Each of the `items` below its head, with what stands around it. Their own code goes before all that is around them,
    /// which has the same share of the room for each, and what one leaves goes to the next.
    pub fn told(&mut self, items: &[(String, Around)]) -> Result<String, Refusal> {
        let mut asked = Vec::new();
        for (head, around) in items {
            let groups = Group::around(around);
            let pieces = groups.iter().flat_map(|group| &group.pieces);
            let files: BTreeSet<&str> = pieces.map(|piece| &*piece.at.file).collect();
            let texts = self.texts(files)?;
            let own = groups.iter().find(|group| group.section == Section::Change);
            let size = own.map_or(0, |own| self.shown.size(own, &texts)) + head.len();
            let left = self.left.checked_sub(size);
            self.left = left.unwrap_or(self.left);
            asked.push(Asked {
                head,
                around,
                texts,
                size,
                stands: left.is_some(),
            });
        }
        let count = asked.len();
        let told = (1..)
            .zip(&asked)
            .map(|(nth, one)| self.one(one, count - nth));
        Ok(told.collect())
    }

    /// One of them, where so many are `to_come` behind it.
    fn one(&mut self, asked: &Asked<'_>, to_come: usize) -> String {
        let Asked {
            head,
            around,
            texts,
            size,
            stands,
        } = asked;
        let left = self.left / (to_come + 1);
        let reaches = &around.reaches;
        let (own, groups): (Vec<_>, Vec<_>) = Group::around(around)
            .into_iter()
            .partition(|group| group.section == Section::Change);
        let lines = Group::in_lines_around(around);
        let mut item = (*head).to_owned();
        for group in &own {
            match stands {
                // It stands below its own name, and needs no other head.
                true => {
                    item.extend(group.told(texts, &mut self.shown).into_iter().skip(1))
                }
                false => item.extend(
                    group
                        .pieces
                        .iter()
                        .map(|one| one.has_no_room(*size > self.room)),
                ),
            }
        }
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
        let (whole, short) = self.shown.whole(single, texts, room);
        for group in Group::joined(whole) {
            told.extend(group.told(texts, &mut self.shown));
        }
        let short = Group::joined(short);
        if !short.is_empty() {
            told += "\nNo room is left for the code of these. `co code <name>` prints one by itself, and `co code <file>:<line>` \
                     what stands at a line.\n";
            // Each kind has its share, so that many callers leave the tests theirs.
            let share = left / LINES / short.len();
            let short = short.iter().flat_map(|group| group.in_lines(share));
            told.extend(short.map(|line| line.text));
        }
        told += &lines;
        self.left = self.left.saturating_sub(told.len());
        item + &told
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
    /// What stands in the place of its code, which `is_long` for any one command, or has no room beside what else was asked for.
    fn has_no_room(&self, is_long: bool) -> String {
        let (name, file, lines) = (self.name, &self.at.file, self.lines());
        match is_long {
            true => format!(
                "\n`{name}` alone is longer than one command prints: read lines {} to {} of {file} in parts.\n",
                lines.start,
                lines.end.saturating_sub(1)
            ),
            false => format!(
                "\nNo room is left for `{name}` beside the others: `co code {file}:{}` prints it by itself.\n",
                self.at.line
            ),
        }
    }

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
        let declared = around.declared.iter().map(Piece::listed);
        let mut groups = vec![
            of(
                "What it stands for, so that a caller of that may mean it",
                declared.collect(),
            ),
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
