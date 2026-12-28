//! One run through all that a call of a contract can reach: what each value comes from, what is stored, and what has to
//! hold.

use std::collections::{
    BTreeSet,
    HashMap,
};

use crate::{
    NoPart,
    contracts::code::Limits,
};

use super::{
    code::{
        Code,
        Deployed,
    },
    holes::Hole,
    tree::{
        Block,
        Clause,
        Expression,
        Function,
        Id,
        Place,
        Statement,
    },
};

/// How many functions deep a call is followed: far deeper than code that somebody wrote goes.
const DEEPEST: usize = 100;

/// A place in storage: a state variable, and the members of a struct on the way to it, up to the first key.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct Field {
    pub(crate) path: Vec<Id>,
    /// Whether it lies below a key, so that its members are no fields of their own.
    pub(crate) keyed: bool,
}

impl Field {
    /// Whether a change of one can change the other.
    pub(crate) fn overlaps(&self, other: &Field) -> bool {
        self.path.starts_with(&other.path) || other.path.starts_with(&self.path)
    }
}

/// What a value comes from.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Origin {
    /// Storage.
    Stored(Field),
    /// How many items a list in storage has.
    Length(Field),
    /// What the caller gives as this parameter.
    Given(Id),
    /// A choice between what the contract holds, by what the caller gives as this parameter.
    Chosen(Id),
    /// The value sent.
    Value,
    /// Who calls.
    Caller,
    /// Who signed the transaction.
    Signer,
    /// The block's time or number.
    Time,
    /// What looks like chance, and whoever makes the block knows or picks.
    Chance,
}

/// All that a value comes from.
pub(crate) type Origins = BTreeSet<Origin>;

/// Whether the caller picks a part of it.
pub(crate) trait Picked {
    /// The parameters and the value sent among it.
    fn picked(&self) -> impl Iterator<Item = &Origin>;

    /// These, and the parameters that chose it.
    fn inputs(&self) -> BTreeSet<Origin>;

    /// The fields among it.
    fn fields(&self) -> impl Iterator<Item = &Field>;
}

impl Picked for Origins {
    fn picked(&self) -> impl Iterator<Item = &Origin> {
        self.iter()
            .filter(|origin| matches!(origin, Origin::Given(_) | Origin::Value))
    }

    fn inputs(&self) -> BTreeSet<Origin> {
        let inputs = self.iter().filter_map(|origin| match origin {
            Origin::Given(id) | Origin::Chosen(id) => Some(Origin::Given(*id)),
            Origin::Value => Some(Origin::Value),
            _ => None,
        });
        inputs.collect()
    }

    fn fields(&self) -> impl Iterator<Item = &Field> {
        self.iter().filter_map(|origin| match origin {
            Origin::Stored(field) => Some(field),
            _ => None,
        })
    }
}

/// A write to storage.
#[derive(Debug)]
pub(crate) struct Write {
    pub(crate) field: Field,
    /// What the value, its key and the choice to write it come from.
    pub(crate) by: Origins,
}

/// A condition without which the call reverts.
#[derive(Debug)]
pub(crate) struct Check {
    pub(crate) on: Origins,
    /// Where it stands in the project; for one in a library, where the project calls that.
    pub(crate) at: Option<Place>,
}

/// What a call does.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    pub(crate) writes: Vec<Write>,
    pub(crate) checks: Vec<Check>,
    /// Holes, each with where it stands in the project, and what the caller picked in it.
    pub(crate) holes: BTreeSet<(Place, Hole, Vec<Origin>)>,
    /// The calls of other contracts that a loop makes: where each stands in the project, and what it calls.
    pub(crate) asks: BTreeSet<(Place, String)>,
    /// The loops that end where a list in storage does.
    pub(crate) rounds: BTreeSet<(Place, Field)>,
    /// The lists in storage that it makes longer, each with what decides where and that it does.
    pub(crate) grows: Vec<Write>,
}

