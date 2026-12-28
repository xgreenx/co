//! Branches on one value that several functions repeat.

use super::{
    Asks,
    Look,
};
use crate::{
    NoPart,
    contracts::tree::{
        Id,
        Node,
        Role,
    },
    lints::Place,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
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

    /// Itself, a branch, and each that is asked where the one before fails.
    fn steps(&self) -> Vec<&Node> {
        let mut steps = Vec::new();
        let mut next = Some(self);
        while let Some(step) = next.filter(|node| node.is("IfStatement")) {
            steps.push(step);
            next = step.at(Role::Else);
        }
        steps
    }
}

impl<'t> Look<'_, 't> {
    /// The case that `node` is; none for a value that is known only when the call runs.
    fn case(&self, node: &Node) -> Option<Case> {
        let declared = |node: &Node| self.laid.code.declared.get(&node.names?);
        let named = || {
            let is_member = || {
                let of = node.at(Role::Expression).and_then(declared);
                of.is_some_and(|of| of.node.is("EnumDefinition"))
            };
            let is_fixed = declared(node).is_some_and(|one| one.node.is_fixed);
            (is_fixed || is_member()).then_some(Case::Named(node.names?))
        };
        match node.is("Literal") {
            true => Some(Case::Written(self.text(node))),
            false => named(),
        }
    }

    /// The value that `condition` compares with cases, and these; none where it asks anything else.
    fn compared(&self, condition: &Node) -> Option<(String, BTreeSet<Case>)> {
        let node = condition.bare();
        let (left, right) = (node.at(Role::Left)?.bare(), node.at(Role::Right)?.bare());
        match node.operator.as_str() {
            "||" => {
                let (on, mut cases) = self.compared(left)?;
                let (other, more) = self.compared(right)?;
                cases.extend(more);
                (on == other).then_some((on, cases))
            }
            "==" => match (self.case(left), self.case(right)) {
                (None, Some(case)) => Some((self.text(left), [case].into())),
                (Some(case), None) => Some((self.text(right), [case].into())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The chains in `function`, each with its cases.
    fn chains(&self, function: Id, node: &'t Node) -> Vec<(BTreeSet<Case>, Chain<'t>)> {
        let mut chains = Vec::new();
        for row in node.rows().iter().filter(|row| row.len() >= CHAIN) {
            let asked = row.iter().map(|branch| {
                let (on, cases) = self.compared(branch.at(Role::Condition)?)?;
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
        for (id, node) in self.functions() {
            self.has_time()?;
            for (cases, chain) in self.chains(id, node) {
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
