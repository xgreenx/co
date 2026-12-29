//! Branches on one value that several functions repeat.

use super::{
    Asks,
    Look,
};
use crate::{
    NoPart,
    contracts::{
        code::{
            Code,
            Declared,
        },
        tree::{
            Id,
            Node,
            Role,
        },
    },
    lints::Place,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
    HashSet,
};

/// How many branches on one value are too many.
const CHAIN: usize = 3;

/// A value that the code names or writes out.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Case {
    /// A constant or a member of an enum, by its declaration.
    Named(Id),
    /// A literal, as it stands.
    Written(String),
}

/// What the project declares, by its name. A tree that was only parsed does not say what a name stands for, so each is looked
/// up as it is written.
struct Names<'l, 't> {
    code: &'l Code<'t>,
    named: HashMap<&'t str, Vec<Id>>,
}

/// A function in which names are looked up.
struct Around<'n, 'l, 't> {
    names: &'n Names<'l, 't>,
    function: &'n Declared<'t>,
    /// What it calls its own variables, which hide the others of that name.
    own: HashSet<&'t str>,
}

impl<'l, 't> Names<'l, 't> {
    fn of(code: &'l Code<'t>) -> Names<'l, 't> {
        let mut named: HashMap<&str, Vec<Id>> = HashMap::new();
        for (id, one) in &code.declared {
            named.entry(&one.node.name).or_default().push(*id);
        }
        Names { code, named }
    }
}

impl<'t> Around<'_, '_, 't> {
    /// What `node` names: the nearest of that name, first in the contract, then in the file; none where several others are as
    /// near.
    fn declared(&self, node: &Node) -> Option<(Id, &Declared<'t>)> {
        let name = node.last_name();
        let of = node.at(Role::Expression).map(Node::last_name);
        if of.is_none() && self.own.contains(name) {
            return None;
        }
        let code = self.names.code;
        let named = self.names.named.get(name)?.iter();
        let named = named.filter_map(|id| Some((*id, code.declared.get(id)?)));
        let mut near: Vec<(u8, Id, &Declared<'t>)> = named
            .filter(|(id, _)| {
                let around = || code.around(*id).map(|one| one.node.name.as_str());
                of.is_none_or(|of| around() == Some(of))
            })
            .map(|(id, one)| {
                let far =
                    match (one.of == self.function.of, one.file == self.function.file) {
                        (true, true) => 0,
                        (_, true) => 1,
                        _ => 2,
                    };
                (far, id, one)
            })
            .collect();
        near.sort_by_key(|(far, ..)| *far);
        match near.as_slice() {
            [(far, id, one), rest @ ..]
                if rest.first().is_none_or(|next| next.0 > *far) =>
            {
                Some((*id, one))
            }
            _ => None,
        }
    }
}

/// Branches in a row on one value, in one function.
struct Chain<'t> {
    function: Id,
    /// The first of them.
    first: &'t Node,
    /// How many.
    branches: usize,
    /// The value.
    on: String,
}

impl Node {
    /// The rows of branches in it: each asked where the one before fails, or side by side without an `else`.
    fn rows(&self) -> Vec<Vec<&Node>> {
        let mut rows = Vec::new();
        for node in self.within() {
            for (role, below) in &node.below {
                let goes_on = *role == Role::Else && node.is("IfStatement");
                if below.at(Role::Else).is_some() && !goes_on {
                    rows.push(below.steps());
                }
            }
            if !matches!(node.kind.as_str(), "Block" | "UncheckedBlock") {
                continue;
            }
            let alone =
                |one: &&Node| one.is("IfStatement") && one.at(Role::Else).is_none();
            let statements: Vec<&Node> = node.all(Role::Other).collect();
            let side_by_side = statements.chunk_by(|one, next| alone(one) && alone(next));
            rows.extend(
                side_by_side
                    .filter(|row| row.first().is_some_and(alone))
                    .map(<[&Node]>::to_vec),
            );
        }
        rows
    }
}

