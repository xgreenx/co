//! The places of a Bash line that zsh reads another way than bash, and the line with them put right.
//!
//! - zsh takes the letter after `$NAME:` for a modifier, so `$REV:crates/a.rs` loses its `c`. It becomes
//!   `${REV}:crates/a.rs`.
//! - zsh expands an unquoted word starting with `=` as a command path, so `echo ====` and `[ "$a" == "$b" ]` fail. Where
//!   the text after `=` cannot be a command name, the leading `=` is escaped: `\====`, `\==`.
//! - zsh does not split a scalar variable's words in `for x in $LIST`, so a loop over a literal multi-word list set in
//!   the same line runs once with the whole string. It becomes `${=LIST}`.
//!
//! What may be meant as written stays: a lone modifier as in `$FILE:h`, a chain of them, command-like `=cmd` such as
//! `ls -l =git` or `=ls`, `==` and `=~` inside `[[ … ]]`, zsh process substitution `=(…)`, quoted `"$LIST"`, arrays,
//! command output, values with `~` or patterns, loops on lines naming `IFS` or variables set outside the line, text in
//! single quotes, in a heredoc, behind a backslash, in a comment, or handed to another program. A line that does not
//! read to its end stays whole.

use std::collections::BTreeMap;
use std::mem;
use std::ops::Range;

/// The letters zsh takes off after `$NAME:`, each a modifier.
const MODIFIERS: &str = "acehlqrstuAPQ";
/// The letters that repeat or spread the modifier after them.
const SPREADERS: &str = "Ffgw";
/// The programs that read an argument as code of their own.
const READERS: [&str; 16] = [
    "awk",
    "docker",
    "eval",
    "gawk",
    "jq",
    "kubectl",
    "mawk",
    "osascript",
    "parallel",
    "perl",
    "psql",
    "sed",
    "sqlite3",
    "ssh",
    "watch",
    "xargs",
];
/// The programs that read the argument after `-c`, `-e` or `-p` as code.
const INTERPRETERS: [&str; 10] = [
    "bash", "bun", "dash", "deno", "ksh", "node", "python", "ruby", "sh", "zsh",
];
/// What ends a simple command.
const ENDS: &str = ";|&\n()";
/// Keywords and command modifiers behind which the next word still stands in command position.
const PREFIXES: [&str; 14] = [
    "!",
    "builtin",
    "command",
    "do",
    "elif",
    "else",
    "exec",
    "if",
    "nocorrect",
    "noglob",
    "then",
    "time",
    "until",
    "while",
];
/// Builtins whose `NAME=value` arguments set shell variables.
const DECLARERS: [&str; 5] = ["declare", "export", "local", "readonly", "typeset"];
/// Builtins whose identifier arguments clear or overwrite shell variables with unknown values.
const MUTATORS: [&str; 2] = ["read", "unset"];

/// What zsh would have done to a place, one of the three kinds the module names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Form {
    /// The letter after `$NAME:` taken for a modifier.
    Modifier,
    /// A leading `=` taken for a command's path.
    Equals,
    /// A list in a variable not split into its words.
    Split,
}

impl Form {
    /// The mark of a conversation told of this kind: no rule's name, which holds no dot.
    pub fn mark(self) -> &'static str {
        match self {
            Form::Modifier => "misread.modifier",
            Form::Equals => "misread.equals",
            Form::Split => "misread.split",
        }
    }
}

/// One place put right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    /// Where it stands in the line.
    at: Range<usize>,
    /// What zsh would have done to it.
    pub form: Form,
    /// As the line spells it.
    pub written: String,
    /// As it runs.
    pub ran: String,
}

/// The places of a line that zsh misreads, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misread(Vec<Repair>);

impl Misread {
    /// What zsh surely misreads in `line`; empty when there is nothing, or the line does not read to its end.
    pub fn of(line: &str) -> Misread {
        let mut reader = Reader::new(line);
        if reader.code(Scope::Top).is_none() || !reader.heredocs.is_empty() {
            return Misread(Vec::new());
        }
        Misread(reader.repairs)
    }

    /// The places.
    pub fn repairs(&self) -> &[Repair] {
        &self.0
    }

    /// `line`, the one it was read from, with each place put right.
    pub fn put_right(&self, line: &str) -> String {
        let mut whole = line.to_owned();
        for repair in self.0.iter().rev() {
            whole.replace_range(repair.at.clone(), &repair.ran);
        }
        whole
    }
}

