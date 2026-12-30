//! The guards of a project's contracts, and the same contracts with a switch at each of them.

use super::tree::{
    Block,
    Call,
    CallKind,
    Contract,
    Declared,
    Expression,
    Function,
    Id,
    Invocation,
    Located,
    Place,
    Statement,
    Unit,
};
use crate::{
    Files,
    NoPart,
    contracts::{
        code::Limits,
        project::Project,
        solc::Version,
    },
    lints::Lints,
    testcode::TestFiles,
    texts::{
        MOST_TEXT,
        Texts,
    },
};
use co_core::{
    RunError,
    SolidityPath as _,
};
use co_facts::Find;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt::Write as _,
    iter,
};

/// The word a block has while the guard with switch 0 is off, which none has: the tests run as they are. The next one
/// switches off guard 1. No test sets it by chance.
const WORD: u128 = 0x6775_6172_6400_0000;

/// The chains whose blocks have a difficulty, as the settings name them.
const BEFORE_THE_MERGE: [&str; 9] = [
    "homestead",
    "tangerineWhistle",
    "spuriousDragon",
    "byzantium",
    "constantinople",
    "petersburg",
    "istanbul",
    "berlin",
    "london",
];
/// The folders right below a project's of what it takes from others.
const LIBRARIES: [&str; 2] = ["lib", "node_modules"];
/// By what a contract that no compiler read may read the word of its block.
const READS_WORD: [&str; 3] = ["prevrandao", "block.difficulty", "difficulty()"];
/// By what a test sets the block: the word itself, or all of it by going to another chain's.
const SETS_BLOCK: [&str; 5] = [
    ".prevrandao(",
    ".difficulty(",
    "electFork(",
    ".rollFork(",
    ".transact(",
];

/// A check that refuses a call: a `revert` below an `if`, or the call of a function there that never comes back; a
/// `require`; or a modifier that only checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Guard {
    /// The folder of its project in the repository, which ends in a slash or is empty.
    folder: String,
    /// The file it stands in, by its path in the repository.
    pub(crate) file: String,
    line: u32,
    /// The function it is in: `Escrow.deposit`.
    within: String,
    /// How it is written.
    words: String,
    /// What decides whether it is reached, without spaces: the condition of each `if` around it and the branch there, or
    /// a modifier's checks and what it is given.
    decides: String,
    /// How it is switched off.
    off: Off,
    /// What its switch reads.
    pub(crate) word: Word,
}

/// What the word of a block is to a project. Where two compilers read a file, the later one here is known to both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Word {
    /// `block.prevrandao`.
    Random,
    /// The same, which a compiler before 0.8.18 calls `block.difficulty`.
    OldName,
    /// The difficulty itself: the tests run on a chain before the merge.
    Difficulty,
}

impl Word {
    /// That of `project`, read by the compiler of `version`. Where the settings name an old compiler, forge runs the tests on
    /// the newest chain that this one knows, whatever `evm_version` says; one that forge picks by itself changes no chain.
    fn of(project: &Project, version: Version) -> Word {
        let is_old = version.is_before_prevrandao();
        let chain = project.evm_version.as_deref();
        if chain.is_some_and(|chain| BEFORE_THE_MERGE.contains(&chain))
            || is_old && project.names_its_compiler()
        {
            Word::Difficulty
        } else if is_old {
            Word::OldName
        } else {
            Word::Random
        }
    }

    /// What a contract calls it.
    fn name(self) -> &'static str {
        match self {
            Word::Random => "prevrandao",
            Word::OldName | Word::Difficulty => "difficulty",
        }
    }

    /// The option of forge that sets it.
    fn option(self) -> &'static str {
        match self {
            Word::Random | Word::OldName => "--block-prevrandao",
            Word::Difficulty => "--block-difficulty",
        }
    }

    /// Its value while the guard with the number `switch` is off, as the option takes it; with 0 each stands.
    fn value(self, switch: usize) -> String {
        let word = WORD + switch as u128;
        match self {
            Word::Random | Word::OldName => format!("{word:#066x}"),
            Word::Difficulty => word.to_string(),
        }
    }
}

