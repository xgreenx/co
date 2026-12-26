//! The names in Rust code that somebody outside it writes: the commands and the options that clap reads, the fields and
//! the words that serde reads.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use proc_macro2::{TokenStream, TokenTree};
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
    /// Its word; none where its own commands stand in its place.
    word: Option<String>,
    /// The type of the variant itself, which holds the options written there.
    own: Type,
    /// The names of the types that it holds.
    holds: BTreeSet<String>,
}

/// The names in the files read, and the commands that they stand in.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) names: BTreeMap<Name, Declared>,
    /// The commands that a type lists.
    lists: BTreeMap<Type, Vec<Listed>>,
    /// The names of the types whose arguments or commands a type takes in.
    takes: BTreeMap<Type, BTreeSet<String>>,
    /// The types that a program begins with, each with the program's name.
    programs: BTreeMap<Type, String>,
    /// The files that declare a type, by its name.
    types: BTreeMap<String, BTreeSet<String>>,
}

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

    /// Whether `name` stands here too: by the same type, or by one of its name in another file where its own file has none
    /// now.
    pub(crate) fn same(&self, name: &Name) -> Option<&Declared> {
        self.names.get(name).or_else(|| {
            let files = self
                .types
                .get(&name.of.name)
                .filter(|files| !files.contains(&name.of.file))?;
            files.iter().find_map(|file| {
                let of = Type {
                    file: file.clone(),
                    ..name.of.clone()
                };
                self.names.get(&Name { of, ..name.clone() })
            })
        })
    }

    /// The types that `name` may mean in `file`: the file's own, else each of that name.
    fn meant(&self, name: &str, file: &str) -> Vec<Type> {
        let files = self.types.get(name).into_iter().flatten();
        let own = files.clone().any(|one| one == file);
        let meant = files.filter(|one| !own || *one == file);
        let of = |file: &String| Type {
            name: name.to_owned(),
            file: file.clone(),
        };
        meant.map(of).collect()
    }

    /// The commands that these types make, from the types down that clap's `Parser` reads.
    pub(crate) fn commands(&self) -> Commands<'_> {
        let mut commands = Commands {
            names: self,
            of: BTreeMap::new(),
            programs: BTreeMap::new(),
        };
        for (of, program) in &self.programs {
            commands.follow(of, &[], program);
        }
        commands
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
}

impl<'n> Commands<'n> {
    fn follow(&mut self, of: &Type, words: &[String], program: &'n str) {
        if !self.of.entry(of.clone()).or_default().insert(words.to_vec()) {
            return;
        }
        self.programs.insert(of.clone(), program);
        let names = self.names;
        for name in names.takes.get(of).into_iter().flatten() {
            for inner in names.meant(name, &of.file) {
                self.follow(&inner, words, program);
            }
        }
        for listed in names.lists.get(of).into_iter().flatten() {
            let below: Vec<String> = words.iter().chain(&listed.word).cloned().collect();
            self.follow(&listed.own, &below, program);
            for inner in listed.holds.iter().flat_map(|name| names.meant(name, &of.file)) {
                self.follow(&inner, &below, program);
            }
        }
    }

    /// The words of each command that the type `of` holds the arguments or the commands of.
    fn words(&self, of: &Type) -> impl Iterator<Item = &Vec<String>> {
        self.of.get(of).into_iter().flatten()
    }

