//! The guards of a project's contracts, and the same contracts with a switch at each of them.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    fmt::Write as _,
    fs,
};

use super::{
    Side,
    compiler::{
        Compiled,
        Project,
    },
    tree::{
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
    },
};
use crate::{
    find::{
        Find,
        Found,
        LintName,
    },
    lints::{
        LintMode,
        LintRules,
        UNTESTED_GUARD,
    },
};

/// The word a block has while the guard with switch 0 is off, which none has: the tests run as they are. The next one
/// switches off guard 1. No test sets it by chance.
const WORD: u128 = 0x6775_6172_6400_0000;

/// A check that refuses a call: a `revert` below an `if`, a `require`, or a modifier that only checks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Guard {
    /// The file it stands in, by its path below the project.
    file: String,
    /// Where, by what it is known, and what is wrong once no test misses it.
    find: Find,
    /// How it is switched off.
    off: Off,
}

/// How a guard is switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Off {
    /// By a condition before the statement that begins here.
    Statement(Place),
    /// By a twin of the modifier, named here in the original's place.
    Modifier {
        /// Where a function names it.
        named: Place,
        /// Where the modifier stands.
        whole: Place,
        /// Before which byte the twin goes.
        twin: Place,
    },
}

/// The guards of a compile, in the order of its files.
#[derive(Debug, Default)]
pub(crate) struct Guards(Vec<Guard>);

/// The path and the text of each file of a compile, by the number that a place gives.
#[derive(Default)]
pub(crate) struct Sources(BTreeMap<i64, (String, String)>);

impl Sources {
    /// Those of `trees`: the files of `side`, and the libraries as `project` has them on the disk.
    pub(crate) fn of(
        project: &Project<'_>,
        trees: &BTreeMap<String, Compiled>,
        side: &Side<'_>,
    ) -> Sources {
        let sources = trees.iter().filter_map(|(path, compiled)| {
            let text = match side.texts.get(path.as_str()) {
                Some(text) => (*text).to_owned(),
                None => fs::read_to_string(project.folder.join(path)).ok()?,
            };
            Some((compiled.id, (path.clone(), text)))
        });
        Sources(sources.collect())
    }

    fn text(&self, source: i64) -> Option<&str> {
        self.0.get(&source).map(|(_, text)| text.as_str())
    }
}

/// A project in which each guard that a change adds has a switch.
#[derive(Debug)]
pub struct Switched {
    /// The project's folder in the repository, which ends in a slash or is empty.
    pub folder: String,
    /// The guards.
    guards: Guards,
    /// The files to lay in the place of the change's, by their paths in the repository.
    pub files: BTreeMap<String, String>,
}

impl Switched {
    /// The project in `folder` with a switch at each of `guards`; none without a guard.
    pub(crate) fn of(
        folder: &str,
        guards: Guards,
        sources: &Sources,
    ) -> Option<Switched> {
        let files = guards.switched(sources).into_iter();
        let files = files.map(|(path, text)| (format!("{folder}{path}"), text));
        (!guards.0.is_empty()).then(|| Switched {
            folder: folder.to_owned(),
            files: files.collect(),
            guards,
        })
    }

    /// The option of forge that sets the word.
    pub const OPTION: &str = "--block-prevrandao";

    /// The lint's name.
    pub fn lint() -> LintName {
        LintName::fixed(UNTESTED_GUARD)
    }

    /// Whether the lint does something by `rules`.
    pub fn asked(rules: &LintRules) -> bool {
        rules.mode(UNTESTED_GUARD) != LintMode::Off
    }

    /// The word with which each guard stands.
    pub fn first() -> String {
        Guards::word(0)
    }

    /// The word that switches each guard off, in their order.
    pub fn words(&self) -> Vec<String> {
        (1..=self.guards.0.len()).map(Guards::word).collect()
    }

