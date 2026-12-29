//! What of a stored type is read by which: the type that a commit has in the place of an older one, and whether a value reads
//! that was written in another shape.

use super::stored::{
    Broken,
    Changes as _,
};
use co_facts::{
    Stored,
    StoredAs,
    StoredField,
    StoredName,
};
use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
};

/// So many types are looked into, one within the other: a type may hold itself.
pub(crate) const DEEPEST: u8 = 6;
/// So much work goes into the types within the types of one change, in the units of [`Both::pays`].
const MOST_WORK: u64 = 100_000_000;
/// Types that take in a value of any shape.
const TAKES_ALL: [&str; 3] = [
    "serde_json::value::Value",
    "serde_core::de::ignored_any::IgnoredAny",
    "serde::de::ignored_any::IgnoredAny",
];

/// The stored types of a commit, by their paths.
#[derive(Default)]
struct Types<'f>(HashMap<&'f str, &'f Stored>);

/// Where the form of a type stands.
#[derive(Clone, Copy)]
struct Shape<'f> {
    /// The type whose fields and kinds it has.
    of: &'f Stored,
    /// What it is stored as in their place.
    alone: Option<&'f StoredAs>,
}

/// What a type is read or written as.
pub(crate) struct Form<'f> {
    /// The type whose fields and kinds it has.
    pub(crate) of: &'f Stored,
    /// That form, under the path of the type that was asked about.
    pub(crate) stored: Stored,
}

/// The stored types before a change and after it.
pub(crate) struct Both<'f> {
    before: Types<'f>,
    after: Types<'f>,
    /// The types that may have taken the place of one that is gone, by its path.
    came: HashMap<&'f str, Vec<&'f Stored>>,
    /// Whether a shape reads another one, as far as so many types within: each pair is compared once.
    told: RefCell<BTreeMap<(StoredAs, StoredAs, u8), bool>>,
    /// The work that is left of [`MOST_WORK`].
    left: Cell<u64>,
}

/// What stands in the place of a type.
pub(crate) enum Now<'f> {
    /// This one.
    One(&'f Stored),
    /// One of these, none of which reads what it wrote.
    OneOf(Vec<&'f Stored>),
    /// None.
    Gone,
}

impl<'f> Types<'f> {
    fn of(all: &'f [Stored]) -> Types<'f> {
        Types(all.iter().map(|one| (one.path.as_str(), one)).collect())
    }

    /// What `one` is stored as, where `side` tells the type in its place.
    fn shape(
        &self,
        one: &'f Stored,
        side: fn(&Stored) -> Option<&StoredAs>,
    ) -> Shape<'f> {
        let mut of = one;
        for _ in 0..DEEPEST {
            let Some(shape) = side(of) else {
                break;
            };
            match self.own(shape) {
                Some(next) => of = next,
                None => {
                    return Shape {
                        of,
                        alone: Some(shape),
                    };
                }
            }
        }
        Shape { of, alone: None }
    }

    fn own(&self, shape: &StoredAs) -> Option<&'f Stored> {
        match shape {
            StoredAs::Own { path, .. } => self.0.get(path.as_str()).copied(),
            _ => None,
        }
    }
}

impl<'f> Shape<'f> {
    fn parts(self) -> u64 {
        self.alone.map_or_else(|| self.of.parts(), Filled::parts)
    }

    /// The form, under the path of `one`.
    fn form(self, one: &Stored) -> Form<'f> {
        let stored = match self.alone {
            Some(shape) => self.of.alone(shape),
            None => self.of.clone(),
        };
        Form {
            of: self.of,
            stored: Stored {
                path: one.path.clone(),
                ..stored
            },
        }
    }
}