/// A call that ran: the function, its arguments, what it hung on and whether a loop made it.
type Ran = (Id, Vec<Origins>, Origins, bool);

/// A run through one entry of a contract.
pub(crate) struct Walk<'w, 't> {
    pub(crate) code: &'w Code<'t>,
    pub(crate) contract: &'w Deployed<'t>,
    /// What each local variable comes from.
    locals: HashMap<Id, Origins>,
    /// The storage that a local variable points to.
    pointers: HashMap<Id, Vec<Field>>,
    /// What decides that the present statement runs.
    control: Origins,
    pub(crate) loops: usize,
    /// Where the transaction's signer was read last.
    signer: Option<Place>,
    /// The functions that run now, the entry first.
    running: Vec<Id>,
    /// The places from which they were called.
    pub(crate) calls: Vec<Place>,
    /// What each of them gives back.
    gives: Vec<Origins>,
    ran: HashMap<Ran, Origins>,
    seen: Seen,
    limits: &'w Limits<'w>,
    /// Why it goes no further.
    stopped: Option<NoPart>,
}

impl<'w, 't> Walk<'w, 't> {
    /// What a call of `entry` does in `contract`.
    pub(crate) fn of(
        code: &'w Code<'t>,
        contract: &'w Deployed<'t>,
        entry: &'t Function,
        limits: &'w Limits<'w>,
    ) -> Result<Seen, NoPart> {
        let mut walk = Walk {
            code,
            contract,
            locals: HashMap::new(),
            pointers: HashMap::new(),
            control: Origins::new(),
            loops: 0,
            signer: None,
            running: Vec::new(),
            calls: Vec::new(),
            gives: Vec::new(),
            ran: HashMap::new(),
            seen: Seen::default(),
            limits,
            stopped: None,
        };
        let parameters = entry.parameters.parameters.iter();
        let given = parameters
            .map(|parameter| [Origin::Given(parameter.id)].into())
            .collect();
        walk.runs(entry, given, Vec::new());
        match walk.stopped {
            Some(why) => Err(why),
            None => Ok(walk.seen),
        }
    }

    /// Counts `values` that it notes, and says whether it goes on.
    fn notes(&mut self, values: usize) -> bool {
        if self.stopped.is_none() {
            self.stopped = self.limits.note(values).err();
        }
        self.stopped.is_none()
    }

    /// Where `place` is in the project: itself, or for one in a library the last call on the way that is the project's.
    fn here(&self, place: Place) -> Option<Place> {
        let way = [&place].into_iter().chain(self.calls.iter().rev());
        way.copied().find(|place| self.code.file(*place).is_some())
    }

    /// Notes that a loop calls `what`, a function of another contract.
    pub(crate) fn asks(&mut self, what: &str, at: Place) {
        if let Some(at) = self.here(at).filter(|_| self.loops > 0) {
            self.seen.asks.insert((at, what.to_owned()));
        }
    }

    /// Notes that the list `of` gets longer by what comes from `by`.
    pub(crate) fn grows(&mut self, of: &'t Expression, by: &Origins) {
        let mut by: Origins = by.union(&self.control).cloned().collect();
        by.extend(self.value(of));
        for field in self.points(of) {
            if !self.notes(by.len()) {
                return;
            }
            let by = by.clone();
            self.seen.grows.push(Write { field, by });
        }
    }

    pub(crate) fn hole(&mut self, hole: Hole, at: Place, by: &Origins) {
        if let Some(at) = self.here(at) {
            let picked = by.picked().cloned().collect();
            self.seen.holes.insert((at, hole, picked));
        }
    }

