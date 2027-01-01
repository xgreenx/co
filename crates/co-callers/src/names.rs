//! The names in Rust code that somebody outside it writes: the commands and the options that clap reads, the fields and
//! the words that serde reads.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::RunError;
use co_facts::{
    Given,
    SerdeCase,
    Shape,
    ShapeField,
    ShapeVariant,
};
use heck::ToSnakeCase as _;
use toml::Value;

use crate::{
    Place,
    cases::ClapCase,
    manifests::{
        Cargos as _,
        MANIFEST,
    },
    texts::{
        Files,
        MOST_TEXT,
    },
};

/// What a name is to whoever writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameKind {
    /// A command, below the program's name.
    Command,
    /// An option of a command, with its two hyphens.
    Option,
    /// A field of a text that serde reads.
    Field,
    /// A word that stands for a value.
    Word,
}

/// A type of the code. Two files may each have one of the same name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Type {
    pub(crate) name: String,
    pub(crate) file: String,
}

/// A name and the type that declares it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Name {
    pub(crate) kind: NameKind,
    /// The name as it is written outside.
    pub(crate) text: String,
    pub(crate) of: Type,
}

/// Where a name is declared.
#[derive(Clone, Debug)]
pub(crate) struct Declared {
    pub(crate) at: Place,
    /// What decides which values may be written for it: its type and a few of its attributes.
    pub(crate) read_as: String,
}

/// A command of a type that lists several.
#[derive(Debug)]
struct Listed {
    /// Its word and its aliases; none where its own commands stand in its place.
    words: Vec<String>,
    /// The type of the variant itself, which holds the options written there.
    own: Type,
    /// The types that it holds, by their paths.
    holds: BTreeSet<String>,
}

/// The names that the types of a commit declare, and the commands that they stand in.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) names: BTreeMap<Name, Declared>,
    /// The commands that a type lists.
    lists: BTreeMap<Type, Vec<Listed>>,
    /// The types whose arguments or commands a type takes in, by their paths.
    takes: BTreeMap<Type, BTreeSet<String>>,
    /// The types that a program begins with, each with the program's name.
    programs: BTreeMap<Type, String>,
    /// The files that declare a type, by its name.
    types: BTreeMap<String, BTreeSet<String>>,
    /// The types by their paths: a program and a library of one name may each have one.
    paths: BTreeMap<String, BTreeSet<Type>>,
}

/// The manifests of a commit, each by the folder that it stands in, with the `/` behind it: they name the programs whose code
/// says no name.
#[derive(Debug, Default)]
pub(crate) struct Programs(BTreeMap<String, Value>);

impl Programs {
    /// Those of the commit whose `files` these are.
    pub(crate) fn of(files: &Files<'_>) -> Result<Programs, RunError> {
        let folder = |path: &str| {
            let folder = path.strip_suffix(MANIFEST)?;
            (folder.is_empty() || folder.ends_with('/')).then(|| folder.to_owned())
        };
        let mut paths = files.paths()?;
        paths.retain(|path| folder(path).is_some());
        let texts = files.texts_within(paths.iter().map(String::as_str), MOST_TEXT)?;
        let manifests = texts.unwrap_or_default().into_iter();
        let manifests = manifests.filter_map(|(path, text)| {
            let manifest = Value::Table(text.parse().ok()?);
            manifest.name()?;
            Some((folder(&path)?, manifest))
        });
        Ok(Programs(manifests.collect()))
    }

    /// The name of the program that the code of `file` is of: that which its first file is, else the only one that the manifest
    /// names, else its package's.
    fn of_file<'p>(&'p self, file: &'p str) -> Option<&'p str> {
        let holds = self.0.iter().filter_map(|(folder, manifest)| {
            Some((file.strip_prefix(folder.as_str())?, manifest))
        });
        let (below, manifest) = holds.min_by_key(|(below, _)| below.len())?;
        let told = manifest.get("bin").and_then(Value::as_array);
        let told = told.map(Vec::as_slice).unwrap_or_default();
        let is_first =
            |one: &&Value| one.get("path").and_then(Value::as_str) == Some(below);
        let named = |one: &'p Value| one.get("name")?.as_str();
        let own = told.iter().find(is_first).and_then(named);
        let own =
            own.or_else(|| below.strip_prefix("src/bin/")?.split(['/', '.']).next());
        let only = match told {
            [one] => named(one),
            _ => None,
        };
        own.or(only).or_else(|| manifest.name())
    }
}

