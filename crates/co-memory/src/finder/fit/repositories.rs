//! The repositories that the work is in, by the paths, names and links in its steps: the folder that a conversation stands in is
//! often that of another one. A text that holds for others alone is left out.

use std::{
    collections::BTreeSet,
    mem,
};

use co_core::{
    Globs,
    Repo,
    company::REPOSITORY,
};
use co_session::last::{
    Last,
    LastSteps,
};

use super::{
    Helpers,
    Look,
    Readable,
    situations::CutJson as _,
};
use crate::finder::About;

/// The tool whose input is a shell command.
const SHELL: &str = "Bash";
/// What begins a whole path: the root, or the home as a shell writes it.
const ROOTS: [&str; 4] = ["/", "~/", "$HOME/", "${HOME}/"];

/// Words that may name files, folders and repositories.
trait Names {
    fn parts(&self) -> impl Iterator<Item = &str>;
    fn paths(&self) -> impl Iterator<Item = &str>;
    fn given(&self) -> impl Iterator<Item = &str>;
    fn repositories(&self) -> impl Iterator<Item = Repo>;
}

impl Names for str {
    /// What stands in it between blanks, quotes and signs that no name holds.
    fn parts(&self) -> impl Iterator<Item = &str> {
        let parts = self.split(|sign: char| {
            sign.is_whitespace() || "'\"`=:;,|&<>()[]#@".contains(sign)
        });
        parts.filter(|part| !part.is_empty())
    }

    /// Its whole paths.
    fn paths(&self) -> impl Iterator<Item = &str> {
        let parts = self.parts();
        parts.filter(|part| ROOTS.iter().any(|root| part.starts_with(root)))
    }

    /// Those that its shell commands give to their programs. A program itself is run from anywhere.
    fn given(&self) -> impl Iterator<Item = &str> {
        let commands = self.split([';', '|', '&', '(', '`', '\n']);
        commands.flat_map(|command| {
            let program = command.parts().next().map(str::as_ptr);
            let paths = command.paths();
            paths.filter(move |path| Some(path.as_ptr()) != program)
        })
    }

    /// Each `owner/name` in it, and the repository of each link and each call to GitHub. A folder and a file in it read as one too.
    fn repositories(&self) -> impl Iterator<Item = Repo> {
        self.parts().filter_map(|part| {
            let link = part.split_once("github.com/").map(|(_, path)| path);
            let path = link.unwrap_or(part);
            let called = path.trim_start_matches('/').strip_prefix("repos/");
            let mut names = called.unwrap_or(path).split('/');
            let (owner, name) = (names.next()?, names.next()?);
            if link.or(called).is_none() && names.next().is_some() {
                return None;
            }
            let name = name.trim_end_matches('.');
            let name = name.strip_suffix(".git").unwrap_or(name);
            format!("{owner}/{name}").parse().ok()
        })
    }
}

/// What a step says, and where its paths stand.
struct Told {
    words: Vec<String>,
    /// Whether they are shell commands.
    runs: bool,
}

impl Told {
    fn by_call(tool: &str, input: &str) -> Told {
        Told {
            words: input.values(),
            runs: tool == SHELL,
        }
    }

    fn repositories(&self, helpers: &dyn Helpers) -> BTreeSet<Repo> {
        let words = || self.words.iter().map(String::as_str);
        let paths: BTreeSet<&str> = match self.runs {
            true => words().flat_map(Names::given).collect(),
            false => words().flat_map(Names::paths).collect(),
        };
        let by_path = paths
            .into_iter()
            .filter_map(|path| helpers.repository(path));
        by_path
            .chain(words().flat_map(Names::repositories))
            .collect()
    }
}

impl Readable {
    /// Where it holds; none where nobody said it, or where what they said is no glob.
    fn bounds(&self) -> Option<Globs> {
        let named = Some(&self.text.repositories).filter(|named| !named.is_empty());
        named.and_then(|named| Globs::new(named.clone()).ok())
    }
}

impl Look {
    /// The repositories that the step and the `last` ones before it name, by themselves or by a file, as far as `bounds`, those of the
    /// texts, know them, with that of the folder that the work stands in. Empty where they name none, and at a prompt that names
    /// none itself: it often begins other work.
    fn repositories(
        &self,
        helpers: &dyn Helpers,
        last: &LastSteps,
        bounds: &[Option<Globs>],
    ) -> BTreeSet<Repo> {
        // One that no text names may be a fork or a copy of one that they do, or a folder with a file.
        let known = |told: Told| {
            let mut named = told.repositories(helpers);
            named.retain(|one| {
                let mut bounds = bounds.iter().flatten();
                bounds.any(|bounds| bounds.holds(one.as_str()))
            });
            named
        };
        // The company's own holds the records of all work, whichever repository that is in.
        let tells =
            |named: &BTreeSet<Repo>| named.iter().any(|one| one.as_str() != REPOSITORY);
        let mut named = known(match &self.about {
            About::Call { tool, input, .. } => Told::by_call(tool, input),
            About::Prompt(words) | About::Words(words) | About::Review(words) => Told {
                words: vec![words.clone()],
                runs: false,
            },
        });
        if matches!(self.about, About::Prompt(_)) && !tells(&named) {
            return BTreeSet::new();
        }
        for step in &last.steps {
            if let Last::Called { tool, input } = step {
                named.extend(known(Told::by_call(tool, input)));
            }
        }
        if !tells(&named) {
            return BTreeSet::new();
        }
        let folder = last.folder.as_deref();
        named.extend(folder.and_then(|folder| helpers.repository(folder)));
        named
    }

    /// Leaves out the texts that hold for repositories that the work is not in, so that they take no place of others; how many.
    pub(crate) fn leaves_elsewhere(
        &mut self,
        helpers: &dyn Helpers,
        last: &LastSteps,
    ) -> usize {
        let bounds: Vec<Option<Globs>> =
            self.texts.iter().map(Readable::bounds).collect();
        let repositories = self.repositories(helpers, last, &bounds);
        if repositories.is_empty() {
            return 0;
        }
        let all = self.texts.len();
        let texts = mem::take(&mut self.texts).into_iter().zip(bounds);
        let here = texts.filter(|(_, bounds)| {
            bounds.as_ref().is_none_or(|bounds| {
                repositories.iter().any(|one| bounds.holds(one.as_str()))
            })
        });
        self.texts = here.map(|(text, _)| text).collect();
        all - self.texts.len()
    }
}
