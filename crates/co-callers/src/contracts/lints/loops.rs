//! Loops in loops, and loops that anybody can make longer.

use super::{
    Asks,
    Look,
    code::{
        Code,
        Deployed,
    },
    tree::{
        self,
        Function,
        FunctionKind,
        Mutability,
    },
    walk::{
        Field,
        Origin,
        Seen,
    },
};
use crate::{
    NoPart,
    contracts::{
        code::Limits,
        tree::{
            Node,
            Role,
        },
    },
    lints::Place,
};
use std::collections::BTreeSet;

/// A loop over a list in storage that anybody makes longer, so that the call it stands in runs out of gas one day.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Open<'t> {
    pub(crate) at: tree::Place,
    /// The list, as a person writes it.
    pub(crate) list: String,
    /// What makes it longer.
    pub(crate) grows: &'t str,
}

impl Function {
    /// Whether somebody calls it once the contract stands. An initializer runs once, as a constructor does.
    pub(crate) fn is_called(&self, code: &Code<'_>) -> bool {
        let mut names = self.modifiers.iter().filter_map(|one| {
            let of = code.function(one.modifier_name.referenced_declaration)?;
            Some(of.name.as_str())
        });
        self.kind != Some(FunctionKind::Constructor)
            && !names.any(|name| matches!(name, "initializer" | "reinitializer"))
    }

    /// Whether it may change what is stored.
    pub(crate) fn changes(&self) -> bool {
        !matches!(
            self.state_mutability,
            Some(Mutability::Pure | Mutability::View)
        )
    }
}

impl Code<'_> {
    /// The name of `field`: "`share.rate`".
    fn named(&self, field: &Field) -> String {
        let path = field.path.iter().filter_map(|id| self.field(*id));
        format!("`{}`", path.collect::<Vec<_>>().join("."))
    }
}

impl<'t> Open<'t> {
    /// Those among `calls`, what each entry of `contract` does.
    pub(crate) fn among(
        code: &Code<'t>,
        contract: &Deployed<'t>,
        calls: &[Seen],
        limits: &Limits<'_>,
    ) -> Result<BTreeSet<Open<'t>>, NoPart> {
        let entries = || contract.entries.iter().copied().zip(calls);
        let anybody = || {
            entries().filter(|(entry, call)| {
                let mut checks = call.checks.iter();
                entry.is_called(code)
                    && !checks.any(|check| check.contains(&Origin::Caller))
            })
        };
        let mut open = BTreeSet::new();
        // One that only reads is asked from outside the chain, where gas costs nothing.
        for (_, call) in entries().filter(|(entry, _)| entry.changes()) {
            for (at, list) in &call.rounds {
                limits.hold(0)?;
                // In a list of their own callers harm themselves alone.
                let grows = anybody().find(|(_, other)| {
                    other.grows.iter().any(|write| {
                        let own = write.field.keyed && write.by.contains(&Origin::Caller);
                        write.field.path == list.path && !own
                    })
                });
                open.extend(grows.map(|(entry, _)| Open {
                    at: *at,
                    list: code.named(list),
                    grows: entry.called(),
                }));
            }
        }
        Ok(open)
    }
}

impl Look<'_, '_> {
    /// The list that the loop `node` goes over from its first item, or from the one behind another loop's: none for a loop
    /// without a counter of its own, which may go on where another one stopped.
    fn goes_over(&self, node: &Node) -> Option<String> {
        let counts = |one: &&Node| one.is("VariableDeclarationStatement");
        node.all(Role::First).find(counts)?;
        let length = node.at(Role::Condition)?.within();
        let length = length.into_iter().find(|node| node.member == "length")?;
        Some(self.text(length.at(Role::Expression)?))
    }

    /// The loops over a list that stand in a loop over the same one.
    pub(crate) fn nested(&self) -> Result<Vec<Place>, NoPart> {
        let mut places = Vec::new();
        for (_, function) in self.functions() {
            for outer in function.within() {
                let Some(list) = self.goes_over(outer) else {
                    continue;
                };
                self.has_time()?;
                let body = outer.at(Role::Body).into_iter().flat_map(Node::within);
                let same =
                    body.filter(|inner| self.goes_over(inner).as_ref() == Some(&list));
                places.extend(same.filter_map(|inner| {
                    let asks = Asks {
                        lint: "loop-in-loop",
                        of: vec![list.clone()],
                        size: None,
                        says: format!(
                            "`{list}` is gone through once for each of its own items"
                        ),
                    };
                    self.place(inner.src, asks)
                }));
            }
        }
        Ok(places)
    }
}
