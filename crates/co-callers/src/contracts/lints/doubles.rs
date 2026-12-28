//! Constants of one value.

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
use std::collections::BTreeMap;

/// The shortest value that is looked at: what is shorter stands anywhere.
const SHORTEST: usize = 4;
/// The most letters of a value that are told.
const TOLD: usize = 40;

/// A constant whose value stands in the text.
struct Constant<'t> {
    id: Id,
    node: &'t Node,
    /// Whether it is a plain number: two of the same may well mean two things.
    is_number: bool,
}

impl Constant<'_> {
    /// Its name as another file might spell it.
    fn plain(&self) -> String {
        self.node.name.replace('_', "").to_lowercase()
    }
}

impl Node {
    /// Whether it is written out, without the name of anything but the language's own functions.
    fn is_written_out(&self) -> bool {
        self.within().all(|node| match node.kind.as_str() {
            "Identifier" => node.name == "keccak256",
            "MemberAccess" | "IndexAccess" | "NewExpression" => false,
            _ => true,
        })
    }

    /// Whether it is a number that a person counts by, and no address or hash.
    fn is_count(&self) -> bool {
        self.within().all(|node| {
            let text = node.text.as_deref().unwrap_or_default();
            let is_text = node.is("Literal") && node.sort != "number";
            !is_text && !node.is("FunctionCall") && !text.starts_with("0x")
        })
    }
}

impl Look<'_, '_> {
    /// The constants whose value another one has too: a number counts where the name is the same.
    pub(crate) fn doubles(&self) -> Result<Vec<Place>, NoPart> {
        let code = self.laid.code;
        let mut alike: BTreeMap<String, Vec<Constant<'_>>> = BTreeMap::new();
        for (id, one) in &code.declared {
            let value = one.node.at(Role::Value);
            let fixed = one.node.is("VariableDeclaration") && one.node.is_fixed;
            let Some(value) = value
                .filter(|value| fixed && self.is_written(*id) && value.is_written_out())
            else {
                continue;
            };
            let text = self.text(value).replace(' ', "");
            let bare = text.trim_start_matches("0x").trim_matches(['"', '\'']);
            if bare.len() >= SHORTEST {
                alike.entry(text).or_default().push(Constant {
                    id: *id,
                    node: one.node,
                    is_number: value.is_count(),
                });
            }
        }
        let mut places = Vec::new();
        for (value, all) in alike {
            for one in &all {
                self.has_time()?;
                let other = all.iter().filter(|other| other.id != one.id);
                let other = other
                    .filter(|other| !one.is_number || other.plain() == one.plain())
                    .min_by_key(|other| (other.plain() != one.plain(), other.id));
                let Some(other) = other else { continue };
                let (Some(name), Some(twin), Some((file, line))) = (
                    self.laid.name(one.id),
                    self.laid.name(other.id),
                    self.line(other.node.src),
                ) else {
                    continue;
                };
                let short: String = value.chars().take(TOLD).collect();
                let asks = Asks {
                    lint: "value-written-twice",
                    says: format!(
                        "`{name}` is `{short}`, and so is `{twin}` at {file}:{line}"
                    ),
                    of: vec![name],
                    size: None,
                };
                places.extend(self.place(one.node.src, asks));
            }
        }
        Ok(places)
    }
}
