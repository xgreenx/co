//! Code that somebody asks for by its name, as one command prints it: the function or the type whole, then its callers, its
//! types and its tests as far as there is room, and a line for each of the rest.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::Write as _,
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
    LINES,
    OfStep,
    Piece,
    Printed,
    Section,
    Shown,
};
use crate::kept::{
    CodeAbove,
    CodeLook,
    Known,
    PlainRead,
    code::{
        ItemAt,
        List,
        Printing,
    },
};

/// The most bytes that one command prints of code with what stands around it: about 30,000 tokens.
const MOST: usize = 75_000;
/// The most bytes that one prints of code alone.
const MOST_ALONE: usize = 28_000;
/// The most bytes of the places that are told beside code that stands alone: some 40 callers.
const PLACES: usize = 4_000;
/// The part of the room beside a plain answer that the names of what has none take at most, one of so many.
const SHORT: usize = 4;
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

    /// The most bytes that an answer of it takes.
    fn most(self) -> usize {
        match self.around || self.callers.takes(1) {
            true => MOST,
            false => MOST_ALONE,
        }
    }
}

/// Code that somebody asks for.
pub struct Wanted {
    /// What stands above it.
    pub head: String,
    /// It, with what stands around it.
    pub around: Around,
    /// The command that reads the same code, ready for what is asked of it.
    pub command: String,
    /// What it is asked for by itself, as a shell reads it.
    pub place: String,
}

impl Wanted {
    /// The command that prints it by itself.
    fn again(&self) -> String {
        format!("{} {}", self.command, self.place)
    }

    /// What stands before the names of those that have no room beside a plain answer.
    fn no_room(&self) -> String {
        format!(
            "\nNo room is left for the code of these. `{} <file>:<line>` prints it, of several places at once too.\n",
            self.command
        )
    }

    /// Its line in the list of those that have no room beside a plain answer.
    fn short(&self) -> String {
        let own = self.around.reaches.changed.iter();
        own.map(|one| format!("- `{}` {}\n", one.name, one.at))
            .collect()
    }

    /// The line that stands for it where its reader has all of it.
    fn names_held(&self) -> String {
        let own = self.around.reaches.changed.iter();
        let names = own
            .map(|one| format!("\n`{}` {}: still the same as above\n", one.name, one.at));
        names.collect()
    }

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
    /// The bytes that all of it may take.
    room: usize,
    /// What stands beside it already, where it is told beside the answer of a plain command: then each item stands whole, also
    /// where its reader has some lines of it, and one that they have whole is only named.
    plain: Option<&'a PlainRead>,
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

/// One of the items, as it is told.
struct Asked<'a> {
    wanted: &'a Wanted,
    /// The bytes of its own code.
    size: usize,
    /// Whether that stands whole.
    stands: bool,
    /// Whether its reader has it, so that it is only named.
    is_held: bool,
}

/// What is told so far.
struct Telling<'a> {
    shown: Shown<'a>,
    /// What its reader has.
    above: Option<&'a CodeAbove>,
    /// The bytes that are left.
    left: usize,
}

impl<'a> ByName<'a> {
    /// The `items`, each below its head, with as much around it as `level` says, within what is `printed` at once and `taken` is
    /// not. `texts` gives the text of each file that is there.
    pub fn of(
        items: &'a [Wanted],
        level: Level,
        (printed, taken): (Printed, usize),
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
            .flat_map(|wanted| Group::in_lines_around(&wanted.around, level));
        let quoted: BTreeSet<&str> = places
            .flat_map(|group| group.pieces.into_iter().take(QUOTED))
            .map(|piece| &*piece.at.file)
            .collect();
        Ok(ByName {
            items,
            level,
            texts: code,
            quoted: texts(quoted)?,
            room: ByName::room(level, printed).saturating_sub(taken),
            plain: None,
        })
    }