    /// What the lint finds: the guards at the indices for which `missed` holds.
    pub fn finds(&self, missed: impl Fn(usize) -> bool) -> Vec<Found> {
        let guards = self.guards.0.iter().enumerate();
        guards
            .filter(|(index, _)| missed(*index))
            .map(|(_, Guard { file, find, .. })| Found {
                lint: Switched::lint(),
                file: format!("{}{file}", self.folder),
                find: find.clone(),
            })
            .collect()
    }
}

impl Guards {
    /// Those in the files of `side`. What `trees` hold beside them are libraries, whose files can't be changed.
    pub(crate) fn of(
        trees: &BTreeMap<String, Compiled>,
        sources: &Sources,
        side: &Side<'_>,
    ) -> Guards {
        let mut modifiers = HashMap::new();
        for compiled in trees.values() {
            for node in &compiled.unit.nodes {
                let Declared::ContractDefinition(contract) = node else {
                    continue;
                };
                modifiers.extend(contract.nodes.iter().filter_map(|node| match node {
                    Declared::ModifierDefinition(modifier) => {
                        Some((modifier.id, modifier))
                    }
                    _ => None,
                }));
            }
        }
        let mut guards = Vec::new();
        for (path, compiled) in trees
            .iter()
            .filter(|(path, _)| side.texts.contains_key(path.as_str()))
        {
            let Some(text) = sources.text(compiled.id) else {
                continue;
            };
            let mut walk = Walk {
                file: path,
                text,
                modifiers: &modifiers,
                sources,
                side,
                within: String::new(),
                guards: &mut guards,
            };
            walk.declared(&compiled.unit.nodes, None);
        }
        Guards(guards)
    }

    /// These without those that stood `before` in the same function and words.
    pub(crate) fn since(self, before: &Guards) -> Guards {
        let mut stood: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
        for Guard { file, find, .. } in &before.0 {
            let keys = stood.entry(file).or_default();
            *keys.entry(&find.key).or_default() += 1;
        }
        let new = self.0.into_iter().filter(|Guard { file, find, .. }| {
            let keys = stood.get_mut(file.as_str());
            match keys.and_then(|keys| keys.get_mut(find.key.as_str())) {
                Some(left @ 1..) => {
                    *left -= 1;
                    false
                }
                _ => true,
            }
        });
        Guards(new.collect())
    }

    /// The word that a block has while the guard with the number `switch` is off; with 0 each stands.
    fn word(switch: usize) -> String {
        format!("{:#066x}", WORD + switch as u128)
    }

    /// The files that change so that each guard gets a switch, by their paths.
    fn switched(&self, sources: &Sources) -> BTreeMap<String, String> {
        // In each file: from where to where what stands in its place.
        let mut edits: BTreeMap<i64, Vec<(usize, usize, String)>> = BTreeMap::new();
        for (index, guard) in self.0.iter().enumerate() {
            let switch = index + 1;
            let on = |source: i64| format!("if (_guardOn{source}({switch}))");
            match guard.off {
                Off::Statement(Place { source, start, .. }) => {
                    let edit = (start, start, format!("{} ", on(source)));
                    edits.entry(source).or_default().push(edit);
                }
                Off::Modifier {
                    named,
                    whole,
                    twin: at,
                } => {
                    let Some(twin) = sources
                        .text(whole.source)
                        .and_then(|text| Twin::of(text, whole))
                    else {
                        continue;
                    };
                    let end = named.start + named.length;
                    let name = format!("_guardOff{switch}");
                    edits
                        .entry(named.source)
                        .or_default()
                        .push((end, end, name.clone()));
                    let twin = twin.switched(&name, &on(at.source));
                    edits
                        .entry(at.source)
                        .or_default()
                        .push((at.start, at.start, twin));
                }
            }
        }
        let files = edits.into_iter().filter_map(|(source, mut edits)| {
            let (path, text) = sources.0.get(&source)?;
            edits.sort_by_key(|(start, ..)| *start);
            let mut switched = String::with_capacity(text.len());
            let mut done = 0;
            for (start, end, new) in edits {
                switched.push_str(text.get(done..start)?);
                switched.push_str(&new);
                done = end;
            }
            switched.push_str(text.get(done..)?);
            Self::add_switch(&mut switched, source);
            Some((path.clone(), switched))
        });
        files.collect()
    }