    /// Runs `function` with `given`, of which each that points to storage names it in `points`, and gives back what its
    /// result comes from. One that already runs, or ran alike, isn't run again.
    pub(crate) fn runs(
        &mut self,
        function: &'t Function,
        given: Vec<Origins>,
        points: Vec<Vec<Field>>,
    ) -> Origins {
        let all =
            |given: &[Origins]| given.iter().flatten().cloned().collect::<Origins>();
        let Some(body) = function
            .body
            .as_ref()
            .filter(|_| !self.running.contains(&function.id))
        else {
            return all(&given);
        };
        let ran = (function.id, given, self.control.clone(), self.loops > 0);
        if let Some(gave) = self.ran.get(&ran) {
            return gave.clone();
        }
        if self.running.len() > DEEPEST {
            self.stopped.get_or_insert(NoPart::InCommit(format!(
                "a call of the contracts goes more than {DEEPEST} functions deep"
            )));
        }
        if !self.notes(ran.1.iter().map(Origins::len).sum::<usize>() + ran.2.len()) {
            return all(&ran.1);
        }
        let parameters = &function.parameters.parameters;
        for (parameter, origins) in parameters.iter().zip(&ran.1) {
            self.locals.insert(parameter.id, origins.clone());
        }
        for (parameter, fields) in parameters.iter().zip(points) {
            self.pointers.insert(parameter.id, fields);
        }
        for result in &function.return_parameters.parameters {
            self.locals.remove(&result.id);
            self.pointers.remove(&result.id);
        }
        self.running.push(function.id);
        self.gives.push(Origins::new());
        for modifier in &function.modifiers {
            let given: Vec<&Expression> = modifier.arguments.iter().flatten().collect();
            let given: Vec<Origins> =
                given.into_iter().map(|given| self.value(given)).collect();
            let id = self
                .contract
                .runs(modifier.modifier_name.referenced_declaration);
            if let Some(modifier) = self.code.function(id) {
                self.runs(modifier, given, Vec::new());
            }
        }
        self.block(body);
        let mut gave = self.gives.pop().unwrap_or_default();
        for result in &function.return_parameters.parameters {
            gave.extend(self.locals.get(&result.id).into_iter().flatten().cloned());
            let points = self.pointers.get(&result.id).into_iter().flatten();
            gave.extend(points.cloned().map(Origin::Stored));
        }
        self.running.pop();
        self.ran.insert(ran, gave.clone());
        gave
    }

    fn block(&mut self, block: &'t Block) {
        for statement in &block.statements {
            self.statement(statement);
        }
    }

    /// Runs `statement`, which `by` decides.
    fn under(&mut self, by: &Origins, run: impl FnOnce(&mut Self)) {
        let before = self.control.clone();
        self.control.extend(by.iter().map(|by| match by {
            Origin::Given(id) => Origin::Chosen(*id),
            by => by.clone(),
        }));
        run(self);
        self.control = before;
    }