impl<'f> Both<'f> {
    pub(crate) fn of(before: &'f [Stored], after: &'f [Stored]) -> Both<'f> {
        let mut both = Both {
            before: Types::of(before),
            after: Types::of(after),
            came: HashMap::new(),
            told: RefCell::default(),
            left: Cell::new(MOST_WORK),
        };
        let came: Vec<&Stored> = after
            .iter()
            .filter(|one| !both.before.0.contains_key(one.path.as_str()))
            .collect();
        for stood in before {
            if both.after.0.contains_key(stood.path.as_str()) {
                continue;
            }
            let wrote = both.written(stood).stored;
            let takes = came.iter().copied().filter(|one| {
                one.name() == stood.name()
                    && one.is_half == stood.is_half
                    && both.read(one).stored.shares(&wrote)
            });
            let takes: Vec<&Stored> = takes.collect();
            both.came.insert(&stood.path, takes);
        }
        both
    }

    /// What `one`, a type after the change, is read as.
    pub(crate) fn read(&self, one: &'f Stored) -> Form<'f> {
        self.after.shape(one, |of| of.reads_as.as_ref()).form(one)
    }

    /// What `stood`, a type before the change, was written as.
    pub(crate) fn written(&self, stood: &'f Stored) -> Form<'f> {
        let shape = self.before.shape(stood, |of| of.writes_as.as_ref());
        shape.form(stood)
    }

    /// What stands in the place of `stood`.
    pub(crate) fn now(&self, stood: &'f Stored) -> Now<'f> {
        if let Some(one) = self.after.0.get(stood.path.as_str()) {
            return Now::One(one);
        }
        let came = self.came.get(stood.path.as_str());
        let came = came.map(Vec::as_slice).unwrap_or_default();
        let wrote = self.written(stood).stored;
        let whole = |one: &&&Stored| self.breaks(one, &wrote, DEEPEST).is_empty();
        match (came.iter().find(whole), came) {
            (Some(one), _) | (None, [one]) => Now::One(one),
            (None, []) => Now::Gone,
            (None, _) => Now::OneOf(came.to_vec()),
        }
    }

    /// What breaks where `one` reads what was written as `wrote`.
    fn breaks(&self, one: &'f Stored, wrote: &Stored, deep: u8) -> Vec<Broken> {
        self.read(one).stored.breaks(wrote, self, deep)
    }

    /// Whether a value of the shape `now` reads what was written in the shape `was`, as far as `deep` types within.
    pub(crate) fn reads(&self, now: &StoredAs, was: &StoredAs, deep: u8) -> bool {
        if now == was {
            return true;
        }
        match (now, was) {
            (StoredAs::Maybe(now), StoredAs::Maybe(was)) => self.reads(now, was, deep),
            (StoredAs::Maybe(now), was) => self.reads(now, was, deep),
            (StoredAs::Number(now), StoredAs::Number(was)) => now.holds(was),
            (StoredAs::List(now), StoredAs::List(was)) => self.reads(now, was, deep),
            (StoredAs::Map(key, now), StoredAs::Map(old, was)) => {
                // Each key is written as a text.
                (**key == StoredAs::Text || self.reads(key, old, deep))
                    && self.reads(now, was, deep)
            }
            (StoredAs::Row(now), StoredAs::Row(was)) => self.read_each(now, was, deep),
            (StoredAs::Own { path, of }, StoredAs::Own { path: old, of: had })
                if path == old || self.took(path, old) =>
            {
                self.read_each(of, had, deep)
            }
            (StoredAs::Other(now), StoredAs::Other(was)) => now.is_named_as(was),
            (StoredAs::Own { path, .. }, _) if TAKES_ALL.contains(&path.as_str()) => true,
            _ => deep == 0 || self.reads_once(now, was, deep - 1),
        }
    }

    fn read_each(&self, now: &[StoredAs], was: &[StoredAs], deep: u8) -> bool {
        let mut both = now.iter().zip(was);
        now.len() == was.len() && both.all(|(now, was)| self.reads(now, was, deep))
    }

    /// Whether the type `path` may stand in the place of `old`, which is gone: that pair is told by itself.
    fn took(&self, path: &str, old: &str) -> bool {
        let came = self.came.get(old).into_iter().flatten();
        came.into_iter().any(|one| one.path == path)
    }

    /// [`Both::reads_within`], whose answer is kept.
    fn reads_once(&self, now: &StoredAs, was: &StoredAs, deep: u8) -> bool {
        let pair = (now.clone(), was.clone(), deep);
        if let Some(reads) = self.told.borrow().get(&pair) {
            return *reads;
        }
        if self.left.get() == 0 {
            return false;
        }
        let reads = self.reads_within(now, was, deep);
        self.told.borrow_mut().insert(pair, reads);
        reads
    }

    /// Takes the work of comparing two types with so many parts together, the square of that number: false where less is left.
    pub(crate) fn pays(&self, parts: u64) -> bool {
        let left = self.left.get().checked_sub(parts.saturating_mul(parts));
        self.left.set(left.unwrap_or_default());
        left.is_some()
    }

    /// [`Both::reads`] of two shapes that differ, by what the types of the program among them are stored as. Where no
    /// work is left it is false, so that the change is asked about.
    fn reads_within(&self, now: &StoredAs, was: &StoredAs, deep: u8) -> bool {
        let reads = self.after.own(now);
        let wrote = self.before.own(was);
        let of_reads = reads.map(|one| self.after.shape(one, |of| of.reads_as.as_ref()));
        let of_wrote =
            wrote.map(|stood| self.before.shape(stood, |of| of.writes_as.as_ref()));
        let parts = |of: Option<Shape<'_>>, made: &StoredAs| {
            made.parts().saturating_mul(of.map_or(1, Shape::parts))
        };
        // Before a type is copied.
        if !self.pays(parts(of_reads, now).saturating_add(parts(of_wrote, was))) {
            return false;
        }
        let reads = reads.map(|one| self.read(one).stored.made_with(now));
        let wrote = wrote.map(|stood| self.written(stood).stored.made_with(was));
        match (reads, wrote) {
            (Some(read), Some(wrote)) => {
                read.breaks(&wrote, self, deep).is_empty()
                    || read
                        .lone()
                        .is_some_and(|field| self.reads(&field.of, was, deep))
                    || wrote
                        .lone()
                        .is_some_and(|field| self.reads(now, &field.of, deep))
            }
            (Some(read), None) => read
                .lone()
                .is_some_and(|field| self.reads(&field.of, was, deep)),
            (None, Some(wrote)) => match wrote.lone() {
                Some(field) => self.reads(now, &field.of, deep),
                None => *now == StoredAs::Text && wrote.is_a_word(),
            },
            (None, None) => false,
        }
    }
}

/// How the value of a type is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// As that of its one field, which has no name.
    Lone,
    /// By its fields.
    Fields,
    /// By its kinds.
    Kinds,
}

