//! The syntax tree that solc prints, as far as the lints read it.

use serde::Deserialize;

/// The number by which one compile knows a declaration. Those of the language itself are negative.
pub(crate) type Id = i64;

/// The name solc gives a kind of type or call, with its parts: `t_function_barecall_payable$_t_bytes…`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Kind {
    #[serde(default, rename = "typeIdentifier")]
    name: Option<String>,
}

impl Kind {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }

    /// Whether it is a function of the kind `kind`, such as `barecall`.
    pub(crate) fn calls(&self, kind: &str) -> bool {
        let rest = self.name().strip_prefix("t_function_");
        rest.and_then(|rest| rest.strip_prefix(kind))
            .is_some_and(|rest| {
                !rest.starts_with(|next: char| next.is_ascii_alphanumeric())
            })
    }

    /// Whether it is a function that changes nothing.
    pub(crate) fn only_reads(&self) -> bool {
        let name = self.name();
        let kind = name.split_once('$').map_or(name, |(kind, _)| kind);
        kind.starts_with("t_function_")
            && (kind.ends_with("_view") || kind.ends_with("_pure"))
    }

    /// Whether the call takes what it is a member of as its first argument.
    pub(crate) fn attached(&self) -> bool {
        self.name().contains("$attached_to$")
    }

    /// Whether a call of it takes `takes` and gives a bool, in solc's names.
    pub(crate) fn gives_bool_for(&self, takes: &str) -> bool {
        self.name().contains(&format!("${takes}$returns$_t_bool_$"))
    }

    /// Whether a value of it stands in storage.
    pub(crate) fn stored(&self) -> bool {
        self.name().ends_with("_storage_ptr") || self.name().ends_with("_storage")
    }

    /// Whether it names a contract or a library itself, not a value.
    pub(crate) fn names_contract(&self) -> bool {
        self.name().starts_with("t_type$_t_contract")
    }

    /// Whether values of it differ in length, so that two of them packed side by side can be cut elsewhere.
    pub(crate) fn any_length(&self) -> bool {
        let name = self.name();
        name.starts_with("t_string_")
            || name.starts_with("t_bytes_")
            || (name.starts_with("t_array$") && name.contains("$dyn_"))
    }

    /// Whether it is one of the language's own objects: `message`, `transaction` or `block`.
    pub(crate) fn magic(&self, which: &str) -> bool {
        self.name().strip_prefix("t_magic_") == Some(which)
    }
}

/// Where a node stands: its first byte, its length and the source it is in.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(try_from = "String")]
pub(crate) struct Place {
    /// The source, by its number in the compile.
    pub(crate) source: i64,
    /// The first byte.
    pub(crate) start: usize,
    /// How many bytes it takes.
    pub(crate) length: usize,
}

impl Place {
    /// Whether `other` stands within it.
    pub(crate) fn holds(self, other: Place) -> bool {
        self.source == other.source
            && self.start <= other.start
            && other.end() <= self.end()
    }

    /// The first byte behind it.
    pub(crate) fn end(self) -> usize {
        self.start + self.length
    }
}

/// A place that is no `start:length:source`.
#[derive(Debug, thiserror::Error)]
#[error("solc gives the place {0:?}")]
pub(crate) struct NoPlace(String);

impl TryFrom<String> for Place {
    type Error = NoPlace;

    fn try_from(text: String) -> Result<Place, NoPlace> {
        let mut parts = text.split(':');
        let start = parts.next().and_then(|start| start.parse().ok());
        let length = parts.next().and_then(|length| length.parse().ok());
        let source = parts.next().and_then(|source| source.parse().ok());
        match (start, length, source) {
            (Some(start), Some(length), Some(source)) => Ok(Place {
                source,
                start,
                length,
            }),
            _ => Err(NoPlace(text)),
        }
    }
}

/// A file.
#[derive(Debug, Deserialize)]
pub(crate) struct Unit {
    pub(crate) src: Place,
    /// What it declares.
    pub(crate) nodes: Vec<Declared>,
}

/// What a file or a contract declares.
#[derive(Debug, Deserialize)]
#[serde(tag = "nodeType")]
pub(crate) enum Declared {
    ContractDefinition(Contract),
    FunctionDefinition(Function),
    ModifierDefinition(Function),
    VariableDeclaration(Variable),
    StructDefinition(Struct),
    #[serde(other)]
    Other,
}

impl Declared {
    /// The function it is; none for a modifier.
    pub(crate) fn function(&self) -> Option<&Function> {
        match self {
            Declared::FunctionDefinition(function) => Some(function),
            _ => None,
        }
    }
}