    fn statement(&mut self, statement: &'t Statement) {
        if !self.notes(0) {
            return;
        }
        match statement {
            Statement::Block(block) | Statement::UncheckedBlock(block) => {
                self.block(block);
            }
            Statement::Expression { expression } => {
                self.dropped(expression);
                self.value(expression);
            }
            Statement::Declaration {
                declarations,
                initial_value,
            } => {
                let Some(value) = initial_value else { return };
                if declarations.len() > 1
                    && declarations.first().is_some_and(Option::is_none)
                {
                    self.dropped(value);
                }
                let mut origins = self.value(value);
                origins.extend(self.control.iter().cloned());
                let points = self.pointed(value);
                for local in declarations.iter().flatten() {
                    self.notes(origins.len());
                    self.locals.insert(local.id, origins.clone());
                    self.pointers.insert(local.id, points.clone());
                }
            }
            Statement::If {
                src,
                condition,
                true_body,
                false_body,
            } => {
                let on = self.condition(condition);
                let refuses = |body: &Statement| body.reverts();
                if refuses(true_body) || false_body.as_deref().is_some_and(refuses) {
                    self.check(&on, *src);
                }
                self.under(&on, |walk| {
                    walk.statement(true_body);
                    if let Some(body) = false_body {
                        walk.statement(body);
                    }
                });
            }
            Statement::For {
                src,
                initialization_expression,
                condition,
                loop_expression,
                body,
            } => {
                if let Some(first) = initialization_expression {
                    self.statement(first);
                }
                self.repeated(*src, condition.as_ref(), |walk| {
                    walk.statement(body);
                    if let Some(next) = loop_expression {
                        walk.statement(next);
                    }
                });
            }
            Statement::While {
                src,
                condition,
                body,
            }
            | Statement::DoWhile {
                src,
                condition,
                body,
            } => {
                self.repeated(*src, Some(condition), |walk| walk.statement(body));
            }
            Statement::Return { expression } => {
                let mut gives = self.control.clone();
                if let Some(expression) = expression {
                    gives.extend(self.value(expression));
                }
                if let Some(result) = self.gives.last_mut() {
                    result.extend(gives);
                }
            }
            Statement::Revert { error_call: call }
            | Statement::Emit { event_call: call } => {
                self.value(call);
            }
            Statement::Try {
                external_call,
                clauses,
            } => {
                let origins = self.value(external_call);
                for Clause { block, parameters } in clauses {
                    for local in parameters.iter().flat_map(|all| &all.parameters) {
                        self.locals.insert(local.id, origins.clone());
                    }
                    self.under(&origins, |walk| walk.block(block));
                }
            }
            Statement::InlineAssembly {
                external_references,
            } => {
                // Which of them it sets from which is not read: each may come from all.
                let held = external_references.iter().filter(|outer| !outer.is_slot);
                let held: Vec<Id> = held.map(|outer| outer.declaration).collect();
                let all = held.iter().filter_map(|id| self.locals.get(id));
                let mut all: Origins = all.flatten().cloned().collect();
                all.extend(self.control.iter().cloned());
                for id in held {
                    self.notes(all.len());
                    self.locals
                        .entry(id)
                        .or_default()
                        .extend(all.iter().cloned());
                }
            }
            Statement::Other => {}
        }
    }

    /// Runs `body` as a loop does: twice, since what one round sets the next one reads.
    fn repeated(
        &mut self,
        at: Place,
        condition: Option<&'t Expression>,
        body: impl Fn(&mut Self),
    ) {
        self.loops += 1;
        for _ in 0..2 {
            let on = condition.map(|on| self.condition(on)).unwrap_or_default();
            // Of one that ends earlier where the caller says so, the caller picks the length.
            if let Some(at) = self.here(at).filter(|_| on.picked().next().is_none()) {
                let lists = on.iter().filter_map(|on| match on {
                    Origin::Length(list) => Some((at, list.clone())),
                    _ => None,
                });
                self.seen.rounds.extend(lists);
            }
            self.under(&on, &body);
        }
        self.loops -= 1;
    }

    pub(crate) fn condition(&mut self, condition: &'t Expression) -> Origins {
        let on = self.value(condition);
        if let Some(at) = self.signer.take()
            && on.contains(&Origin::Signer)
            && !on.contains(&Origin::Caller)
        {
            self.hole(Hole::Signer, at, &Origins::new());
        }
        on
    }

    pub(crate) fn check(&mut self, on: &Origins, at: Place) {
        let on: Origins = on.union(&self.control).cloned().collect();
        self.notes(on.len());
        let at = self.here(at);
        self.seen.checks.push(Check { on, at });
    }