    /// The same beside the answer of a plain command, which showed `plain`, within `room` bytes.
    pub fn beside(self, plain: &'a PlainRead, room: usize) -> ByName<'a> {
        ByName {
            room,
            plain: Some(plain),
            ..self
        }
    }

    /// The bytes that an answer of `level` takes at most of what is `printed` at once.
    pub fn room(level: Level, printed: Printed) -> usize {
        printed.part().min(level.most())
    }

    /// The files whose code stands here.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// All that a reader is told who has the code `above`. The items' own code goes before all that is around them, which has the
    /// same share of the room for each, and what one leaves goes to the next.
    pub fn told(&self, above: &CodeAbove) -> ToldCode {
        let above = Some(above).filter(|above| !above.is_empty());
        let mut telling = Telling {
            shown: Shown::of(&[]),
            above,
            left: self.room,
        };
        telling.shown.above = above.filter(|_| self.plain.is_none());
        // Beside a plain answer who uses it is told also where its code would take all of the room.
        let mut for_lists = 0;
        if self.plain.is_some() {
            let has_lists = |wanted: &&Wanted| {
                !Group::in_lines_around(&wanted.around, self.level).is_empty()
            };
            if self.items.iter().any(|wanted| has_lists(&wanted)) {
                for_lists = self.room / 4;
            }
        }
        telling.left -= for_lists;
        // Where not all has room, a line stands for each that has none.
        let own = |wanted: &'a Wanted| {
            let groups = Group::around(&wanted.around, self.level).into_iter();
            groups.filter(|group| group.section == Section::Change)
        };
        let is_held = |wanted: &'a Wanted| {
            let Some(above) = above.filter(|_| self.plain.is_some()) else {
                return false;
            };
            let mut pieces = own(wanted).flat_map(|group| group.pieces);
            pieces.all(|piece| {
                let text = self.texts.get(&piece.at.file);
                text.is_some_and(|text| {
                    above.holds((&piece.at.file, text), &piece.lines())
                })
            })
        };
        let new = || self.items.iter().filter(|wanted| !is_held(wanted));
        let sizes = new().flat_map(own);
        let sizes = sizes.map(|group| telling.shown.size(&group, &self.texts));
        if sizes.sum::<usize>() > telling.left {
            let lines = new().map(|wanted| {
                let pieces = own(wanted).flat_map(|group| group.pieces);
                match self.plain {
                    Some(_) => wanted.short().len(),
                    None => {
                        let lines = pieces
                            .map(|one| one.has_no_room(false, &wanted.again()).len());
                        wanted.head.len() + lines.sum::<usize>()
                    }
                }
            });
            // Beside a plain answer their lines leave most of the room to code.
            let lines = match self.plain {
                Some(_) => {
                    let head = self.items.first().map(Wanted::no_room);
                    lines.sum::<usize>().min(self.room / SHORT)
                        + head.map_or(0, |head| head.len())
                }
                None => lines.sum(),
            };
            telling.left = telling.left.saturating_sub(lines);
        }
        let mut asked = Vec::new();
        for wanted in self.items {
            let groups = Group::around(&wanted.around, self.level);
            let own = groups.iter().find(|group| group.section == Section::Change);
            let is_held = is_held(wanted);
            let size = match is_held {
                true => wanted.names_held().len(),
                false => {
                    own.map_or(0, |own| telling.shown.size(own, &self.texts))
                        + wanted.head.len()
                }
            };
            let left = telling.left.checked_sub(size);
            telling.left = left.unwrap_or(telling.left);
            asked.push(Asked {
                wanted,
                size,
                stands: left.is_some(),
                is_held,
            });
        }
        telling.left += for_lists;
        let count = asked.len();
        let text = (1..)
            .zip(&asked)
            .map(|(nth, one)| self.one(one, count - nth, &mut telling))
            .collect::<String>();
        let text = match self.plain {
            Some(_) => text + &self.without_room(&asked),
            None => text,
        };
        let Shown {
            lines, printing, ..
        } = telling.shown;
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