    /// Whether some type of the same program gives the command `words` the option or the command below it that `name` is,
    /// where `before` knows its program.
    fn has(&self, words: &[String], name: &Name, before: &Commands<'_>) -> bool {
        let program = before.program(&name.of);
        let same =
            |other: &&Name| other.kind == name.kind && other.text == name.text && self.program(&other.of) == program;
        let mut all = self.names.names.keys().filter(same);
        all.any(|other| self.words(&other.of).any(|here| here == words))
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
        let others = self.names.names.keys();
        let alone = !others
            .into_iter()
            .any(|other| other.text == name.text && other.of != name.of);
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
            self.arguments(&of, &item.fields);
        }
        if derives.has("Deserialize") {
            let within = Within {
                kind: NameKind::Field,
                of: &of,
                case: Case::of(&item.attrs),
            };
            for field in &item.fields {
                if let Some(ident) = &field.ident {
                    self.reads(within, (ident, &field.attrs), &field.ty);
                }
            }
        }
    }

    fn visit_item_enum(&mut self, item: &'a syn::ItemEnum) {
        let derives = Given::of(&item.attrs, "derive");
        let of = self.declares(&item.ident);
        if derives.has("Parser") {
            self.begins(&of, &item.attrs);
        }
        if derives.has("Parser") || derives.has("Subcommand") || self.adds(&derives) {
            for variant in &item.variants {
                self.command(&of, variant);
            }
        }
        for (derive, attribute) in [("Deserialize", "serde"), ("ValueEnum", "value")] {
            if !derives.has(derive) {
                continue;
            }
            let case = match attribute {
                "serde" => Case::of(&item.attrs),
                _ => Case::Kebab,
            };
            let within = Within {
                kind: NameKind::Word,
                of: &of,
                case,
            };
            for variant in &item.variants {
                self.reads(within, (&variant.ident, &variant.attrs), &variant.fields);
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
}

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

    /// The words of a type, those of its generics too.
    fn words_in(tokens: TokenStream) -> BTreeSet<String> {
        let mut words = BTreeSet::new();
        for token in tokens {
            match token {
                TokenTree::Ident(word) => drop(words.insert(word.to_string())),
                TokenTree::Group(group) => words.extend(Reader::words_in(group.stream())),
                _ => {}
            }
        }
        words
    }

    /// Takes in the options and the inner types of `fields`, which clap reads for the type `of`.
    fn arguments(&mut self, of: &Type, fields: &Fields) {
        for field in fields {
            let command = Given::of(&field.attrs, "command");
            if command.has("subcommand") || command.has("flatten") {
                let takes = self.names.takes.entry(of.clone()).or_default();
                takes.extend(Reader::words_in(field.ty.to_token_stream()));
            }
            let arg = Given::of(&field.attrs, "arg");
            let Some(ident) = field.ident.as_ref().filter(|_| arg.has("long")) else {
                continue;
            };
            let long = arg.text("long").unwrap_or_else(|| Case::Kebab.write(ident));
            let read_as = format!("{} {}", field.ty.to_token_stream(), arg.only(&WRITTEN));
            let more = arg.text("alias").into_iter().chain(arg.text("visible_alias"));
            for long in more.chain([long]) {
                self.add(
                    Name::of(NameKind::Option, format!("--{long}"), of),
                    ident,
                    read_as.clone(),
                );
            }
        }
    }

    /// Takes in a command that the type `of` lists.
    fn command(&mut self, of: &Type, variant: &syn::Variant) {
        let command = Given::of(&variant.attrs, "command");
        let word = (!command.has("flatten")).then(|| {
            command
                .text("name")
                .unwrap_or_else(|| Case::Kebab.write(&variant.ident))
        });
        let own = Type {
            name: format!("{}::{}", of.name, variant.ident),
            file: of.file.clone(),
        };
        self.arguments(&own, &variant.fields);
        let holds = match &variant.fields {
            Fields::Unnamed(fields) => Reader::words_in(fields.to_token_stream()),
            _ => BTreeSet::new(),
        };
        let more = command.text("alias").into_iter().chain(command.text("visible_alias"));
        for word in more.chain(word.clone()) {
            // The type that holds its arguments is nothing that a caller writes.
            self.add(Name::of(NameKind::Command, word, of), &variant.ident, String::new());
        }
        let lists = self.names.lists.entry(of.clone()).or_default();
        lists.push(Listed { word, own, holds });
    }

    /// Takes in the field or the word `ident` of the type `within`, with its `attributes`; `holds` is its type.
    fn reads(&mut self, within: Within<'_>, (ident, attributes): (&Ident, &[Attribute]), holds: &impl ToTokens) {
        let serde = Given::of(attributes, "serde");
        if ["skip", "skip_deserializing", "flatten", "other"]
            .iter()
            .any(|word| serde.has(word))
        {
            return;
        }
        let name = serde
            .text("rename")
            .or_else(|| Given::of(attributes, "value").text("name"));
        let name = name.unwrap_or_else(|| within.case.write(ident));
        let read_as = format!(
            "{} {}",
            holds.to_token_stream(),
            serde.only(&["with", "deserialize_with"])
        );
        for name in serde.text("alias").into_iter().chain([name]) {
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
}

impl Case {
    /// The one that serde's `rename_all` names in `attributes`; none stands for the names as they are.
    fn of(attributes: &[Attribute]) -> Case {
        match Given::of(attributes, "serde").text("rename_all").as_deref() {
            Some("lowercase") => Case::Flat,
            Some("UPPERCASE") => Case::UpperFlat,
            Some("PascalCase") => Case::Pascal,
            Some("camelCase") => Case::Camel,
            Some("snake_case") => Case::Snake,
            Some("SCREAMING_SNAKE_CASE") => Case::UpperSnake,
            Some("kebab-case") => Case::Kebab,
            Some("SCREAMING-KEBAB-CASE") => Case::UpperKebab,
            _ => Case::AsIs,
        }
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
