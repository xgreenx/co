//! The change of a type that serde writes and reads which a reader of older data does not survive.

use super::{
    forms::{
        Both,
        DEEPEST,
        Filled as _,
        Form,
        Laid as _,
        NamedAs as _,
        Now,
    },
    kept::{
        Kept,
        Lack,
        Proof,
        Told,
    },
};
use co_facts::{
    Find,
    Stored,
    StoredAs,
    StoredField,
    StoredName,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

/// The lint of a change that a reader of older data does not survive.
pub const STORED: &str = "stored-form";
/// The lint of such a change that no test can show, by the form of the type.
pub const UNPROVABLE: &str = "stored-unprovable";
/// The name of a find that tells of a change which a test shows on a value of the version before.
pub const SHOWN: &str = "stored-shown";

/// What a change does to stored types.
pub(crate) trait Changes: Sized {
    /// The types of `before` that stand in `after` in a form that breaks a reader, each named with what breaks, by what their
    /// commits tell of them: whoever stores such a type has to read what the version before wrote. A type that no other version
    /// reads is passed over. What a test shows is told by itself, and what none can show is asked by [`UNPROVABLE`].
    fn changed(before: (&[Self], &Kept), after: (&[Self], &Kept)) -> Vec<Find>;

    /// What it does to a reader of `stood`, the same type before, where `both` tells the types that lie in it, as far as
    /// `deep` within.
    fn breaks(&self, stood: &Self, both: &Both<'_>, deep: u8) -> Vec<Broken>;

    /// Whether one of its kinds, which are told apart by what they hold alone, reads `stood`, which has none.
    fn has_a_kind_for(&self, stood: &Self, both: &Both<'_>, deep: u8) -> bool;

    /// The find of `lint` about each `broken` thing together, with what mends it, beside the text that would show it or why
    /// none does.
    fn asks(&self, lint: &str, broken: &[(Broken, String)]) -> Option<Find>;

    /// The find of what is `shown`, each by a test.
    fn shown(&self, shown: &[(Broken, String)]) -> Option<Find>;

    /// A find of `lint` about each `broken` thing.
    fn find(&self, lint: &str, broken: &[&Broken], says: String) -> Option<Find>;
}

impl Changes for Stored {
    fn changed(
        (before, kept): (&[Stored], &Kept),
        (after, keeps): (&[Stored], &Kept),
    ) -> Vec<Find> {
        let both = Both::of(before, after);
        let mut finds = Vec::new();
        for was in before.iter().filter(|was| !was.is_half) {
            let Form { of, stored: stood } = both.written(was);
            let (one, breaks) = match both.now(was) {
                Now::Gone => continue,
                Now::OneOf(came) => {
                    let first = came[0].clone();
                    let breaks = came
                        .iter()
                        .map(|one| Broken::kind(Break::Moved, first.line, &one.path));
                    (first.clone(), breaks.collect())
                }
                Now::One(now) => {
                    let read = both.read(now);
                    // Both are stored as one type, which is asked about by itself.
                    if of.path == read.of.path && of.path != was.path && !of.is_half {
                        continue;
                    }
                    let mut one = read.stored;
                    let mut breaks = one.breaks(&stood, &both, DEEPEST);
                    if read.of.path != now.path && of.path != read.of.path {
                        // What the change names in its place may be older than the change.
                        one.file.clone_from(&now.file);
                        breaks.iter_mut().for_each(|broken| broken.line = now.line);
                    }
                    (one, breaks)
                }
            };
            if breaks.is_empty() || kept.is_apart(keeps, was) {
                continue;
            }
            let (mut open, mut unprovable, mut shown) =
                (Vec::new(), Vec::new(), Vec::new());
            let older = keeps.older(&stood);
            for broken in breaks {
                match older.shows(&broken) {
                    Proof::By(test) => shown.push((broken, test)),
                    Proof::Lacking(lack) => {
                        let lay = stood.lays(&lack);
                        open.push((broken, lay));
                    }
                    Proof::Beyond(why) => {
                        let none =
                            format!(". No text of the version before shows it: {why}");
                        unprovable.push((broken, none));
                    }
                }
            }
            finds.extend(one.asks(STORED, &open));
            finds.extend(one.asks(UNPROVABLE, &unprovable));
            finds.extend(one.shown(&shown));
        }
        finds
    }

    fn breaks(&self, stood: &Stored, both: &Both<'_>, deep: u8) -> Vec<Broken> {
        let mut breaks = Vec::new();
        if self.layout() != stood.layout() {
            let is_empty = stood.fields.is_empty() && stood.kinds.is_empty();
            if !is_empty && !self.has_a_kind_for(stood, both, deep) {
                let had = stood.layout().says();
                breaks.push(Broken::kind(Break::Form, self.line, had));
            }
            return breaks;
        }
        if self.told_by != stood.told_by {
            breaks.push(Broken::kind(Break::Tag, self.line, "tag"));
        }
        for had in &stood.kinds {
            if !self.takes_any_kind && !self.kinds.iter().any(|kind| kind.reads(had)) {
                breaks.push(Broken::kind(Break::LostKind, self.line, &had.writes));
            }
        }
        for (kind, stood_kind) in self.pairs(stood) {
            // What stands in the place of a flat field has names of its own, which nobody sees here.
            if self.has_flat_of(kind, stood, stood_kind) {
                let own = self.of_kind(kind);
                let had = stood.of_kind(stood_kind);
                breaks.extend(Broken::come(&own, &had, stood_kind));
                breaks.extend(Broken::turn(&own, &had, |now, was| {
                    both.reads(now, was, deep)
                }));
                breaks.extend(Broken::go(self, &own, &had));
            }
        }
        breaks.sort();
        breaks
    }

    fn has_a_kind_for(&self, stood: &Stored, both: &Both<'_>, deep: u8) -> bool {
        let is_told_by_name = !self.told_by.iter().any(|told| told == "untagged");
        if is_told_by_name || !stood.kinds.is_empty() {
            return false;
        }
        let mut own: BTreeMap<&str, Vec<&StoredField>> = BTreeMap::new();
        for field in &self.fields {
            if let Some(kind) = &field.kind {
                own.entry(kind).or_default().push(field);
            }
        }
        let had = stood.parts();
        self.kinds.iter().any(|kind| {
            let own = own.get(kind.writes.as_str());
            let own = own.map(Vec::as_slice).unwrap_or_default();
            let parts: u64 = own.iter().map(|field| field.of.parts()).sum();
            // Before the fields are copied.
            if !both.pays(parts.saturating_add(had)) {
                return false;
            }
            let fields = own.iter().map(|&field| StoredField {
                kind: None,
                ..field.clone()
            });
            let of_kind = self.with(fields.collect());
            of_kind.layout() == stood.layout()
                && of_kind.breaks(stood, both, deep).is_empty()
        })
    }

    fn asks(&self, lint: &str, broken: &[(Broken, String)]) -> Option<Find> {
        let all: Vec<&Broken> = broken.iter().map(|(broken, _)| broken).collect();
        let same = |one: &&Broken, next: &&Broken| one.how == next.how;
        let mends: Vec<String> = all
            .chunk_by(same)
            .map(|same| same[0].how.mend(&Broken::list(same)))
            .collect();
        let ways: BTreeSet<&str> = broken.iter().map(|(_, way)| way.as_str()).collect();
        let ways: Vec<&str> = ways.into_iter().collect();
        let says = format!("{}: {}{}", self.told(&all), mends.join(", "), ways.concat());
        self.find(lint, &all, says)
    }

    fn shown(&self, shown: &[(Broken, String)]) -> Option<Find> {
        let all: Vec<&Broken> = shown.iter().map(|(broken, _)| broken).collect();
        let (_, test) = shown.first()?;
        let says = format!("{}: shown by `{test}`", self.told(&all));
        self.find(SHOWN, &all, says)
    }

    fn find(&self, lint: &str, broken: &[&Broken], says: String) -> Option<Find> {
        let names: Vec<&str> = broken.iter().map(|one| one.says.as_str()).collect();
        Some(Find {
            file: self.file.clone(),
            line: broken.iter().map(|one| one.line).min()?,
            lint: lint.to_owned(),
            key: format!("{}::{}", self.name(), names.join(",")),
            says,
        })
    }
}

/// A stored type in the words of a find.
trait Words {
    /// What `broken` does to it.
    fn told(&self, broken: &[&Broken]) -> String;

    /// How a text of the version before shows a break, by what it `lacks`.
    fn lays(&self, lacks: &Lack) -> String;
}

impl Words for Stored {
    fn told(&self, broken: &[&Broken]) -> String {
        let says: Vec<String> = broken
            .chunk_by(|one, next| one.how == next.how)
            .map(|same| same[0].how.says(&Broken::list(same)))
            .collect();
        format!("`{}` {}", self.name(), says.join(", and "))
    }

    fn lays(&self, lacks: &Lack) -> String {
        let (name, path) = (self.name(), self.path.replace("::", "."));
        let reads = "by the program's own reader and say what comes out";
        match lacks {
            Lack::Text => format!(
                ", or lay a `{name}` of the version before in `tests/stored/{path}.json`, and let a test read it {reads}"
            ),
            Lack::Value(why) => format!(
                ", or add a `{name}` of the version before as one more line of `tests/stored/{path}.jsonl`, leave the older \
                 values, and let a test read it {reads} ({why})"
            ),
            Lack::Test(file) => format!(
                ", or let a test read `{file}` {reads} (no test that runs names it)"
            ),
        }
    }
}

/// The parts of a stored type.
trait Parts {
    /// Its kinds that `stood` had too, by the name of each here and there; the type itself where it has none.
    fn pairs<'s>(&'s self, stood: &'s Self) -> Vec<(Option<&'s str>, Option<&'s str>)>;

    /// The types whose fields stand in the place of a field of `kind`.
    fn flat_of(&self, kind: Option<&str>) -> BTreeSet<&str>;

    /// Whether those of `kind` have the names of those that `stood` had of `stood_kind`.
    fn has_flat_of(
        &self,
        kind: Option<&str>,
        stood: &Self,
        stood_kind: Option<&str>,
    ) -> bool;

    /// The fields of `kind` that stand under a name of their own.
    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField>;
}

impl Parts for Stored {
    fn pairs<'s>(&'s self, stood: &'s Stored) -> Vec<(Option<&'s str>, Option<&'s str>)> {
        if self.kinds.is_empty() && stood.kinds.is_empty() {
            return vec![(None, None)];
        }
        let both = self.kinds.iter().filter_map(|kind| {
            let had = stood.kinds.iter().find(|had| kind.reads(had))?;
            Some((Some(kind.writes.as_str()), Some(had.writes.as_str())))
        });
        both.collect()
    }

    fn flat_of(&self, kind: Option<&str>) -> BTreeSet<&str> {
        let own = self
            .fields
            .iter()
            .filter(|field| field.kind.as_deref() == kind);
        own.filter_map(|field| field.flat.as_deref()).collect()
    }

    fn has_flat_of(
        &self,
        kind: Option<&str>,
        stood: &Stored,
        stood_kind: Option<&str>,
    ) -> bool {
        let (own, had) = (self.flat_of(kind), stood.flat_of(stood_kind));
        let mut both = own.iter().zip(&had);
        own.len() == had.len() && both.all(|(own, had)| own.is_named_as(had))
    }

    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField> {
        self.fields
            .iter()
            .filter(|field| field.kind.as_deref() == kind && field.flat.is_none())
            .collect()
    }
}

/// A name that serde writes and reads.
trait Named {
    /// Whether it reads what `writer` writes.
    fn reads(&self, writer: &Self) -> bool;
}

impl Named for StoredName {
    fn reads(&self, writer: &StoredName) -> bool {
        self.reads.contains(&writer.writes)
    }
}

/// A field as a find names it.
trait Says {
    /// Its name, behind that of its kind.
    fn says(&self) -> String;
}

impl Says for StoredField {
    fn says(&self) -> String {
        match &self.kind {
            Some(kind) => format!("{kind}.{}", self.name.writes),
            None => self.name.writes.clone(),
        }
    }
}

/// How a change breaks a reader of older data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Break {
    /// A field has to be there that the version before does not write, or not always.
    Required,
    /// A field is gone from a type that refuses what it does not know.
    LostField,
    /// A field is gone, and one of another name came.
    Renamed,
    /// A kind is gone.
    LostKind,
    /// The kinds are told apart in another way.
    Tag,
    /// It has fields in the place of kinds, or the other way round, or a value alone in the place of either.
    Form,
    /// A field of the same name holds another type.
    Turned,
    /// The type went, and several came that may stand in its place.
    Moved,
}

impl Break {
    /// What it does with `names`.
    fn says(self, names: &str) -> String {
        match self {
            Break::Required => format!("needs {names}, which a stored one may lack"),
            Break::LostField => format!("refuses {names}, which a stored one may have"),
            Break::Renamed => format!("reads what stood as {names} no more"),
            Break::LostKind => format!("reads the kind {names} no more"),
            Break::Tag => "tells its kinds apart in another way".to_owned(),
            Break::Form => format!("is no longer stored {}", names.replace('`', "")),
            Break::Turned => format!("reads {names} as another type"),
            Break::Moved => format!(
                "is gone, and nobody can tell which of {names} came in its place: none reads all that it wrote"
            ),
        }
    }

    /// What a change does so that nothing breaks, with `names`.
    fn mend(self, names: &str) -> String {
        match self {
            Break::Required => format!("give {names} `#[serde(default)]`"),
            Break::LostField => format!("let it read {names} still"),
            Break::Renamed => {
                format!("give what took the place of {names} a `#[serde(alias)]`")
            }
            Break::LostKind => format!("let it read {names} still"),
            Break::Tag => "keep the way".to_owned(),
            Break::Form => "let it read the older form still".to_owned(),
            Break::Turned => format!("let it read the older type of {names} still"),
            Break::Moved => "let one of them read it whole".to_owned(),
        }
    }
}

/// What a change breaks in a type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Broken {
    how: Break,
    line: u32,
    /// What it is about, as a find names it.
    says: String,
    /// The kind of an older value that it is about, by the name that stood; none for one of any kind.
    kind: Option<String>,
    /// The names of the field: of a new one each that it is read by, of one that is gone the one that stood.
    names: Vec<String>,
}