impl Layout {
    /// How a value is laid out so.
    pub(crate) fn says(self) -> &'static str {
        match self {
            Layout::Lone => "as one value",
            Layout::Fields => "by its fields",
            Layout::Kinds => "by its kinds",
        }
    }
}

/// A stored type as a whole.
pub(crate) trait Laid {
    /// The last part of its path.
    fn name(&self) -> &str;

    fn layout(&self) -> Layout;

    /// Its one field, where it is stored as that alone.
    fn lone(&self) -> Option<&StoredField>;

    /// Whether each value of it is the name of its kind.
    fn is_a_word(&self) -> bool;

    /// Whether it has a field or a kind that `wrote` has too.
    fn shares(&self, wrote: &Self) -> bool;

    /// The number of its kinds and of the shapes in its fields.
    fn parts(&self) -> u64;

    /// The type stored as a value of `shape` alone.
    fn alone(&self, shape: &StoredAs) -> Stored;

    /// The type with `fields` and no kinds.
    fn with(&self, fields: Vec<StoredField>) -> Stored;

    /// The type as `shape` makes it, with what that gives for its parameters.
    fn made_with(self, shape: &StoredAs) -> Self;
}

/// A shape that may hold what the type around it is made with.
pub(crate) trait Filled {
    /// The same with `given` in the place of the parameters.
    fn filled(&self, given: &[StoredAs]) -> StoredAs;

    /// The number of shapes in it, itself included.
    fn parts(&self) -> u64;
}

impl Filled for StoredAs {
    fn filled(&self, given: &[StoredAs]) -> StoredAs {
        let boxed = |of: &StoredAs| Box::new(of.filled(given));
        let each =
            |all: &[StoredAs]| all.iter().map(|of| of.filled(given)).collect::<Vec<_>>();
        match self {
            StoredAs::Given(at) => {
                let at = usize::try_from(*at).ok();
                let of = at.and_then(|at| given.get(at));
                of.unwrap_or(self).clone()
            }
            StoredAs::Maybe(of) => StoredAs::Maybe(boxed(of)),
            StoredAs::List(of) => StoredAs::List(boxed(of)),
            StoredAs::Map(key, of) => StoredAs::Map(boxed(key), boxed(of)),
            StoredAs::Row(all) => StoredAs::Row(each(all)),
            StoredAs::Own { path, of } => StoredAs::Own {
                path: path.clone(),
                of: each(of),
            },
            StoredAs::Truth
            | StoredAs::Number(_)
            | StoredAs::Text
            | StoredAs::Other(_) => self.clone(),
        }
    }
    fn parts(&self) -> u64 {
        let within = match self {
            StoredAs::Maybe(of) | StoredAs::List(of) => of.parts(),
            StoredAs::Map(key, of) => key.parts() + of.parts(),
            StoredAs::Row(all) | StoredAs::Own { of: all, .. } => {
                all.iter().map(Filled::parts).sum()
            }
            StoredAs::Truth
            | StoredAs::Number(_)
            | StoredAs::Text
            | StoredAs::Given(_)
            | StoredAs::Other(_) => 0,
        };
        within + 1
    }
}