    /// What `expression` comes from.
    pub(crate) fn value(&mut self, expression: &'t Expression) -> Origins {
        match expression {
            Expression::Assignment {
                operator,
                left_hand_side,
                right_hand_side,
            } => {
                if let Expression::Tuple { components, .. } = &**left_hand_side
                    && components.first().is_some_and(Option::is_none)
                {
                    self.dropped(right_hand_side);
                }
                let mut by = self.value(right_hand_side);
                let points = self.pointed(right_hand_side);
                if operator != "=" {
                    by.extend(self.value(left_hand_side));
                }
                self.write(left_hand_side, &by, &points);
                by
            }
            Expression::BinaryOperation {
                operator,
                src,
                left_expression,
                right_expression,
            } => {
                let left = self.value(left_expression);
                if operator == "%" && left.contains(&Origin::Chance) {
                    self.hole(Hole::Chance, *src, &left);
                }
                let right = self.value(right_expression);
                left.into_iter().chain(right).collect()
            }
            Expression::UnaryOperation {
                operator,
                sub_expression,
            } => {
                let by = self.value(sub_expression);
                match operator.as_str() {
                    "++" | "--" => self.write(sub_expression, &by, &[]),
                    "delete" => self.write(sub_expression, &Origins::new(), &[]),
                    _ => {}
                }
                by
            }
            Expression::Conditional {
                condition,
                true_expression,
                false_expression,
            } => {
                let mut origins = self.condition(condition);
                origins.extend(self.value(true_expression));
                origins.extend(self.value(false_expression));
                origins
            }
            Expression::FunctionCall(call) => self.call(call),
            Expression::FunctionCallOptions {
                expression,
                options,
                ..
            } => {
                let mut origins = self.value(expression);
                for option in options {
                    origins.extend(self.value(option));
                }
                origins
            }
            Expression::Identifier {
                referenced_declaration,
                ..
            } => {
                let id = referenced_declaration.unwrap_or_default();
                let mut origins = self.locals.get(&id).cloned().unwrap_or_default();
                if self.code.field(id).is_some() {
                    origins
                        .extend(self.points(expression).into_iter().map(Origin::Stored));
                }
                origins
            }
            Expression::IndexAccess {
                base_expression,
                index_expression,
                ..
            } => {
                let mut origins = self.value(base_expression);
                if let Some(index) = index_expression {
                    origins.extend(self.value(index));
                }
                origins
            }
            Expression::IndexRangeAccess {
                base_expression,
                start_expression,
                end_expression,
                ..
            } => {
                let mut origins = self.value(base_expression);
                for end in [start_expression, end_expression].into_iter().flatten() {
                    origins.extend(self.value(end));
                }
                origins
            }
            Expression::MemberAccess {
                src,
                expression: of,
                member_name,
                ..
            } => self.member(expression, of, member_name, *src),
            Expression::Tuple { components, .. } => {
                let parts = components.iter().flatten();
                parts.fold(Origins::new(), |mut origins, part| {
                    origins.extend(self.value(part));
                    origins
                })
            }
            Expression::Other => Origins::new(),
        }
    }

    /// What `whole`, the member `name` of `of`, comes from.
    fn member(
        &mut self,
        whole: &'t Expression,
        of: &'t Expression,
        name: &str,
        at: Place,
    ) -> Origins {
        let kind = of.kind();
        let origin = if kind.magic("message") {
            match name {
                "sender" => Origin::Caller,
                "value" => {
                    if self.loops > 0 {
                        self.hole(Hole::Value, at, &Origins::new());
                    }
                    Origin::Value
                }
                _ => return Origins::new(),
            }
        } else if kind.magic("transaction") {
            match name {
                "origin" => {
                    self.signer = Some(at);
                    Origin::Signer
                }
                _ => return Origins::new(),
            }
        } else if kind.magic("block") {
            match name {
                "prevrandao" | "difficulty" => Origin::Chance,
                "timestamp" | "number" | "coinbase" => Origin::Time,
                _ => return Origins::new(),
            }
        } else {
            let mut origins = self.value(of);
            if kind.stored() {
                // The member alone, in place of the struct it is of.
                let whole = self.points(whole);
                let of = self.points(of);
                origins.retain(|origin| match origin {
                    Origin::Stored(field) => !of.contains(field),
                    _ => true,
                });
                origins.extend(whole.into_iter().map(Origin::Stored));
                if name == "length" && kind.any_length() {
                    origins.extend(of.into_iter().map(Origin::Length));
                }
            }
            return origins;
        };
        [origin].into()
    }

