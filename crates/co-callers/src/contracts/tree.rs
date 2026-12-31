//! The syntax tree that solc prints, with every node in one form: what names a declaration may stand anywhere in it.

use serde::{
    Deserialize,
    Deserializer,
    de::{
        self,
        IgnoredAny,
        MapAccess,
        SeqAccess,
        Visitor,
    },
};
use std::{
    fmt,
    iter,
    str::FromStr,
};

/// The number by which one compile knows a declaration. Those of the language itself are negative.
pub(crate) type Id = i64;

/// A node, with what the calls are read from.
#[derive(Debug, Default)]
pub(crate) struct Node {
    /// Its kind, such as `FunctionDefinition`; empty for a part without one.
    pub(crate) kind: String,
    pub(crate) id: Id,
    pub(crate) src: Span,
    pub(crate) name: String,
    /// The member that it takes of what stands before the dot.
    pub(crate) member: String,
    /// Which kind of a function, a contract or a call it is.
    pub(crate) sort: String,
    /// The sign of an operation, such as `==`.
    pub(crate) operator: String,
    /// The text of a literal.
    pub(crate) text: Option<String>,
    pub(crate) visibility: String,
    /// Where a variable of many parts lies, such as `memory`.
    pub(crate) lies: String,
    /// The first four bytes of a call from outside, in hex.
    pub(crate) selector: Option<String>,
    /// The declaration that it names.
    pub(crate) names: Option<Id>,
    /// The functions of its bases that it takes the place of.
    pub(crate) replaces: Vec<Id>,
    /// Of a contract: it and all it inherits from, the most derived first.
    pub(crate) line: Vec<Id>,
    pub(crate) is_abstract: bool,
    pub(crate) is_virtual: bool,
    pub(crate) is_implemented: bool,
    pub(crate) is_state: bool,
    /// Whether it is a variable that has its value in the code, and takes no place in storage.
    pub(crate) is_fixed: bool,
    /// What an error or an event is known by in the code, in hex.
    pub(crate) mark: Option<String>,
    /// Its type, as solc names it for itself.
    pub(crate) kind_of_type: String,
    /// The same as a person writes it.
    pub(crate) type_text: String,
    /// The nodes below it, each by what it is to this one.
    pub(crate) below: Vec<(Role, Node)>,
}

/// What a node is to the one above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// What is called, or what stands before the dot.
    Expression,
    /// What a call gets.
    Argument,
    /// A parameter of a function.
    Parameters,
    /// The name of a called function in assembly.
    FunctionName,
    /// Its comment.
    Documentation,
    /// What a branch or a loop asks.
    Condition,
    /// What a loop does before its first round.
    First,
    /// What runs where the condition holds.
    Then,
    /// What runs where it does not.
    Else,
    /// What a function or a loop runs.
    Body,
    Left,
    Right,
    /// The first value of a variable.
    Value,
    /// The type that a variable is written with.
    Type,
    Other,
}

impl From<&str> for Role {
    fn from(key: &str) -> Role {
        match key {
            "expression" => Role::Expression,
            "arguments" => Role::Argument,
            "parameters" => Role::Parameters,
            "functionName" => Role::FunctionName,
            "documentation" => Role::Documentation,
            "condition" => Role::Condition,
            "initializationExpression" => Role::First,
            "trueBody" => Role::Then,
            "falseBody" => Role::Else,
            "body" => Role::Body,
            "leftExpression" | "leftHandSide" => Role::Left,
            "rightExpression" | "rightHandSide" => Role::Right,
            "value" => Role::Value,
            "typeName" => Role::Type,
            _ => Role::Other,
        }
    }
}

/// Where a node stands.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(try_from = "String")]
pub(crate) struct Span {
    /// The source, by its number in the compile.
    pub(crate) source: i64,
    /// The first byte.
    pub(crate) start: usize,
    /// How many bytes it takes.
    pub(crate) length: usize,
}

