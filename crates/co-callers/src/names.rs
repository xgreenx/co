//! The names in Rust code that somebody outside it writes: the commands and the options that clap reads, the fields and
//! the words that serde reads.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, Fields, Ident, Lit, Meta, Token};

use crate::Place;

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
    /// The types that it holds.
    holds: BTreeSet<Held>,
}

/// A type as another one names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Held {
    /// The module written before it.
    module: Option<String>,
    name: String,
}

impl Held {
    /// Whether the module before it is `file`'s.
    fn stands_in(&self, file: &str) -> bool {
        let path = file.trim_end_matches(".rs").trim_end_matches("/mod");
        self.module.as_deref() == path.rsplit('/').next()
    }
}

/// Takes in each type that a type names, those of its generics too.
#[derive(Default)]
struct Types(BTreeSet<Held>);

impl Types {
    fn of<'t>(types: impl IntoIterator<Item = &'t syn::Type>) -> BTreeSet<Held> {
        let mut held = Types::default();
        types.into_iter().for_each(|one| held.visit_type(one));
        held.0
    }
}

impl<'a> Visit<'a> for Types {
    fn visit_path(&mut self, path: &'a syn::Path) {
        let mut names = path.segments.iter().rev().map(|segment| segment.ident.to_string());
        if let Some(name) = names.next() {
            let module = names.next();
            self.0.insert(Held { module, name });
        }
        visit::visit_path(self, path);
    }
}

/// The names in the files read, and the commands that they stand in.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) names: BTreeMap<Name, Declared>,
    /// The commands that a type lists.
    lists: BTreeMap<Type, Vec<Listed>>,
    /// The types whose arguments or commands a type takes in.
    takes: BTreeMap<Type, BTreeSet<Held>>,
    /// The types that a program begins with, each with the program's name.
    programs: BTreeMap<Type, String>,
    /// The files that declare a type, by its name.
    types: BTreeMap<String, BTreeSet<String>>,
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

/// The traits that make a name one from outside, as a derive names them.
const DERIVES: [&str; 5] = ["Deserialize", "Args", "Parser", "Subcommand", "ValueEnum"];

/// What of an option's attribute decides which values may be written after it.
const WRITTEN: [&str; 5] = [
    "action",
    "num_args",
    "require_equals",
    "value_delimiter",
    "value_parser",
];

impl Names {
    /// Whether `text` may declare one.
    pub(crate) fn may_stand_in(text: &str) -> bool {
        DERIVES.iter().any(|derive| text.contains(derive))
    }

    /// Those in the file `path`, whose text is `text`; none where that is no Rust.
    pub(crate) fn read(&mut self, path: &str, text: &str) {
        if !Names::may_stand_in(text) {
            return;
        }
        if let Ok(file) = syn::parse_file(text) {
            let package = path.split_once("src/").map(|(folder, _)| folder.trim_end_matches('/'));
            let package = package.and_then(|folder| folder.rsplit('/').next()).unwrap_or_default();
            Reader {
                names: self,
                path,
                package,
                in_macro: false,
            }
            .visit_file(&file);
        }
    }