impl Broken {
    fn kind(how: Break, line: u32, name: &str) -> Broken {
        Broken {
            how,
            line,
            says: name.to_owned(),
            kind: (how == Break::LostKind).then(|| name.to_owned()),
            names: Vec::new(),
        }
    }

    /// What comes with the fields `own`, where those before were `had`, of the kind that stood as `kind`.
    fn come(
        own: &[&StoredField],
        had: &[&StoredField],
        kind: Option<&str>,
    ) -> Vec<Broken> {
        let new = own.iter().filter(|field| {
            let stood = had.iter().find(|had| field.name.reads(&had.name));
            field.required && stood.is_none_or(|had| !had.required)
        });
        new.map(|field| Broken {
            how: Break::Required,
            line: field.line,
            says: field.says(),
            kind: kind.map(str::to_owned),
            names: field.name.reads.clone(),
        })
        .collect()
    }

    /// The fields of `own` that hold another type than that of the same name among `had`, by what `reads` what.
    fn turn(
        own: &[&StoredField],
        had: &[&StoredField],
        reads: impl Fn(&StoredAs, &StoredAs) -> bool,
    ) -> Vec<Broken> {
        let turned = own.iter().filter_map(|field| {
            let had = had.iter().find(|had| field.name.reads(&had.name))?;
            let was = match &had.of {
                // None is left out, not written.
                StoredAs::Maybe(of) if had.may_go => of,
                of => of,
            };
            // One that has to be there and could be missing is told as that.
            let is_told = field.required && !had.required;
            (!is_told && !reads(&field.of, was)).then(|| Broken {
                how: Break::Turned,
                line: field.line,
                says: field.says(),
                kind: had.kind.clone(),
                names: vec![had.name.writes.clone()],
            })
        });
        turned.collect()
    }