impl Span {
    /// Whether `other` stands within it.
    pub(crate) fn holds(self, other: Span) -> bool {
        self.source == other.source
            && self.start <= other.start
            && other.end() <= self.end()
    }

    /// The first byte behind it.
    pub(crate) fn end(self) -> usize {
        self.start + self.length
    }
}

impl Default for Span {
    fn default() -> Span {
        Span {
            source: -1,
            start: 0,
            length: 0,
        }
    }
}

/// A place that is no `start:length:source`.
#[derive(Debug, thiserror::Error)]
#[error("solc gives the place {0:?}")]
pub(crate) struct NoSpan(String);

impl FromStr for Span {
    type Err = NoSpan;

    fn from_str(text: &str) -> Result<Span, NoSpan> {
        let refused = || NoSpan(text.to_owned());
        let mut parts = text.split(':').map(|part| part.parse::<i64>().ok());
        let mut number = || parts.next().flatten().ok_or_else(refused);
        let (start, length, source) = (number()?, number()?, number()?);
        Ok(Span {
            source,
            start: usize::try_from(start).map_err(|_| refused())?,
            length: usize::try_from(length).map_err(|_| refused())?,
        })
    }
}

impl TryFrom<String> for Span {
    type Error = NoSpan;

    fn try_from(text: String) -> Result<Span, NoSpan> {
        text.parse()
    }
}

impl Node {
    pub(crate) fn is(&self, kind: &str) -> bool {
        self.kind == kind
    }

    /// The first node below it that is `role` to it.
    pub(crate) fn at(&self, role: Role) -> Option<&Node> {
        self.all(role).next()
    }

    /// Each node below it that is `role` to it.
    pub(crate) fn all(&self, role: Role) -> impl Iterator<Item = &Node> {
        let below = self.below.iter().filter(move |(of, _)| *of == role);
        below.map(|(_, node)| node)
    }

    /// It and all that stands below it, but for comments, in the order of the text.
    pub(crate) fn within(&self) -> impl Iterator<Item = &Node> {
        let mut left = vec![self];
        iter::from_fn(move || {
            let node = left.pop()?;
            let below = node.below.iter().rev();
            let below = below.filter(|(role, _)| *role != Role::Documentation);
            left.extend(below.map(|(_, node)| node));
            Some(node)
        })
    }

    /// Its last name, as it is written: that of `Fault` in `Lock.Fault`.
    pub(crate) fn last_name(&self) -> &str {
        match self.member.as_str() {
            "" => &self.name,
            member => member,
        }
    }

    /// Whether something in it reads the word of the block, by either name.
    pub(crate) fn reads_word(&self) -> bool {
        let is_word = |name: &str| matches!(name, "prevrandao" | "difficulty");
        self.within().any(|node| match node.kind.as_str() {
            "MemberAccess" => {
                let on = node.at(Role::Expression);
                is_word(&node.member)
                    && on.is_some_and(|on| on.kind_of_type == "t_magic_block")
            }
            "YulFunctionCall" => {
                let called = node.at(Role::FunctionName);
                called.is_some_and(|called| is_word(&called.name))
            }
            _ => false,
        })
    }

    /// Whether somebody outside may call it.
    pub(crate) fn is_open(&self) -> bool {
        matches!(self.visibility.as_str(), "external" | "public")
    }

    /// Whether it is a value of a contract, and no name of one.
    pub(crate) fn is_instance(&self) -> bool {
        self.kind_of_type.starts_with("t_contract$")
    }
}

/// What stands behind a key.
enum Value {
    Node(Box<Node>),
    Many(Vec<Value>),
    Text(String),
    Number(i64),
    Yes(bool),
    Nothing,
}