/// A heredoc whose body starts at the next line.
struct Heredoc {
    /// The line that ends it.
    end: String,
    /// Whether tabs before that line are dropped, as after `<<-`.
    tabs: bool,
}

/// What the line itself has put into a variable so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VarState {
    /// A literal string with at least two whitespace-separated words and no expansions.
    PlainWords,
    /// Anything else: an array, command output, one word, or an unknown value.
    Other,
}

/// Where a `for` loop's header stands in the current simple command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ForLoop {
    #[default]
    None,
    /// Saw `for`, waiting for the loop variable name.
    Name,
    /// Saw `for <name>`, waiting for `in`.
    AfterName,
    /// Saw `for <name> in`, reading the words the loop iterates over.
    In,
}

/// How the enclosing command list ends and whether it stays inside `[[ … ]]`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Top-level input, read to the end.
    Top,
    /// A subshell or `$(…)`, read to `)` with its own variable scope.
    Subshell,
    /// A parenthesized group inside `[[ … ]]`, read to `)`.
    CondGroup,
}

/// Whether a word is an array literal assignment such as `arr=(a b)`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WordForm {
    Plain,
    ArrayAssign,
}

/// Whether the current command runs unconditionally or only on failure behind `||`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RunFlow {
    Always,
    Fallback,
}

/// Whether a branch is a `case` block, and if so whether we are reading its pattern or an arm's body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseState {
    /// Not a `case` block (`if`, `for`, `while`, `until`).
    None,
    /// Reading a `case` subject or pattern alternatives up to `)` or `esac`.
    Pattern,
    /// Reading a `case` arm's commands after `)`.
    Body,
}

/// Snapshot of variables across arms of a conditional or loop (`if`, `case`, `for`, `while`, `until`).
struct Branch {
    /// Variables before the construct opened.
    before: BTreeMap<String, VarState>,
    /// Variables demoted from `PlainWords` to `Other` in any arm seen so far.
    demoted: Vec<String>,
    /// State of a `case` block, or [`CaseState::None`] for other constructs.
    case: CaseState,
}

impl Branch {
    /// Records every variable that was `PlainWords` before the construct and is no longer `PlainWords` in `vars`.
    fn note_demoted(&mut self, vars: &BTreeMap<String, VarState>) {
        for (name, state) in &self.before {
            if *state == VarState::PlainWords
                && vars.get(name) != Some(&VarState::PlainWords)
                && !self.demoted.contains(name)
            {
                self.demoted.push(name.clone());
            }
        }
    }

    /// Rebuilds `vars` from `before` with every demoted variable marked `Other`.
    fn restored(&self) -> BTreeMap<String, VarState> {
        let mut vars = self.before.clone();
        for name in &self.demoted {
            vars.insert(name.clone(), VarState::Other);
        }
        vars
    }
}

/// The simple command being read.
#[derive(Debug, Default)]
pub(crate) struct Simple {
    /// Its words so far, quotes included.
    pub(crate) words: Vec<String>,
    /// Where each of them ends in the line.
    pub(crate) ends: Vec<usize>,
    /// The command word once seen; none while still at prefixes or leading assignments.
    command: Option<String>,
    /// Leading `NAME=value` assignments before any command word.
    assignments: Vec<(String, VarState)>,
    /// Whether a declarer command (`typeset`, `local`, `declare`) got an array flag (`-a` or `-A`).
    array_flag: bool,
    /// Whether a `set` command got `-A` (zsh array assignment `set -A name …`).
    set_array: bool,
    /// Where a `for` loop's header stands.
    for_loop: ForLoop,
    /// Loop variable of a `for <name> in …` header, demoted once the header ends.
    loop_var: Option<String>,
}

impl Simple {
    /// Whether the next word stands in command position.
    fn in_command_pos(&self) -> bool {
        self.command.is_none()
    }

    /// Whether the current command is a variable-declaring builtin.
    fn is_declarer(&self) -> bool {
        self.command.as_deref().is_some_and(|cmd| DECLARERS.contains(&cmd))
    }

    /// Whether an assignment word here sets a shell variable (standalone or argument to a declarer).
    fn in_assign_pos(&self) -> bool {
        self.command.is_none() || self.is_declarer()
    }

