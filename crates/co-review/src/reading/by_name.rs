//! Code that somebody asks for by its name, as one command prints it: the function or the type whole, then its callers, its
//! types and its tests as far as there is room, and a line for each of the rest.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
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
    code::{
        ItemAt,
        List,
        Printing,
    },
};

/// The most bytes that one command prints of code: about 30,000 tokens.
const MOST: usize = 75_000;

/// Code that somebody asks for.
pub struct Wanted {
    /// What stands above it.
    pub head: String,
    /// It, with what stands around it.
    pub around: Around,
    /// The command that prints it by itself.
    pub again: String,
}

/// Code that is asked for by name or by its place, each with what stands around it.
pub struct ByName<'a> {
    items: &'a [Wanted],
    /// Up to which step callers stand whole.
    callers: WholeSteps,
    /// The code of all their files.
    texts: BTreeMap<String, String>,
    /// The bytes that all of it may take.
    room: usize,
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
}

/// What is told so far.
struct Telling<'a> {
    shown: Shown<'a>,
    /// The bytes that are left.
    left: usize,
}

impl<'a> ByName<'a> {
    /// The `items`, each below its head, with callers whole up to the step `callers`, within what is `printed` at once and
    /// `taken` is not. `texts` gives the text of each file that is there.
    pub fn of(
        items: &'a [Wanted],
        callers: WholeSteps,
        (printed, taken): (Printed, usize),
        texts: impl FnOnce(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<ByName<'a>, Refusal> {
        let groups = items
            .iter()
            .flat_map(|wanted| Group::around(&wanted.around, callers));
        let files: BTreeSet<&str> = groups
            .flat_map(|group| group.pieces)
            .map(|piece| &*piece.at.file)
            .collect();
        Ok(ByName {
            items,
            callers,
            texts: texts(files)?,
            room: printed.part().min(MOST).saturating_sub(taken),
        })
    }

    /// The files whose code stands here.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// All that a reader is told who has the code `above`. The items' own code goes before all that is around them, which has the
    /// same share of the room for each, and what one leaves goes to the next.
    pub fn told(&self, above: &CodeAbove) -> ToldCode {
        let mut telling = Telling {
            shown: Shown::of(&[]),
            left: self.room,
        };
        telling.shown.above = Some(above).filter(|above| !above.is_empty());
        // Where not all has room, a line stands for each that has none.
        let own = |wanted: &'a Wanted| {
            let groups = Group::around(&wanted.around, self.callers).into_iter();
            groups.filter(|group| group.section == Section::Change)
        };
        let sizes = self.items.iter().flat_map(own);
        let sizes = sizes.map(|group| telling.shown.size(&group, &self.texts));
        if sizes.sum::<usize>() > self.room {
            let lines = self.items.iter().map(|wanted| {
                let pieces = own(wanted).flat_map(|group| group.pieces);
                let lines = pieces.map(|one| one.has_no_room(false, &wanted.again).len());
                wanted.head.len() + lines.sum::<usize>()
            });
            telling.left = telling.left.saturating_sub(lines.sum());
        }
        let mut asked = Vec::new();
        for wanted in self.items {
            let groups = Group::around(&wanted.around, self.callers);
            let own = groups.iter().find(|group| group.section == Section::Change);
            let size = own.map_or(0, |own| telling.shown.size(own, &self.texts));
            let size = size + wanted.head.len();
            let left = telling.left.checked_sub(size);
            telling.left = left.unwrap_or(telling.left);
            asked.push(Asked {
                wanted,
                size,
                stands: left.is_some(),
            });
        }
        let count = asked.len();
        let text = (1..)
            .zip(&asked)
            .map(|(nth, one)| self.one(one, count - nth, &mut telling))
            .collect();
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
        Telling { shown, left: all }: &mut Telling<'_>,
    ) -> String {
        let texts = &self.texts;
        let left = *all / (to_come + 1);
        let Wanted {
            head,
            around,
            again,
        } = asked.wanted;
        let (own, groups): (Vec<_>, Vec<_>) = Group::around(around, self.callers)
            .into_iter()
            .partition(|group| group.section == Section::Change);
        let mut item = head.clone();
        for group in &own {
            if asked.stands {
                // It stands below its own name, and needs no other head.
                item.extend(group.told(texts, shown).into_iter().skip(1));
            } else {
                let is_long = asked.size > self.room;
                item.extend(
                    group
                        .pieces
                        .iter()
                        .map(|one| one.has_no_room(is_long, again)),
                );
            }
        }
        let mut told = match around.is_alone {
            true => String::new(),
            false => Head::unknown(&around.reaches).concat(),
        };
        let lists = Group::in_lines_around(around, self.callers);
        let item_at = own.iter().flat_map(|group| &group.pieces).next();
        let item_at = item_at.and_then(|piece| {
            Some(ItemAt {
                name: piece.name,
                file: &piece.at.file,
                text: texts.get(&piece.at.file)?,
                line: usize::try_from(piece.at.line).ok()?,
            })
        });
        // Of an item whose file does not read nothing says which list above is its own.
        let above = shown.above.filter(|_| item_at.is_some());
        let mut lines = String::new();
        let mut room = left / LINES;
        let mut unnamed = 0;
        for group in &lists {
            if room == 0 && group.step.is_some() {
                unnamed += group.pieces.len();
                continue;
            }
            let list = List {
                title: group.title.clone(),
                head: group.head(),
                count: group.pieces.len(),
                lines: group.lines(room).map(|line| line.text).collect(),
            };
            let is_whole = list.lines.len() == list.count;
            let list = shown.printing.list(above, item_at, list);
            // Where one of them has no line, none behind it has.
            room = if is_whole {
                room.saturating_sub(list.len())
            } else {
                0
            };
            lines += &list;
        }
        if unnamed > 0 {
            lines += &format!("\nFurther up the call stack stand {unnamed} more.\n");
        }
        let room = left.saturating_sub(told.len() + lines.len());
        // One caller of many that has no room leaves it to the others.
        let single = groups.into_iter().flat_map(Group::split).collect();
        let (whole, short) = shown.whole(single, texts, (room, room / LINES));
        for group in Group::joined(whole) {
            told.extend(group.told(texts, shown));
        }
        let short = Group::joined(short);
        if !short.is_empty() {
            told += "\nNo room is left for the code of these. `co code <name>` prints one by itself, and `co code <file>:<line>` \
                     what stands at a line.\n";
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

    /// What stands with its code as far as there is room, the first of it first: `callers` says which of those.
    fn around(around: &'a Around, callers: WholeSteps) -> Vec<Group<'a>> {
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
            callers.takes(step)
        }));
        groups.extend([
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
        ]);
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }

    /// What a line each is enough for, the callers that `callers` leaves out last.
    fn in_lines_around(around: &'a Around, callers: WholeSteps) -> Vec<Group<'a>> {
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
            of(BY_TYPE, reaches.by_type.iter().map(Piece::namer).collect()),
            of("What it calls or reads", used.map(Piece::named).collect()),
            of("Tests by way of these helpers", by_helpers.collect()),
        ];
        groups.extend(Group::callers(around, Section::Lines, |step| {
            !callers.takes(step)
        }));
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