/// How a guard is switched off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Off {
    /// By a condition before the statement that begins at this byte of its file.
    Statement(usize),
    /// By another way to pass a `require`, beside its condition between these bytes: what it and the arguments behind it
    /// call happens all the same.
    Condition(usize, usize),
    /// By a twin of the modifier, named in the original's place.
    Modifier {
        /// Where the name ends in the guard's file.
        named: usize,
        twin: Twin,
        /// The file that the twin goes into, and before which byte.
        into: (String, usize),
    },
}

/// A project in which each guard that a change adds has a switch.
#[derive(Debug)]
pub struct Switched {
    /// The project's folder in the repository, which ends in a slash or is empty.
    pub folder: String,
    guards: Vec<Guard>,
    /// The files to lay in the place of the change's, by their paths in the repository.
    pub files: BTreeMap<String, String>,
    /// Its contracts that read the word of the block, whose answers a switch would change.
    pub reads_word: Vec<String>,
    /// Its tests that set the block, which switches each guard on again.
    pub sets_block: Vec<String>,
}

impl Switched {
    /// The guards that get no switch, which somebody looks at by hand.
    pub const BY_HAND: &str = "`assert`; a revert in assembly; a revert without an `if` before it, or right before an \
                               `else`; a `require` of a bare `true` or `false`; a modifier that writes, acts after `_`, \
                               or is overridden; most modifiers of a library; a check in a function that returns a \
                               storage or calldata pointer";
    /// Each project of `files` with a switch at each of its `guards`; none for one without a guard. `lints` read the files, of which
    /// `test_files` are tests.
    pub(crate) fn all(
        guards: Vec<Guard>,
        (lints, test_files): (&Lints, &TestFiles),
        files: &Files<'_>,
    ) -> Result<Vec<Switched>, RunError> {
        let edited = guards.iter().flat_map(Guard::edits);
        let edited: BTreeSet<&str> = edited.collect();
        let texts = files.texts_within(edited, MOST_TEXT)?;
        let texts = texts.ok_or(RunError::TooMuch {
            what: "the contracts with a new guard",
            most: MOST_TEXT,
        })?;
        let mut projects: BTreeMap<String, Vec<Guard>> = BTreeMap::new();
        for guard in guards {
            let project = projects.entry(guard.folder.clone()).or_default();
            project.push(guard);
        }
        if projects.is_empty() {
            return Ok(Vec::new());
        }
        let paths = files.paths()?;
        let folders = Project::of_foundry(&paths);
        let ours = |path: &&str| {
            path.is_solidity() && !folders.iter().any(|folder| path.is_library_of(folder))
        };
        let ours: Vec<&str> = paths.iter().map(String::as_str).filter(ours).collect();
        let whole = files.texts_within(ours, MOST_TEXT)?;
        let whole = whole.ok_or(RunError::TooMuch {
            what: "the contracts and their tests",
            most: MOST_TEXT,
        })?;
        let holds =
            |text: &str, words: &[&str]| words.iter().any(|word| text.contains(word));
        let reads_word = |path: &str, text: &str| {
            lints
                .reads_word(path)
                .unwrap_or_else(|| holds(text, &READS_WORD))
        };
        let among = |folder: &str, tests: bool, is: &dyn Fn(&str, &str) -> bool| {
            let within = whole.iter().filter(|(path, _)| {
                path.starts_with(folder) && test_files.hold(path) == tests
            });
            let those = within.filter(|(path, text)| is(path, text));
            those.map(|(path, _)| path.clone()).collect::<Vec<_>>()
        };
        let projects = projects.into_iter().map(|(folder, guards)| Switched {
            files: Guard::switched(&guards, &texts),
            reads_word: among(&folder, false, &reads_word),
            sets_block: among(&folder, true, &|_, text| holds(text, &SETS_BLOCK)),
            folder,
            guards,
        });
        Ok(projects.collect())
    }

