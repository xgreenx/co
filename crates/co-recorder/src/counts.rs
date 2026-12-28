//! The counters that a program left, in the form of LLVM's raw profile.

use std::collections::BTreeSet;

/// The first word of such a file.
const MAGIC: u64 = 0xff_6c_70_72_6f_66_72_81;
/// The forms that are read, as `InstrProfData.inc` of LLVM has them: a new compiler may bring another one.
const FORMS: [Form; 2] = [
    // LLVM 22.
    Form {
        version: 10,
        head: 16,
        delta: 10,
        function: 64,
        counters: 48,
    },
    // LLVM 23.
    Form {
        version: 11,
        head: 19,
        delta: 13,
        function: 72,
        counters: 56,
    },
];
/// The bytes of a word.
const WORD: usize = 8;

/// Where a version of the form has what is read here.
struct Form {
    version: u64,
    /// The words of the head.
    head: usize,
    /// The word of the head that says how far the counters stood from the functions.
    delta: usize,
    /// The bytes of what stands for a function.
    function: usize,
    /// Where in them the number of its counters stands.
    counters: usize,
}

/// Why the counts of a program do not read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CountsError {
    /// It has another form.
    #[error("no raw profile that is read here begins with {0:x} {1:x}")]
    Form(u64, u64),
    /// It ends too early.
    #[error("the raw profile is cut off")]
    Cut,
}

/// The words and numbers of a file, the lowest byte first.
pub(crate) trait Numbers {
    /// The word at the byte `at`.
    fn word(&self, at: usize) -> Option<u64>;

    /// The number of four bytes at the byte `at`.
    fn half(&self, at: usize) -> Option<u32>;
}

impl Numbers for [u8] {
    fn word(&self, at: usize) -> Option<u64> {
        let bytes = self.get(at..)?.first_chunk()?;
        Some(u64::from_le_bytes(*bytes))
    }

    fn half(&self, at: usize) -> Option<u32> {
        let bytes = self.get(at..)?.first_chunk()?;
        Some(u32::from_le_bytes(*bytes))
    }
}

/// The counters of one program.
pub struct Counts<'r>(pub &'r [u8]);

impl Counts<'_> {
    /// The functions that ran, each by the digest of its symbol. A program that was killed before it began left an empty file
    /// or an empty head, and ran none.
    pub fn ran(&self) -> Result<BTreeSet<u64>, CountsError> {
        let Counts(raw) = self;
        let head = FORMS.iter().map(|form| form.head * WORD).max();
        if raw
            .iter()
            .take(head.unwrap_or_default())
            .all(|byte| *byte == 0)
        {
            return Ok(BTreeSet::new());
        }
        let head = |word: usize| raw.word(word * WORD).ok_or(CountsError::Cut);
        let (magic, version) = (head(0)?, head(1)?);
        let form = FORMS.iter().find(|form| form.version == version & 0xffff);
        let form = form.filter(|_| magic == MAGIC);
        let form = form.ok_or(CountsError::Form(magic, version))?;
        let size = |word: usize| {
            head(word)
                .and_then(|size| usize::try_from(size).map_err(|_| CountsError::Cut))
        };
        let (ids, functions, padding) = (size(2)?, size(3)?, size(4)?);
        let delta = head(form.delta)?;
        let first = form.head * WORD + ids;
        let counters = first + functions * form.function + padding;
        let mut ran = BTreeSet::new();
        for own in (0..functions).map(|number| number * form.function) {
            let at = first + own;
            let name = raw.word(at).ok_or(CountsError::Cut)?;
            // Where its counters stand is told from its own place, as both stood in the program.
            let place = raw.word(at + 2 * WORD).ok_or(CountsError::Cut)?;
            let place = place.wrapping_sub(delta).wrapping_add(own as u64);
            let place = usize::try_from(place).map_err(|_| CountsError::Cut)?;
            let many = raw.half(at + form.counters).ok_or(CountsError::Cut)? as usize;
            let own = counters
                .checked_add(place)
                .and_then(|from| raw.get(from..from.checked_add(many * WORD)?))
                .ok_or(CountsError::Cut)?;
            if own.iter().any(|byte| *byte != 0) {
                ran.insert(name);
            }
        }
        Ok(ran)
    }
}
