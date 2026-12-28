//! Which declaration each part of the contracts names, and what may run there.

use crate::{
    NoPart,
    contracts::{
        code::{
            Code,
            Deployed,
        },
        tree::{
            Id,
            Node,
            Role,
        },
    },
    index::How,
};
use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    slice,
};

/// What starts a program at an address that is chosen as it runs, in assembly.
const BLIND: [&str; 6] = [
    "call",
    "callcode",
    "create",
    "create2",
    "delegatecall",
    "staticcall",
];

/// A part of a function that names something.
#[derive(Debug)]
struct Mention<'t> {
    /// Its first byte in its file.
    at: usize,
    names: Named<'t>,
}

#[derive(Debug)]
enum Named<'t> {
    /// A declaration by its name alone: what runs is what the deployed contract has in its place.
    Bare(Id),
    /// One of the contracts further up the line, by `super`.
    Super(Id),
    /// The function of a contract at some address, which any contract may stand at that answers it.
    Outside(Id),
    /// This one and no other.
    Itself(Id),
    /// A contract that is deployed there.
    Built(Id),
    /// A function by its signature in words.
    Signed(&'t str),
    /// Nothing that the code tells: an address and what is called there are chosen as it runs.
    Blind,
}

impl<'t> Mention<'t> {
    /// Those in `node`, a whole declaration.
    fn all(node: &'t Node) -> Vec<Mention<'t>> {
        let named = |node: &'t Node| {
            let names = Named::of(node)?;
            let at = node.src.start;
            Some(Mention { at, names })
        };
        node.within().filter_map(named).collect()
    }
}

impl<'t> Named<'t> {
    /// Whether it means another declaration in each deployed contract.
    fn follows_the_line(&self) -> bool {
        matches!(self, Named::Bare(_) | Named::Super(_))
    }

    /// What `node` itself names, the nodes below it aside.
    fn of(node: &'t Node) -> Option<Named<'t>> {
        let on = node.at(Role::Expression);
        Some(match node.kind.as_str() {
            "Identifier" | "IdentifierPath" => Named::Bare(node.names?),
            "MemberAccess" => match (node.names, on) {
                (Some(id), Some(on)) if on.is("Identifier") && on.name == "super" => {
                    Named::Super(id)
                }
                (Some(id), Some(on)) if on.is("Identifier") && on.name == "this" => {
                    Named::Bare(id)
                }
                (Some(id), Some(on)) if on.is_instance() => Named::Outside(id),
                (Some(id), _) => Named::Itself(id),
                (None, on) if matches!(&*node.member, "creationCode" | "runtimeCode") => {
                    Named::Built(on?.at(Role::Argument)?.names?)
                }
                (None, _) if node.kind_of_type.starts_with("t_function_bare") => {
                    Named::Blind
                }
                (None, _) => return None,
            },
            "NewExpression" => {
                Named::Built(node.all(Role::Other).find_map(|one| one.names)?)
            }
            "ModifierInvocation" if node.sort == "baseConstructorSpecifier" => {
                Named::Built(node.all(Role::Other).find_map(|one| one.names)?)
            }
            "FunctionCall" => {
                let on = on?;
                if on.member != "encodeWithSignature" && on.name != "keccak256" {
                    return None;
                }
                let text = node.at(Role::Argument)?.text.as_deref()?;
                let (name, rest) = text.split_once('(')?;
                if name.is_empty() || !rest.ends_with(')') || name.contains(' ') {
                    return None;
                }
                Named::Signed(text)
            }
            "YulFunctionCall" => {
                let name = &node.at(Role::FunctionName)?.name;
                if !BLIND.contains(&name.as_str()) {
                    return None;
                }
                Named::Blind
            }
            // An operator that a library defines, and what assembly names of the code around it.
            _ => Named::Itself(node.names?),
        })
    }
}

/// Who names what in the project's own code.
#[derive(Default)]
pub(crate) struct Calls {
    /// By what is named and who names it, with the first byte of that and how sure it is.
    pub(crate) all: BTreeMap<(Id, Id), BTreeSet<(usize, How)>>,
    /// What names nothing that the code tells, by the function and the first byte.
    pub(crate) blind: BTreeSet<(Id, usize)>,
}

/// A function in one of the deployed contracts, by its number; in none where it belongs to no line of them.
type InDeployed = (Option<usize>, Id);

/// The way through the contracts from one function on.
pub(crate) struct Reader<'c, 't> {
    pub(crate) code: &'c Code<'t>,
    pub(crate) deployed: &'c [Deployed<'c>],
    mentions: HashMap<Id, Vec<Mention<'t>>>,
    /// The project's functions and variables that answer a call from outside, by its first four bytes.
    answers: HashMap<&'t str, BTreeSet<Id>>,
    /// The same by their names.
    named: HashMap<&'t str, Vec<Id>>,
    /// What a library's function reaches of the project, in each deployed contract.
    reached: RefCell<HashMap<InDeployed, BTreeSet<Id>>>,
}

