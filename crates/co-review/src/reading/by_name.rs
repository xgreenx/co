//! Code that somebody asks for by its name, as one command prints it: each function or type whole, then its callers, its types
//! and its tests. What is more than one call shows is left to one command, which the text names.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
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

/// The most bytes of the places that are told beside code that stands alone: some 40 callers.
const PLACES: usize = 4_000;
/// The most places of a list whose line is read.
const QUOTED: usize = 100;
/// The bytes that the head of a cut item takes beside its names.
const FRAME: usize = 100;
/// The bytes that stay free beside the beginning of a line that has no room.
const BEGINNING: usize = 300;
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
    /// The command that reads the same code, ready for what is asked of it.
    pub command: String,
    /// What it is asked for by itself, as a shell reads it.
    pub place: String,
    /// The short functions in it: where it has to be cut, none of them is.
    pub uncut: Vec<Range<u32>>,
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
    /// The bytes that one call may take.
    room: usize,
    /// The command that prints what has no room, ready for its places.
    goes_on: String,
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

/// What of a call is given away before the code.
#[derive(Clone, Copy)]
pub struct Taken {
    /// All of its bytes.
    pub all: usize,
    /// Those of them that the command which goes on does not print again.
    pub once: usize,
}

/// How an item stands here.
enum Stands {
    Whole,
    /// Its first lines: it is longer than one call shows.
    UpTo {
        /// The line behind the last.
        end: u32,
        /// The bytes for them.
        room: usize,
        /// Those for the places around it, of each kind of list.
        lines: usize,
    },
    /// With the next call.
    Later,
}

/// What the next call prints: one command for all of it.
#[derive(Default)]
struct Rest {
    /// The places, as a shell reads them.
    places: Vec<String>,
    /// What stands at those that were asked for by themselves.
    names: Vec<String>,
    /// How many of these have a place in it and no name.
    unnamed: usize,
    /// How many of these have no place in it.
    unasked: usize,
    /// How many of those that stand around an item have no place in it.
    unplaced: usize,
    /// The bytes that are left for the places of what was asked for.
    for_items: usize,
    /// The same for the names.
    for_names: usize,
    /// The same for the places of what stands around the items.
    for_around: usize,
}

impl Rest {
    /// The most bytes that its sentences take beside the command, the places and the names.
    const FRAME: usize = 500;

    /// Whether `left` bytes hold `text` and a sign behind it, which are taken from them then.
    fn holds(text: &str, left: &mut usize) -> bool {
        let rest = left.checked_sub(text.len() + 1);
        *left = rest.unwrap_or(*left);
        rest.is_some()
    }

    /// Adds the `place` of what was asked for, which is called `name`.
    fn adds(&mut self, place: String, name: String) {
        if self.places.contains(&place) {
            return;
        }
        // The first one has its place whatever its length, so that each call goes on.
        if !Rest::holds(&place, &mut self.for_items) && !self.places.is_empty() {
            self.unasked += 1;
            return;
        }
        self.places.push(place);
        match Rest::holds(&name, &mut self.for_names) {
            true => self.names.push(name),
            false => self.unnamed += 1,
        }
    }

    /// The same for a `piece` that stands around an item.
    fn adds_around(&mut self, piece: &Piece<'_>) {
        let place = piece.lines_as_place();
        if self.places.contains(&place) {
            return;
        }
        match Rest::holds(&place, &mut self.for_around) {
            true => self.places.push(place),
            false => self.unplaced += 1,
        }
    }

    /// What is said of it, where `command` reads the same code; empty where all stands here.
    fn told(&self, command: &str) -> String {
        if self.places.is_empty() {
            return String::new();
        }
        let what = match self.unasked {
            0 => "all that is still to come",
            _ => "what comes next",
        };
        let names = match (self.names.is_empty(), self.unnamed) {
            (true, _) => String::new(),
            (false, 0) => format!(": {}", self.names.join(", ")),
            (false, more) => format!(": {} and {more} more", self.names.join(", ")),
        };
        let unasked = match self.unasked {
            0 => String::new(),
            more => {
                format!(" {more} more have no place in it: ask for fewer at once.")
            }
        };
        let unplaced = match self.unplaced {
            0 => String::new(),
            more => format!(" {more} more that stand around these are only counted."),
        };
        format!(
            "\nClaude Code carries no more in one call. `{command} {}` prints {what}{names}.{unasked}{unplaced}\n",
            self.places.join(" ")
        )
    }
}