    /// The option of forge that sets the word.
    pub fn option(&self) -> &'static str {
        Guard::word(&self.guards).option()
    }

    /// The word with which each guard stands.
    pub fn first(&self) -> String {
        Guard::word(&self.guards).value(0)
    }

    /// The word that switches each guard off, in their order.
    pub fn words(&self) -> Vec<String> {
        let word = Guard::word(&self.guards);
        let switches = 1..=self.guards.len();
        switches.map(|switch| word.value(switch)).collect()
    }

    /// What the lint `lint` says of the guards at the indices for which `missed` holds: no test misses them.
    pub fn finds(&self, lint: &str, missed: impl Fn(usize) -> bool) -> Vec<Find> {
        let guards = self.guards.iter().enumerate();
        guards
            .filter(|(index, _)| missed(*index))
            .map(|(_, guard)| {
                let (within, words) = (&guard.within, &guard.words);
                Find {
                    file: guard.file.clone(),
                    line: guard.line,
                    lint: lint.to_owned(),
                    key: format!("{within}: {words}"),
                    says: format!(
                        "with `{words}` off in `{within}`, every test still passes"
                    ),
                }
            })
            .collect()
    }
}

impl Guard {
    /// The folder of its project.
    pub(crate) fn folder(&self) -> &str {
        &self.folder
    }

