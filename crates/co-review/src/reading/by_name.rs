//! Code that somebody asks for by its name, as one command prints it: each function or type whole, then its callers, its types
//! and its tests, whatever all of it takes.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
    ops::Range,
};

use co_callers::{
    Around,
    Listed,
    NearTests,
};
use co_core::{
    Refusal,
    Repo,
    WholeSteps,
};

use super::{
    BY_TYPE,
    Group,
    Head,
    OfStep,
    Piece,
    Section,
    Shown,
    items::Item,
};
use crate::kept::{
    CodeAbove,
    CodeLook,
    Known,
    code::{
        ItemAt,
        List,
        Printing,
    },
};

/// The most bytes of the places that are told beside code that stands alone: some 40 callers.
const PLACES: usize = 4_000;
/// The most places of a list whose line is read.
const QUOTED: usize = 100;
/// The most signs of the line at a place that stand there.
const QUOTE: usize = 200;

/// How much of what stands around an item is told with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// Up to which step up the call stack callers stand whole. Those of the next one are told by their places.
    pub callers: WholeSteps,
    /// Whether its types, its tests, what it calls and the callers of each further step are told too.
    pub around: bool,
}

impl Level {
    /// Whether the callers of `step` that do not stand whole are told by their places.
    fn places(self, step: usize) -> bool {
        self.around || step == 1 || self.callers.takes(step - 1)
    }
}

/// Code that somebody asks for.
pub struct Wanted {
    /// What stands above it.
    pub head: String,
    /// It, with what stands around it.
    pub around: Around,
    /// The variant or field of it that is asked for, where those alone are told as its users who name that.
    pub part: Option<String>,
    /// The command that reads the same code, ready for what is asked of it.
    pub command: String,
}

impl Wanted {
    /// The command that prints what `group` has in the file of the first piece that is not among its `told` ones; none where all
    /// are.
    fn others(&self, group: &Group<'_>, told: usize) -> Option<String> {
        let left = group.pieces.get(told..)?;
        let next = left.first()?.at;
        if group.step == Some(OfStep::Callers(1)) {
            let name = &self.around.reaches.changed.first()?.name;
            let file = shlex::try_quote(&next.file).ok()?;
            let word = format!("{}(", name.rsplit("::").next()?);
            let word = shlex::try_quote(&word).ok()?;
            return Some(format!("{} --in {file} -- {word}", self.command));
        }
        // By its bare name a type would mean itself in its own file, and the same list would come again. A caller further up
        // does not name the item.
        let there = left.iter().filter(|piece| piece.at.file == next.file);
        let lines = there.map(|piece| piece.at.line);
        let (first, last) = (lines.clone().min()?, lines.max()?);
        let place = format!("{}:{first}-{last}", next.file);
        Some(format!(
            "{} {}",
            self.command,
            shlex::try_quote(&place).ok()?
        ))
    }
}

/// Code that is asked for by name or by its place, each with what stands around it.
pub struct ByName<'a> {
    items: &'a [Wanted],
    level: Level,
    /// The code of all their files.
    texts: BTreeMap<String, String>,
    /// The code of the files with the places that are told by their line.
    quoted: BTreeMap<String, String>,
}

/// What one call prints of them.
pub struct ToldCode {
    /// The text.
    pub text: String,
    printing: Printing,
}

impl ToldCode {
    /// The `lists` that its reader gets with it, those by name alone that stand in what is `above`.
    pub fn lists(&mut self, above: &CodeAbove, lists: Vec<List>) -> String {
        let told = lists.into_iter();
        told.map(|list| self.printing.list(Some(above), None, list))
            .collect()
    }

    /// Whether something is left out that stands above, or only told as far as it changed.
    pub fn spares(&self) -> bool {
        self.printing.spares
    }

    /// What its reader has of the code of `by_name`, which is of `repo`, once they read all of the answer `printed`.
    pub fn look(self, (repo, printed): (&Repo, &str), by_name: &ByName<'_>) -> CodeLook {
        CodeLook::of((repo, printed), &by_name.texts, self.printing)
    }
}

/// A file taken apart.
struct Parted {
    items: Vec<Item>,
    /// The bytes up to the end of each line, and before the first one none.
    ends: Vec<usize>,
}