/// What is told so far.
struct Telling<'a> {
    shown: Shown<'a>,
    /// What its reader has.
    above: Option<&'a CodeAbove>,
    /// The bytes that are left.
    left: usize,
    rest: Rest,
}

impl<'a> ByName<'a> {
    /// The `items`, each below its head, with as much around it as `level` says, within what is `printed` at once.
    /// `goes_on` prints what has no room there, at the same level. `texts` gives the text of each file that is there.
    pub fn of(
        items: &'a [Wanted],
        (level, goes_on): (Level, String),
        printed: Printed,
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
            room: printed.part(),
            goes_on,
        })
    }

    /// The files whose code stands here.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// The bytes that the items' own code takes for a reader who has the code `above`.
    pub fn of_code(&self, above: &CodeAbove) -> usize {
        let mut shown = Shown::of(&[]);
        shown.above = Some(above).filter(|above| !above.is_empty());
        let sizes = self.items.iter().map(|wanted| {
            let size = self.size(wanted, &shown);
            shown.takes(wanted);
            size
        });
        sizes.sum()
    }

    /// All that a reader is told who has the code `above`, where so much of the call is `taken`. The items' own code goes
    /// before all that is around them, in the order that they were asked for. What has no room comes whole by the one command
    /// that the text begins with. Where the first is longer than a call shows, its first lines stand here.
    pub fn told(&self, above: &CodeAbove, taken: Taken) -> ToldCode {
        let above = Some(above).filter(|above| !above.is_empty());
        let mut telling = Telling {
            shown: Shown::of(&[]),
            above,
            left: self.room.saturating_sub(taken.all),
            rest: Rest::default(),
        };
        telling.shown.above = above;
        self.keeps_for_the_rest(&mut telling);
        let stands = self.stands(&mut telling, taken);
        let is_whole = |one: &&Stands| matches!(one, Stands::Whole);
        let mut to_come = stands.iter().filter(is_whole).count();
        let text = self
            .items
            .iter()
            .zip(&stands)
            .map(|one| {
                to_come -= usize::from(is_whole(&one.1));
                self.one(one, to_come, &mut telling)
            })
            .collect::<String>();
        let text = telling.rest.told(&self.goes_on) + &text;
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

    /// How each of the items stands, in their order, with the room for its own code taken.
    fn stands(&self, telling: &mut Telling<'_>, taken: Taken) -> Vec<Stands> {
        let mut chosen = Shown::of(&[]);
        chosen.above = telling.above;
        let mut stands = Vec::new();
        for wanted in self.items {
            let Some(left) = telling.left.checked_sub(self.size(wanted, &chosen)) else {
                stands.push(Stands::Later);
                continue;
            };
            telling.left = left;
            stands.push(Stands::Whole);
            chosen.takes(wanted);
        }
        let is_none = stands.iter().all(|one| matches!(one, Stands::Later));
        if let (true, Some(wanted), Some(first)) =
            (is_none, self.items.first(), stands.first_mut())
        {
            // The next call has the room that only this one gives away, and may hold it whole.
            let next = telling.left + taken.once;
            if taken.once == 0 || self.size(wanted, &chosen) > next {
                let (around, lines) = self.keeps_for_lists(wanted, telling.left);
                let room = telling.left.saturating_sub(around);
                let end = self.cut(wanted, room);
                *first = Stands::UpTo { end, room, lines };
                telling.left = around;
            }
        }
        stands
    }

    /// The bytes that stay free for what is told around the code of `wanted` where that is cut, and those of each kind of list
    /// in them.
    fn keeps_for_lists(&self, wanted: &Wanted, left: usize) -> (usize, usize) {
        let around = &wanted.around;
        let lists = Group::in_lines_around(around, self.level);
        let whole = Group::around(around, self.level);
        let whole = whole
            .iter()
            .filter(|group| group.section != Section::Change)
            .count();
        let lines = PLACES.min(left / LINES);
        let heads = (lists.len() + whole) * (wanted.command.len() + QUOTE);
        let kinds = usize::from(!lists.is_empty()) + usize::from(whole > 0);
        let unknown = match around.is_alone {
            true => 0,
            false => Head::unknown(&around.reaches).concat().len(),
        };
        (unknown + heads + kinds * lines, lines)
    }

    /// The bytes that the own code of `wanted` takes with its heads.
    fn size(&self, wanted: &Wanted, shown: &Shown<'_>) -> usize {
        let groups = Group::around(&wanted.around, self.level).into_iter();
        let own = groups.filter(|group| group.section == Section::Change);
        own.map(|own| shown.size(&own, &self.texts)).sum::<usize>() + wanted.head.len()
    }

    /// Keeps the room of the command for what the next call prints, where not all may have room here.
    fn keeps_for_the_rest(&self, telling: &mut Telling<'_>) {
        let groups = self.items.iter().flat_map(|wanted| {
            let groups = Group::around(&wanted.around, self.level);
            groups
                .into_iter()
                .filter(|group| group.section != Section::Change)
        });
        let (mut size, mut places) = (0, 0);
        for group in groups {
            size += telling.shown.size(&group, &self.texts);
            places += group
                .pieces
                .iter()
                .map(|piece| piece.lines_as_place().len() + 1)
                .sum::<usize>();
        }
        let own = self.items.iter();
        size += own
            .map(|wanted| self.size(wanted, &telling.shown))
            .sum::<usize>();
        // Beside the code stand lines, which take a part of the room too.
        let lines = match places {
            0 => 0,
            _ => telling.left / LINES,
        };
        let of_items = self.items.iter().map(|wanted| wanted.place.len() + 1);
        let changed = self
            .items
            .iter()
            .flat_map(|wanted| &wanted.around.reaches.changed);
        let names = changed.map(|own| own.name.len() + 4);
        let names = names.sum::<usize>() + "the rest of ".len();
        let rest = &mut telling.rest;
        rest.for_around = places.min(telling.left / LINES);
        // However many were asked for, half of the room stays for their code.
        rest.for_items = of_items.sum::<usize>().min(telling.left / 2);
        rest.for_names = names.min(telling.left / LINES);
        if size + lines <= telling.left {
            return;
        }
        let places = rest.for_around + rest.for_items + rest.for_names;
        let kept = Rest::FRAME + self.goes_on.len() + places;
        telling.left = telling.left.saturating_sub(kept);
    }

    /// The line behind the last of `wanted` that `left` bytes take and that parts none of its short functions; its first one
    /// where that alone is longer.
    fn cut(&self, wanted: &Wanted, left: usize) -> u32 {
        let Some(own) = wanted.around.reaches.changed.first() else {
            return 0;
        };
        let text = self.texts.get(&own.at.file).map_or("", String::as_str);
        let heads = wanted.head.len() + own.name.len() + own.at.file.len() + FRAME;
        let mut left = left.saturating_sub(heads);
        let lines = (1..)
            .zip(text.lines())
            .skip_while(|(nth, _)| *nth < own.body.start);
        let fits = lines.take_while(|(nth, line)| {
            let rest = left.checked_sub(Printed::line(line));
            left = rest.unwrap_or_default();
            *nth < own.body.end && rest.is_some()
        });
        let end = fits.last().map_or(own.body.start, |(nth, _)| nth + 1);
        let parted = wanted
            .uncut
            .iter()
            .filter(|one| one.start > own.body.start && one.start < end && end < one.end);
        parted.map(|one| one.start).min().unwrap_or(end)
    }

    /// The beginning of the line `number` of `file`, for which `left` bytes are no room, and how much of it is missing.
    fn begins(&self, (file, number): (&str, u32), left: usize) -> String {
        let text = self.texts.get(file).map_or("", String::as_str);
        let above = usize::try_from(number)
            .unwrap_or_default()
            .saturating_sub(1);
        let line = text.lines().nth(above).unwrap_or_default();
        let end = line.floor_char_boundary(left.saturating_sub(BEGINNING));
        let (begins, lacks) = line.split_at(end);
        format!(
            "\n{number:>6}  {begins}\nThe line goes on: {} bytes of it have no room in this call.\n",
            lacks.len()
        )
    }

    /// The first lines of `piece`, those before `end` within `room` bytes; `rest` has the others then.
    fn first_lines(
        &self,
        piece: &Piece<'_>,
        (end, room): (u32, usize),
        shown: &mut Shown<'_>,
        rest: &mut Rest,
    ) -> String {
        let body = piece.body.start..end.min(piece.body.end);
        let (told, behind) = match body.is_empty() {
            true => {
                let line = (piece.at.file.as_str(), body.start);
                (self.begins(line, room), body.start + 1)
            }
            false => {
                let part = Group {
                    section: Section::Change,
                    title: String::new(),
                    step: None,
                    pieces: vec![Piece {
                        body: &body,
                        ..piece.clone()
                    }],
                };
                let told = part.told(&self.texts, shown, &[]);
                (told.into_iter().skip(1).collect(), body.end)
            }
        };
        let behind = behind..piece.body.end;
        if !behind.is_empty() {
            let place = Piece::lines_at(&piece.at.file, &behind);
            rest.adds(place, format!("the rest of `{}`", piece.name));
        }
        told
    }

    /// One of them, where so many that stand whole are `to_come` behind it.
    fn one(
        &self,
        (wanted, stands): (&Wanted, &Stands),
        to_come: usize,
        Telling {
            shown,
            above,
            left: all,
            rest,
        }: &mut Telling<'_>,
    ) -> String {
        let texts = &self.texts;
        // Lines have the same share for each item, and whole code all that the lines of those to come leave.
        let share = *all / (to_come + 1);
        let left = *all - to_come * (share / LINES);
        let Wanted { head, around, .. } = wanted;
        let (own, groups): (Vec<_>, Vec<_>) = Group::around(around, self.level)
            .into_iter()
            .partition(|group| group.section == Section::Change);
        let mut item = head.clone();
        match *stands {
            Stands::Whole => {
                for group in &own {
                    // It stands below its own name, and needs no other head.
                    item.extend(group.told(texts, shown, &[]).into_iter().skip(1));
                }
            }
            Stands::UpTo { end, room, .. } => {
                for piece in own.iter().flat_map(|group| &group.pieces) {
                    item += &self.first_lines(piece, (end, room), shown, rest);
                }
            }
            Stands::Later => {
                let names = own.iter().flat_map(|group| &group.pieces);
                let names: Vec<String> =
                    names.map(|piece| format!("`{}`", piece.name)).collect();
                // What stands around it comes with it.
                rest.adds(wanted.place.clone(), names.join(", "));
                return String::new();
            }
        }
        let mut told = match around.is_alone {
            true => String::new(),
            false => Head::unknown(&around.reaches).concat(),
        };
        let lists = Group::in_lines_around(around, self.level);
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
        let mut room = match (stands, self.level.around) {
            (Stands::UpTo { lines, .. }, _) => *lines,
            (_, true) => share / LINES,
            (_, false) => share.min(PLACES),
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
            let is_whole = list.lines.len() == list.count;
            let others = match self.level.around {
                true => None,
                false => wanted.others(group, list.lines.len()),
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
        let (whole, short) = match stands {
            Stands::UpTo { .. } => (Vec::new(), groups),
            _ => shown.whole(groups, texts, (room, room / LINES)),
        };
        let short = Group::joined(short);
        for group in Group::joined(whole) {
            told.extend(group.told(texts, shown, &short));
        }
        if !short.is_empty() {
            told += "\nThese come by the command above:\n";
            for piece in short.iter().flat_map(|group| &group.pieces) {
                rest.adds_around(piece);
            }
            // Each kind has its share, so that many callers leave the tests theirs.
            let share = match stands {
                Stands::UpTo { lines, .. } => *lines,
                _ => share / LINES,
            };
            let share = share / short.len();
            let short = short.iter().flat_map(|group| group.in_lines(share).told);
            told.extend(short.map(|line| line.text));
        }
        told += &lines;
        *all = all.saturating_sub(told.len());
        item + &told
    }
}

impl ByName<'_> {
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

impl Shown<'_> {
    /// Notes that the own code of `wanted` stands: what two items hold stands once, and takes room once.
    fn takes(&mut self, wanted: &Wanted) {
        for own in &wanted.around.reaches.changed {
            for line in Piece::lines_of(&own.body) {
                self.lines.add(&own.at.file, line);
            }
        }
    }
}

impl<'a> Piece<'a> {
    /// Its lines, as a shell reads them.
    fn lines_as_place(&self) -> String {
        Piece::lines_at(&self.at.file, self.body)
    }

    /// The `lines` of `file` and nothing around them, as a shell reads them: by one line alone somebody asks for all that it is
    /// in.
    fn lines_at(file: &str, lines: &Range<u32>) -> String {
        let place = format!("{file}:{}-{}", lines.start, lines.end.saturating_sub(1));
        // No name of a file holds a zero byte, which alone can't be quoted.
        shlex::try_quote(&place)
            .map_or_else(|_| "<file>:<line>".to_owned(), Cow::into_owned)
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