impl<'t> Look<'_, 't> {
    /// The case that `node` is; none for a value that is known only when the call runs.
    fn case(&self, node: &Node, around: &Around<'_, '_, '_>) -> Option<Case> {
        let named = || {
            let of = node.at(Role::Expression).and_then(|of| around.declared(of));
            if let Some((_, of)) = of.filter(|(_, of)| of.node.is("EnumDefinition")) {
                let mut members = of.node.all(Role::Other);
                let member = members.find(|member| member.name == node.member)?;
                return Some(Case::Named(member.id));
            }
            let (id, one) = around.declared(node)?;
            one.node.is_fixed.then_some(Case::Named(id))
        };
        match node.is("Literal") {
            true => Some(Case::Written(self.text(node))),
            false => named(),
        }
    }

    /// The value that `condition` compares with cases, and these; none where it asks anything else.
    fn compared(
        &self,
        condition: &Node,
        around: &Around<'_, '_, '_>,
    ) -> Option<(String, BTreeSet<Case>)> {
        let node = condition.bare();
        let (left, right) = (node.at(Role::Left)?.bare(), node.at(Role::Right)?.bare());
        match node.operator.as_str() {
            "||" => {
                let (on, mut cases) = self.compared(left, around)?;
                let (other, more) = self.compared(right, around)?;
                cases.extend(more);
                (on == other).then_some((on, cases))
            }
            "==" => match (self.case(left, around), self.case(right, around)) {
                (None, Some(case)) => Some((self.text(left), [case].into())),
                (Some(case), None) => Some((self.text(right), [case].into())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The chains in `function`, each with its cases.
    fn chains(
        &self,
        function: Id,
        node: &'t Node,
        names: &Names<'_, 't>,
    ) -> Vec<(BTreeSet<Case>, Chain<'t>)> {
        let mut chains = Vec::new();
        let Some(declared) = names.code.declared.get(&function) else {
            return chains;
        };
        let own = node.within().filter(|one| one.is("VariableDeclaration"));
        let around = Around {
            names,
            function: declared,
            own: own.map(|one| one.name.as_str()).collect(),
        };
        for row in node.rows().iter().filter(|row| row.len() >= CHAIN) {
            let asked = row.iter().map(|branch| {
                let (on, cases) = self.compared(branch.at(Role::Condition)?, &around)?;
                Some((*branch, on, cases))
            });
            let asked: Vec<_> = asked.collect();
            let on = |one: &Option<(_, String, _)>| one.as_ref().map(|one| one.1.clone());
            for run in asked.chunk_by(|one, next| on(one) == on(next)) {
                let run: Vec<_> = run.iter().flatten().collect();
                let Some((first, on, _)) = run.first().filter(|_| run.len() >= CHAIN)
                else {
                    continue;
                };
                let cases = run.iter().flat_map(|(_, _, cases)| cases).cloned();
                chains.push((
                    cases.collect(),
                    Chain {
                        function,
                        first,
                        branches: run.len(),
                        on: on.clone(),
                    },
                ));
            }
        }
        chains
    }

    /// Three or more branches on one value, whose cases another function asks too.
    pub(crate) fn branches(&self) -> Result<Vec<Place>, NoPart> {
        let mut alike: BTreeMap<BTreeSet<Case>, Vec<Chain<'t>>> = BTreeMap::new();
        let names = Names::of(self.laid.code);
        for (id, node) in self.functions() {
            self.has_time()?;
            for (cases, chain) in self.chains(id, node, &names) {
                let known = alike.entry(cases).or_default();
                if known.iter().all(|one| one.function != id) {
                    known.push(chain);
                }
            }
        }
        let mut places = Vec::new();
        for all in alike.into_values().filter(|all| all.len() > 1) {
            for (nth, chain) in all.iter().enumerate() {
                let Some(other) = all.get(usize::from(nth == 0)) else {
                    continue;
                };
                let (Some(name), Some(twin), Some((file, line))) = (
                    self.laid.name(chain.function),
                    self.laid.name(other.function),
                    self.line(other.first.src),
                ) else {
                    continue;
                };
                let asks = Asks {
                    lint: "repeated-branches",
                    says: format!(
                        "the {} branches on `{}` in `{name}` stand in `{twin}` too, at {file}:{line}",
                        chain.branches, chain.on
                    ),
                    of: vec![name],
                    size: Some(chain.branches),
                };
                places.extend(self.place(chain.first.src, asks));
            }
        }
        Ok(places)
    }
}