/// The most bytes that the ways down to the types of all programs take: each way on which a type is met is one, so types
/// that hold each other many times over have no end of them.
const MOST: usize = 4 * 1024 * 1024;
/// The most types below each other.
const DEEPEST: usize = 64;

/// The commands of the programs are more than are followed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TooMany;

/// The names of types that a change brings, each with one place that declares it.
#[derive(Debug)]
pub(crate) struct Newcomers<'n>(BTreeMap<(NameKind, &'n str), &'n Declared>);

/// What of an option's attribute decides which values may be written after it.
const WRITTEN: [&str; 5] = [
    "action",
    "num_args",
    "require_equals",
    "value_delimiter",
    "value_parser",
];

impl Names {
    /// Those of `shapes`.
    pub(crate) fn of<'s>(
        shapes: impl IntoIterator<Item = &'s Shape>,
        programs: &Programs,
    ) -> Names {
        let mut names = Names::default();
        for shape in shapes {
            names.take(shape, programs);
        }
        names
    }

    /// What `name` is here too: of the same type, or of one of its name in another file where its own file has none now. A
    /// field or a word is also one of `new`, those of the types that came, where its type went.
    pub(crate) fn same<'n>(
        &'n self,
        name: &Name,
        new: &Newcomers<'n>,
    ) -> Option<&'n Declared> {
        let files = self.types.get(&name.of.name);
        let other = match files {
            Some(files) if !files.contains(&name.of.file) => self
                .beginning(name, &name.of.name)
                .next()
                .filter(|(other, _)| other.of.name == name.of.name)
                .map(|(_, declared)| declared),
            Some(_) => None,
            None => new.0.get(&(name.kind, name.text.as_str())).copied(),
        };
        self.names.get(name).or(other)
    }

    /// The fields and the words of the types here that `before` does not have.
    pub(crate) fn newcomers(&self, before: &Names) -> Newcomers<'_> {
        let mut new = BTreeMap::new();
        for (name, declared) in &self.names {
            let read = matches!(name.kind, NameKind::Field | NameKind::Word);
            if read && !before.types.contains_key(&name.of.name) {
                new.entry((name.kind, name.text.as_str()))
                    .or_insert(declared);
            }
        }
        Newcomers(new)
    }

    /// The names of the kind and the text of `name`, whatever type declares them.
    fn alike(&self, name: &Name) -> impl Iterator<Item = (&Name, &Declared)> {
        self.beginning(name, "")
    }

    /// The names of the kind and the text of `name`, from those on that the types called `of` declare.
    fn beginning(
        &self,
        name: &Name,
        of: &str,
    ) -> impl Iterator<Item = (&Name, &Declared)> {
        // Names stand by their kind, then by their text, then by their type and its file.
        let first = Name {
            of: Type {
                name: of.to_owned(),
                file: String::new(),
            },
            ..name.clone()
        };
        let (kind, text) = (first.kind, first.text.clone());
        let those = self.names.range(first..);
        those.take_while(move |(other, _)| other.kind == kind && other.text == text)
    }

    /// The types that `path` names.
    fn meant(&self, path: &str) -> Vec<Type> {
        self.paths
            .get(path)
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }

    /// The commands that these types make, from the types down that clap's `Parser` reads.
    pub(crate) fn commands(&self) -> Result<Commands<'_>, TooMany> {
        let mut commands = Commands {
            names: self,
            of: BTreeMap::new(),
            programs: BTreeMap::new(),
            left: MOST,
        };
        for (of, program) in &self.programs {
            commands.follow(of, &[], program, &mut Vec::new())?;
        }
        Ok(commands)
    }
}