/// A contract, an interface or a library.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Contract {
    pub(crate) id: Id,
    pub(crate) name: String,
    pub(crate) src: Place,
    #[serde(rename = "abstract")]
    pub(crate) is_abstract: bool,
    pub(crate) contract_kind: ContractKind,
    /// It and all it inherits from, the most derived first.
    pub(crate) linearized_base_contracts: Vec<Id>,
    pub(crate) nodes: Vec<Declared>,
}

/// Which of the three.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ContractKind {
    Contract,
    Interface,
    Library,
}

/// A struct.
#[derive(Debug, Deserialize)]
pub(crate) struct Struct {
    pub(crate) members: Vec<Variable>,
}

/// A function or a modifier.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Function {
    pub(crate) id: Id,
    pub(crate) name: String,
    pub(crate) src: Place,
    /// None for a modifier.
    #[serde(default)]
    pub(crate) kind: Option<FunctionKind>,
    #[serde(default)]
    pub(crate) state_mutability: Option<Mutability>,
    pub(crate) visibility: Visibility,
    pub(crate) parameters: Parameters,
    #[serde(default)]
    pub(crate) return_parameters: Parameters,
    #[serde(default)]
    pub(crate) modifiers: Vec<Invocation>,
    #[serde(default)]
    pub(crate) body: Option<Block>,
    /// Those it takes the place of.
    #[serde(default)]
    pub(crate) base_functions: Vec<Id>,
    /// The same of a modifier.
    #[serde(default)]
    pub(crate) base_modifiers: Vec<Id>,
}

/// What a function is.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FunctionKind {
    Constructor,
    Fallback,
    FreeFunction,
    Function,
    Receive,
}

impl FunctionKind {
    /// Its word in the language.
    pub(crate) fn word(self) -> &'static str {
        match self {
            FunctionKind::Constructor => "constructor",
            FunctionKind::Fallback => "fallback",
            FunctionKind::FreeFunction | FunctionKind::Function => "function",
            FunctionKind::Receive => "receive",
        }
    }
}

/// What a function may do to the state.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mutability {
    Nonpayable,
    Payable,
    Pure,
    View,
}

/// Who may name a function.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Visibility {
    External,
    Internal,
    Private,
    Public,
}

/// A list of parameters.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Parameters {
    pub(crate) parameters: Vec<Variable>,
}

/// A variable of any kind.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Variable {
    pub(crate) id: Id,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) state_variable: bool,
    #[serde(default)]
    pub(crate) mutability: Option<Changes>,
    #[serde(default)]
    pub(crate) storage_location: Located,
}

/// Where what a variable names lies.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Located {
    Calldata,
    #[default]
    Default,
    Memory,
    Storage,
    Transient,
}

/// Whether a variable can change once it is set.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Changes {
    Constant,
    Immutable,
    Mutable,
    Transient,
}

/// A modifier, or a base's constructor, that a function names.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Invocation {
    pub(crate) src: Place,
    pub(crate) modifier_name: Path,
    #[serde(default)]
    pub(crate) arguments: Option<Vec<Expression>>,
}

/// The name of a declaration.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Path {
    pub(crate) src: Place,
    pub(crate) referenced_declaration: Id,
}

/// Statements in braces.
#[derive(Debug, Deserialize)]
pub(crate) struct Block {
    #[serde(default)]
    pub(crate) statements: Vec<Statement>,
}

/// A statement.
#[derive(Debug, Deserialize)]
#[serde(tag = "nodeType", rename_all_fields = "camelCase")]
pub(crate) enum Statement {
    Block(Block),
    UncheckedBlock(Block),
    #[serde(rename = "ExpressionStatement")]
    Expression {
        expression: Expression,
    },
    #[serde(rename = "VariableDeclarationStatement")]
    Declaration {
        /// None for a place that is left out.
        declarations: Vec<Option<Variable>>,
        initial_value: Option<Expression>,
    },
    #[serde(rename = "IfStatement")]
    If {
        src: Place,
        condition: Expression,
        true_body: Box<Statement>,
        false_body: Option<Box<Statement>>,
    },
    #[serde(rename = "ForStatement")]
    For {
        src: Place,
        initialization_expression: Option<Box<Statement>>,
        condition: Option<Expression>,
        loop_expression: Option<Box<Statement>>,
        body: Box<Statement>,
    },
    #[serde(rename = "WhileStatement")]
    While {
        src: Place,
        condition: Expression,
        body: Box<Statement>,
    },
    #[serde(rename = "DoWhileStatement")]
    DoWhile {
        src: Place,
        condition: Expression,
        body: Box<Statement>,
    },
    Return {
        expression: Option<Expression>,
    },
    #[serde(rename = "RevertStatement")]
    Revert {
        error_call: Expression,
    },
    #[serde(rename = "EmitStatement")]
    Emit {
        event_call: Expression,
    },
    #[serde(rename = "TryStatement")]
    Try {
        external_call: Expression,
        clauses: Vec<Clause>,
    },
    InlineAssembly {
        external_references: Vec<Outer>,
    },
    #[serde(other)]
    Other,
}

