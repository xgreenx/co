//! The words of a gh command after its verb, as gh's flag parser reads them.

/// The words after a verb, and which of its flags take a value.
#[derive(Clone, Copy)]
pub(crate) struct Flags<'a> {
    /// The words.
    pub words: &'a [String],
    /// The long flags that take a value.
    pub valued: &'a [&'a str],
    /// The short ones, each a letter.
    pub valued_short: &'a str,
}

/// One thing that the words give.
#[derive(Clone, Copy)]
enum Given<'a> {
    /// A long flag, dashes included, with its value.
    Long(&'a str, Option<&'a str>),
    /// A short flag, alone or in a run such as `-df`, with its value.
    Short(char, Option<&'a str>),
    /// A word that is no flag.
    Word(&'a str),
}

impl<'a> Flags<'a> {
    /// What a flag without a value takes for off after a `=`.
    const OFF: [&'static str; 6] = ["0", "f", "F", "false", "FALSE", "False"];

    /// Everything the words give, in their order. A flag that takes a value takes the next word where none is attached,
    /// whatever it looks like, and after `--` every word is one.
    fn given(self) -> Vec<Given<'a>> {
        let mut given = Vec::new();
        let mut words = self.words.iter().map(String::as_str);
        while let Some(word) = words.next() {
            if word == "--" {
                given.extend(words.by_ref().map(Given::Word));
            } else if word.starts_with("--") {
                let (name, value) = match word.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (word, None),
                };
                let value = match self.valued.contains(&name) {
                    true => value.or_else(|| words.next()),
                    false => value,
                };
                given.push(Given::Long(name, value));
            } else if let Some(run) = word.strip_prefix('-').filter(|run| !run.is_empty())
            {
                given.extend(self.short(run, &mut words));
            } else {
                given.push(Given::Word(word));
            }
        }
        given
    }

    /// The short flags of `run`, such as the `df` of `-df`: one that takes a value takes the rest of the run, else the next
    /// of `words`, and ends it, as a `=` does.
    fn short(
        self,
        run: &'a str,
        words: &mut impl Iterator<Item = &'a str>,
    ) -> Vec<Given<'a>> {
        let mut given = Vec::new();
        for (at, flag) in run.char_indices() {
            let rest = &run[at + flag.len_utf8()..];
            let attached = rest.strip_prefix('=');
            if self.valued_short.contains(flag) {
                let value = (!rest.is_empty()).then(|| attached.unwrap_or(rest));
                given.push(Given::Short(flag, value.or_else(|| words.next())));
                break;
            }
            given.push(Given::Short(flag, attached));
            if attached.is_some() {
                break;
            }
        }
        given
    }

    /// The value of each time that `long` or `short` is given, none where it has none.
    fn values(
        self,
        long: &str,
        short: Option<char>,
    ) -> impl DoubleEndedIterator<Item = Option<&'a str>> {
        let given = self
            .given()
            .into_iter()
            .filter_map(move |given| match given {
                Given::Long(name, value) => (name == long).then_some(value),
                Given::Short(flag, value) => (Some(flag) == short).then_some(value),
                Given::Word(_) => None,
            });
        given.collect::<Vec<_>>().into_iter()
    }

    /// Whether the flag without a value `long`, or `short`, is on: the last counts where it is given twice, as gh takes it.
    pub(crate) fn has(self, long: &str, short: Option<char>) -> bool {
        let last = self.values(long, short).next_back();
        last.is_some_and(|value| value.is_none_or(|value| !Flags::OFF.contains(&value)))
    }

    /// The value of `long` or `short`, the last where it is given twice, as gh takes it.
    pub(crate) fn value(self, long: &str, short: char) -> Option<&'a str> {
        self.values(long, Some(short)).next_back().flatten()
    }

    /// The first word that is neither a flag nor a flag's value.
    pub(crate) fn first_word(self) -> Option<&'a str> {
        self.given().into_iter().find_map(|given| match given {
            Given::Word(word) => Some(word),
            Given::Long(..) | Given::Short(..) => None,
        })
    }
}
