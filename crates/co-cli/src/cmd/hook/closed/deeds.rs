//! What one command of a line does with the files and the names it is given, and which commands it starts.

use std::{
    iter,
    mem,
};

use co_usage::shell::{
    Ran,
    Then,
};

use super::{
    Beside,
    DEEPEST,
    FILE_FIRST,
    HANDED,
    LISTERS,
    REMOVERS,
    SETTERS,
    STARTERS,
    Search,
    TAKERS,
    counts,
    find::RUNNERS,
};
use crate::cmd::hook::heard::{
    Asked as _,
    SHELLS,
    is_interpreter,
};

/// What a command does with files.
pub(crate) trait Deeds: Sized {
    /// Whether it takes names of files from what is written to it, to open them: not where it hands them to a program
    /// that shows names alone, as `xargs -n 1 basename` does.
    fn opens_named(&self) -> bool;

    /// Whether it deletes files: itself, or by a program that it starts, as a `find` does on what it finds.
    fn deletes(&self) -> bool;

    /// Whether the names that it deletes can't be followed: by a variable that another names, or a text run as a line.
    fn hides_names(&self) -> bool;

    /// Whether it prints the name of each file it measures, as `du -a` does.
    fn measures_each(&self) -> bool;

    /// Whether what is written to it ends there: a `wc` alone behind the pipe, which opens no file.
    fn tallies(&self) -> bool;

    /// The line that it is, where it stands in quotes as one word, as in `watch 'grep x notes'`.
    fn in_quotes(&self) -> Option<String>;

    /// The command that it starts, past each program between them, as `grep` of `sudo timeout 5 grep`; none where it is
    /// none of [`STARTERS`] or names no command. An option in the program's place is one of a word read past, as in
    /// `time -p grep`.
    fn started_by(&self) -> Option<Ran>;

    /// The commands that it, an `xargs` or a `parallel`, starts on the names written to it.
    fn started_on_names(&self) -> Vec<Ran>;

    /// The commands that it, a `find`, starts itself on what it finds, as an `xargs` starts one on the names it gets.
    fn started_on_found(&self) -> Vec<Ran>;

    /// Whether it goes through the folders among its arguments. The names it gets may be all of them, as those of
    /// `xargs rm -r`.
    fn goes_through(&self) -> bool;

    /// The same with the folder `path` among its arguments: twice, since the last one of a copy is where it goes.
    fn on_folder(&self, path: &str) -> Ran;

    /// The shells and interpreters that it starts, as `timeout 5 bash -c …` does: [`DEEPEST`] at most.
    fn handed_on(&self) -> Vec<Ran>;

    /// The command that it starts, whose program is its argument `at`.
    fn started_at(&self, at: usize) -> Ran;
}

impl Deeds for Ran {
    fn opens_named(&self) -> bool {
        let lists = |started: Ran| LISTERS.contains(&started.program.as_str());
        TAKERS.contains(&self.program.as_str())
            && (self.program == "read" || !self.started_by().is_some_and(lists))
    }

    fn deletes(&self) -> bool {
        let alone = |ran: &Ran| {
            let started = ran.started_by();
            [Some(ran), started.as_ref()]
                .into_iter()
                .flatten()
                .any(|ran| REMOVERS.contains(&ran.program.as_str()))
        };
        // A script may name its program by what it is given.
        let in_script = |ran: &Ran| {
            let script = ran.script().map(|script| Ran::all(&ran.args[script]));
            script.is_some_and(|script| {
                script
                    .iter()
                    .any(|ran| alone(ran) || ran.program.starts_with('$'))
            })
        };
        let removes = |ran: &Ran| {
            alone(ran)
                || in_script(ran)
                || ran.started_by().as_ref().is_some_and(in_script)
        };
        let found = || {
            let runs = (1..self.args.len())
                .filter(|at| RUNNERS.contains(&self.args[at - 1].as_str()));
            self.args.iter().any(|arg| arg == "-delete")
                || runs.map(|at| self.started_at(at)).any(|ran| removes(&ran))
        };
        removes(self) || self.program == "find" && found()
    }

    fn hides_names(&self) -> bool {
        let of_another = |arg: &String| arg.contains("${!") || arg.contains("${(");
        let removes =
            |word: &str| REMOVERS.contains(&word.rsplit('/').next().unwrap_or_default());
        match self.program == "eval" {
            true => self
                .args
                .iter()
                .flat_map(|arg| arg.split_whitespace())
                .any(removes),
            false => self.deletes() && self.args.iter().any(of_another),
        }
    }