impl Laid for Stored {
    fn name(&self) -> &str {
        self.path.rsplit("::").next().unwrap_or(&self.path)
    }

    fn layout(&self) -> Layout {
        match self.lone() {
            Some(_) => Layout::Lone,
            None if self.kinds.is_empty() => Layout::Fields,
            None => Layout::Kinds,
        }
    }

    fn lone(&self) -> Option<&StoredField> {
        match self.fields.as_slice() {
            [field]
                if self.kinds.is_empty()
                    && field.name.writes == "0"
                    && field.flat.is_none() =>
            {
                Some(field)
            }
            _ => None,
        }
    }

    fn is_a_word(&self) -> bool {
        !self.kinds.is_empty() && self.fields.is_empty() && self.told_by.is_empty()
    }

    fn shares(&self, wrote: &Stored) -> bool {
        let names = |of: &Stored| -> BTreeSet<String> {
            let fields = of.fields.iter().map(|field| &field.name);
            let all = fields.chain(&of.kinds);
            all.flat_map(|name| name.reads.iter().chain([&name.writes]).cloned())
                .collect()
        };
        !names(self).is_disjoint(&names(wrote))
    }

    fn made_with(mut self, shape: &StoredAs) -> Stored {
        if let StoredAs::Own { of: given, .. } = shape {
            for field in &mut self.fields {
                field.of = field.of.filled(given);
            }
        }
        self
    }

    fn parts(&self) -> u64 {
        let fields = self.fields.iter().map(|field| field.of.parts());
        let kinds = self.kinds.iter().map(|_| 1);
        fields.chain(kinds).sum()
    }

    fn alone(&self, shape: &StoredAs) -> Stored {
        let field = StoredField {
            name: StoredName {
                writes: "0".to_owned(),
                reads: vec!["0".to_owned()],
            },
            kind: None,
            line: self.line,
            required: true,
            flat: None,
            of: shape.clone(),
            may_go: false,
        };
        Stored {
            strict: false,
            takes_any_kind: false,
            ..self.with(vec![field])
        }
    }

    fn with(&self, fields: Vec<StoredField>) -> Stored {
        Stored {
            file: self.file.clone(),
            line: self.line,
            path: self.path.clone(),
            strict: self.strict,
            takes_any_kind: self.takes_any_kind,
            told_by: Vec::new(),
            fields,
            kinds: Vec::new(),
            reads_as: self.reads_as.clone(),
            writes_as: self.writes_as.clone(),
            is_half: self.is_half,
        }
    }
}

/// The name of a number's type.
trait Holds {
    /// Whether a number of this type holds each one of the type `was`.
    fn holds(&self, was: &str) -> bool;

    /// Whether it has a sign, and how many bits it has beside that.
    fn width(&self) -> Option<(bool, u32)>;
}

impl Holds for str {
    fn holds(&self, was: &str) -> bool {
        if self.starts_with('f') {
            return true;
        }
        let (Some((signed, bits)), Some((had_sign, had))) = (self.width(), was.width())
        else {
            return false;
        };
        bits >= had && (signed || !had_sign)
    }

    fn width(&self) -> Option<(bool, u32)> {
        let (sign, bits) = self.split_at_checked(1)?;
        let bits = match bits {
            "size" => 64,
            bits => bits.parse().ok()?,
        };
        match sign {
            "i" => Some((true, bits - 1)),
            "u" => Some((false, bits)),
            _ => None,
        }
    }
}

/// A type or a function as the code writes it.
pub(crate) trait NamedAs {
    /// Whether it has the names of `was`, wherever each of them stands.
    fn is_named_as(&self, was: &str) -> bool;
}

impl NamedAs for str {
    fn is_named_as(&self, was: &str) -> bool {
        let names = |text: &str| -> Vec<String> {
            let is_of_path = |of: char| of.is_alphanumeric() || of == '_' || of == ':';
            text.split(|of: char| !is_of_path(of))
                .filter_map(|path| path.rsplit("::").next().map(str::to_owned))
                .collect()
        };
        names(self) == names(was)
    }
}
