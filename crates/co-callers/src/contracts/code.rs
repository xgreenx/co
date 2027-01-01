//! The declarations of a project's contracts, and which of them runs where one is deployed.

use crate::{
    NoPart,
    contracts::tree::{
        Id,
        Node,
        Role,
    },
    fence::Fence,
    index::What,
};
use std::{
    cell::Cell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
};

/// The most links between the contracts of a project that are held: far more than code that somebody wrote has.
const MOST_LINKS: usize = 2_000_000;
/// The most values that are noted on the way through all calls, each with what it comes from: far more too.
const MOST_NOTES: usize = 2_000_000;
/// The most bytes of the contracts of a commit that their guards repeat: each keeps the condition of every `if` around it.
const MOST_QUOTED: usize = 16 << 20;
/// The most bytes in the name of a contract, of what it declares or of its file: each function is told with all three.
const LONGEST: usize = 1_000;

/// What following the contracts may take: a small text can have each of its contracts lead to each function.
pub(crate) struct Limits<'f> {
    fence: Option<&'f Fence>,
    links: Cell<usize>,
    notes: Cell<usize>,
    /// How many bytes the guards of all projects of the commit repeat so far.
    quoted: &'f Cell<usize>,
}

impl<'f> Limits<'f> {
    /// Those within the time of the `fence`, beside what is `quoted` so far.
    pub(crate) fn of(fence: Option<&'f Fence>, quoted: &'f Cell<usize>) -> Limits<'f> {
        Limits {
            fence,
            links: Cell::default(),
            notes: Cell::default(),
            quoted,
        }
    }

    /// Counts `more` links that are held from now on; refused where they or the time are too much.
    pub(crate) fn hold(&self, more: usize) -> Result<(), NoPart> {
        if let Some(fence) = self.fence {
            fence.has_time()?;
        }
        let links = self.links.get().saturating_add(more);
        self.links.set(links);
        match links > MOST_LINKS {
            true => Err(NoPart::InCommit(format!(
                "the contracts lead to each other in more than {MOST_LINKS} ways"
            ))),
            false => Ok(()),
        }
    }

    /// Counts `more` that is noted on the way through a call; refused where that or the time is too much.
    pub(crate) fn note(&self, more: usize) -> Result<(), NoPart> {
        let notes = self.notes.get().saturating_add(more);
        self.notes.set(notes);
        match notes > MOST_NOTES {
            true => Err(NoPart::InCommit(format!(
                "the calls of the contracts pass on more than {MOST_NOTES} values"
            ))),
            false => self.hold(0),
        }
    }

    /// Counts `more` bytes that a guard repeats; refused where they or the time are too much.
    pub(crate) fn quote(&self, more: usize) -> Result<(), NoPart> {
        let quoted = self.quoted.get().saturating_add(more);
        self.quoted.set(quoted);
        match quoted > MOST_QUOTED {
            true => Err(NoPart::InCommit(format!(
                "the guards of the contracts repeat more than {MOST_QUOTED} bytes"
            ))),
            false => self.hold(0),
        }
    }

    /// Refuses `name` where it is longer than one that somebody wrote.
    fn name(&self, name: &str) -> Result<(), NoPart> {
        match name.len() > LONGEST {
            true => Err(NoPart::InCommit(format!(
                "a name in the contracts has more than {LONGEST} bytes"
            ))),
            false => Ok(()),
        }
    }
}

/// A function, a modifier, a variable or a type that a contract or a file declares.
pub(crate) struct Declared<'t> {
    pub(crate) node: &'t Node,
    /// The contract that declares it; none for one at the top of a file.
    pub(crate) of: Option<Id>,
    /// Its file, by the path that it is imported by.
    pub(crate) file: &'t str,
}

/// A contract, an interface or a library.
pub(crate) struct Contract<'t> {
    pub(crate) node: &'t Node,
    pub(crate) file: &'t str,
    /// What it declares itself.
    pub(crate) own: Vec<Id>,
}

impl Contract<'_> {
    pub(crate) fn is(&self, sort: &str) -> bool {
        self.node.sort == sort
    }
}