    /// Whether an argument of it is another program's code.
    fn hands_on(&self) -> bool {
        let mut interpreter = false;
        self.words.iter().any(|word| {
            let program = word.rsplit('/').next().unwrap_or(word);
            let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            interpreter |= INTERPRETERS.contains(&program);
            let short = word.starts_with('-') && !word.starts_with("--");
            READERS.contains(&program) || interpreter && short && word.contains(['c', 'e', 'p'])
        })
    }

    /// Commits standalone assignments and loop-variable demotions when this simple command ends.
    fn finish(&mut self, vars: &mut BTreeMap<String, VarState>, flow: RunFlow) {
        if let Some(name) = self.loop_var.take() {
            vars.insert(name, VarState::Other);
        }
        if self.command.is_none() {
            for (name, state) in self.assignments.drain(..) {
                let effective = match flow {
                    RunFlow::Fallback => VarState::Other,
                    RunFlow::Always => state,
                };
                vars.insert(name, effective);
            }
        }
    }

    /// Advances the command's state for `word`, updating `vars` for declarers and mutators.
    fn record(&mut self, word: &str, form: WordForm, vars: &mut BTreeMap<String, VarState>, flow: RunFlow) {
        match self.for_loop {
            ForLoop::Name => {
                if is_ident(word) {
                    self.loop_var = Some(word.to_owned());
                    self.for_loop = ForLoop::AfterName;
                } else {
                    self.for_loop = ForLoop::None;
                }
            }
            ForLoop::AfterName => {
                self.for_loop = match word == "in" {
                    true => ForLoop::In,
                    false => ForLoop::None,
                };
            }
            ForLoop::In | ForLoop::None => {}
        }

        if self.command.is_none() {
            if word == "for" {
                self.command = Some(word.to_owned());
                self.for_loop = ForLoop::Name;
            } else if PREFIXES.contains(&word) {
                // Stay in command position for the command behind the prefix.
            } else if let Some((name, op_end, is_append)) = split_assignment(word) {
                let state = if form == WordForm::ArrayAssign || is_append {
                    VarState::Other
                } else {
                    plain_words(&word[op_end..])
                };
                self.assignments.push((name.to_owned(), state));
            } else {
                self.command = Some(word.to_owned());
            }
        } else if self.is_declarer() {
            let short = word.starts_with('-') && !word.starts_with("--");
            if short && word.contains(['a', 'A']) {
                self.array_flag = true;
            } else if let Some((name, op_end, is_append)) = split_assignment(word) {
                let state =
                    if form == WordForm::ArrayAssign || is_append || self.array_flag || flow == RunFlow::Fallback {
                        VarState::Other
                    } else {
                        plain_words(&word[op_end..])
                    };
                vars.insert(name.to_owned(), state);
            } else if self.array_flag && is_ident(word) {
                vars.insert(word.to_owned(), VarState::Other);
            }
        } else if self.command.as_deref().is_some_and(|cmd| MUTATORS.contains(&cmd)) {
            if is_ident(word) {
                vars.insert(word.to_owned(), VarState::Other);
            }
        } else if self.command.as_deref() == Some("set") {
            if word == "-A" {
                self.set_array = true;
            } else if self.set_array && is_ident(word) {
                vars.insert(word.to_owned(), VarState::Other);
                self.set_array = false;
            }
        }

        self.words.push(word.to_owned());
    }
}

/// Reads a line as zsh does, as far as quotes, substitutions and comments go. Each step answers none where the line does
/// not read.
struct Reader<'l> {
    line: &'l str,
    at: usize,
    heredocs: Vec<Heredoc>,
    repairs: Vec<Repair>,
    vars: BTreeMap<String, VarState>,
    branches: Vec<Branch>,
    /// The simple commands read to their end, a substitution's before the one that holds it.
    commands: Vec<Simple>,
}

impl Simple {
    /// The simple commands of `line`, those of its substitutions too; none where it does not read to its end.
    pub(crate) fn all(line: &str) -> Vec<Simple> {
        let mut reader = Reader::new(line);
        if reader.code(Scope::Top).is_none() || !reader.heredocs.is_empty() {
            return Vec::new();
        }
        reader.commands
    }
}