    /// Adds the function that says whether a guard stands. It reads the block and calls nobody, so the answer of the last
    /// call stays; a pure function may ask it too.
    fn add_switch(text: &mut String, source: i64) {
        // Writing into a text never fails.
        let _ = write!(
            text,
            "
function _guardOn{source}(uint256 switched) pure returns (bool) {{
    function(uint256) view returns (bool) reads = _guardRead{source};
    function(uint256) pure returns (bool) asked;
    assembly {{ asked := reads }}
    return asked(switched);
}}
function _guardRead{source}(uint256 switched) view returns (bool) {{
    return block.prevrandao != {WORD:#x} + switched;
}}
"
        );
    }
}

/// A modifier's text, taken apart for a twin that a switch turns off.
struct Twin<'t> {
    name: &'t str,
    /// With its parentheses; empty where it takes nothing.
    takes: &'t str,
    /// What it does before the function's body.
    checks: &'t str,
}

impl<'t> Twin<'t> {
    /// The parts of the modifier at `whole` in `text`; none where it does anything after the function's body.
    fn of(text: &'t str, whole: Place) -> Option<Twin<'t>> {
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
            .then_some(Twin {
                name,
                takes,
                checks,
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
    sources: &'g Sources,
    side: &'g Side<'t>,
    /// The function it is in: `Escrow.deposit`.
    within: String,
    guards: &'g mut Vec<Guard>,
}

impl<'t> Walk<'t, '_> {
    fn declared(&mut self, nodes: &'t [Declared], contract: Option<&Contract>) {
        for node in nodes {
            match node {
                Declared::ContractDefinition(contract) => {
                    self.declared(&contract.nodes, Some(contract));
                }
                Declared::FunctionDefinition(function)
                | Declared::ModifierDefinition(function) => {
                    self.function(function, contract);
                }
                _ => {}
            }
        }
    }

    fn function(&mut self, function: &'t Function, contract: Option<&Contract>) {
        let name = match (function.name.as_str(), function.kind) {
            ("", Some(kind)) => kind.word(),
            (name, _) => name,
        };
        self.within = match contract {
            Some(contract) => format!("{}.{name}", contract.name),
            None => name.to_owned(),
        };
        for named in &function.modifiers {
            self.named(named, contract);
        }
        // solc asks that each way to the end sets such a value, and one past a guard that is off may not.
        let mut returned = function.return_parameters.parameters.iter();
        let has_to_be_set = returned.any(|value| {
            matches!(value.storage_location, Located::Calldata | Located::Storage)
        });
        if let Some(body) = function.body.as_ref().filter(|_| !has_to_be_set) {
            self.all(&body.statements, Below::None);
        }
    }

    /// A modifier that a function of `contract` names is a guard where it checks and does nothing else. The twin of one
    /// from a library goes into `contract`, where what a call names is known too.
    fn named(&mut self, named: &Invocation, contract: Option<&Contract>) {
        let id = named.modifier_name.referenced_declaration;
        let (Some(modifier), Some(contract)) = (self.modifiers.get(&id), contract) else {
            return;
        };
        let whole = modifier.src;
        let Some((path, text)) = self.sources.0.get(&whole.source) else {
            return;
        };
        let foreign = !self.side.texts.contains_key(path.as_str());
        let statements = modifier.body.iter().flat_map(|body| &body.statements);
        let mut checks = statements
            .take_while(|statement| !matches!(statement, Statement::Other))
            .peekable();
        let is_guard = checks.peek().is_some()
            && checks
                .all(|check| check.only_checks() && (!foreign || check.only_calls()))
            && Twin::of(text, whole).is_some();
        if !is_guard {
            return;
        }
        let (stands, brace) = match foreign {
            true => (contract.src, 1),
            false => (whole, 0),
        };
        let off = Off::Modifier {
            named: named.modifier_name.src,
            whole,
            twin: Place {
                start: stands.start + stands.length - brace,
                ..stands
            },
        };
        self.add(named.modifier_name.src.start, &modifier.name, off);
    }

    fn all(&mut self, statements: &'t [Statement], below: Below) {
        for statement in statements {
            self.statement(statement, below);
        }
    }

    fn statement(&mut self, statement: &'t Statement, below: Below) {
        match statement {
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                let below = match below {
                    Below::None => Below::None,
                    Below::Branch | Below::BeforeElse => Below::Branch,
                };
                self.all(&block.statements, below);
            }
            Statement::If {
                true_body,
                false_body,
                ..
            } => {
                let first = match false_body {
                    Some(_) => Below::BeforeElse,
                    None if below == Below::BeforeElse => below,
                    None => Below::Branch,
                };
                self.statement(true_body, first);
                if let Some(other) = false_body {
                    let other_is = match below {
                        Below::BeforeElse => below,
                        _ => Below::Branch,
                    };
                    self.statement(other, other_is);
                }
            }
            Statement::For { body, .. }
            | Statement::While { body, .. }
            | Statement::DoWhile { body, .. } => self.statement(body, below),
            Statement::Try { clauses, .. } => {
                for clause in clauses {
                    self.all(&clause.block.statements, Below::None);
                }
            }
            Statement::Revert {
                error_call: Expression::FunctionCall(call),
            } if below == Below::Branch => {
                let before = self.text.get(..call.src.start).unwrap_or_default();
                if let Some(before) = before.trim_end().strip_suffix("revert") {
                    self.call(before.len(), call);
                }
            }
            Statement::Expression {
                expression: Expression::FunctionCall(call),
            } => {
                let kind = call.expression.kind();
                let guards = match below {
                    Below::BeforeElse => false,
                    Below::Branch if kind.calls("revert") => true,
                    // What its condition changes has to happen while it is off too.
                    _ => {
                        kind.calls("require")
                            && call.arguments.first().is_some_and(Expression::only_reads)
                    }
                };
                if guards {
                    self.call(call.src.start, call);
                }
            }
            _ => {}
        }
    }

    /// The guard that begins at `start` and ends with `call`.
    fn call(&mut self, start: usize, call: &Call) {
        let words = self
            .text
            .get(start..call.src.start + call.src.length)
            .unwrap_or_default();
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        self.add(start, &words, Off::Statement(Place { start, ..call.src }));
    }

    fn add(&mut self, start: usize, words: &str, off: Off) {
        let before = self.text.get(..start).unwrap_or_default();
        self.guards.push(Guard {
            file: self.file.to_owned(),
            find: Find {
                line: before.matches('\n').count() + 1,
                key: format!("{}: {words}", self.within),
                says: format!("without `{words}` in `{}` every test passes", self.within),
            },
            off,
        });
    }
}

impl Statement {
    /// Whether it is a call of a function by its bare name, with nothing but names given to it.
    fn only_calls(&self) -> bool {
        let is_name = |part: &Expression| matches!(part, Expression::Identifier { .. });
        matches!(
            self,
            Statement::Expression { expression: Expression::FunctionCall(call) }
                if is_name(&call.expression) && call.arguments.iter().all(is_name)
        )
    }

    /// Whether it refuses the call or does nothing.
    fn only_checks(&self) -> bool {
        match self {
            Statement::If {
                condition,
                true_body,
                false_body: None,
                ..
            } => condition.only_reads() && true_body.reverts(),
            Statement::Expression { expression } => expression.only_reads(),
            _ => false,
        }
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
            } => {
                !matches!(operator.as_str(), "++" | "--" | "delete")
                    && sub_expression.only_reads()
            }
            Expression::Conditional {
                condition,
                true_expression,
                false_expression,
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