    /// Its file, and the one that its switch goes into.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        let into = match &self.off {
            Off::Modifier { into, .. } => Some(into.0.as_str()),
            Off::Statement(_) | Off::Condition(..) => None,
        };
        iter::once(self.file.as_str()).chain(into)
    }

    /// Those in the files of `project`, in their order. What `units` hold beside them are libraries, whose files can't be
    /// changed.
    pub(crate) fn all(
        project: &Project,
        units: &BTreeMap<String, Unit>,
        version: Version,
        limits: &Limits<'_>,
    ) -> Result<Vec<Guard>, NoPart> {
        let mut modifiers = HashMap::new();
        let mut overridden = HashSet::new();
        let mut functions = Vec::new();
        let mut files = HashMap::new();
        for (path, unit) in units {
            files.insert(unit.src.source, path.as_str());
            functions.extend(unit.nodes.iter().filter_map(Declared::function));
        }
        let declared = units.values().flat_map(|unit| &unit.nodes);
        let contracts = declared.filter_map(|node| match node {
            Declared::ContractDefinition(contract) => Some(contract),
            _ => None,
        });
        for contract in contracts {
            functions.extend(contract.nodes.iter().filter_map(Declared::function));
            let own = contract.nodes.iter().filter_map(|node| match node {
                Declared::ModifierDefinition(modifier) => Some(modifier),
                _ => None,
            });
            for modifier in own {
                modifiers.insert(modifier.id, modifier);
                overridden.extend(&modifier.base_modifiers);
            }
        }
        let refusing = Refusing::among(&functions, limits)?;
        let mut guards = Vec::new();
        for (path, unit) in units.iter().filter(|(path, _)| project.own.contains(*path)) {
            let Some(text) = project.texts.get(path) else {
                continue;
            };
            let mut walk = Walk {
                file: path,
                text,
                modifiers: &modifiers,
                overridden: &overridden,
                refusing: &refusing,
                files: &files,
                project,
                word: Word::of(project, version),
                limits,
                within: String::new(),
                conditions: Vec::new(),
                guards: &mut guards,
            };
            walk.declared(&unit.nodes, None)?;
        }
        Ok(guards)
    }

    /// Those of `now` without those that stood `before` in the same function and words, and under the same conditions.
    pub(crate) fn since(now: &[Guard], before: &[Guard]) -> Vec<Guard> {
        let mut stood: HashMap<_, usize> = HashMap::new();
        for guard in before {
            *stood.entry(guard.known()).or_default() += 1;
        }
        let new = now
            .iter()
            .filter(|guard| match stood.get_mut(&guard.known()) {
                Some(left @ 1..) => {
                    *left -= 1;
                    false
                }
                _ => true,
            });
        new.cloned().collect()
    }

    /// Its file, its function, its words and what decides it, by which it is the same in another commit.
    fn known(&self) -> [&str; 4] {
        [&self.file, &self.within, &self.words, &self.decides]
    }

    /// Whether `other` is the same guard, which another compiler may have read.
    pub(crate) fn is_of(&self, other: &Guard) -> bool {
        self.folder == other.folder
            && self.off == other.off
            && self.known() == other.known()
    }

    /// The files that change for its switch.
    fn edits(&self) -> impl Iterator<Item = &str> {
        let twin = match &self.off {
            Off::Statement(_) | Off::Condition(..) => None,
            Off::Modifier { into, .. } => Some(into.0.as_str()),
        };
        [self.file.as_str()].into_iter().chain(twin)
    }

    /// What the switches of `guards`, those of one project, read.
    fn word(guards: &[Guard]) -> Word {
        let words = guards.iter().map(|guard| guard.word);
        words.max().unwrap_or(Word::Random)
    }

    /// Those of `texts` that change so that each of `guards` gets a switch, by their paths.
    fn switched(guards: &[Guard], texts: &Texts) -> BTreeMap<String, String> {
        // Functions of two files may meet in a third, so each file's own have its number.
        let files: BTreeSet<&str> = guards.iter().flat_map(Guard::edits).collect();
        let numbers: HashMap<&str, usize> = files.into_iter().zip(1..).collect();
        let number = |file: &str| numbers.get(file).copied().unwrap_or_default();
        let name = Guard::word(guards).name();
        // In each file: before which byte what goes.
        let mut edits: BTreeMap<&str, Vec<(usize, String)>> = BTreeMap::new();
        for (guard, switch) in guards.iter().zip(1..) {
            let stands = |file: &str| format!("_guardOn{}({switch})", number(file));
            let on = |file: &str| format!("if ({})", stands(file));
            let mut edit = |file, at, new| {
                let edits: &mut Vec<_> = edits.entry(file).or_default();
                edits.push((at, new));
            };
            let file = guard.file.as_str();
            match &guard.off {
                Off::Statement(start) => edit(file, *start, format!("{} ", on(file))),
                Off::Condition(from, to) => {
                    edit(file, *from, "(".to_owned());
                    edit(file, *to, format!(") || !{}", stands(file)));
                }
                Off::Modifier {
                    named,
                    twin,
                    into: (into, at),
                } => {
                    let name = format!("_guardOff{switch}");
                    let twin = twin.switched(&name, &on(into));
                    edit(file, *named, name);
                    edit(into, *at, twin);
                }
            }
        }
        let files = edits.into_iter().filter_map(|(file, mut edits)| {
            let text = texts.get(file)?;
            edits.sort_by_key(|(at, _)| *at);
            let mut switched = String::with_capacity(text.len());
            let mut done = 0;
            for (at, new) in edits {
                switched.push_str(text.get(done..at)?);
                switched.push_str(&new);
                done = at;
            }
            switched.push_str(text.get(done..)?);
            Guard::add_switch(&mut switched, number(file), name);
            Some((file.to_owned(), switched))
        });
        files.collect()
    }

    /// Adds the function that says whether a guard stands. It reads the block and calls nobody, so the answer of the last
    /// call stays; a pure function may ask it too. `name` is what the compiler calls the word of a block.
    fn add_switch(text: &mut String, number: usize, name: &str) {
        // Writing into a text never fails.
        let _ = write!(
            text,
            "
function _guardOn{number}(uint256 switched) pure returns (bool) {{
    function(uint256) view returns (bool) reads = _guardRead{number};
    function(uint256) pure returns (bool) asked;
    assembly {{ asked := reads }}
    return asked(switched);
}}
function _guardRead{number}(uint256 switched) view returns (bool) {{
    return block.{name} != {WORD:#x} + switched;
}}
"
        );
    }
}