impl<'l> Reader<'l> {
    fn new(line: &'l str) -> Reader<'l> {
        Reader {
            line,
            at: 0,
            heredocs: Vec::new(),
            repairs: Vec::new(),
            vars: BTreeMap::new(),
            branches: Vec::new(),
            commands: Vec::new(),
        }
    }

    fn rest(&self) -> &'l str {
        &self.line[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip(&mut self, c: char) {
        self.at += c.len_utf8();
    }

    /// Goes past the next `end`.
    fn past(&mut self, end: &str) -> Option<()> {
        self.at += self.rest().find(end)? + end.len();
        Some(())
    }

    /// Goes past a backslash and what it holds.
    fn escaped(&mut self) -> Option<()> {
        self.at += 1;
        let held = self.peek()?;
        self.skip(held);
        Some(())
    }

    /// Reads commands according to `scope`.
    fn code(&mut self, scope: Scope) -> Option<()> {
        let close = match scope {
            Scope::Top => None,
            Scope::Subshell | Scope::CondGroup => Some(')'),
        };
        let mut in_cond = scope == Scope::CondGroup;
        let mut simple = Simple::default();
        let mut after_redir = false;
        let mut flow = RunFlow::Always;
        loop {
            let Some(c) = self.peek() else {
                simple.finish(&mut self.vars, flow);
                self.commands.push(simple);
                return (close.is_none() && !in_cond).then_some(());
            };
            if Some(c) == close {
                simple.finish(&mut self.vars, flow);
                self.skip(c);
                self.commands.push(simple);
                return (scope == Scope::CondGroup || !in_cond).then_some(());
            }
            match c {
                '\n' => {
                    simple.finish(&mut self.vars, flow);
                    self.at += 1;
                    self.bodies()?;
                    self.commands.push(mem::take(&mut simple));
                    after_redir = false;
                    flow = RunFlow::Always;
                }
                '(' => {
                    simple.finish(&mut self.vars, flow);
                    let child = match in_cond {
                        true => Scope::CondGroup,
                        false => Scope::Subshell,
                    };
                    self.nested(child)?;
                    self.commands.push(mem::take(&mut simple));
                    after_redir = false;
                }
                '&' if self.rest().starts_with("&>") => {
                    self.at += 2;
                    after_redir = true;
                }
                '|' if self.rest().starts_with("||") => {
                    simple.finish(&mut self.vars, flow);
                    self.at += 2;
                    self.commands.push(mem::take(&mut simple));
                    after_redir = false;
                    flow = RunFlow::Fallback;
                }
                ';' if self.rest().starts_with(";;") => {
                    simple.finish(&mut self.vars, flow);
                    self.at += 2;
                    if let Some(branch) = self.branches.last_mut().filter(|branch| branch.case != CaseState::None) {
                        branch.note_demoted(&self.vars);
                        self.vars = branch.restored();
                        branch.case = CaseState::Pattern;
                    }
                    self.commands.push(mem::take(&mut simple));
                    after_redir = false;
                    flow = RunFlow::Always;
                }
                _ if ENDS.contains(c) => {
                    simple.finish(&mut self.vars, flow);
                    let resets_flow = matches!(c, ';' | '\n');
                    if c == ')'
                        && let Some(branch) = self.branches.last_mut()
                        && branch.case == CaseState::Pattern
                    {
                        branch.case = CaseState::Body;
                    }
                    self.at += 1;
                    self.commands.push(mem::take(&mut simple));
                    after_redir = false;
                    if resets_flow {
                        flow = RunFlow::Always;
                    }
                }
                _ if c.is_whitespace() => self.skip(c),
                '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                '<' if self.rest().starts_with("<<<") => {
                    self.at += 3;
                    after_redir = true;
                }
                '<' if self.rest().starts_with("<<") => self.heredoc()?,
                // `>&` and `>|` go on with the command.
                '<' | '>' => {
                    self.at += 1;
                    self.taken(|c| "<>&|!".contains(c));
                    // `<(` and `>(` are process substitutions, not redirection targets.
                    after_redir = self.peek() != Some('(');
                }
                _ => {
                    let from = self.at;
                    let before = self.repairs.len();
                    let form = self.word(&simple)?;
                    let to = self.at;
                    let word = &self.line[from..to];
                    // The patterns of a `case` close brackets nothing opened.
                    if word == "case" && close.is_some() {
                        return None;
                    }
                    let in_case_pattern = self
                        .branches
                        .last()
                        .is_some_and(|branch| branch.case == CaseState::Pattern);
                    let cmd_pos = !after_redir && simple.in_command_pos() && !in_case_pattern;
                    if cmd_pos && word == "[[" {
                        in_cond = true;
                    } else if in_cond && word == "]]" {
                        in_cond = false;
                    }
                    if !simple.hands_on() {
                        if (after_redir || !cmd_pos) && needs_equals_escape(word, in_cond) {
                            self.repair_equals(from, to, before);
                        }
                        if !after_redir
                            && !in_case_pattern
                            && simple.in_assign_pos()
                            && form != WordForm::ArrayAssign
                            && let Some((_, op_end, _)) = split_assignment(word)
                        {
                            let rhs_from = from + op_end;
                            if needs_equals_escape(&self.line[rhs_from..to], false) {
                                self.repair_equals(rhs_from, to, before);
                            }
                        }
                        if !after_redir
                            && simple.for_loop == ForLoop::In
                            && let Some(name) = bare_variable(word)
                            && self.vars.get(name) == Some(&VarState::PlainWords)
                            && !self.line.contains("IFS")
                        {
                            self.repairs.push(Repair {
                                at: from..to,
                                form: Form::Split,
                                written: word.to_owned(),
                                ran: format!("${{={name}}}"),
                            });
                        }
                    }
                    if after_redir {
                        after_redir = false;
                        simple.words.push(word.to_owned());
                    } else if in_case_pattern {
                        if word == "esac" {
                            self.step_branch(word);
                        }
                        simple.words.push(word.to_owned());
                    } else {
                        if cmd_pos {
                            self.step_branch(word);
                        }
                        simple.record(word, form, &mut self.vars, flow);
                    }
                    simple.ends.push(to);
                }
            }
        }
    }

    /// Updates control-flow branch snapshots for a keyword in command position.
    fn step_branch(&mut self, word: &str) {
        match word {
            "if" | "for" | "while" | "until" | "case" => {
                self.branches.push(Branch {
                    before: self.vars.clone(),
                    demoted: Vec::new(),
                    case: match word == "case" {
                        true => CaseState::Pattern,
                        false => CaseState::None,
                    },
                });
            }
            "elif" | "else" => {
                if let Some(branch) = self.branches.last_mut() {
                    branch.note_demoted(&self.vars);
                    self.vars = branch.restored();
                }
            }
            "fi" | "esac" | "done" => {
                if let Some(mut branch) = self.branches.pop() {
                    branch.note_demoted(&self.vars);
                    self.vars = branch.restored();
                }
            }
            _ => {}
        }
    }

    /// Inserts an escape before the leading `=` at `eq_from`, keeping repairs sorted and disjoint.
    fn repair_equals(&mut self, eq_from: usize, word_to: usize, before: usize) {
        let end = match self.repairs.get(before) {
            None => word_to,
            Some(first) => {
                let prefix = &self.line[eq_from..first.at.start];
                let stop = prefix.find(['$', '"', '\'', '`', '\\']).unwrap_or(prefix.len());
                eq_from + stop.max(1)
            }
        };
        let written = self.line[eq_from..end].to_owned();
        let ran = format!("\\{written}");
        self.repairs.insert(
            before,
            Repair {
                at: eq_from..end,
                form: Form::Equals,
                written,
                ran,
            },
        );
    }

    /// Reads a subshell or conditional group, or goes past an arithmetic one.
    fn nested(&mut self, scope: Scope) -> Option<()> {
        if self.rest().starts_with("((") {
            return self.arithmetic();
        }
        // `(#i)` is a pattern's flag, no comment.
        if self.rest().starts_with("(#") {
            return None;
        }
        self.at += 1;
        if scope == Scope::Subshell {
            let saved_vars = self.vars.clone();
            let saved_branches = mem::take(&mut self.branches);
            let done = self.code(Scope::Subshell);
            self.vars = saved_vars;
            self.branches = saved_branches;
            return done;
        }
        self.code(scope)
    }

    /// Goes past `((…))`, which must end as it began.
    fn arithmetic(&mut self) -> Option<()> {
        let mut open = 0_usize;
        loop {
            let c = self.peek()?;
            match c {
                '(' => open += 1,
                ')' => open -= 1,
                '\'' | '"' | '`' | '\n' | '\\' => return None,
                _ => {}
            }
            if open == 1 && c == ')' && !self.rest().starts_with("))") {
                return None;
            }
            self.skip(c);
            if open == 0 {
                return Some(());
            }
        }
    }

    /// Reads one word of `simple`, quotes and substitutions within it. Answers whether the word is an array literal
    /// assignment such as `arr=(a b)`.
    fn word(&mut self, simple: &Simple) -> Option<WordForm> {
        let start = self.at;
        let mut form = WordForm::Plain;
        while let Some(c) = self.peek() {
            match c {
                '(' => {
                    let prefix = &self.line[start..self.at];
                    if simple.in_assign_pos()
                        && split_assignment(prefix).is_some_and(|(_, op_end, _)| op_end == prefix.len())
                    {
                        form = WordForm::ArrayAssign;
                        self.at += 1;
                        self.array_items(simple)?;
                    } else {
                        // A function's `name()`, process substitution `=(…)`, or a pattern's brackets.
                        self.nested(Scope::Subshell)?;
                    }
                }
                _ if c.is_whitespace() || ENDS.contains(c) || c == '<' || c == '>' => break,
                '\\' => self.escaped()?,
                '\'' => {
                    self.at += 1;
                    self.past("'")?;
                }
                '"' => {
                    self.at += 1;
                    self.double(simple)?;
                }
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, false)?,
                _ => self.skip(c),
            }
        }
        Some(form)
    }