impl Value {
    fn text(self) -> Option<String> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    fn number(&self) -> Option<i64> {
        match self {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    fn numbers(&self) -> Vec<i64> {
        match self {
            Value::Many(all) => all.iter().filter_map(Value::number).collect(),
            _ => Vec::new(),
        }
    }

    /// Puts the nodes of it into `below`, as what `role` says.
    fn put(self, role: Role, below: &mut Vec<(Role, Node)>) {
        match self {
            Value::Node(node) => below.push((role, *node)),
            Value::Many(all) => all.into_iter().for_each(|one| one.put(role, below)),
            Value::Text(_) | Value::Number(_) | Value::Yes(_) | Value::Nothing => {}
        }
    }
}

struct AnyValue;

impl<'de> Visitor<'de> for AnyValue {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a part of solc's tree")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut node = Node::default();
        while let Some(key) = map.next_key::<String>()? {
            let key = key.as_str();
            if matches!(key, "nativeSrc" | "nameLocation" | "memberLocation") {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            let value = map.next_value::<Value>()?;
            match (key, value) {
                ("nodeType", value) => node.kind = value.text().unwrap_or_default(),
                ("id", Value::Number(id)) => node.id = id,
                ("src", Value::Text(src)) => {
                    node.src = src.parse().map_err(de::Error::custom)?
                }
                // An import gives what it takes a name of its own.
                ("name" | "local", Value::Text(name)) => node.name = name,
                ("memberName", Value::Text(member)) => node.member = member,
                ("kind" | "contractKind", Value::Text(sort)) => node.sort = sort,
                ("value", Value::Text(text)) => node.text = Some(text),
                ("operator", Value::Text(operator)) => node.operator = operator,
                ("constant", Value::Yes(yes)) => node.is_fixed |= yes,
                ("mutability", Value::Text(how)) => node.is_fixed |= how == "immutable",
                ("errorSelector" | "eventSelector", value) => node.mark = value.text(),
                ("visibility", Value::Text(visibility)) => node.visibility = visibility,
                ("storageLocation", Value::Text(lies)) => node.lies = lies,
                ("functionSelector", value) => node.selector = value.text(),
                // An operator that a library defines names its function.
                (
                    "referencedDeclaration" | "declaration" | "function",
                    Value::Number(id),
                ) => node.names = Some(id),
                ("baseFunctions", value) => node.replaces = value.numbers(),
                ("linearizedBaseContracts", value) => node.line = value.numbers(),
                ("abstract", Value::Yes(yes)) => node.is_abstract = yes,
                ("virtual", Value::Yes(yes)) => node.is_virtual = yes,
                ("implemented", Value::Yes(yes)) => node.is_implemented = yes,
                ("stateVariable", Value::Yes(yes)) => node.is_state = yes,
                ("typeIdentifier", Value::Text(text)) => node.kind_of_type = text,
                ("typeString", Value::Text(text)) => node.type_text = text,
                ("typeDescriptions", Value::Node(of)) => {
                    node.kind_of_type = of.kind_of_type;
                    node.type_text = of.type_text;
                }
                (key, value) => value.put(Role::from(key), &mut node.below),
            }
        }
        Ok(Value::Node(Box::new(node)))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut all = Vec::new();
        while let Some(value) = seq.next_element()? {
            all.push(value);
        }
        Ok(Value::Many(all))
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Value, E> {
        Ok(Value::Text(text.to_owned()))
    }

    fn visit_i64<E: de::Error>(self, number: i64) -> Result<Value, E> {
        Ok(Value::Number(number))
    }

    fn visit_u64<E: de::Error>(self, number: u64) -> Result<Value, E> {
        Ok(i64::try_from(number).map_or(Value::Nothing, Value::Number))
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Value, E> {
        Ok(Value::Nothing)
    }

    fn visit_bool<E: de::Error>(self, yes: bool) -> Result<Value, E> {
        Ok(Value::Yes(yes))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Nothing)
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Value, D::Error> {
        from.deserialize_any(AnyValue)
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Node, D::Error> {
        match Value::deserialize(from)? {
            Value::Node(node) => Ok(*node),
            _ => Err(de::Error::custom("no node")),
        }
    }
}