impl Parted {
    fn of(file: &str, text: &str) -> Parted {
        let ends = text.lines().scan(0, |end, line| {
            *end += line.len() + 1;
            Some(*end)
        });
        Parted {
            items: Item::all(file, text),
            ends: iter::once(0).chain(ends).collect(),
        }
    }

    /// The bytes of its `lines`, which are numbered from 1.
    fn size(&self, lines: &Range<usize>) -> usize {
        let end = |line: usize| self.ends.get(line).or(self.ends.last());
        let of = |line| end(line).copied().unwrap_or_default();
        of(lines.end - 1) - of(lines.start - 1)
    }
}

impl<'a> ByName<'a> {
    /// The `items`, each below its head, with as much around it as `level` says. `texts` gives the text of each file that is
    /// there.
    pub fn of(
        items: &'a [Wanted],
        level: Level,
        mut texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<ByName<'a>, Refusal> {
        let groups = items
            .iter()
            .flat_map(|wanted| Group::around(&wanted.around, level));
        let files: BTreeSet<&str> = groups
            .flat_map(|group| group.pieces)
            .map(|piece| &*piece.at.file)
            .collect();
        let code = texts(files)?;
        let places = items
            .iter()
            .filter(|_| !level.around)
            .flat_map(|wanted| Group::in_lines_around(wanted, level));
        let quoted: BTreeSet<&str> = places
            .flat_map(|group| group.pieces.into_iter().take(QUOTED))
            .map(|piece| &*piece.at.file)
            .collect();
        Ok(ByName {
            items,
            level,
            texts: code,
            quoted: texts(quoted)?,
        })
    }

    /// The files whose code stands here.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// All that a reader is told who has the code `above`, in the order that the items were asked for.
    pub fn told(&self, above: &CodeAbove) -> ToldCode {
        let mut shown = Shown::of(&[]);
        shown.above = Some(above).filter(|above| !above.is_empty());
        let items = self.items.iter();
        let text = items.map(|wanted| self.one(wanted, &mut shown)).collect();
        let Shown {
            lines, printing, ..
        } = shown;
        ToldCode {
            text,
            printing: Printing {
                known: Known {
                    lines,
                    ..printing.known
                },
                ..printing
            },
        }
    }

    /// Where each of them stands, with the functions and types in it, their places and their sizes, and none of the code.
    pub fn essential(&self) -> String {
        let mut told = String::new();
        // A file is taken apart once, whatever number of these stand in it.
        let mut files: BTreeMap<&str, Parted> = BTreeMap::new();
        for wanted in self.items {
            told += &wanted.head;
            for own in &wanted.around.reaches.changed {
                let file = &*own.at.file;
                let text = self.texts.get(file).map_or("", String::as_str);
                let number = |line: u32| usize::try_from(line).unwrap_or(usize::MAX);
                let body = number(own.body.start)..number(own.body.end);
                if body.is_empty() || body.start == 0 {
                    continue;
                }
                let parted = files.entry(file).or_insert_with(|| Parted::of(file, text));
                let mut line = |name: &str, lines: &Range<usize>| {
                    let place = format!("{file}:{}-{}", lines.start, lines.end - 1);
                    told += &Item::line(name, &place, parted.size(lines));
                };
                line(&own.name, &body);
                let within = parted.items.iter().filter(|item| {
                    body.start <= item.lines.start
                        && item.lines.end <= body.end
                        && item.lines.len() < body.len()
                });
                // One alone is the item itself below its comments.
                let within: Vec<&Item> = within.collect();
                for item in within.iter().filter(|_| within.len() > 1) {
                    line(&Item::name(&item.head), &item.lines);
                }
            }
        }
        told
    }

