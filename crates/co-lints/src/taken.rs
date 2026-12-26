//! What a function takes first: an object, or plain data.

use crate::foreign::Foreign;
use syn::{
    GenericArgument,
    Ident,
    PathArguments,
    ReturnType,
    Type,
};

/// The types of the standard library and of common crates that hold plain data: a text, a number, a list, a moment.
const PLAIN: [&str; 61] = [
    "Address",
    "B256",
    "BTreeMap",
    "BTreeSet",
    "BinaryHeap",
    "Bytes",
    "CStr",
    "CString",
    "Cow",
    "Date",
    "DateTime",
    "Duration",
    "FixedBytes",
    "HashMap",
    "HashSet",
    "I256",
    "IndexMap",
    "IndexSet",
    "Instant",
    "IpAddr",
    "Ipv4Addr",
    "Ipv6Addr",
    "NaiveDate",
    "NaiveDateTime",
    "NonZeroU32",
    "NonZeroU64",
    "NonZeroUsize",
    "OffsetDateTime",
    "Ordering",
    "OsStr",
    "OsString",
    "Path",
    "PathBuf",
    "Pubkey",
    "Range",
    "RangeInclusive",
    "Result",
    "SignedDuration",
    "SocketAddr",
    "String",
    "SystemTime",
    "Timestamp",
    "TokenStream",
    "U256",
    "Uri",
    "Url",
    "Uuid",
    "Vec",
    "VecDeque",
    "Zoned",
    "bool",
    "char",
    "f32",
    "f64",
    "i128",
    "i16",
    "i32",
    "i64",
    "i8",
    "isize",
    "str",
];
/// The plain numbers without a sign.
const NUMBERS: [&str; 6] = ["u128", "u16", "u32", "u64", "u8", "usize"];
/// What holds one value of another type, which is what the function takes.
const AROUND: [&str; 8] = [
    "Arc",
    "Box",
    "MutexGuard",
    "Option",
    "Pin",
    "Rc",
    "RwLockReadGuard",
    "RwLockWriteGuard",
];

/// The object that a function takes first.
pub(crate) struct Taken {
    /// The type's name.
    pub(crate) name: String,
    /// Whether the function borrows it.
    pub(crate) lent: bool,
}

impl Taken {
    /// That of a parameter of type `ty`; none for plain data, for a list, and for what a trait or one of `generics` stands
    /// for. `foreign` names more plain data of the file.
    pub(crate) fn of(ty: &Type, generics: &[&Ident], foreign: &Foreign) -> Option<Taken> {
        match ty {
            Type::Reference(reference) => Taken::of(&reference.elem, generics, foreign)
                .map(|taken| Taken {
                    lent: true,
                    ..taken
                }),
            Type::Paren(inner) => Taken::of(&inner.elem, generics, foreign),
            Type::Group(inner) => Taken::of(&inner.elem, generics, foreign),
            Type::Path(path) if path.qself.is_none() => {
                let last = path.path.segments.last()?;
                let first = path.path.segments.first()?;
                if generics.contains(&&first.ident) {
                    return None;
                }
                let is = |names: &[&str]| names.iter().any(|name| last.ident == name);
                if is(&AROUND) {
                    let PathArguments::AngleBracketed(inner) = &last.arguments else {
                        return None;
                    };
                    return inner.args.iter().find_map(|argument| match argument {
                        GenericArgument::Type(inner) => {
                            Taken::of(inner, generics, foreign)
                        }
                        _ => None,
                    });
                }
                (!is(&PLAIN) && !is(&NUMBERS) && !foreign.holds(&path.path)).then(|| {
                    Taken {
                        name: last.ident.to_string(),
                        lent: false,
                    }
                })
            }
            _ => None,
        }
    }

    /// Whether a function with this `output` gives something other than plain data or nothing.
    pub(crate) fn made(output: &ReturnType, foreign: &Foreign) -> bool {
        match output {
            ReturnType::Default => false,
            ReturnType::Type(_, ty) => Taken::makes(ty, foreign),
        }
    }

    fn makes(ty: &Type, foreign: &Foreign) -> bool {
        match ty {
            Type::Tuple(tuple) => tuple.elems.iter().any(|ty| Taken::makes(ty, foreign)),
            Type::Array(array) => Taken::makes(&array.elem, foreign),
            Type::ImplTrait(_) | Type::TraitObject(_) => true,
            Type::Path(path) => path.path.segments.last().is_some_and(|last| {
                let PathArguments::AngleBracketed(inner) = &last.arguments else {
                    return Taken::of(ty, &[], foreign).is_some();
                };
                let first = inner.args.iter().find_map(|argument| match argument {
                    GenericArgument::Type(inner) => Some(inner),
                    _ => None,
                });
                Taken::of(ty, &[], foreign).is_some()
                    || first.is_some_and(|ty| Taken::makes(ty, foreign))
            }),
            _ => false,
        }
    }
}