    /// The storage that `expression` points to, where it is a pointer.
    pub(crate) fn pointed(&mut self, expression: &'t Expression) -> Vec<Field> {
        if expression.kind().stored() {
            self.points(expression)
        } else {
            Vec::new()
        }
    }

    /// The places in storage that `expression` names.
    fn points(&mut self, expression: &'t Expression) -> Vec<Field> {
        match expression {
            Expression::Identifier {
                referenced_declaration: Some(id),
                ..
            } => match self.pointers.get(id) {
                Some(fields) => fields.clone(),
                None if self.code.field(*id).is_some() => vec![Field {
                    path: vec![*id],
                    keyed: false,
                }],
                None => Vec::new(),
            },
            Expression::MemberAccess {
                expression: of,
                referenced_declaration,
                ..
            } if of.kind().stored() => {
                let mut fields = self.points(of);
                let member =
                    referenced_declaration.filter(|id| self.code.field(*id).is_some());
                if let Some(member) = member {
                    // A struct at a fixed slot has no field of its own above its members.
                    if fields.is_empty() {
                        fields.push(Field::default());
                    }
                    for field in fields.iter_mut().filter(|field| !field.keyed) {
                        field.path.push(member);
                    }
                }
                fields
            }
            Expression::IndexAccess {
                base_expression, ..
            } => {
                let mut fields = self.points(base_expression);
                for field in &mut fields {
                    field.keyed = true;
                }
                fields
            }
            Expression::Tuple { components, .. } => {
                let parts = components.iter().flatten();
                parts.flat_map(|part| self.points(part)).collect()
            }
            Expression::Conditional {
                true_expression,
                false_expression,
                ..
            } => {
                let mut fields = self.points(true_expression);
                fields.extend(self.points(false_expression));
                fields
            }
            Expression::FunctionCall(call) if call.type_descriptions.stored() => {
                self.call(call).fields().cloned().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Writes what comes from `by`, or points to `points`, to `target`.
    pub(crate) fn write(
        &mut self,
        target: &'t Expression,
        by: &Origins,
        points: &[Field],
    ) {
        match target {
            Expression::Tuple { components, .. } => {
                for part in components.iter().flatten() {
                    self.write(part, by, points);
                }
                return;
            }
            Expression::Identifier {
                referenced_declaration: Some(id),
                ..
            } if self.code.field(*id).is_none() => {
                let origins = by.union(&self.control).cloned();
                self.locals.entry(*id).or_default().extend(origins);
                let pointer = self.pointers.entry(*id).or_default();
                pointer.extend(points.iter().cloned());
                pointer.sort();
                pointer.dedup();
                return;
            }
            _ => {}
        }
        let fields = self.points(target);
        if fields.is_empty() {
            if let Some(local) = target.root() {
                let origins = by.union(&self.control).cloned();
                self.locals.entry(local).or_default().extend(origins);
            }
            return;
        }
        let keys = self.value(target);
        let keys = keys
            .into_iter()
            .filter(|origin| !matches!(origin, Origin::Stored(_)));
        let mut by: Origins = by.union(&self.control).cloned().collect();
        by.extend(keys);
        self.notes(by.len() * fields.len());
        let writes = fields.into_iter().map(|field| Write {
            field,
            by: by.clone(),
        });
        self.seen.writes.extend(writes);
    }
}

impl Expression {
    /// The variable that it is a part of.
    fn root(&self) -> Option<Id> {
        match self {
            Expression::Identifier {
                referenced_declaration,
                ..
            } => *referenced_declaration,
            Expression::MemberAccess { expression, .. } => expression.root(),
            Expression::IndexAccess {
                base_expression, ..
            } => base_expression.root(),
            _ => None,
        }
    }
}