/// The declarations of one compile.
pub(crate) struct Code<'t> {
    pub(crate) contracts: HashMap<Id, Contract<'t>>,
    pub(crate) declared: BTreeMap<Id, Declared<'t>>,
    /// The files of the project; the others are libraries.
    own: &'t BTreeSet<String>,
    pub(crate) limits: Limits<'t>,
}

impl<'t> Code<'t> {
    /// Those of `trees`, by their paths, of which `own` are the project's; followed for as long as `fence` lets a build go on.
    /// `quoted` counts what the guards of the commit repeat.
    pub(crate) fn of(
        trees: impl Iterator<Item = (&'t str, &'t Node)>,
        own: &'t BTreeSet<String>,
        (fence, quoted): (Option<&'t Fence>, &'t Cell<usize>),
    ) -> Result<Code<'t>, NoPart> {
        let mut code = Code {
            contracts: HashMap::new(),
            declared: BTreeMap::new(),
            own,
            limits: Limits::of(fence, quoted),
        };
        for (file, tree) in trees {
            for node in tree.all(Role::Other) {
                if node.is_item() {
                    code.declare(node, None, file)?;
                } else if node.is("ContractDefinition") {
                    code.declare_contract(node, file)?;
                }
            }
        }
        Ok(code)
    }

    /// Takes in the contract `node` of `file` with all that it declares.
    fn declare_contract(&mut self, node: &'t Node, file: &'t str) -> Result<(), NoPart> {
        let items = node.all(Role::Other).filter(|node| node.is_item());
        let items: Vec<&Node> = items.collect();
        for item in &items {
            self.declare(item, Some(node.id), file)?;
        }
        self.limits.name(&node.name)?;
        let contract = Contract {
            node,
            file,
            own: items.iter().map(|item| item.id).collect(),
        };
        self.contracts.insert(node.id, contract);
        Ok(())
    }

    fn declare(
        &mut self,
        node: &'t Node,
        of: Option<Id>,
        file: &'t str,
    ) -> Result<(), NoPart> {
        self.limits.name(&node.name)?;
        self.limits.name(file)?;
        self.declared.insert(node.id, Declared { node, of, file });
        Ok(())
    }

    /// Whether the declaration `id` stands in a file of the project.
    pub(crate) fn is_own(&self, id: Id) -> bool {
        self.declared
            .get(&id)
            .is_some_and(|one| self.own.contains(one.file))
    }

    /// Whether the declaration `id` is a type.
    pub(crate) fn is_type(&self, id: Id) -> bool {
        self.declared.get(&id).is_some_and(|one| one.node.is_type())
    }

    /// What the declaration `id` is.
    pub(crate) fn what(&self, id: Id) -> What {
        match self.declared.get(&id).map(|one| one.node) {
            Some(node) if node.is_type() => What::Type,
            Some(node) if node.is("VariableDeclaration") => What::Value,
            _ => What::Function,
        }
    }

    /// The contract that declares `id`.
    pub(crate) fn around(&self, id: Id) -> Option<&Contract<'t>> {
        self.contracts.get(&self.declared.get(&id)?.of?)
    }

    /// The constructor of the contract `id`, where it writes one.
    pub(crate) fn constructor(&self, id: Id) -> Option<Id> {
        let own = &self.contracts.get(&id)?.own;
        let is_constructor = |id: &&Id| {
            let one = self.declared.get(id);
            one.is_some_and(|one| one.node.sort == "constructor")
        };
        own.iter().find(is_constructor).copied()
    }

    /// The project's contracts that are deployed as they stand, and the abstract ones that no such contract inherits from.
    pub(crate) fn deployed(&self) -> Result<Vec<Deployed<'_>>, NoPart> {
        let own = || {
            let contracts = self.contracts.values();
            contracts.filter(|one| one.is("contract") && self.own.contains(one.file))
        };
        let whole = own().filter(|one| !one.node.is_abstract);
        let inherited: HashSet<Id> = whole
            .flat_map(|one| one.node.line.iter().copied())
            .collect();
        let mut deployed: Vec<&Contract<'_>> = own()
            .filter(|one| !one.node.is_abstract || !inherited.contains(&one.node.id))
            .collect();
        deployed.sort_by_key(|one| (one.file, one.node.src.start));
        deployed
            .into_iter()
            .map(|one| {
                let deployed = self.deploy(one.node);
                self.limits.hold(deployed.runs.len())?;
                Ok(deployed)
            })
            .collect()
    }

    fn deploy<'c>(&'c self, contract: &'c Node) -> Deployed<'c> {
        let mut runs: HashMap<Id, Id> = HashMap::new();
        let line = contract.line.iter();
        let line = line.filter_map(|id| self.contracts.get(id));
        for id in line.flat_map(|one| &one.own) {
            let Some(one) = self.declared.get(id).filter(|_| !runs.contains_key(id))
            else {
                continue;
            };
            // One without a body is no answer to a call, whoever inherits it later in the line.
            if one.node.is("FunctionDefinition") && !one.node.is_implemented {
                continue;
            }
            let mut replaced = vec![*id];
            while let Some(before) = replaced.pop() {
                if runs.contains_key(&before) {
                    continue;
                }
                runs.insert(before, *id);
                let bases = self.declared.get(&before);
                replaced.extend(bases.into_iter().flat_map(|one| &one.node.replaces));
            }
        }
        Deployed { contract, runs }
    }

    /// What `super` finds from the contract `from` on for the function `named`, in the line of `deployed`.
    pub(crate) fn above(
        &self,
        deployed: &Deployed<'_>,
        from: Id,
        named: Id,
    ) -> Option<Id> {
        let wanted = self.declared.get(&named)?;
        let line = deployed.contract.line.iter().skip_while(|id| **id != from);
        let own = line
            .skip(1)
            .filter_map(|id| self.contracts.get(id))
            .flat_map(|contract| &contract.own);
        let answers = |id: &&Id| {
            self.declared.get(id).is_some_and(|one| {
                one.node.is_implemented
                    && one.node.kind == wanted.node.kind
                    && one.node.name == wanted.node.name
                    && one.node.takes().eq(wanted.node.takes())
            })
        };
        own.into_iter().find(answers).copied()
    }
}

