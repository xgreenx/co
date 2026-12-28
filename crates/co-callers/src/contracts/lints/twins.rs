//! Functions that do the same, whatever their variables are called.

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
    HashMap,
};

/// The fewest parts of a body that is compared: a shorter one says one thing, which many functions do.
const LEAST: usize = 25;

/// What a function does, a part after the other: its own variables by their numbers, all else by its name.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Does(Vec<String>);

impl Does {
    /// What `function` does; none without a body that is long enough.
    fn of(function: &Node) -> Option<Does> {
        let body = function.at(Role::Body)?;
        let own = function
            .within()
            .filter(|node| node.is("VariableDeclaration"));
        let own: Vec<&Node> = own.collect();
        let numbers = own.iter().enumerate();
        let numbers: HashMap<Id, usize> =
            numbers.map(|(nth, node)| (node.id, nth)).collect();
        let takes = own.iter().map(|node| node.type_text.clone());
        let parts = body.within().filter(|node| !node.kind.is_empty());
        let parts = parts.map(|node| {
            let own = node.names.or(Some(node.id)).and_then(|id| numbers.get(&id));
            let name = own.map_or_else(|| node.name.clone(), |nth| format!("#{nth}"));
            let text = node.text.as_deref().unwrap_or_default();
            let (kind, member) = (&node.kind, &node.member);
            format!(
                "{kind} {} {} {name} {member} {text}",
                node.sort, node.operator
            )
        });
        let parts: Vec<String> = parts.collect();
        (parts.len() >= LEAST).then(|| Does(takes.chain(parts).collect()))
    }
}

impl Look<'_, '_> {
    /// The functions whose body stands in another one too, under other names.
    pub(crate) fn twins(&self) -> Result<Vec<Place>, NoPart> {
        let mut alike: BTreeMap<Does, Vec<(Id, &Node)>> = BTreeMap::new();
        for (id, node) in self.functions() {
            self.has_time()?;
            if let Some(does) = Does::of(node) {
                alike.entry(does).or_default().push((id, node));
            }
        }
        let mut places = Vec::new();
        for all in alike.into_values().filter(|all| all.len() > 1) {
            for (nth, (id, node)) in all.iter().enumerate() {
                self.has_time()?;
                let Some((other, twin)) = all.get(usize::from(nth == 0)) else {
                    continue;
                };
                let (Some(name), Some(other), Some((file, line))) = (
                    self.laid.name(*id),
                    self.laid.name(*other),
                    self.line(twin.src),
                ) else {
                    continue;
                };
                let asks = Asks {
                    lint: "copied-block",
                    says: format!("`{name}` does what `{other}` does at {file}:{line}"),
                    of: vec![name],
                    size: None,
                };
                places.extend(self.place(node.src, asks));
            }
        }
        Ok(places)
    }
}
