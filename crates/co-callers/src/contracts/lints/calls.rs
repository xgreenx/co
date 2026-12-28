//! The calls that a contract makes: what each gives back, and what it opens.

use super::{
    holes::Hole,
    tree::{
        Call,
        CallKind,
        Expression,
        Id,
        Kind,
    },
    walk::{
        Field,
        Origin,
        Origins,
        Picked as _,
        Walk,
    },
};

impl<'t> Walk<'_, 't> {
    /// Looks at `expression`, whose result, or the first part of it, nobody reads.
    pub(crate) fn dropped(&mut self, expression: &Expression) {
        let Expression::FunctionCall(call) = expression else {
            return;
        };
        let kind = call.expression.kind();
        let low = ["barecall", "baredelegatecall", "barestaticcall", "send"];
        let hole = if low.iter().any(|low| kind.calls(low)) {
            Hole::Call
        } else if kind.calls("external")
            && Hole::MOVES
                .iter()
                .any(|(name, takes)| call.names(name) && kind.gives_bool_for(takes))
        {
            Hole::Transfer
        } else {
            return;
        };
        self.hole(hole, call.src, &Origins::new());
    }

    pub(crate) fn call(&mut self, call: &'t Call) -> Origins {
        let points: Vec<Vec<Field>> = call
            .arguments
            .iter()
            .map(|given| self.pointed(given))
            .collect();
        let given: Vec<Origins> = call
            .arguments
            .iter()
            .map(|given| self.value(given))
            .collect();
        let mut all: Origins = given.iter().flatten().cloned().collect();
        if call.kind != CallKind::FunctionCall {
            return all;
        }
        let kind = call.expression.kind();
        let called = call.expression.called();
        if kind.calls("require") || kind.calls("assert") {
            if let (Some(on), Some(condition)) = (given.first(), call.arguments.first()) {
                self.condition(condition);
                self.check(on, call.src);
            }
            return Origins::new();
        }
        if kind.calls("blockhash") {
            all.insert(Origin::Chance);
            return all;
        }
        if kind.calls("keccak256") || kind.calls("sha256") {
            if all.contains(&Origin::Time) {
                all.insert(Origin::Chance);
            }
            if let Some(Expression::FunctionCall(packed)) = call.arguments.first()
                && packed.expression.kind().calls("abiencodepacked")
            {
                // Texts that the contract itself fixes can't be cut elsewhere by a caller.
                let given = packed.arguments.iter().filter(|given| {
                    given.kind().any_length()
                        && self.value(given).picked().next().is_some()
                });
                if given.count() > 1 {
                    self.hole(Hole::Packed, call.src, &Origins::new());
                }
            }
            return all;
        }
        if kind.calls("selfdestruct") {
            self.hole(Hole::End, call.src, &all);
            return all;
        }
        let of = match called {
            Expression::MemberAccess { expression, .. } => Some(&**expression),
            _ => None,
        };
        let is_super =
            matches!(of, Some(Expression::Identifier { name, .. }) if name == "super");
        self.pulls(call, of, kind, &given);
        if kind.calls("internal") || kind.calls("delegatecall") {
            let id = called.names().unwrap_or_default();
            let id = if is_super { id } else { self.contract.runs(id) };
            let Some(function) = self.code.function(id) else {
                return all;
            };
            let (mut given, mut points) = (given, points);
            if let Some(of) = of.filter(|_| kind.attached()) {
                points.insert(0, self.pointed(of));
                given.insert(0, self.value(of));
            }
            self.calls.push(call.src);
            let gave = self.runs(function, given, points);
            self.calls.pop();
            return gave;
        }
        if kind.calls("arraypush") || kind.calls("arraypop") {
            if let Some(of) = of {
                if kind.calls("arraypush") {
                    self.grows(of, &all);
                }
                self.write(of, &all, &[]);
            }
            return all;
        }
        let away = [
            "external",
            "barecall",
            "baredelegatecall",
            "barestaticcall",
            "send",
            "transfer",
        ];
        if away.iter().any(|away| kind.calls(away))
            && let Expression::MemberAccess { member_name, .. } = called
        {
            self.asks(member_name, call.src);
        }
        let target = self.value(&call.expression);
        if kind.calls("baredelegatecall") {
            let target = of.map(|of| self.value(of)).unwrap_or_default();
            if target.picked().next().is_some() {
                self.hole(Hole::Delegate, call.src, &target);
            }
        }
        all.extend(target);
        all
    }

    /// Looks at a call that moves tokens from an address: whether its caller names that.
    fn pulls(
        &mut self,
        call: &Call,
        of: Option<&Expression>,
        kind: &Kind,
        given: &[Origins],
    ) {
        let pulls = kind.calls("external") || kind.calls("internal");
        if !pulls || !Hole::PULLS.iter().any(|name| call.names(name)) {
            return;
        }
        // A library's function called by its own name takes the token first.
        let first = usize::from(of.is_some_and(|of| of.kind().names_contract()));
        let Some(from) = given.get(first).filter(|_| given.len() >= first + 3) else {
            return;
        };
        if from.picked().next().is_some() && !from.contains(&Origin::Caller) {
            let from = from.clone();
            self.hole(Hole::Pull, call.src, &from);
        }
    }
}

impl Call {
    /// Whether it calls a member `name`.
    fn names(&self, name: &str) -> bool {
        matches!(
            self.expression.called(),
            Expression::MemberAccess { member_name, .. } if member_name == name
        )
    }
}

impl Expression {
    /// Itself without the value and the gas that a call sends along.
    fn called(&self) -> &Expression {
        match self {
            Expression::FunctionCallOptions { expression, .. } => expression.called(),
            called => called,
        }
    }

    /// The declaration it names.
    fn names(&self) -> Option<Id> {
        match self {
            Expression::Identifier {
                referenced_declaration,
                ..
            }
            | Expression::MemberAccess {
                referenced_declaration,
                ..
            } => *referenced_declaration,
            _ => None,
        }
    }
}