/// A modifier's text, taken apart for a twin that a switch turns off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Twin {
    name: String,
    /// With its parentheses; empty where it takes nothing.
    takes: String,
    /// What it does before the function's body.
    checks: String,
}

impl Twin {
    /// The parts of the modifier at `whole` in `text`; none where it does anything after the function's body.
    fn of(text: &str, whole: Place) -> Option<Twin> {
        let text = text.get(whole.start..whole.start + whole.length)?;
        let (head, body) = text.split_once('{')?;
        let head = head.trim_start().strip_prefix("modifier")?.trim_start();
        let end = head
            .find(|next: char| !(next.is_alphanumeric() || "_$".contains(next)))
            .unwrap_or(head.len());
        let (name, rest) = head.split_at_checked(end)?;
        let takes = match rest.trim_start() {
            rest if rest.starts_with('(') => rest.get(..=rest.find(')')?)?,
            _ => "",
        };
        let checks = body.trim_end().strip_suffix('}')?.trim_end();
        let checks = checks.strip_suffix(';')?.trim_end().strip_suffix('_')?;
        checks
            .ends_with(|last: char| last.is_whitespace() || "{};".contains(last))
            .then(|| Twin {
                name: name.to_owned(),
                takes: takes.to_owned(),
                checks: checks.to_owned(),
            })
    }

    /// The twin: its name goes on with `ends`, and it checks where `on` holds.
    fn switched(&self, ends: &str, on: &str) -> String {
        let Twin {
            name,
            takes,
            checks,
        } = self;
        format!("\nmodifier {name}{ends}{takes} {{ {on} {{ {checks} }} _; }}\n")
    }
}

/// The functions of a project and its libraries that never come back: each way through one ends in a refusal.
#[derive(Default)]
struct Refusing(HashSet<Id>);

impl Refusing {
    /// Those of `functions`. One that only calls itself refuses nothing.
    fn among(functions: &[&Function], limits: &Limits<'_>) -> Result<Refusing, NoPart> {
        let bodies = functions.iter();
        let bodies =
            bodies.filter_map(|function| Some((function.id, function.body.as_ref()?)));
        let bodies: HashMap<Id, &Block> = bodies.collect();
        let mut callers: HashMap<Id, Vec<Id>> = HashMap::new();
        for (id, body) in &bodies {
            for statement in &body.statements {
                statement.calls(&mut |called| {
                    callers.entry(called).or_default().push(*id);
                });
            }
        }
        let mut refusing = Refusing::default();
        // After the first round only who calls one that was just found is asked again.
        let mut open: HashSet<Id> = bodies.keys().copied().collect();
        while !open.is_empty() {
            limits.hold(0)?;
            open.retain(|id| {
                let body = bodies.get(id).filter(|_| !refusing.0.contains(id));
                body.is_some_and(|body| refusing.all_end(&body.statements) == Some(true))
            });
            refusing.0.extend(&open);
            let found = open.iter().filter_map(|id| callers.get(id));
            open = found.flatten().copied().collect();
        }
        Ok(refusing)
    }

    /// Whether what `call` calls never comes back.
    fn refuses(&self, call: &Call) -> bool {
        let called = &call.expression;
        called.kind().calls("revert")
            || called.names().is_some_and(|id| self.0.contains(&id))
    }

    /// Whether `statements` end in a refusal; none where one of them may leave the function in another way.
    fn all_end(&self, statements: &[Statement]) -> Option<bool> {
        for statement in statements {
            if self.ends_at(statement)? {
                return Some(true);
            }
        }
        Some(false)
    }