/// The commands of a program, by the types that hold their arguments.
#[derive(Debug)]
pub(crate) struct Commands<'n> {
    names: &'n Names,
    /// The words that lead to the arguments in each type, the program's name left out: those of each command that takes them.
    of: BTreeMap<Type, BTreeSet<Vec<String>>>,
    /// The program that each stands in.
    programs: BTreeMap<Type, &'n str>,
    /// How many bytes the ways still to come may take.
    left: usize,
}

impl<'n> Commands<'n> {
    /// Takes in what stands below the type `of`, whose commands begin with `words`; `above` are the types on the way down
    /// to it, none of which is followed again.
    fn follow(
        &mut self,
        of: &Type,
        words: &[String],
        program: &'n str,
        above: &mut Vec<Type>,
    ) -> Result<(), TooMany> {
        let takes = words.iter().map(|word| size_of::<String>() + word.len());
        let takes = size_of::<Vec<String>>() + takes.sum::<usize>();
        self.left = self.left.checked_sub(takes).ok_or(TooMany)?;
        if above.contains(of)
            || !self
                .of
                .entry(of.clone())
                .or_default()
                .insert(words.to_vec())
        {
            return Ok(());
        }
        if above.len() == DEEPEST {
            return Err(TooMany);
        }
        self.programs.insert(of.clone(), program);
        above.push(of.clone());
        let names = self.names;
        for held in names.takes.get(of).into_iter().flatten() {
            for inner in names.meant(held) {
                self.follow(&inner, words, program, above)?;
            }
        }
        for listed in names.lists.get(of).into_iter().flatten() {
            let named = listed.words.iter().map(Some);
            for word in named.chain(listed.words.is_empty().then_some(None)) {
                let below: Vec<String> = words.iter().chain(word).cloned().collect();
                self.follow(&listed.own, &below, program, above)?;
                for inner in listed.holds.iter().flat_map(|held| names.meant(held)) {
                    self.follow(&inner, &below, program, above)?;
                }
            }
        }
        above.pop();
        Ok(())
    }

    /// The words of each command that the type `of` holds the arguments or the commands of.
    fn words(&self, of: &Type) -> impl Iterator<Item = &Vec<String>> {
        self.of.get(of).into_iter().flatten()
    }

    /// Whether some type of the same program gives the command `words` the option or the command below it that `name` is,
    /// where `before` knows its program.
    fn has(&self, words: &[String], name: &Name, before: &Commands<'_>) -> bool {
        let program = before.program(&name.of);
        let mut same = self
            .names
            .alike(name)
            .filter(|(other, _)| self.program(&other.of) == program);
        same.any(|(other, _)| {
            self.of
                .get(&other.of)
                .is_some_and(|here| here.contains(words))
        })
    }

    /// How many looks at a type it takes to tell what is left of `name` where `after` stands beside.
    pub(crate) fn looks(&self, name: &Name, after: &Commands<'_>) -> usize {
        let ways = self.of.get(&name.of).map_or(0, BTreeSet::len);
        let alike = self.names.alike(name).count() + after.names.alike(name).count();
        (1 + ways).saturating_mul(1 + alike)
    }

    /// How the command `name` is written, with the words before it, but where `after` still has it; none where nothing is
    /// left. Below no other one it stands after the program's name.
    pub(crate) fn commands(
        &self,
        name: &Name,
        after: Option<&Commands<'_>>,
    ) -> Option<BTreeSet<String>> {
        let gone = self
            .words(&name.of)
            .filter(|words| after.is_none_or(|after| !after.has(words, name, self)));
        let written = gone.filter_map(|words| match words.as_slice() {
            [] => Some(format!("{} {}", self.program(&name.of)?, name.text)),
            words => Some(format!("{} {}", words.join(" "), name.text)),
        });
        Some(written.collect()).filter(|written: &BTreeSet<_>| !written.is_empty())
    }