    /// One of them: its code, then what stands around it.
    fn one(&self, wanted: &Wanted, shown: &mut Shown<'_>) -> String {
        let texts = &self.texts;
        let Wanted { head, around, .. } = wanted;
        let (own, groups): (Vec<_>, Vec<_>) = Group::around(around, self.level)
            .into_iter()
            .partition(|group| group.section == Section::Change);
        let mut told = head.clone();
        for group in &own {
            // It stands below its own name, and needs no other head.
            told.extend(group.told(texts, shown, &[]).into_iter().skip(1));
        }
        if !around.is_alone {
            told += &Head::unknown(&around.reaches).concat();
        }
        for group in &groups {
            told.extend(group.told(texts, shown, &[]));
        }
        let item_at = own.iter().flat_map(|group| &group.pieces).next();
        let item_at = item_at.and_then(|piece| {
            Some(ItemAt {
                name: piece.name,
                file: &piece.at.file,
                text: texts.get(&piece.at.file).map(String::as_str),
                line: usize::try_from(piece.at.line).ok()?,
            })
        });
        let lists = Group::in_lines_around(wanted, self.level);
        let mut room = PLACES;
        for (nth, group) in lists.iter().enumerate() {
            let lines = match self.level.around {
                true => group.lines(usize::MAX).map(|line| line.text).collect(),
                // Nobody asked for these. Each kind has its share, so that many of one leave the callers theirs.
                false => self.lines(group, room / (lists.len() - nth)),
            };
            let others = wanted.others(group, lines.len());
            let list = List {
                title: group.title.clone(),
                head: group.head(),
                count: group.pieces.len(),
                lines,
            };
            let list = shown.printing.list(shown.above, item_at, list);
            room = room.saturating_sub(list.len());
            told += &list;
            if let Some(others) = others {
                told += &format!("`{others}` prints those of one file.\n");
            }
        }
        told
    }
}

impl ByName<'_> {
    /// A line for each piece of `group`, as many as `left` bytes take: where it stands, with the line there.
    fn lines(&self, group: &Group<'_>, mut left: usize) -> Vec<String> {
        let line = |piece: &Piece<'_>| {
            let text = self.quoted.get(&piece.at.file)?;
            let above = usize::try_from(piece.at.line).ok()?.checked_sub(1)?;
            let line: String = text
                .lines()
                .nth(above)?
                .trim()
                .chars()
                .take(QUOTE)
                .collect();
            Some(format!("- `{}` {}: {line}\n", piece.name, piece.at))
        };
        let lines = group.pieces.iter();
        let lines = lines.map(|piece| line(piece).unwrap_or(format!("- {piece}\n")));
        lines
            .map_while(|line| {
                left = left.checked_sub(line.len())?;
                Some(line)
            })
            .collect()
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
    /// Those of its callers that stand at the steps which `are` meant, a group for each step.
    fn callers(
        around: &'a Around,
        section: Section,
        are: impl Fn(usize) -> bool,
    ) -> impl Iterator<Item = Group<'a>> {
        let steps = (1..).zip(&around.reaches.steps);
        steps
            .filter(move |(number, _)| are(*number))
            .map(move |(number, step)| Group {
                section,
                title: match number {
                    1 => "Who calls it".to_owned(),
                    _ => format!("Callers, step {number} up"),
                },
                step: (section == Section::Lines).then_some(OfStep::Callers(number)),
                pieces: step.callers.iter().map(Piece::namer).collect(),
            })
    }

    /// What stands with its code, the first of it first: `level` says what of it.
    fn around(around: &'a Around, level: Level) -> Vec<Group<'a>> {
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
        let types = reaches.named.iter().filter(|one| one.is_type);
        let NearTests { steps, nearest, .. } = &around.tests;
        let tests = match steps {
            0 | 1 => "Tests that name it, with their helpers".to_owned(),
            steps => format!("No test names it; those nearest to it, {steps} calls up"),
        };
        let mut groups = vec![of(Section::Change, "It".to_owned(), own.collect())];
        groups.extend(Group::callers(around, Section::Callers, |step| {
            level.callers.takes(step)
        }));
        let beside = [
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
        groups.extend(beside.into_iter().filter(|_| level.around));
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }

    /// What a line each is enough for, the callers that `level` does not print whole last.
    fn in_lines_around(wanted: &'a Wanted, level: Level) -> Vec<Group<'a>> {
        let Wanted { around, part, .. } = wanted;
        // A reader's last list is known by its title, and who names a part is another list than who uses the type.
        let uses = match part {
            Some(part) => format!("What names `{part}`"),
            None => "What uses it".to_owned(),
        };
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
            of(&uses, reaches.users.iter().map(Piece::namer).collect()),
        ];
        let beside = [
            of(BY_TYPE, reaches.by_type.iter().map(Piece::namer).collect()),
            of("What it calls or reads", used.map(Piece::named).collect()),
            of("Tests by way of these helpers", by_helpers.collect()),
        ];
        groups.extend(beside.into_iter().filter(|_| level.around));
        groups.extend(Group::callers(around, Section::Lines, |step| {
            !level.callers.takes(step) && level.places(step)
        }));
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }
}