    /// The same of one.
    fn ends_at(&self, statement: &Statement) -> Option<bool> {
        match statement {
            Statement::Revert { .. } => Some(true),
            Statement::Expression {
                expression: Expression::FunctionCall(call),
            } => Some(self.refuses(call)),
            Statement::Expression { .. } | Statement::Declaration { .. } => Some(false),
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                self.all_end(&block.statements)
            }
            Statement::If {
                true_body,
                false_body,
                ..
            } => {
                let first = self.ends_at(true_body)?;
                let other = match false_body {
                    Some(other) => self.ends_at(other)?,
                    None => false,
                };
                Some(first && other)
            }
            _ => None,
        }
    }
}

/// How a statement stands below an `if`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Below {
    /// Not at all.
    None,
    /// As one of its branches, or within one.
    Branch,
    /// Bare before an `else`, which would belong to a condition put there.
    BeforeElse,
}

/// Goes through a file for its guards.
struct Walk<'t, 'g> {
    file: &'t str,
    text: &'t str,
    modifiers: &'g HashMap<Id, &'t Function>,
    /// Those that another contract's takes the place of: a call by a name of our own would pass that by.
    overridden: &'g HashSet<Id>,
    refusing: &'g Refusing,
    /// The path of each file, by the number that a place gives.
    files: &'g HashMap<i64, &'t str>,
    project: &'t Project,
    word: Word,
    limits: &'g Limits<'g>,
    /// The function it is in: `Escrow.deposit`.
    within: String,
    /// The condition of each `if` around the statement, with the branch it stands in.
    conditions: Vec<String>,
    guards: &'g mut Vec<Guard>,
}