    /// The last word of each command that has the option `name`, but where `after` still has it: one of them stands on a
    /// line that uses it. Empty where no other type has such an option; none where nothing is left.
    pub(crate) fn option(
        &self,
        name: &Name,
        after: Option<&Commands<'_>>,
    ) -> Option<BTreeSet<String>> {
        let mut gone = self
            .words(&name.of)
            .filter(|words| after.is_none_or(|after| !after.has(words, name, self)));
        let known = self.words(&name.of).next().is_some();
        let program = self.program(&name.of);
        let last = |words: &Vec<String>| {
            words
                .last()
                .map(String::as_str)
                .or(program)
                .map(str::to_owned)
        };
        let with: BTreeSet<String> = gone.by_ref().filter_map(last).collect();
        if known && with.is_empty() {
            return None;
        }
        let alone = !self.names.alike(name).any(|(other, _)| other.of != name.of);
        Some(if alone { BTreeSet::new() } else { with })
    }

    /// The program that the type `of` is an argument of.
    fn program(&self, of: &Type) -> Option<&str> {
        self.programs
            .get(of)
            .copied()
            .filter(|name| !name.is_empty())
    }
}

/// The type whose fields or words are read, and how it writes them.
#[derive(Clone, Copy)]
struct Within<'t> {
    of: &'t Type,
    style: Style,
}

/// What the names of a type are, and how whoever reads them has them written.
#[derive(Clone, Copy)]
enum Style {
    /// The values of an option, by clap.
    Value(ClapCase),
    /// The variants of an enum, by serde.
    Variant(SerdeCase),
    /// Fields, by serde.
    Field(SerdeCase),
}

impl Style {
    const fn kind(self) -> NameKind {
        match self {
            Style::Value(_) | Style::Variant(_) => NameKind::Word,
            Style::Field(_) => NameKind::Field,
        }
    }

    /// The attribute that says otherwise for one of them, and its word for the name.
    const fn by(self) -> (&'static str, &'static str) {
        match self {
            Style::Value(_) => ("value", "name"),
            Style::Variant(_) | Style::Field(_) => ("serde", "rename"),
        }
    }

    fn write(self, name: &str) -> String {
        match self {
            Style::Value(case) => case.write(name),
            Style::Variant(case) => case.variant(name),
            Style::Field(case) => case.field(name),
        }
    }
}

impl Name {
    fn of(kind: NameKind, text: String, of: &Type) -> Name {
        Name {
            kind,
            text,
            of: of.clone(),
        }
    }

    /// Whether it is made of several words: one alone, such as `base`, stands in every file.
    pub(crate) fn has_words(&self) -> bool {
        self.text.to_snake_case().contains('_')
    }
}

impl Names {
    /// Takes in what the type `shape` declares, which may name none of the `programs`.
    fn take(&mut self, shape: &Shape, programs: &Programs) {
        let derives = |wanted: &str| shape.derives.iter().any(|one| one == wanted);
        let of = Type {
            name: shape.name.clone(),
            file: shape.file.clone(),
        };
        let files = self.types.entry(of.name.clone()).or_default();
        files.insert(of.file.clone());
        let same = self.paths.entry(shape.path.clone()).or_default();
        same.insert(of.clone());
        let command = shape.given.within("command");
        if derives("Parser") {
            let name = command.text("name").or_else(|| programs.of_file(&of.file));
            self.programs
                .insert(of.clone(), name.unwrap_or_default().to_owned());
        }
        let case = command.clap_case().unwrap_or_default();
        if !shape.is_enum && (derives("Parser") || derives("Args")) {
            self.arguments(&of, &shape.fields, case);
        }
        if shape.is_enum && (derives("Parser") || derives("Subcommand")) {
            for variant in &shape.variants {
                self.command(&of, shape, variant);
            }
        }
        if derives("ValueEnum") {
            let case = shape.given.within("value").clap_case();
            let within = Within {
                of: &of,
                style: Style::Value(case.unwrap_or_default()),
            };
            for variant in &shape.variants {
                self.reads(within, &Named::from(variant));
            }
        }
        if derives("Deserialize") {
            self.stored(&of, shape);
        }
    }

