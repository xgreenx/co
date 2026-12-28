//! Values that are yes or no and together stand for one state.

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
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
};

/// How the code shows that flags stand together.
const ASKED: &str = "asked one after the other";
const SET: &str = "set against each other";

/// Flags of one holder, a contract or a struct, that a function puts together.
struct Together<'t> {
    at: &'t Node,
    holder: String,
    names: BTreeSet<String>,
    how: &'static str,
}

impl Node {
    /// Itself without the parentheses around it.
    pub(crate) fn bare(&self) -> &Node {
        let mut below = self.below.iter().map(|(_, node)| node);
        match (self.is("TupleExpression"), below.next(), below.next()) {
            (true, Some(only), None) => only.bare(),
            _ => self,
        }
    }

    /// Whether the call ends where its condition holds, with an answer.
    fn answers(&self) -> bool {
        let last = self.at(Role::Then).map(|then| match then.is("Block") {
            true => then.all(Role::Other).last().unwrap_or(then),
            false => then,
        });
        last.is_some_and(|last| last.is("Return"))
    }

    /// The branch that is asked where its own condition fails.
    fn asked_next(&self) -> Option<&Node> {
        self.at(Role::Else).filter(|next| next.is("IfStatement"))
    }

    /// Itself, a branch, and each that is asked where the one before fails.
    pub(crate) fn steps(&self) -> Vec<&Node> {
        let first = Some(self).filter(|one| one.is("IfStatement"));
        iter::successors(first, |one| one.asked_next()).collect()
    }

    /// The branches in it of which one alone runs: each asked where the one before fails.
    fn chains(&self) -> Vec<Vec<&Node>> {
        let mut chains = Vec::new();
        for node in self.within() {
            for (role, below) in &node.below {
                let goes_on = *role == Role::Else && node.is("IfStatement");
                if below.is("IfStatement") && !goes_on {
                    chains.push(below.steps());
                }
            }
            if matches!(node.kind.as_str(), "Block" | "UncheckedBlock") {
                let steps: Vec<&Node> = node.all(Role::Other).collect();
                let answers = |one: &&Node| one.at(Role::Else).is_none() && one.answers();
                let runs = steps.split(|one| !answers(one));
                chains.extend(runs.map(<[_]>::to_vec));
            }
        }
        chains.retain(|steps| steps.len() > 1);
        chains
    }
}

impl Look<'_, '_> {
    /// What holds the flag that `node` names; none where it is no flag that storage or a struct keeps.
    fn holder(&self, node: &Node) -> Option<String> {
        if node.kind_of_type != "t_bool" {
            return None;
        }
        match node.kind.as_str() {
            "Identifier" => {
                let one = self.laid.code.declared.get(&node.names?)?;
                (one.node.is_state && !one.node.is_fixed).then(String::new)
            }
            // The member of a struct; what a contract gives is asked by a call.
            "MemberAccess" => {
                let of = node.at(Role::Expression)?;
                let is_struct = of.kind_of_type.starts_with("t_struct$");
                is_struct.then(|| self.text(of))
            }
            _ => None,
        }
    }

    /// The flags that `condition` asks for, all of one holder; none where it asks anything else.
    fn asked_flags(&self, condition: &Node) -> Option<(String, BTreeSet<String>)> {
        let node = condition.bare();
        match node.operator.as_str() {
            "!" => self.asked_flags(node.below.iter().map(|(_, node)| node).next()?),
            "&&" | "||" => {
                let (holder, mut names) = self.asked_flags(node.at(Role::Left)?)?;
                let (other, more) = self.asked_flags(node.at(Role::Right)?)?;
                names.extend(more);
                (other == holder).then_some((holder, names))
            }
            _ => Some((self.holder(node)?, [self.text(node)].into())),
        }
    }

    /// What `statement` sets to yes or no: the holder, the flag and the value.
    fn set_flag(&self, statement: &Node) -> Option<(String, String, bool)> {
        let does = statement.at(Role::Expression)?;
        let to = does
            .at(Role::Right)
            .filter(|_| does.is("Assignment"))?
            .bare();
        let to = Some(to).filter(|to| to.is("Literal") && to.sort == "bool")?;
        let flag = does.at(Role::Left)?;
        let holder = self.holder(flag)?;
        Some((holder, self.text(flag), to.text.as_deref() == Some("true")))
    }

    fn together<'t>(&self, function: &'t Node) -> Vec<Together<'t>> {
        let mut all = Vec::new();
        let mut asked = |steps: Vec<(&'t Node, &'t Node)>| {
            let mut by_holder: BTreeMap<String, (&Node, usize, BTreeSet<String>)> =
                BTreeMap::new();
            for (at, condition) in steps {
                let Some((holder, names)) = self.asked_flags(condition) else {
                    continue;
                };
                let one = by_holder
                    .entry(holder)
                    .or_insert_with(|| (at, 0, BTreeSet::new()));
                one.1 += 1;
                one.2.extend(names);
            }
            for (holder, (at, times, names)) in by_holder {
                if times > 1 {
                    let how = ASKED;
                    all.push(Together {
                        at,
                        holder,
                        names,
                        how,
                    });
                }
            }
        };
        for steps in function.chains() {
            let steps = steps.into_iter();
            asked(
                steps
                    .filter_map(|at| Some((at, at.at(Role::Condition)?)))
                    .collect(),
            );
        }
        for block in function.within().filter(|node| node.is("Block")) {
            let mut sets: BTreeMap<String, (BTreeSet<String>, BTreeSet<bool>)> =
                BTreeMap::new();
            for (holder, flag, to) in
                block.all(Role::Other).filter_map(|one| self.set_flag(one))
            {
                let set = sets.entry(holder).or_default();
                set.0.insert(flag);
                set.1.insert(to);
            }
            for (holder, (names, to)) in sets {
                if to.len() > 1 {
                    let (at, how) = (block, SET);
                    all.push(Together {
                        at,
                        holder,
                        names,
                        how,
                    });
                }
            }
        }
        all.retain(|one| one.names.len() > 1);
        all
    }

    /// Two flags or more of a contract that together stand for one state.
    pub(crate) fn flags(&self) -> Result<Vec<Place>, NoPart> {
        // A group for each contract and holder: its first place, its names and what shows them together.
        type Group<'t> = (&'t Node, BTreeSet<String>, BTreeSet<&'static str>);
        let mut groups: BTreeMap<_, Vec<Group<'_>>> = BTreeMap::new();
        for (id, function) in self.functions() {
            self.has_time()?;
            let of = self.laid.code.declared.get(&id).and_then(|one| one.of);
            for one in self.together(function) {
                self.has_time()?;
                let groups = groups.entry((of, one.holder)).or_default();
                let met = groups
                    .iter_mut()
                    .find(|(_, names, _)| !names.is_disjoint(&one.names));
                match met {
                    Some((_, names, hows)) => {
                        names.extend(one.names);
                        hows.insert(one.how);
                    }
                    None => groups.push((one.at, one.names, [one.how].into())),
                }
            }
        }
        let groups = groups.into_values().flatten();
        let places = groups.filter_map(|(at, names, hows)| {
            let told: Vec<String> =
                names.iter().map(|name| format!("`{name}`")).collect();
            let hows: Vec<&str> = hows.into_iter().collect();
            let asks = Asks {
                lint: "flags-for-one-state",
                of: names.into_iter().collect(),
                size: None,
                says: format!("{} are {}", told.join(", "), hows.join(" and ")),
            };
            self.place(at.src, asks)
        });
        Ok(places.collect())
    }
}