impl<'t> Walk<'t, '_> {
    fn declared(
        &mut self,
        nodes: &'t [Declared],
        contract: Option<&Contract>,
    ) -> Result<(), NoPart> {
        for node in nodes {
            match node {
                Declared::ContractDefinition(contract) => {
                    self.declared(&contract.nodes, Some(contract))?;
                }
                Declared::FunctionDefinition(function)
                | Declared::ModifierDefinition(function) => {
                    self.function(function, contract)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn function(
        &mut self,
        function: &'t Function,
        contract: Option<&Contract>,
    ) -> Result<(), NoPart> {
        let name = match (function.name.as_str(), function.kind) {
            ("", Some(kind)) => kind.word(),
            (name, _) => name,
        };
        self.within = match contract {
            Some(contract) => format!("{}.{name}", contract.name),
            None => name.to_owned(),
        };
        for named in &function.modifiers {
            self.named(named, contract)?;
        }
        // solc asks that each way to the end sets such a value, and one past a guard that is off may not.
        let mut returned = function.return_parameters.parameters.iter();
        let has_to_be_set = returned.any(|value| {
            matches!(value.storage_location, Located::Calldata | Located::Storage)
        });
        if let Some(body) = function.body.as_ref().filter(|_| !has_to_be_set) {
            self.all(&body.statements, Below::None)?;
        }
        Ok(())
    }

    /// A modifier that a function of `contract` names is a guard where it checks and does nothing else. The twin of one
    /// from a library goes into `contract`, where what a call names is known too.
    fn named(
        &mut self,
        named: &Invocation,
        contract: Option<&Contract>,
    ) -> Result<(), NoPart> {
        self.limits.hold(0)?;
        let id = named.modifier_name.referenced_declaration;
        let (Some(modifier), Some(contract)) = (self.modifiers.get(&id), contract) else {
            return Ok(());
        };
        let whole = modifier.src;
        let path = self.files.get(&whole.source).copied().unwrap_or_default();
        let Some(text) = self.project.texts.get(path) else {
            return Ok(());
        };
        let foreign = !self.project.own.contains(path);
        let statements = modifier.body.iter().flat_map(|body| &body.statements);
        let mut checks = statements
            .take_while(|statement| !matches!(statement, Statement::Other))
            .peekable();
        let is_guard = !self.overridden.contains(&id)
            && checks.peek().is_some()
            && checks
                .all(|check| self.only_checks(check) && (!foreign || check.only_calls()));
        if !is_guard {
            return Ok(());
        }
        // Its checks stand in the twin, and in what decides.
        self.limits.quote(2 * whole.length)?;
        let Some(twin) = Twin::of(text, whole) else {
            return Ok(());
        };
        let (into, stands, brace) = match foreign {
            true => (self.file, contract.src, 1),
            false => (path, whole, 0),
        };
        let into = format!("{}{into}", self.project.folder);
        let Place { start, length, .. } = named.modifier_name.src;
        // What stands behind the name: `(60)`.
        let given = self
            .text
            .get(start + length..named.src.end())
            .unwrap_or_default();
        let decides = format!("{}{given}", twin.checks);
        let off = Off::Modifier {
            named: start + length,
            twin,
            into: (into, stands.start + stands.length - brace),
        };
        self.add(start, &modifier.name, &decides, off)
    }

    fn all(&mut self, statements: &'t [Statement], below: Below) -> Result<(), NoPart> {
        for statement in statements {
            self.statement(statement, below)?;
        }
        Ok(())
    }

    fn statement(
        &mut self,
        statement: &'t Statement,
        below: Below,
    ) -> Result<(), NoPart> {
        match statement {
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                let below = match below {
                    Below::None => Below::None,
                    Below::Branch | Below::BeforeElse => Below::Branch,
                };
                self.all(&block.statements, below)?;
            }
            Statement::If {
                condition,
                true_body,
                false_body,
            } => {
                let stands = condition.place().and_then(|place| {
                    self.text.get(place.start..place.start + place.length)
                });
                let condition = stands.unwrap_or_default();
                let last = match below {
                    Below::BeforeElse => below,
                    _ => Below::Branch,
                };
                let first = match false_body {
                    Some(_) => Below::BeforeElse,
                    None => last,
                };
                self.conditions.push(format!("if({condition})"));
                self.statement(true_body, first)?;
                self.conditions.pop();
                if let Some(other) = false_body {
                    self.conditions.push(format!("else({condition})"));
                    self.statement(other, last)?;
                    self.conditions.pop();
                }
            }
            Statement::For { body, .. }
            | Statement::While { body, .. }
            | Statement::DoWhile { body, .. } => self.statement(body, below)?,
            Statement::Try { clauses, .. } => {
                for clause in clauses {
                    self.all(&clause.block.statements, Below::None)?;
                }
            }
            Statement::Revert {
                error_call: Expression::FunctionCall(call),
            } if below == Below::Branch => {
                let before = self.text.get(..call.src.start).unwrap_or_default();
                if let Some(before) = before.trim_end().strip_suffix("revert") {
                    let start = before.len();
                    self.call(start, call, Off::Statement(start))?;
                }
            }
            Statement::Expression {
                expression: Expression::FunctionCall(call),
            } => {
                let kind = call.expression.kind();
                let start = call.src.start;
                if kind.calls("require") {
                    let condition = call.arguments.first();
                    if let Some(place) = condition.and_then(Expression::place) {
                        self.call(start, call, Off::Condition(place.start, place.end()))?;
                    }
                } else if below == Below::Branch && self.refusing.refuses(call) {
                    self.call(start, call, Off::Statement(start))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether `statement` refuses the call or does nothing.
    fn only_checks(&self, statement: &Statement) -> bool {
        match statement {
            Statement::If {
                condition,
                true_body,
                false_body: None,
            } => {
                let ends = self.refusing.ends_at(true_body);
                condition.only_reads() && (true_body.reverts() || ends == Some(true))
            }
            Statement::Expression { expression } => expression.only_reads(),
            _ => false,
        }
    }

    /// The guard that begins at `start` and ends with `call`.
    fn call(&mut self, start: usize, call: &Call, off: Off) -> Result<(), NoPart> {
        let words = self
            .text
            .get(start..call.src.start + call.src.length)
            .unwrap_or_default();
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let around = self.conditions.iter().map(String::len).sum::<usize>();
        self.limits.quote(around + words.len())?;
        self.add(start, &words, &self.conditions.concat(), off)
    }

    fn add(
        &mut self,
        start: usize,
        words: &str,
        decides: &str,
        off: Off,
    ) -> Result<(), NoPart> {
        let before = self.text.get(..start).unwrap_or_default();
        let folder = &self.project.folder;
        self.limits
            .quote(folder.len() + self.file.len() + self.within.len())?;
        self.guards.push(Guard {
            folder: folder.clone(),
            file: format!("{folder}{}", self.file),
            line: u32::try_from(before.matches('\n').count() + 1).unwrap_or(u32::MAX),
            within: self.within.clone(),
            words: words.to_owned(),
            decides: decides.split_whitespace().collect(),
            off,
            word: self.word,
        });
        Ok(())
    }
}

/// The path of a file in its repository.
trait InProject {
    /// Whether the project in `folder` takes it from others.
    fn is_library_of(&self, folder: &str) -> bool;
}

impl InProject for str {
    fn is_library_of(&self, folder: &str) -> bool {
        let within = self
            .strip_prefix(folder)
            .and_then(|path| path.split_once('/'));
        within.is_some_and(|(first, _)| LIBRARIES.contains(&first))
    }
}

impl Statement {
    /// Tells `hear` which function each statement in it calls, where that may end it.
    fn calls(&self, hear: &mut impl FnMut(Id)) {
        match self {
            Statement::Expression {
                expression: Expression::FunctionCall(call),
            } => {
                if let Some(called) = call.expression.names() {
                    hear(called);
                }
            }
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                for statement in &block.statements {
                    statement.calls(hear);
                }
            }
            Statement::If {
                true_body,
                false_body,
                ..
            } => {
                true_body.calls(hear);
                if let Some(other) = false_body {
                    other.calls(hear);
                }
            }
            _ => {}
        }
    }

    /// Whether it is a call of a function by its bare name, with nothing but names given to it.
    fn only_calls(&self) -> bool {
        let is_name = |part: &Expression| matches!(part, Expression::Identifier { .. });
        matches!(
            self,
            Statement::Expression { expression: Expression::FunctionCall(call) }
                if is_name(&call.expression) && call.arguments.iter().all(is_name)
        )
    }
}

impl Expression {
    /// Whether it changes nothing.
    fn only_reads(&self) -> bool {
        match self {
            Expression::Assignment { .. } => false,
            Expression::BinaryOperation {
                left_expression,
                right_expression,
                ..
            } => left_expression.only_reads() && right_expression.only_reads(),
            Expression::UnaryOperation {
                operator,
                sub_expression,
                ..
            } => {
                !matches!(operator.as_str(), "++" | "--" | "delete")
                    && sub_expression.only_reads()
            }
            Expression::Conditional {
                condition,
                true_expression,
                false_expression,
                ..
            } => [condition, true_expression, false_expression]
                .iter()
                .all(|part| part.only_reads()),
            Expression::FunctionCall(call) => {
                let reads = call.kind != CallKind::FunctionCall
                    || call.expression.kind().only_reads();
                reads
                    && call.expression.only_reads()
                    && call.arguments.iter().all(Expression::only_reads)
            }
            Expression::FunctionCallOptions { expression, .. }
            | Expression::MemberAccess { expression, .. } => expression.only_reads(),
            Expression::IndexAccess {
                base_expression,
                index_expression,
                ..
            } => {
                base_expression.only_reads()
                    && index_expression.iter().all(|index| index.only_reads())
            }
            Expression::IndexRangeAccess {
                base_expression,
                start_expression,
                end_expression,
                ..
            } => {
                let ends = start_expression.iter().chain(end_expression);
                base_expression.only_reads()
                    && ends.into_iter().all(|end| end.only_reads())
            }
            Expression::Tuple { components, .. } => {
                components.iter().flatten().all(Expression::only_reads)
            }
            Expression::Identifier { .. } | Expression::Other => true,
        }
    }
}