impl<'c, 't> Reader<'c, 't> {
    pub(crate) fn of(
        code: &'c Code<'t>,
        deployed: &'c [Deployed<'c>],
    ) -> Result<Self, NoPart> {
        let mut answers: HashMap<&str, BTreeSet<Id>> = HashMap::new();
        let mut named: HashMap<&str, Vec<Id>> = HashMap::new();
        for (id, one) in &code.declared {
            code.limits.hold(0)?;
            let node: &'t Node = one.node;
            if let Some(selector) = &node.selector
                && code.is_own(*id)
                && deployed.iter().any(|deployed| deployed.has(*id))
            {
                answers.entry(selector).or_default().insert(*id);
                named.entry(&node.name).or_default().push(*id);
            }
        }
        let mentions = code.declared.iter();
        Ok(Reader {
            mentions: mentions
                .map(|(id, one)| (*id, Mention::all(one.node)))
                .collect(),
            code,
            deployed,
            answers,
            named,
            reached: RefCell::default(),
        })
    }

    /// The numbers of the deployed contracts in which `id` may run; none alone for what belongs to no line of them.
    fn runs_in(&self, id: Id) -> Vec<Option<usize>> {
        let of = self.code.declared.get(&id).and_then(|one| one.of);
        let holds = self.deployed.iter().enumerate();
        let holds = holds.filter(|(_, one)| of.is_some_and(|of| one.holds(of)));
        let holds: Vec<Option<usize>> = holds.map(|(at, _)| Some(at)).collect();
        if holds.is_empty() { vec![None] } else { holds }
    }

    /// Everything that the project's own code names of itself, through its libraries too.
    pub(crate) fn calls(&self) -> Result<Calls, NoPart> {
        let mut calls = Calls::default();
        let own = self
            .code
            .declared
            .keys()
            .filter(|id| self.code.is_own(**id));
        for by in own.copied() {
            let runs_in = self.runs_in(by);
            for mention in self.mentions.get(&by).into_iter().flatten() {
                if matches!(mention.names, Named::Blind) {
                    calls.blind.insert((by, mention.at));
                }
                self.follow(&mut calls, (by, mention), &runs_in)?;
            }
        }
        Ok(calls)
    }

    /// Adds to `calls` what `mention`, a part of `by`, names in the contracts `runs_in` that run it.
    fn follow(
        &self,
        calls: &mut Calls,
        (by, mention): (Id, &Mention<'_>),
        runs_in: &[Option<usize>],
    ) -> Result<(), NoPart> {
        let follows = mention.names.follows_the_line();
        let looks = match follows {
            true => runs_in,
            false => runs_in.get(..1).unwrap_or_default(),
        };
        for deployed in looks {
            // What a library calls back is chosen by who inherits it.
            let through = match follows {
                true => slice::from_ref(deployed),
                false => runs_in,
            };
            let mut new = 0;
            for (id, how) in self.called(*deployed, (by, mention), through)? {
                let known = calls.all.entry((id, by)).or_default();
                new += usize::from(known.insert((mention.at, how)));
            }
            self.code.limits.hold(new)?;
        }
        Ok(())
    }

    /// Whom of the project `mention`, a part of `by`, calls where that runs in `deployed`; a library that it calls is followed
    /// in each contract of `through`.
    fn called(
        &self,
        deployed: Option<usize>,
        (by, mention): (Id, &Mention<'_>),
        through: &[Option<usize>],
    ) -> Result<BTreeSet<(Id, How)>, NoPart> {
        let mut called = BTreeSet::new();
        for (id, how) in self.meant(deployed, by, mention) {
            if self.code.is_own(id) {
                called.insert((id, how));
                continue;
            }
            for deployed in through {
                let reached = self.reaches(*deployed, id)?;
                called.extend(reached.into_iter().map(|id| (id, How::Picked)));
            }
        }
        Ok(called)
    }

    /// What of the project a library's function `id` reaches in the contract `deployed`, its own calls followed.
    pub(crate) fn reaches(
        &self,
        deployed: Option<usize>,
        id: Id,
    ) -> Result<BTreeSet<Id>, NoPart> {
        if let Some(known) = self.reached.borrow().get(&(deployed, id)) {
            return Ok(known.clone());
        }
        let mut found = BTreeSet::new();
        let mut seen = HashSet::from([id]);
        let mut open = vec![id];
        while let Some(by) = open.pop() {
            for mention in self.mentions.get(&by).into_iter().flatten() {
                self.code.limits.hold(0)?;
                let meant = self.meant(deployed, by, mention).into_iter();
                let (own, others): (Vec<Id>, Vec<Id>) = meant
                    .map(|(id, _)| id)
                    .partition(|id| self.code.is_own(*id));
                found.extend(own);
                open.extend(others.into_iter().filter(|id| seen.insert(*id)));
            }
        }
        self.code.limits.hold(found.len() + 1)?;
        let mut reached = self.reached.borrow_mut();
        reached.insert((deployed, id), found.clone());
        Ok(found)
    }

    /// Whom `mention`, a part of `by`, means where that runs in `deployed`.
    fn meant(
        &self,
        deployed: Option<usize>,
        by: Id,
        mention: &Mention<'_>,
    ) -> Vec<(Id, How)> {
        let line = deployed.and_then(|at| self.deployed.get(at));
        let own = |id: Id| self.code.declared.get(&id);
        let mut meant = Vec::new();
        let named = match mention.names {
            Named::Blind => return meant,
            Named::Built(contract) => {
                let built = self.code.constructor(contract);
                return built.map(|id| (id, How::Named)).into_iter().collect();
            }
            Named::Signed(signature) => {
                let name = signature.split('(').next().unwrap_or_default();
                let answers = self.named.get(name).into_iter().flatten();
                let answers = answers
                    .filter(|id| own(**id).is_some_and(|one| one.node.may_be(signature)));
                return answers.map(|id| (*id, How::Picked)).collect();
            }
            Named::Bare(id)
            | Named::Super(id)
            | Named::Outside(id)
            | Named::Itself(id) => id,
        };
        let Some(one) = own(named) else { return meant };
        let around = self.code.around(named);
        let of = |sort: &str| around.is_some_and(|around| around.is(sort));
        // By the contract's name too, as in `IRoots.root.selector`, an interface tells no contract.
        let outside = matches!(mention.names, Named::Outside(_)) && !of("library")
            || of("interface");
        if outside {
            let selector = one.node.selector.as_deref();
            let answers = selector.and_then(|selector| self.answers.get(selector));
            let answers = answers.into_iter().flatten().filter(|id| **id != named);
            meant.extend(answers.map(|id| (*id, How::Picked)));
        } else {
            let runs = match (&mention.names, line) {
                (Named::Super(_), Some(line)) => {
                    let from = own(by).and_then(|one| one.of);
                    from.and_then(|from| self.code.above(line, from, named))
                }
                (Named::Bare(_), Some(line)) => line.runs(named),
                _ => None,
            };
            let chosen = one.node.is_virtual
                || one.node.is("FunctionDefinition") && !one.node.is_implemented;
            let picks = line.is_some() && matches!(mention.names, Named::Super(_))
                || runs.is_some() && chosen;
            if picks {
                let runs = runs.unwrap_or(named);
                meant.push((runs, How::Picked));
                if runs == named {
                    return meant;
                }
            }
        }
        // Who changes the declaration changes it for whoever names it.
        meant.push((
            named,
            match self.code.is_type(named) {
                true => How::Type,
                false => How::Named,
            },
        ));
        meant
    }
}

impl Node {
    /// Whether `signature`, such as `pay(address,uint256)`, may be this function's, by its name and how much it takes.
    fn may_be(&self, signature: &str) -> bool {
        let Some((name, takes)) = signature.split_once('(') else {
            return false;
        };
        let takes = takes.trim_end_matches(')');
        // A tuple counts as one, whatever it holds.
        let mut deep = 0_u32;
        let commas = takes.chars().filter(|sign| {
            match sign {
                '(' => deep += 1,
                ')' => deep = deep.saturating_sub(1),
                _ => {}
            }
            *sign == ',' && deep == 0
        });
        let count = commas.count() + usize::from(!takes.is_empty());
        // What a variable takes, a mapping's keys, stands in its type.
        self.name == name
            && (self.is("VariableDeclaration") || self.takes().count() == count)
    }
}