    /// Reads the value words inside an array literal `NAME=( … )` up to its closing `)`.
    fn array_items(&mut self, simple: &Simple) -> Option<()> {
        loop {
            match self.peek()? {
                ')' => {
                    self.at += 1;
                    return Some(());
                }
                '\n' => {
                    self.at += 1;
                    self.bodies()?;
                }
                '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                c if c.is_whitespace() => self.skip(c),
                _ => {
                    let from = self.at;
                    let before = self.repairs.len();
                    self.word(simple)?;
                    let to = self.at;
                    if !simple.hands_on() && needs_equals_escape(&self.line[from..to], false) {
                        self.repair_equals(from, to, before);
                    }
                }
            }
        }
    }

    /// Reads on to the closing double quote.
    fn double(&mut self, simple: &Simple) -> Option<()> {
        loop {
            match self.peek()? {
                '"' => {
                    self.at += 1;
                    return Some(());
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, true)?,
                // A heredoc's body would start inside the quotes.
                '\n' if !self.heredocs.is_empty() => return None,
                c => self.skip(c),
            }
        }
    }

    /// Goes past a command in backquotes.
    fn backquoted(&mut self) -> Option<()> {
        self.at += 1;
        loop {
            match self.peek()? {
                '`' => {
                    self.at += 1;
                    return Some(());
                }
                '\\' => self.escaped()?,
                c => self.skip(c),
            }
        }
    }