    /// What `name` is here too: of the same type, or of one of its name in another file where its own file has none now. A
    /// field or a word is also one of `new`, those of the types that came, where its type went.
    pub(crate) fn same<'n>(&'n self, name: &Name, new: &Newcomers<'n>) -> Option<&'n Declared> {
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
                new.entry((name.kind, name.text.as_str())).or_insert(declared);
            }
        }
        Newcomers(new)
    }

    /// The names of the kind and the text of `name`, whatever type declares them.
    fn alike(&self, name: &Name) -> impl Iterator<Item = (&Name, &Declared)> {
        self.beginning(name, "")
    }

    /// The names of the kind and the text of `name`, from those on that the types called `of` declare.
    fn beginning(&self, name: &Name, of: &str) -> impl Iterator<Item = (&Name, &Declared)> {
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

    /// The types that `held` may mean in `file`: those in the file of the module before it, else the file's own, else each
    /// of that name.
    fn meant(&self, held: &Held, file: &str) -> Vec<Type> {
        let files = self.types.get(&held.name);
        let of = |file: &String| Type {
            name: held.name.clone(),
            file: file.clone(),
        };
        let those = |stands: &dyn Fn(&str) -> bool| -> Vec<Type> {
            let files = files.into_iter().flatten();
            files.filter(|one| stands(one)).map(of).collect()
        };
        let nearest = [those(&|one| held.stands_in(one)), those(&|one| one == file)];
        let nearest = nearest.into_iter().find(|types| !types.is_empty());
        nearest.unwrap_or_else(|| those(&|_| true))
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
    fn follow(&mut self, of: &Type, words: &[String], program: &'n str, above: &mut Vec<Type>) -> Result<(), TooMany> {
        let takes = words.iter().map(|word| size_of::<String>() + word.len());
        let takes = size_of::<Vec<String>>() + takes.sum::<usize>();
        self.left = self.left.checked_sub(takes).ok_or(TooMany)?;
        if above.contains(of) || !self.of.entry(of.clone()).or_default().insert(words.to_vec()) {
            return Ok(());
        }
        if above.len() == DEEPEST {
            return Err(TooMany);
        }
        self.programs.insert(of.clone(), program);
        above.push(of.clone());
        let names = self.names;
        for held in names.takes.get(of).into_iter().flatten() {
            for inner in names.meant(held, &of.file) {
                self.follow(&inner, words, program, above)?;
            }
        }
        for listed in names.lists.get(of).into_iter().flatten() {
            let named = listed.words.iter().map(Some);
            for word in named.chain(listed.words.is_empty().then_some(None)) {
                let below: Vec<String> = words.iter().chain(word).cloned().collect();
                self.follow(&listed.own, &below, program, above)?;
                for inner in listed.holds.iter().flat_map(|held| names.meant(held, &of.file)) {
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
        same.any(|(other, _)| self.of.get(&other.of).is_some_and(|here| here.contains(words)))
    }

    /// How many looks at a type it takes to tell what is left of `name` where `after` stands beside.
    pub(crate) fn looks(&self, name: &Name, after: &Commands<'_>) -> usize {
        let ways = self.of.get(&name.of).map_or(0, BTreeSet::len);
        let alike = self.names.alike(name).count() + after.names.alike(name).count();
        (1 + ways).saturating_mul(1 + alike)
    }

    /// How the command `name` is written, with the words before it, but where `after` still has it; none where nothing is
    /// left. Below no other one it stands after the program's name.
    pub(crate) fn commands(&self, name: &Name, after: Option<&Commands<'_>>) -> Option<BTreeSet<String>> {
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
    pub(crate) fn option(&self, name: &Name, after: Option<&Commands<'_>>) -> Option<BTreeSet<String>> {
        let mut gone = self
            .words(&name.of)
            .filter(|words| after.is_none_or(|after| !after.has(words, name, self)));
        let known = self.words(&name.of).next().is_some();
        let program = self.program(&name.of);
        let last = |words: &Vec<String>| words.last().map(String::as_str).or(program).map(str::to_owned);
        let with: BTreeSet<String> = gone.by_ref().filter_map(last).collect();
        if known && with.is_empty() {
            return None;
        }
        let alone = !self.names.alike(name).any(|(other, _)| other.of != name.of);
        Some(if alone { BTreeSet::new() } else { with })
    }

    /// The program that the type `of` is an argument of.
    fn program(&self, of: &Type) -> Option<&str> {
        self.programs.get(of).copied().filter(|name| !name.is_empty())
    }
}

/// Reads the types of one file.
struct Reader<'n> {
    names: &'n mut Names,
    path: &'n str,
    /// The folder of its package, by which clap names a program that names itself nowhere.
    package: &'n str,
    /// Whether it reads what a macro is given, which may add the derives that a type there does not show.
    in_macro: bool,
}

impl<'a> Visit<'a> for Reader<'_> {
    fn visit_item_mod(&mut self, module: &'a syn::ItemMod) {
        if !Given::of(&module.attrs, "cfg").has("test") {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_macro(&mut self, item: &'a syn::ItemMacro) {
        // What a macro is given is Rust or a language of its own.
        if let Ok(given) = item.mac.parse_body::<syn::File>() {
            let before = mem::replace(&mut self.in_macro, true);
            Reader::visit_file(self, &given);
            self.in_macro = before;
        }
    }

    fn visit_item_struct(&mut self, item: &'a syn::ItemStruct) {
        let derives = Given::of(&item.attrs, "derive");
        let of = self.declares(&item.ident);
        if derives.has("Parser") {
            self.begins(&of, &item.attrs);
        }
        if derives.has("Parser") || derives.has("Args") || self.adds(&derives) {
            self.arguments(
                &of,
                &item.fields,
                Case::of_clap(&item.attrs, "command").unwrap_or(Case::Kebab),
            );
        }
        if derives.has("Deserialize") {
            let within = Within {
                kind: NameKind::Field,
                of: &of,
                case: Case::of_serde(&item.attrs, "rename_all").unwrap_or(Case::AsIs),
                by: SERDE,
            };
            self.fields(within, &item.fields);
        }
    }

    fn visit_item_enum(&mut self, item: &'a syn::ItemEnum) {
        let derives = Given::of(&item.attrs, "derive");
        let of = self.declares(&item.ident);
        if derives.has("Parser") {
            self.begins(&of, &item.attrs);
        }
        if derives.has("Parser") || derives.has("Subcommand") || self.adds(&derives) {
            let case = Case::of_clap(&item.attrs, "command").unwrap_or(Case::Kebab);
            for variant in &item.variants {
                self.command(&of, variant, case);
            }
        }
        let word = |case, by| Within {
            kind: NameKind::Word,
            of: &of,
            case,
            by,
        };
        if derives.has("ValueEnum") {
            let within = word(Case::of_clap(&item.attrs, "value").unwrap_or(Case::Kebab), VALUE);
            for variant in &item.variants {
                self.reads(within, (&variant.ident, &variant.attrs), &variant.fields);
            }
        }
        if derives.has("Deserialize") {
            let within = word(Case::of_serde(&item.attrs, "rename_all").unwrap_or(Case::AsIs), SERDE);
            let of_all = Case::of_serde(&item.attrs, "rename_all_fields").unwrap_or(Case::AsIs);
            for variant in &item.variants {
                self.reads(within, (&variant.ident, &variant.attrs), &variant.fields);
                let within = Within {
                    kind: NameKind::Field,
                    case: Case::of_serde(&variant.attrs, "rename_all").unwrap_or(of_all),
                    ..within
                };
                self.fields(within, &variant.fields);
            }
        }
    }
}

/// The type whose fields or words are read, and how it writes them.
#[derive(Clone, Copy)]
struct Within<'t> {
    kind: NameKind,
    of: &'t Type,
    case: Case,
    /// The attribute that says otherwise for one of them, and its word for the name.
    by: (&'static str, &'static str),
}

/// What serde goes by.
const SERDE: (&str, &str) = ("serde", "rename");
/// What clap goes by for the values of an option.
const VALUE: (&str, &str) = ("value", "name");

impl Name {
    fn of(kind: NameKind, text: String, of: &Type) -> Name {
        Name {
            kind,
            text,
            of: of.clone(),
        }
    }
}

impl Reader<'_> {
    /// Whether a macro may add clap's derives to a type that shows only `derives`. Where none does, no program's commands
    /// lead to the type, and nothing is told of it.
    fn adds(&self, derives: &Given) -> bool {
        self.in_macro && derives.0.is_empty()
    }

    /// Takes in the type `ident` of this file.
    fn declares(&mut self, ident: &Ident) -> Type {
        let name = ident.to_string();
        let files = self.names.types.entry(name.clone()).or_default();
        files.insert(self.path.to_owned());
        Type {
            name,
            file: self.path.to_owned(),
        }
    }

    /// Takes in the type `of`, with its `attributes`, as one that a program begins with.
    fn begins(&mut self, of: &Type, attributes: &[Attribute]) {
        let name = Given::of(attributes, "command").text("name");
        let name = name.unwrap_or_else(|| self.package.to_owned());
        self.names.programs.insert(of.clone(), name);
    }

    fn add(&mut self, name: Name, at: &Ident, read_as: String) {
        let at = Place {
            file: self.path.to_owned(),
            line: u32::try_from(at.span().start().line).unwrap_or(u32::MAX),
        };
        self.names.names.insert(name, Declared { at, read_as });
    }

    /// Takes in the options and the inner types of `fields`, which clap reads for the type `of` and writes in `case`.
    fn arguments(&mut self, of: &Type, fields: &Fields, case: Case) {
        for field in fields {
            let command = Given::of(&field.attrs, "command");
            if command.has("subcommand") || command.has("flatten") {
                let takes = self.names.takes.entry(of.clone()).or_default();
                takes.extend(Types::of([&field.ty]));
            }
            let arg = Given::of(&field.attrs, "arg");
            let Some(ident) = field.ident.as_ref().filter(|_| arg.has("long")) else {
                continue;
            };
            let long = arg.text("long").unwrap_or_else(|| case.write(ident));
            let read_as = format!("{} {}", field.ty.to_token_stream(), arg.only(&WRITTEN));
            for long in arg.aliases().into_iter().chain([long]) {
                self.add(
                    Name::of(NameKind::Option, format!("--{long}"), of),
                    ident,
                    read_as.clone(),
                );
            }
        }
    }

    /// Takes in a command that the type `of` lists, written in `case`.
    fn command(&mut self, of: &Type, variant: &syn::Variant, case: Case) {
        let command = Given::of(&variant.attrs, "command");
        let word =
            (!command.has("flatten")).then(|| command.text("name").unwrap_or_else(|| case.write(&variant.ident)));
        let words: Vec<String> = word
            .map(|word| [vec![word], command.aliases()].concat())
            .unwrap_or_default();
        let own = Type {
            name: format!("{}::{}", of.name, variant.ident),
            file: of.file.clone(),
        };
        let of_fields = Case::of_clap(&variant.attrs, "command").unwrap_or(case);
        self.arguments(&own, &variant.fields, of_fields);
        let holds = match &variant.fields {
            Fields::Unnamed(fields) => Types::of(fields.unnamed.iter().map(|field| &field.ty)),
            _ => BTreeSet::new(),
        };
        for word in &words {
            // The type that holds its arguments is nothing that a caller writes.
            self.add(
                Name::of(NameKind::Command, word.clone(), of),
                &variant.ident,
                String::new(),
            );
        }
        let lists = self.names.lists.entry(of.clone()).or_default();
        lists.push(Listed { words, own, holds });
    }

    /// Takes in each of `fields` that has a name.
    fn fields(&mut self, within: Within<'_>, fields: &Fields) {
        for field in fields {
            if let Some(ident) = &field.ident {
                self.reads(within, (ident, &field.attrs), &field.ty);
            }
        }
    }

    /// Takes in the field or the word `ident` of the type `within`, with its `attributes`; `holds` is its type.
    fn reads(&mut self, within: Within<'_>, (ident, attributes): (&Ident, &[Attribute]), holds: &impl ToTokens) {
        let (attribute, named) = within.by;
        let given = Given::of(attributes, attribute);
        if ["skip", "skip_deserializing", "flatten", "other"]
            .iter()
            .any(|word| given.has(word))
        {
            return;
        }
        let name = given.text(named).unwrap_or_else(|| within.case.write(ident));
        let read_as = format!(
            "{} {}",
            holds.to_token_stream(),
            given.only(&["with", "deserialize_with"])
        );
        for name in given.aliases().into_iter().chain([name]) {
            self.add(Name::of(within.kind, name, within.of), ident, read_as.clone());
        }
    }
}

/// What the attributes of one name give.
struct Given(Vec<Meta>);

impl Given {
    /// What stands in the brackets of each attribute `name`.
    fn of(attributes: &[Attribute], name: &str) -> Given {
        let named = attributes.iter().filter(|attribute| attribute.path().is_ident(name));
        let all = named.filter_map(|attribute| {
            let all = attribute.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
            all.ok()
        });
        Given(all.flatten().collect())
    }

    /// Whether `word` stands there, by the last part of its path.
    fn has(&self, word: &str) -> bool {
        self.named(word).next().is_some()
    }

    fn named(&self, word: &str) -> impl Iterator<Item = &Meta> {
        let is = move |meta: &&Meta| meta.path().segments.last().is_some_and(|last| last.ident == word);
        self.0.iter().filter(is)
    }

    /// The text that is given for `word`; of a pair for reading and writing, the one for reading.
    fn text(&self, word: &str) -> Option<String> {
        self.named(word).find_map(|meta| match meta {
            Meta::NameValue(given) => match &given.value {
                Expr::Lit(ExprLit {
                    lit: Lit::Str(text), ..
                }) => Some(text.value()),
                _ => None,
            },
            Meta::List(list) => {
                let both = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
                Given(both.ok()?.into_iter().collect()).text("deserialize")
            }
            Meta::Path(_) => None,
        })
    }

    /// Each other name that it gives.
    fn aliases(&self) -> Vec<String> {
        let words = ["alias", "aliases", "visible_alias", "visible_aliases"];
        let mut found = Aliases::default();
        for meta in words.iter().flat_map(|word| self.named(word)) {
            if let Meta::NameValue(given) = meta {
                found.visit_expr(&given.value);
            }
        }
        found.0
    }

    /// What it gives for each of `words`.
    fn only(&self, words: &[&str]) -> String {
        let kept = self
            .0
            .iter()
            .filter(|meta| words.iter().any(|word| meta.path().is_ident(word)));
        kept.map(|meta| meta.to_token_stream().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Takes in each text of a value, one alone or several in a list.
#[derive(Default)]
struct Aliases(Vec<String>);

impl<'a> Visit<'a> for Aliases {
    fn visit_lit_str(&mut self, text: &'a syn::LitStr) {
        self.0.push(text.value());
    }
}

/// How a name in the code is written outside.
#[derive(Clone, Copy, Debug)]
enum Case {
    AsIs,
    Flat,
    UpperFlat,
    Pascal,
    Camel,
    Snake,
    UpperSnake,
    Kebab,
    UpperKebab,
    /// Its words together, in lowercase.
    Joined,
    /// The same in capitals.
    UpperJoined,
}

impl Case {
    /// The one that `rename_all` of clap's attribute `name` gives in `attributes`. clap passes over capitals, `-` and `_`
    /// there, and the word `case`.
    fn of_clap(attributes: &[Attribute], name: &str) -> Option<Case> {
        let given = Given::of(attributes, name).text("rename_all")?;
        let given = given.replace(['-', '_'], "").to_lowercase();
        Some(match given.strip_suffix("case").unwrap_or(&given) {
            "camel" => Case::Camel,
            "pascal" => Case::Pascal,
            "screamingsnake" => Case::UpperSnake,
            "snake" => Case::Snake,
            "lower" => Case::Joined,
            "upper" => Case::UpperJoined,
            "verbatim" => Case::AsIs,
            _ => Case::Kebab,
        })
    }

    /// The one that serde's `word` names in `attributes`.
    fn of_serde(attributes: &[Attribute], word: &str) -> Option<Case> {
        Some(match Given::of(attributes, "serde").text(word)?.as_str() {
            "lowercase" => Case::Flat,
            "UPPERCASE" => Case::UpperFlat,
            "PascalCase" => Case::Pascal,
            "camelCase" => Case::Camel,
            "snake_case" => Case::Snake,
            "SCREAMING_SNAKE_CASE" => Case::UpperSnake,
            "kebab-case" => Case::Kebab,
            "SCREAMING-KEBAB-CASE" => Case::UpperKebab,
            _ => Case::AsIs,
        })
    }

    fn write(self, ident: &Ident) -> String {
        let name = ident.to_string();
        let name = name.trim_start_matches("r#");
        let words = parts(name);
        let capital = |word: &String| {
            let mut letters = word.chars();
            let first = letters.next().map(|first| first.to_ascii_uppercase());
            first.into_iter().chain(letters).collect::<String>()
        };
        match self {
            Case::AsIs => name.to_owned(),
            Case::Flat => name.to_lowercase(),
            Case::UpperFlat => name.to_uppercase(),
            Case::Pascal => words.iter().map(capital).collect(),
            Case::Camel => {
                let (first, rest) = words
                    .split_first()
                    .map_or((None, &[][..]), |(first, rest)| (Some(first), rest));
                first.cloned().into_iter().chain(rest.iter().map(capital)).collect()
            }
            Case::Snake => words.join("_"),
            Case::UpperSnake => words.join("_").to_uppercase(),
            Case::Kebab => words.join("-"),
            Case::UpperKebab => words.join("-").to_uppercase(),
            Case::Joined => words.concat(),
            Case::UpperJoined => words.concat().to_uppercase(),
        }
    }
}

/// The words that the name `name` is made of, in lowercase: they end at `_`, `-` and before a capital.
pub(crate) fn parts(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = None;
    for letter in name.chars() {
        let begins = letter.is_uppercase() && before.is_some_and(|before: char| before.is_lowercase());
        if begins || matches!(letter, '_' | '-') {
            words.push(String::new());
        }
        if !matches!(letter, '_' | '-') {
            words
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|word| word.extend(letter.to_lowercase()));
        }
        before = Some(letter);
    }
    words.retain(|word| !word.is_empty());
    words
}