/// A contract as it is deployed, with all it inherits.
pub(crate) struct Deployed<'c> {
    pub(crate) contract: &'c Node,
    /// For each function, modifier and variable of its line, the one that runs in its place.
    runs: HashMap<Id, Id>,
}

impl Deployed<'_> {
    /// Whether the contract `id` is part of it.
    pub(crate) fn holds(&self, id: Id) -> bool {
        self.contract.line.contains(&id)
    }

    /// What runs where `id` is called.
    pub(crate) fn runs(&self, id: Id) -> Option<Id> {
        self.runs.get(&id).copied()
    }

    /// Whether `id` runs in it by itself, and nothing takes its place.
    pub(crate) fn has(&self, id: Id) -> bool {
        self.runs(id) == Some(id)
    }
}

impl Node {
    /// Whether others may name it: a function, a modifier, a variable that is more than a function's own, or a type.
    fn is_item(&self) -> bool {
        self.is_type()
            || matches!(
                self.kind.as_str(),
                "FunctionDefinition" | "ModifierDefinition" | "VariableDeclaration"
            )
    }

    /// Whether it is a type, so that whoever names it may meet a change of it: an error and an event have a form too.
    pub(crate) fn is_type(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "EnumDefinition"
                | "ErrorDefinition"
                | "EventDefinition"
                | "StructDefinition"
                | "UserDefinedValueTypeDefinition"
        )
    }

    /// What a function takes.
    pub(crate) fn parameters(&self) -> impl Iterator<Item = &Node> {
        let parameters = self.at(Role::Parameters).into_iter();
        parameters.flat_map(|list| list.all(Role::Parameters))
    }

    /// The types of what a function takes, as a person writes them and without where each lies.
    pub(crate) fn takes(&self) -> impl Iterator<Item = &str> {
        self.parameters().map(|one| {
            let text = one.type_text.as_str();
            let text = ["struct ", "contract ", "enum "]
                .iter()
                .find_map(|word| text.strip_prefix(word))
                .unwrap_or(text);
            [" memory", " calldata", " storage pointer", " storage ref"]
                .iter()
                .find_map(|place| text.strip_suffix(place))
                .unwrap_or(text)
        })
    }

    /// Its name; for one without, what it is.
    pub(crate) fn called(&self) -> &str {
        if self.name.is_empty() {
            &self.sort
        } else {
            &self.name
        }
    }
}