    /// Reads what a `$` starts, and notes a variable that loses the letter after its colon.
    fn dollar(&mut self, simple: &Simple, quoted: bool) -> Option<()> {
        let from = self.at;
        self.at += 1;
        match self.peek() {
            Some('(') if self.rest().starts_with("((") => self.arithmetic(),
            Some('(') => self.nested(Scope::Subshell),
            Some('{') => {
                self.at += 1;
                self.braced(simple)
            }
            Some('\'') if !quoted => {
                self.at += 1;
                loop {
                    match self.peek()? {
                        '\'' => {
                            self.at += 1;
                            return Some(());
                        }
                        '\\' => self.escaped()?,
                        c => self.skip(c),
                    }
                }
            }
            Some('$') => {
                self.at += 1;
                Some(())
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let name = self.taken(|c| c.is_ascii_alphanumeric() || c == '_');
                if let Some(after) = self.rest().strip_prefix(':') {
                    let letters = &after[..after.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(after.len())];
                    if eaten(letters) && !simple.hands_on() {
                        let to = self.at + 1 + letters.len();
                        self.repairs.push(Repair {
                            at: from..to,
                            form: Form::Modifier,
                            written: self.line[from..to].to_owned(),
                            ran: format!("${{{name}}}:{letters}"),
                        });
                    }
                }
                Some(())
            }
            _ => Some(()),
        }
    }

