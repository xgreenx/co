//! Branches that are asked one after the other.

use super::{
    Asks,
    Look,
};
use crate::{
    NoPart,
    contracts::tree::{
        Node,
        Role,
    },
    lints::Place,
};

/// How many branches on one value are too many.
const CHAIN: usize = 3;

impl Node {
    /// Itself without the parentheses around it.
    pub(crate) fn bare(&self) -> &Node {
        let mut below = self.below.iter().map(|(_, node)| node);
        match (self.is("TupleExpression"), below.next(), below.next()) {
            (true, Some(only), None) => only.bare(),
            _ => self,
        }
    }

    /// Whether it is a value that the code names or writes out: a literal, a constant, or a member of an enum.
    fn is_case(&self, look: &Look<'_, '_>) -> bool {
        let declared = |node: &Node| look.laid.code.declared.get(&node.names?);
        match self.kind.as_str() {
            "Literal" => true,
            "Identifier" => declared(self).is_some_and(|one| one.node.is_fixed),
            "MemberAccess" => {
                let of = self.at(Role::Expression);
                of.and_then(declared)
                    .is_some_and(|of| of.node.is("EnumDefinition"))
                    || declared(self).is_some_and(|one| one.node.is_fixed)
            }
            _ => false,
        }
    }

    /// The chains of branches in it: each asked where the one before fails, or side by side without an `else`.
    pub(crate) fn chains(&self) -> Vec<Vec<&Node>> {
        let is_if = |node: &&Node| node.is("IfStatement");
        let mut chains = Vec::new();
        for node in self.within() {
            for (role, below) in &node.below {
                let goes_on = *role == Role::Else && node.is("IfStatement");
                if below.is("IfStatement") && below.at(Role::Else).is_some() && !goes_on {
                    let mut steps = vec![below];
                    let mut last = below;
                    while let Some(next) = last.at(Role::Else).filter(is_if) {
                        steps.push(next);
                        last = next;
                    }
                    chains.push(steps);
                }
            }
            if !matches!(node.kind.as_str(), "Block" | "UncheckedBlock") {
                continue;
            }
            let mut steps = Vec::new();
            for one in node.all(Role::Other) {
                if one.is("IfStatement") && one.at(Role::Else).is_none() {
                    steps.push(one);
                } else {
                    chains.push(std::mem::take(&mut steps));
                }
            }
            chains.push(steps);
        }
        chains.retain(|steps| steps.len() > 1);
        chains
    }
}

impl Look<'_, '_> {
    /// The value that `condition` compares with ones that the code names; none where it asks anything else.
    fn compared(&self, condition: &Node) -> Option<String> {
        let node = condition.bare();
        let (left, right) = (node.at(Role::Left)?, node.at(Role::Right)?);
        match node.operator.as_str() {
            "||" => {
                let on = self.compared(left)?;
                (self.compared(right)? == on).then_some(on)
            }
            "==" => match (left.bare(), right.bare()) {
                (on, case) if case.is_case(self) && !on.is_case(self) => {
                    Some(self.text(on))
                }
                (case, on) if case.is_case(self) && !on.is_case(self) => {
                    Some(self.text(on))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Three or more branches in a row on one value.
    pub(crate) fn branches(&self) -> Result<Vec<Place>, NoPart> {
        let mut places = Vec::new();
        for (_, function) in self.functions() {
            self.has_time()?;
            for steps in function.chains() {
                let on = steps.iter().map(|step| {
                    let on = step.at(Role::Condition)?;
                    self.compared(on)
                });
                let on: Vec<Option<String>> = on.collect();
                let mut from = 0;
                for run in on.chunk_by(|one, next| one == next) {
                    let first = steps.get(from);
                    from += run.len();
                    let (Some(Some(on)), Some(first)) = (run.first(), first) else {
                        continue;
                    };
                    if run.len() < CHAIN {
                        continue;
                    }
                    let asks = Asks {
                        lint: "branches-on-one-value",
                        of: vec![on.clone()],
                        size: Some(run.len()),
                        says: format!("{} branches on `{on}`", run.len()),
                    };
                    places.extend(self.place(first.src, asks));
                }
            }
        }
        Ok(places)
    }
}