/// A variable that a block of assembly names.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outer {
    pub(crate) declaration: Id,
    /// Whether it asks where the variable stands in storage, not what it holds.
    pub(crate) is_slot: bool,
}

/// What a `try` does when the call came back, or when it failed.
#[derive(Debug, Deserialize)]
pub(crate) struct Clause {
    pub(crate) block: Block,
    #[serde(default)]
    pub(crate) parameters: Option<Parameters>,
}

/// An expression.
#[derive(Debug, Deserialize)]
#[serde(tag = "nodeType", rename_all_fields = "camelCase")]
pub(crate) enum Expression {
    Assignment {
        src: Place,
        operator: String,
        left_hand_side: Box<Expression>,
        right_hand_side: Box<Expression>,
    },
    BinaryOperation {
        operator: String,
        src: Place,
        left_expression: Box<Expression>,
        right_expression: Box<Expression>,
    },
    UnaryOperation {
        src: Place,
        operator: String,
        sub_expression: Box<Expression>,
    },
    Conditional {
        src: Place,
        condition: Box<Expression>,
        true_expression: Box<Expression>,
        false_expression: Box<Expression>,
    },
    FunctionCall(Call),
    FunctionCallOptions {
        expression: Box<Expression>,
        options: Vec<Expression>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    Identifier {
        src: Place,
        name: String,
        #[serde(default)]
        referenced_declaration: Option<Id>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    IndexAccess {
        src: Place,
        base_expression: Box<Expression>,
        index_expression: Option<Box<Expression>>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    IndexRangeAccess {
        base_expression: Box<Expression>,
        start_expression: Option<Box<Expression>>,
        end_expression: Option<Box<Expression>>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    MemberAccess {
        src: Place,
        expression: Box<Expression>,
        member_name: String,
        #[serde(default)]
        referenced_declaration: Option<Id>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    #[serde(rename = "TupleExpression")]
    Tuple {
        src: Place,
        /// None for a place that is left out.
        components: Vec<Option<Expression>>,
        #[serde(default)]
        type_descriptions: Kind,
    },
    #[serde(other)]
    Other,
}

/// A call, a conversion of a type, or a struct built from its members.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Call {
    pub(crate) src: Place,
    pub(crate) kind: CallKind,
    pub(crate) expression: Box<Expression>,
    pub(crate) arguments: Vec<Expression>,
    #[serde(default)]
    pub(crate) type_descriptions: Kind,
}

/// Which of the three.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CallKind {
    FunctionCall,
    StructConstructorCall,
    TypeConversion,
}

impl Expression {
    /// Its type; nothing for one the lints don't ask.
    pub(crate) fn kind(&self) -> &Kind {
        const NONE: &Kind = &Kind { name: None };
        match self {
            Expression::FunctionCall(call) => &call.type_descriptions,
            Expression::FunctionCallOptions {
                type_descriptions, ..
            }
            | Expression::Identifier {
                type_descriptions, ..
            }
            | Expression::IndexAccess {
                type_descriptions, ..
            }
            | Expression::IndexRangeAccess {
                type_descriptions, ..
            }
            | Expression::MemberAccess {
                type_descriptions, ..
            }
            | Expression::Tuple {
                type_descriptions, ..
            } => type_descriptions,
            _ => NONE,
        }
    }
}

impl Expression {
    /// Where one stands that can be a condition; none for a literal.
    pub(crate) fn place(&self) -> Option<Place> {
        match self {
            Expression::Assignment { src, .. }
            | Expression::BinaryOperation { src, .. }
            | Expression::UnaryOperation { src, .. }
            | Expression::Conditional { src, .. }
            | Expression::FunctionCall(Call { src, .. })
            | Expression::Identifier { src, .. }
            | Expression::IndexAccess { src, .. }
            | Expression::MemberAccess { src, .. }
            | Expression::Tuple { src, .. } => Some(*src),
            Expression::FunctionCallOptions { .. }
            | Expression::IndexRangeAccess { .. }
            | Expression::Other => None,
        }
    }
}

impl Statement {
    /// Whether nothing after it runs because it refuses the call.
    pub(crate) fn reverts(&self) -> bool {
        match self {
            Statement::Revert { .. } => true,
            Statement::Expression {
                expression: Expression::FunctionCall(call),
            } => call.expression.kind().calls("revert"),
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                block.statements.iter().any(Statement::reverts)
            }
            _ => false,
        }
    }
}
