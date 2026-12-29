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
        Span,
    },
    lints::Place,
};
use co_facts::Stands;
use std::collections::{
    BTreeMap,
    HashMap,
};

/// The fewest parts of a body that is compared: a shorter one says one thing, which many functions do.
const LEAST: usize = 25;

/// What a function does, a part after the other: its own variables by their numbers, all else by its name.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Does(Vec<String>);

impl Node {
    /// Whether its sign stands behind what it changes: `count++` gives the value from before.
    fn is_behind(&self) -> bool {
        let of = self.below.first().map(|(_, of)| of.src.start);
        self.is("UnaryOperation") && of == Some(self.src.start)
    }
}

impl Look<'_, '_> {
    /// Which of its places `node` leaves empty, where it takes or gives several values: how many commas stand before each
    /// one that it fills.
    fn gaps(&self, node: &Node) -> Vec<usize> {
        if !matches!(
            &*node.kind,
            "TupleExpression" | "VariableDeclarationStatement"
        ) {
            return Vec::new();
        }
        let mut from = node.src.start;
        let gaps = node.below.iter().map(|(_, one)| {
            let gap = Node {
                src: Span {
                    start: from,
                    length: one.src.start.saturating_sub(from),
                    source: node.src.source,
                },
                ..Node::default()
            };
            from = one.src.start + one.src.length;
            self.text(&gap).matches(',').count()
        });
        gaps.collect()
    }

    /// What `function` does; none without a body that is long enough.
    fn does(&self, function: &Node) -> Option<Does> {
        let body = function.at(Role::Body)?;
        let own = function
            .within()
            .filter(|node| node.is("VariableDeclaration"));
        let own: Vec<&Node> = own.collect();
        // By their names, since a tree that was only parsed does not say what a name stands for.
        let mut numbers: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (nth, node) in own.iter().enumerate() {
            let named = numbers.entry(&node.name).or_default();
            named.push((node.src.start, nth));
        }
        let number = |node: &Node| {
            let is_name = node.is("Identifier") || node.is("VariableDeclaration");
            let named = numbers.get(node.name.as_str()).filter(|_| is_name)?;
            let before = named.iter().filter(|(start, _)| *start <= node.src.start);
            before.max().map(|(_, nth)| *nth)
        };
        let takes = own
            .iter()
            .map(|node| format!("{} {}", self.written_type(node), node.lies));
        let parts = body.within().filter(|node| !node.kind.is_empty());
        let parts = parts.map(|node| {
            let name =
                number(node).map_or_else(|| node.name.clone(), |nth| format!("#{nth}"));
            // Bytes that are no text stand in the code alone.
            let text = match &node.text {
                None if node.is("Literal") => self.text(node),
                text => text.clone().unwrap_or_default(),
            };
            let (kind, member) = (&node.kind, &node.member);
            // Whether a call makes a type of its value is said by its name too, and only a compiled tree says it here.
            let sort = match node.is("FunctionCall") {
                true => "",
                false => &node.sort,
            };
            format!(
                "{kind} {sort} {} {} {:?} {name} {member} {text}",
                node.operator,
                node.is_behind(),
                self.gaps(node)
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
            if let Some(does) = self.does(node) {
                alike.entry(does).or_default().push((id, node));
            }
        }
        let mut places = Vec::new();
        for all in alike.into_values().filter(|all| all.len() > 1) {
            for (nth, (id, node)) in all.iter().enumerate() {
                self.has_time()?;
                let others = all.iter().enumerate().filter(|(at, _)| *at != nth);
                let others: Vec<String> = others
                    .filter_map(|(_, (other, twin))| {
                        let (file, line) = self.line(twin.src)?;
                        Some(format!(
                            "`{}` does at {file}:{line}",
                            self.laid.name(*other)?
                        ))
                    })
                    .collect();
                let Some(name) = self.laid.name(*id).filter(|_| !others.is_empty())
                else {
                    continue;
                };
                let asks = Asks {
                    lint: "copied-block",
                    says: format!("`{name}` does what {}", Stands::listed(&others)),
                    of: vec![name],
                    size: None,
                };
                places.extend(self.place(node.src, asks));
            }
        }
        Ok(places)
    }
}