    /// Takes in what serde reads for the type `of`, which `shape` declares.
    fn stored(&mut self, of: &Type, shape: &Shape) {
        let serde = shape.given.within("serde");
        let case = serde.serde_case("rename_all").unwrap_or_default();
        let within = Within {
            of,
            style: Style::Field(case),
        };
        self.fields(within, &shape.fields);
        let of_all = serde.serde_case("rename_all_fields").unwrap_or_default();
        for variant in &shape.variants {
            let within = Within {
                of,
                style: Style::Variant(case),
            };
            self.reads(within, &Named::from(variant));
            let own = variant.given.within("serde").serde_case("rename_all");
            let within = Within {
                of,
                style: Style::Field(own.unwrap_or(of_all)),
            };
            self.fields(within, &variant.fields);
        }
    }

    fn add(&mut self, name: Name, line: u32, read_as: String) {
        let at = Place {
            file: name.of.file.clone(),
            line,
        };
        self.names.insert(name, Declared { at, read_as });
    }

    /// Takes in the options and the inner types of `fields`, which clap reads for the type `of` and writes in `case`.
    fn arguments(&mut self, of: &Type, fields: &[ShapeField], case: ClapCase) {
        for field in fields {
            let command = field.given.within("command");
            if command.has("subcommand") || command.has("flatten") {
                let takes = self.takes.entry(of.clone()).or_default();
                takes.extend(field.holds.iter().cloned());
            }
            let arg = field.given.within("arg");
            let Some(name) = field.name.as_ref().filter(|_| arg.has("long")) else {
                continue;
            };
            let long = arg.text("long").map(str::to_owned);
            let long = long.unwrap_or_else(|| case.write(name));
            let read_as = format!("{} {}", field.of, arg.only(&WRITTEN));
            for long in arg.aliases().chain([long.as_str()]) {
                self.add(
                    Name::of(NameKind::Option, format!("--{long}"), of),
                    field.line,
                    read_as.clone(),
                );
            }
        }
    }

    /// Takes in the command `variant` that the type `of` lists, which `shape` declares.
    fn command(&mut self, of: &Type, shape: &Shape, variant: &ShapeVariant) {
        let command = variant.given.within("command");
        let aliases = command.aliases().map(str::to_owned);
        let words: Vec<String> = match shape.command_word(variant) {
            Some(word) => [word].into_iter().chain(aliases).collect(),
            None => Vec::new(),
        };
        let own = Type {
            name: format!("{}::{}", of.name, variant.name),
            file: of.file.clone(),
        };
        let case = command
            .clap_case()
            .or_else(|| shape.given.within("command").clap_case());
        self.arguments(&own, &variant.fields, case.unwrap_or_default());
        let unnamed = variant.fields.iter().filter(|field| field.name.is_none());
        let holds = unnamed.flat_map(|field| field.holds.iter().cloned());
        let holds = holds.collect();
        for word in &words {
            // The type that holds its arguments is nothing that a caller writes.
            self.add(
                Name::of(NameKind::Command, word.clone(), of),
                variant.line,
                String::new(),
            );
        }
        let lists = self.lists.entry(of.clone()).or_default();
        lists.push(Listed { words, own, holds });
    }

    /// Takes in each of `fields` that has a name.
    fn fields(&mut self, within: Within<'_>, fields: &[ShapeField]) {
        for field in fields {
            if let Some(name) = &field.name {
                let named = Named {
                    name,
                    line: field.line,
                    given: &field.given,
                    holds: field.of.clone(),
                };
                self.reads(within, &named);
            }
        }
    }