    /// What goes with those of `had` that none of `own`, the fields of the type `of`, reads.
    fn go(of: &Stored, own: &[&StoredField], had: &[&StoredField]) -> Vec<Broken> {
        let has_new = own
            .iter()
            .any(|field| !had.iter().any(|had| field.name.reads(&had.name)));
        // Its value is lost without a word where another name took its place.
        let how = match of.strict {
            true => Break::LostField,
            false if has_new => Break::Renamed,
            false => return Vec::new(),
        };
        let gone = had
            .iter()
            .filter(|had| !own.iter().any(|field| field.name.reads(&had.name)));
        gone.map(|had| Broken {
            how,
            line: of.line,
            says: had.says(),
            kind: had.kind.clone(),
            names: vec![had.name.writes.clone()],
        })
        .collect()
    }

    /// What each of `all` is about.
    fn list(all: &[&Broken]) -> String {
        let names: Vec<String> =
            all.iter().map(|one| format!("`{}`", one.says)).collect();
        names.join(", ")
    }

    /// Whether an older value that says `told` meets it.
    pub(crate) fn is_met_by(&self, told: &Told) -> bool {
        let has = self.names.iter().any(|name| told.fields.contains(name));
        let is_of_kind = self.kind.is_none() || self.kind == told.kind;
        is_of_kind
            && match self.how {
                Break::Required => !has,
                Break::LostField | Break::Renamed | Break::Turned => has,
                Break::LostKind | Break::Tag | Break::Form | Break::Moved => true,
            }
    }

    /// What such a value is.
    pub(crate) fn wants(&self) -> String {
        match self.how {
            Break::Required => format!("without `{}`", self.says),
            Break::LostField | Break::Renamed | Break::Turned => {
                format!("with `{}`", self.says)
            }
            Break::LostKind => format!("of the kind `{}`", self.says),
            Break::Tag | Break::Form | Break::Moved => {
                "in the form that it had".to_owned()
            }
        }
    }
}
