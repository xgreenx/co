//! What is said to a program on its standard input: all at once, or in a talk, each part by what it answered.

use std::{
    fmt,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    process::{
        Child,
        ChildStdin,
        ChildStdout,
    },
    sync::Arc,
};

/// What is said next to a program that answers while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Say {
    /// This, which it answers with so many lines more.
    Ask(Vec<u8>, usize),
    /// This as the last: its standard input ends.
    Last(Vec<u8>),
}

/// Tells what is said next by all that the program answered so far.
type Next = dyn Fn(&[u8]) -> Say + Send + Sync;

/// What a program reads on its standard input. It can hold a credential, so its debug text gives its length alone.
#[derive(Clone)]
pub(crate) struct Said(Way);

/// How it is said.
#[derive(Clone)]
enum Way {
    Whole(Vec<u8>),
    Talk(Arc<Next>),
}

impl From<Vec<u8>> for Said {
    fn from(input: Vec<u8>) -> Said {
        Said(Way::Whole(input))
    }
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Way::Whole(input) => write!(f, "Input({} bytes)", input.len()),
            Way::Talk(_) => f.write_str("Talk"),
        }
    }
}

impl PartialEq for Said {
    fn eq(&self, other: &Said) -> bool {
        match (&self.0, &other.0) {
            (Way::Whole(one), Way::Whole(other)) => one == other,
            (Way::Talk(one), Way::Talk(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

impl Eq for Said {}

impl Said {
    /// A talk: `next` tells what is said by all that the program answered so far, first by nothing.
    pub(crate) fn talk(next: impl Fn(&[u8]) -> Say + Send + Sync + 'static) -> Said {
        Said(Way::Talk(Arc::new(next)))
    }

    /// What says it to `child`, whose pipes it takes: its standard input, and for a talk its standard output, which it
    /// then gives whole. A child that ends early closes the pipe: the write's error says nothing more.
    pub(crate) fn to(
        self,
        child: &mut Child,
    ) -> impl FnOnce() -> Option<Vec<u8>> + Send + 'static {
        let stdin = child.stdin.take();
        let stdout = match self.0 {
            Way::Whole(_) => None,
            Way::Talk(_) => child.stdout.take(),
        };
        move || match self.0 {
            Way::Whole(input) => {
                drop(stdin?.write_all(&input));
                None
            }
            Way::Talk(next) => Some(Said::hold(&*next, stdin?, stdout?)),
        }
    }

    /// Holds a talk to the end of the program's output, which is given whole. One that ends early is told nothing more.
    fn hold(next: &Next, mut stdin: ChildStdin, stdout: ChildStdout) -> Vec<u8> {
        let (mut stdout, mut heard) = (BufReader::new(stdout), Vec::new());
        let mut said =
            |text: &[u8]| stdin.write_all(text).and_then(|()| stdin.flush()).is_ok();
        loop {
            let (text, lines) = match next(&heard) {
                Say::Ask(text, lines) => (text, lines),
                Say::Last(text) => {
                    said(&text);
                    break;
                }
            };
            let mut answers = |_| {
                stdout
                    .read_until(b'\n', &mut heard)
                    .is_ok_and(|read| read > 0)
            };
            if !said(&text) || !(0..lines).all(&mut answers) {
                break;
            }
        }
        drop(stdin);
        // A read error ends the output where it stopped.
        drop(stdout.read_to_end(&mut heard));
        heard
    }
}