    /// Takes in the field or the word `named` of the type `within`.
    fn reads(&mut self, within: Within<'_>, named: &Named<'_>) {
        let (attribute, renames) = within.style.by();
        let given = named.given.within(attribute);
        if ["skip", "skip_deserializing", "flatten", "other"]
            .iter()
            .any(|word| given.has(word))
        {
            return;
        }
        let name = given.text(renames).map(str::to_owned);
        let name = name.unwrap_or_else(|| within.style.write(named.name));
        let read_as = format!(
            "{} {}",
            named.holds,
            given.only(&["with", "deserialize_with"])
        );
        for name in given.aliases().chain([name.as_str()]) {
            self.add(
                Name::of(within.style.kind(), name.to_owned(), within.of),
                named.line,
                read_as.clone(),
            );
        }
    }
}

/// A field or a variant.
struct Named<'n> {
    name: &'n str,
    line: u32,
    given: &'n [Given],
    /// Its type, or those of its fields.
    holds: String,
}

impl<'n> From<&'n ShapeVariant> for Named<'n> {
    fn from(variant: &'n ShapeVariant) -> Named<'n> {
        let holds = variant.fields.iter().map(|field| match &field.name {
            Some(name) => format!("{name}:{}", field.of),
            None => field.of.clone(),
        });
        Named {
            name: &variant.name,
            line: variant.line,
            given: &variant.given,
            holds: holds.collect::<Vec<_>>().join(","),
        }
    }
}

/// A type as clap reads its commands.
pub(crate) trait Reads {
    /// The word of the command `variant`; none where its own commands stand in its place.
    fn command_word(&self, variant: &ShapeVariant) -> Option<String>;
}

impl Reads for Shape {
    fn command_word(&self, variant: &ShapeVariant) -> Option<String> {
        let command = variant.given.within("command");
        if command.has("flatten") {
            return None;
        }
        let case = self.given.within("command").clap_case().unwrap_or_default();
        let given = command.text("name").map(str::to_owned);
        Some(given.unwrap_or_else(|| case.write(&variant.name)))
    }
}

/// What attributes give.
trait Gives {
    /// What stands in the brackets of each attribute `name`.
    fn within(&self, name: &str) -> Words<'_>;
}

impl Gives for [Given] {
    fn within(&self, name: &str) -> Words<'_> {
        let named = self.iter().filter(|given| given.word == name);
        Words(named.flat_map(|given| &given.within).collect())
    }
}

/// The words in the brackets of the attributes of one name.
struct Words<'g>(Vec<&'g Given>);

impl<'g> Words<'g> {
    /// Whether `word` stands there.
    fn has(&self, word: &str) -> bool {
        self.named(word).next().is_some()
    }

    fn named(&self, word: &str) -> impl Iterator<Item = &'g Given> {
        self.0
            .iter()
            .copied()
            .filter(move |given| given.word == word)
    }

    /// The text that is given for `word`; of a pair for reading and writing, the one for reading.
    fn text(&self, word: &str) -> Option<&'g str> {
        self.named(word).find_map(|given| {
            let reading = given.within.iter().find(|one| one.word == "deserialize");
            let given = reading.unwrap_or(given);
            given.texts.first().map(String::as_str)
        })
    }

    /// The case that `rename_all` of clap gives.
    fn clap_case(&self) -> Option<ClapCase> {
        self.text("rename_all").map(ClapCase::from)
    }

    /// The case that serde's `word` gives.
    fn serde_case(&self, word: &str) -> Option<SerdeCase> {
        self.text(word).map(SerdeCase::from)
    }

    /// Each other name that it gives.
    fn aliases(&self) -> impl Iterator<Item = &'g str> {
        ["alias", "aliases", "visible_alias", "visible_aliases"]
            .into_iter()
            .flat_map(|word| self.named(word))
            .flat_map(|given| given.texts.iter().map(String::as_str))
    }

    /// What it gives for each of `words`.
    fn only(&self, words: &[&str]) -> String {
        let kept = self
            .0
            .iter()
            .filter(|given| words.contains(&given.word.as_str()));
        kept.map(|given| given.text.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}