    /// One of them, where so many are `to_come` behind it.
    fn one(
        &self,
        asked: &Asked<'_>,
        to_come: usize,
        Telling {
            shown,
            above,
            left: all,
        }: &mut Telling<'_>,
    ) -> String {
        let texts = &self.texts;
        let left = *all / (to_come + 1);
        let Wanted { head, around, .. } = asked.wanted;
        let again = asked.wanted.again();
        let (own, groups): (Vec<_>, Vec<_>) = Group::around(around, self.level)
            .into_iter()
            .partition(|group| group.section == Section::Change);
        if self.plain.is_some() && !asked.stands && around.is_alone {
            // One list names all of these.
            return String::new();
        }
        let mut item = match asked.is_held {
            true => asked.wanted.names_held(),
            false => head.clone(),
        };
        for group in own.iter().filter(|_| !asked.is_held) {
            if asked.stands {
                // It stands below its own name, and needs no other head.
                item.extend(group.told(texts, shown, &[]).into_iter().skip(1));
            } else if self.plain.is_none() {
                let is_long = asked.size > self.room;
                item.extend(
                    group
                        .pieces
                        .iter()
                        .map(|one| one.has_no_room(is_long, &again)),
                );
            }
        }
        let mut told = match around.is_alone {
            true => String::new(),
            false => Head::unknown(&around.reaches).concat(),
        };
        let mut lists = Group::in_lines_around(around, self.level);
        if let Some(plain) = self.plain {
            for group in &mut lists {
                group.pieces.retain(|piece| {
                    let line = usize::try_from(piece.at.line).unwrap_or_default();
                    !plain.has(&piece.at.file, line)
                });
            }
            lists.retain(|group| !group.pieces.is_empty());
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
        let mut lines = String::new();
        let mut room = match self.level.around {
            true => left / LINES,
            false => left.min(PLACES),
        };
        let mut unnamed = 0;
        for (nth, group) in lists.iter().enumerate() {
            if self.level.around && room == 0 && group.step.is_some() {
                unnamed += group.pieces.len();
                continue;
            }
            let list = List {
                title: group.title.clone(),
                head: group.head(),
                count: group.pieces.len(),
                lines: self.lines(
                    group,
                    match self.level.around {
                        true => room,
                        // Each kind has its share, so that many of one leave the callers theirs.
                        false => room / (lists.len() - nth),
                    },
                ),
            };
            if self.plain.is_some()
                && above.is_some_and(|above| !above.lacks_of(&list, item_at))
            {
                continue;
            }
            let is_whole = list.lines.len() == list.count;
            let others = match self.level.around {
                true => None,
                false => asked.wanted.others(group, list.lines.len()),
            };
            let list = shown.printing.list(*above, item_at, list);
            // Beside all that stands around an item, where one of them has no line, none behind it has.
            room = if is_whole || !self.level.around {
                room.saturating_sub(list.len())
            } else {
                0
            };
            lines += &list;
            if let Some(others) = others {
                lines += &format!("`{others}` prints those of one file.\n");
            }
        }
        if unnamed > 0 {
            lines += &format!("\nFurther up the call stack stand {unnamed} more.\n");
        }
        let room = left.saturating_sub(told.len() + lines.len());
        // They stand at no step, so one caller of many that has no room leaves it to the others.
        let (whole, short) = shown.whole(groups, texts, (room, room / LINES));
        let short = Group::joined(short);
        for group in Group::joined(whole) {
            told.extend(group.told(texts, shown, &short));
        }
        if !short.is_empty() {
            let command = &asked.wanted.command;
            let _ = write!(
                told,
                "\nNo room is left for the code of these. `{command} <name>` prints one by itself, and `{command} <file>:<line>` \
                 what stands at a line.\n"
            );
            // Each kind has its share, so that many callers leave the tests theirs.
            let share = left / LINES / short.len();
            let short = short.iter().flat_map(|group| group.in_lines(share).told);
            told.extend(short.map(|line| line.text));
        }
        told += &lines;
        *all = all.saturating_sub(told.len());
        item + &told
    }
}

impl ByName<'_> {
    /// Those of `asked` that have no room beside a plain answer, by a line each, as many as their share takes.
    fn without_room(&self, asked: &[Asked<'_>]) -> String {
        let without = || asked.iter().filter(|one| !one.stands);
        let Some(first) = without().next() else {
            return String::new();
        };
        let lines: Vec<String> = without().map(|one| one.wanted.short()).collect();
        let mut left = self.room / SHORT;
        let named = lines.iter().take_while(|line| {
            let rest = left.checked_sub(line.len());
            left = rest.unwrap_or_default();
            rest.is_some()
        });
        let named: Vec<&str> = named.map(String::as_str).collect();
        let more = match lines.len() - named.len() {
            0 => String::new(),
            more => List::more(more),
        };
        format!("{}{}{more}", first.wanted.no_room(), named.concat())
    }

    /// A line for each piece of `group`, as many as `left` bytes take: where it stands with the line there, or beside all that
    /// stands around an item what it uses.
    fn lines(&self, group: &Group<'_>, mut left: usize) -> Vec<String> {
        if self.level.around {
            return group.lines(left).map(|line| line.text).collect();
        }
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
    /// What stands in the place of its code, which `is_long` for any one command, or has no room beside what else was asked for.
    /// The command `again` prints it by itself.
    fn has_no_room(&self, is_long: bool, again: &str) -> String {
        let (name, file, lines) = (self.name, &self.at.file, self.lines());
        match is_long {
            true => format!(
                "\n`{name}` alone is longer than one command prints: read lines {} to {} of {file} in parts.\n",
                lines.start,
                lines.end.saturating_sub(1)
            ),
            false => format!(
                "\nNo room is left for `{name}` beside the others: `{again}` prints it by itself.\n"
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

    /// What stands with its code as far as there is room, the first of it first: `level` says what of it.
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
    fn in_lines_around(around: &'a Around, level: Level) -> Vec<Group<'a>> {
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