    /// Goes past the characters `held` takes, and answers them.
    fn taken(&mut self, held: impl Fn(char) -> bool) -> &'l str {
        let rest = self.rest();
        let taken = &rest[..rest.find(|c| !held(c)).unwrap_or(rest.len())];
        self.at += taken.len();
        taken
    }

    /// Reads on to the brace that closes `${`. A single quote in there means one thing in quotes and another outside.
    fn braced(&mut self, simple: &Simple) -> Option<()> {
        loop {
            match self.peek()? {
                '}' => {
                    self.at += 1;
                    return Some(());
                }
                '\'' => return None,
                '"' => {
                    self.at += 1;
                    self.double(simple)?;
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, true)?,
                c => self.skip(c),
            }
        }
    }

    /// Notes the heredoc a `<<` opens.
    fn heredoc(&mut self) -> Option<()> {
        self.at += 2;
        let tabs = self.rest().starts_with('-');
        if tabs {
            self.at += 1;
        }
        self.taken(|c| c == ' ' || c == '\t');
        let word = self.taken(|c| !c.is_whitespace() && !ENDS.contains(c) && c != '<' && c != '>');
        let end = word.replace(['\'', '"', '\\'], "");
        if end.is_empty() || end.contains(['$', '`']) {
            return None;
        }
        self.heredocs.push(Heredoc { end, tabs });
        Some(())
    }

    /// Goes past the bodies of the heredocs the line before opened.
    fn bodies(&mut self) -> Option<()> {
        for heredoc in mem::take(&mut self.heredocs) {
            loop {
                let rest = self.rest();
                if rest.is_empty() {
                    return None;
                }
                let text = rest.split('\n').next().unwrap_or(rest);
                let last = text.len() == rest.len();
                let ends = if heredoc.tabs {
                    text.trim_start_matches('\t')
                } else {
                    text
                } == heredoc.end;
                // The line end after the last body stays, as it ends the command too.
                self.at += text.len() + usize::from(!last);
                if ends {
                    break;
                }
            }
        }
        Some(())
    }
}

/// Whether zsh takes the first of `letters`, the ones after `$NAME:`, though more follow than a modifier has.
fn eaten(letters: &str) -> bool {
    let mut each = letters.chars();
    match (each.next(), each.next(), each.next()) {
        (Some(first), Some(_), _) if MODIFIERS.contains(first) => true,
        (Some(first), Some(second), Some(_)) => SPREADERS.contains(first) && MODIFIERS.contains(second),
        _ => false,
    }
}

/// Whether `word` is a valid shell variable identifier.
fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Splits `NAME=value` or `NAME+=value` into `(name, rhs_start, is_append)`.
fn split_assignment(word: &str) -> Option<(&str, usize, bool)> {
    let eq = word.find('=')?;
    let (name, is_append) = match word[..eq].strip_suffix('+') {
        Some(name) => (name, true),
        None => (&word[..eq], false),
    };
    is_ident(name).then_some((name, eq + 1, is_append))
}

/// Whether `rest` (the text after a leading `=`) could be meant as a command name in `$PATH`.
fn may_be_command_name(rest: &str) -> bool {
    let mut chars = rest.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))
}

/// Whether `word` starts with an unquoted `=` that zsh expands and that cannot be meant as a command lookup or
/// conditional operator.
fn needs_equals_escape(word: &str, in_cond: bool) -> bool {
    let Some(rest) = word.strip_prefix('=') else {
        return false;
    };
    if rest.is_empty() || rest.starts_with('(') {
        return false;
    }
    if in_cond && matches!(word, "==" | "=~") {
        return false;
    }
    !may_be_command_name(rest)
}

/// The variable name if `word` is an unquoted bare `$NAME` or `${NAME}`.
fn bare_variable(word: &str) -> Option<&str> {
    let rest = word.strip_prefix('$')?;
    let name = match rest.strip_prefix('{') {
        Some(braced) => braced.strip_suffix('}')?,
        None => rest,
    };
    is_ident(name).then_some(name)
}

/// Whether an assignment's right-hand side `rhs` is a single-line quoted literal containing at least two
/// whitespace-separated words and no quotes, escapes, expansions, `~`, patterns or shell operators.
fn plain_words(rhs: &str) -> VarState {
    let mut chars = rhs.chars();
    let quote = match chars.next() {
        Some(q @ ('\'' | '"')) => q,
        _ => return VarState::Other,
    };
    let mut words = 0_usize;
    let mut in_word = false;
    loop {
        match chars.next() {
            Some(c) if c == quote => break,
            Some(' ' | '\t') => in_word = false,
            Some(
                '\'' | '"' | '\\' | '$' | '`' | '\n' | '\r' | ';' | '|' | '&' | '(' | ')' | '<' | '>' | '#' | '~' | '*'
                | '?' | '[',
            )
            | None => return VarState::Other,
            Some(_) => {
                if !in_word {
                    in_word = true;
                    words += 1;
                }
            }
        }
    }
    match chars.next().is_none() && words >= 2 {
        true => VarState::PlainWords,
        false => VarState::Other,
    }
}
