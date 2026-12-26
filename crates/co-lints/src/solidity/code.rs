//! The declarations of a compile, by their numbers.

use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
};

use super::{
    compiler::Compiled,
    tree::{
        Changes,
        Contract,
        ContractKind,
        Declared,
        Function,
        FunctionKind,
        Id,
        Place,
        Visibility,
    },
};

/// The declarations of one compile.
pub(crate) struct Code<'t> {
    /// The project's own files, by their numbers. The others are libraries.
    own: HashMap<i64, &'t str>,
    contracts: HashMap<Id, &'t Contract>,
    /// Functions and modifiers.
    functions: HashMap<Id, &'t Function>,
    /// What can change in storage, state variables and members of structs, each with its name.
    fields: HashMap<Id, &'t str>,
}

impl<'t> Code<'t> {
    /// Those of `trees`, of which `own` are the project's.
    pub(crate) fn of(
        trees: &'t BTreeMap<String, Compiled>,
        own: &BTreeSet<&str>,
    ) -> Code<'t> {
        let mut code = Code {
            own: HashMap::new(),
            contracts: HashMap::new(),
            functions: HashMap::new(),
            fields: HashMap::new(),
        };
        for (path, compiled) in trees {
            if own.contains(path.as_str()) {
                code.own.insert(compiled.id, path);
            }
            code.declare(&compiled.unit.nodes);
        }
        code
    }

    fn declare(&mut self, nodes: &'t [Declared]) {
        for node in nodes {
            match node {
                Declared::ContractDefinition(contract) => {
                    self.contracts.insert(contract.id, contract);
                    self.declare(&contract.nodes);
                }
                Declared::FunctionDefinition(function)
                | Declared::ModifierDefinition(function) => {
                    self.functions.insert(function.id, function);
                }
                Declared::VariableDeclaration(variable) => {
                    let changes = matches!(
                        variable.mutability,
                        Some(Changes::Mutable | Changes::Transient)
                    );
                    if variable.state_variable && changes {
                        self.fields.insert(variable.id, &variable.name);
                    }
                }
                Declared::StructDefinition(members) => {
                    let members = members.members.iter();
                    self.fields
                        .extend(members.map(|member| (member.id, member.name.as_str())));
                }
                Declared::Other => {}
            }
        }
    }

    /// The file of `place`, where it is the project's own.
    pub(crate) fn file(&self, place: Place) -> Option<&'t str> {
        self.own.get(&place.source).copied()
    }

    /// The function that `place` stands in, with its contract: `Shop.pay`.
    pub(crate) fn around(&self, place: Place) -> String {
        let contract = self.contracts.values().find(|one| one.src.holds(place));
        let function = self.functions.values().find(|one| one.src.holds(place));
        let contract = contract.map(|contract| contract.name.as_str());
        let function = function.map(|function| function.called());
        let parts: Vec<&str> = contract.into_iter().chain(function).collect();
        parts.join(".")
    }

    /// The function or modifier `id`.
    pub(crate) fn function(&self, id: Id) -> Option<&'t Function> {
        self.functions.get(&id).copied()
    }

    /// The name of the field `id`, where it can change.
    pub(crate) fn field(&self, id: Id) -> Option<&'t str> {
        self.fields.get(&id).copied()
    }

    /// The project's contracts that are deployed as they stand, and those that no other of its contracts completes; and
    /// its libraries.
    pub(crate) fn deployed(&self) -> Vec<Deployed<'t>> {
        let own = || {
            let contracts = self.contracts.values().copied();
            contracts.filter(|contract| self.file(contract.src).is_some())
        };
        let bases: BTreeSet<Id> = own()
            .flat_map(|contract| contract.linearized_base_contracts.iter().skip(1))
            .copied()
            .collect();
        let mut deployed: Vec<&Contract> = own()
            .filter(|contract| match contract.contract_kind {
                ContractKind::Contract => {
                    !contract.is_abstract || !bases.contains(&contract.id)
                }
                ContractKind::Library => true,
                ContractKind::Interface => false,
            })
            .collect();
        deployed.sort_by_key(|contract| contract.src);
        deployed
            .into_iter()
            .map(|contract| self.deploy(contract))
            .collect()
    }

    fn deploy(&self, contract: &'t Contract) -> Deployed<'t> {
        let line = contract.linearized_base_contracts.iter();
        let functions = line
            .filter_map(|id| self.contracts.get(id))
            .flat_map(|contract| &contract.nodes)
            .filter_map(|node| match node {
                Declared::FunctionDefinition(function)
                | Declared::ModifierDefinition(function) => Some(function),
                _ => None,
            });
        let mut runs = HashMap::new();
        let mut entries = Vec::new();
        for function in functions {
            if runs.contains_key(&function.id) {
                continue;
            }
            let mut replaced = vec![function.id];
            while let Some(id) = replaced.pop() {
                if runs.contains_key(&id) {
                    continue;
                }
                runs.insert(id, function.id);
                let bases = self.function(id).map(|base| &base.base_functions);
                replaced.extend(bases.into_iter().flatten());
            }
            let open = matches!(
                function.visibility,
                Visibility::External | Visibility::Public
            );
            let called = !matches!(function.kind, None | Some(FunctionKind::Constructor));
            // A constructor runs in the contract alone, those of its bases before it.
            let builds = function.kind == Some(FunctionKind::Constructor);
            if function.body.is_some() && (open && called || builds) {
                entries.push(function);
            }
        }
        Deployed { runs, entries }
    }
}

impl Function {
    /// Its name; for one without, what it is.
    pub(crate) fn called(&self) -> &str {
        match self.kind {
            Some(FunctionKind::Constructor) => "constructor",
            Some(FunctionKind::Fallback) => "fallback",
            Some(FunctionKind::Receive) => "receive",
            _ => &self.name,
        }
    }
}

/// A contract with all it inherits.
pub(crate) struct Deployed<'t> {
    /// For each function and modifier, the one that runs in its place.
    runs: HashMap<Id, Id>,
    /// What somebody outside can call, and the constructors.
    pub(crate) entries: Vec<&'t Function>,
}

impl Deployed<'_> {
    /// What runs where `id` is called.
    pub(crate) fn runs(&self, id: Id) -> Id {
        self.runs.get(&id).copied().unwrap_or(id)
    }
}