    fn measures_each(&self) -> bool {
        let each = |arg: &String| {
            arg == "--all"
                || arg.starts_with('-') && !arg.starts_with("--") && arg.contains('a')
        };
        self.program == "du" && self.args.iter().any(each)
    }

    fn tallies(&self) -> bool {
        let short = |arg: &String| {
            let letters = arg.strip_prefix('-');
            letters
                .is_some_and(|letters| letters.chars().all(|c| c.is_ascii_alphabetic()))
        };
        self.program == "wc"
            && self.leads
            && self.from.is_empty()
            && self.into.is_empty()
            && self.args.iter().all(short)
    }

    fn in_quotes(&self) -> Option<String> {
        let words = iter::once(&self.spelled).chain(&self.args);
        let line = || words.map(String::as_str).collect::<Vec<_>>().join(" ");
        self.spelled.contains(char::is_whitespace).then(line)
    }

    fn started_by(&self) -> Option<Ran> {
        let mut program = self.program.as_str();
        let mut at = None;
        let mut before = "";
        let mut file = FILE_FIRST.contains(&program);
        for (place, arg) in self.args.iter().enumerate() {
            let starter = STARTERS.iter().find(|(name, _)| *name == program);
            let valued = starter.map(|(_, valued)| *valued);
            let Some(valued) = valued.or(program.starts_with('-').then_some("")) else {
                break;
            };
            let option = mem::replace(&mut before, arg);
            let short = option.len() == 2
                && option.starts_with('-')
                && option.ends_with(|c| valued.contains(c));
            if short
                || HANDED.contains(&option)
                || arg.starts_with('-')
                || mem::take(&mut file)
            {
                continue;
            }
            // Any other with a blank in it is a line in quotes.
            let sets = arg.contains('=')
                && (SETTERS.contains(&program) || !arg.contains(char::is_whitespace));
            if sets || counts(arg) {
                continue;
            }
            at = Some(place);
            program = arg.rsplit('/').next().unwrap_or_default();
            file = FILE_FIRST.contains(&program);
        }
        at.map(|at| Ran {
            then: self.then,
            ..self.started_at(at)
        })
    }

    fn started_on_names(&self) -> Vec<Ran> {
        let Some(started) = self
            .started_by()
            .filter(|_| matches!(self.program.as_str(), "parallel" | "xargs"))
        else {
            return Vec::new();
        };
        match started.script() {
            Some(script) => Ran::all(&started.args[script]),
            None => started
                .in_quotes()
                .map_or_else(|| vec![started], |line| Ran::all(&line)),
        }
    }

    fn started_on_found(&self) -> Vec<Ran> {
        let runs = |at: &usize| RUNNERS.contains(&self.args[*at].as_str());
        let started = (0..self.args.len()).filter(runs).flat_map(|at| {
            let words = self.args[at + 1..].iter();
            let words = words.take_while(|word| !matches!(word.as_str(), ";" | "+"));
            Ran {
                program: "xargs".to_owned(),
                args: words.filter(|word| *word != "{}").cloned().collect(),
                ..self.clone()
            }
            .started_on_names()
        });
        started.collect()
    }

    fn goes_through(&self) -> bool {
        Search::of(&self.on_folder("."), Beside::default()).is_some()
    }

    fn on_folder(&self, path: &str) -> Ran {
        let mut on = self.clone();
        on.args.extend([path.to_owned(), path.to_owned()]);
        on
    }

    fn handed_on(&self) -> Vec<Ran> {
        let program = |at: usize| self.args[at].rsplit('/').next().unwrap_or_default();
        let runs =
            |at: &usize| is_interpreter(program(*at)) || SHELLS.contains(&program(*at));
        (0..self.args.len())
            .filter(runs)
            .take(DEEPEST)
            .map(|at| self.started_at(at))
            .collect()
    }

    fn started_at(&self, at: usize) -> Ran {
        Ran {
            set: Vec::new(),
            program: self.args[at]
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned(),
            spelled: self.args[at].clone(),
            args: self.args[at + 1..].to_vec(),
            into: Vec::new(),
            from: Vec::new(),
            then: Then::Other,
            leads: false,
        }
    }
}
