//! How clap and serde write a name of the code for whoever types it.

use heck::{
    ToKebabCase as _,
    ToLowerCamelCase as _,
    ToShoutySnakeCase as _,
    ToSnakeCase as _,
    ToUpperCamelCase as _,
};

/// How clap writes the names of a type.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum ClapCase {
    #[default]
    Kebab,
    Snake,
    UpperSnake,
    Pascal,
    Camel,
    /// Its words together, in small letters.
    Lower,
    /// The same in capitals.
    Upper,
    Verbatim,
}

impl From<&str> for ClapCase {
    /// The one that `rename_all` names. clap passes over capitals, `-` and `_` there, and the word `case`.
    fn from(given: &str) -> ClapCase {
        let given = given.replace(['-', '_'], "").to_lowercase();
        match given.strip_suffix("case").unwrap_or(&given) {
            "camel" => ClapCase::Camel,
            "pascal" => ClapCase::Pascal,
            "screamingsnake" => ClapCase::UpperSnake,
            "snake" => ClapCase::Snake,
            "lower" => ClapCase::Lower,
            "upper" => ClapCase::Upper,
            "verbatim" => ClapCase::Verbatim,
            _ => ClapCase::Kebab,
        }
    }
}

impl ClapCase {
    /// `name` by the crate that clap itself takes.
    pub(crate) fn write(self, name: &str) -> String {
        match self {
            ClapCase::Kebab => name.to_kebab_case(),
            ClapCase::Snake => name.to_snake_case(),
            ClapCase::UpperSnake => name.to_shouty_snake_case(),
            ClapCase::Pascal => name.to_upper_camel_case(),
            ClapCase::Camel => name.to_lower_camel_case(),
            ClapCase::Lower => name.to_snake_case().replace('_', ""),
            ClapCase::Upper => name.to_shouty_snake_case().replace('_', ""),
            ClapCase::Verbatim => name.to_owned(),
        }
    }
}

/// How serde writes the names of a type.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum SerdeCase {
    #[default]
    AsIs,
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    UpperSnake,
    Kebab,
    UpperKebab,
}

impl From<&str> for SerdeCase {
    fn from(given: &str) -> SerdeCase {
        match given {
            "lowercase" => SerdeCase::Lower,
            "UPPERCASE" => SerdeCase::Upper,
            "PascalCase" => SerdeCase::Pascal,
            "camelCase" => SerdeCase::Camel,
            "snake_case" => SerdeCase::Snake,
            "SCREAMING_SNAKE_CASE" => SerdeCase::UpperSnake,
            "kebab-case" => SerdeCase::Kebab,
            "SCREAMING-KEBAB-CASE" => SerdeCase::UpperKebab,
            _ => SerdeCase::AsIs,
        }
    }
}

impl SerdeCase {
    /// The field `name`, whose words serde takes to end at each `_`.
    pub(crate) fn field(self, name: &str) -> String {
        match self {
            SerdeCase::AsIs | SerdeCase::Lower | SerdeCase::Snake => name.to_owned(),
            SerdeCase::Upper | SerdeCase::UpperSnake => name.to_ascii_uppercase(),
            SerdeCase::Pascal => name
                .split('_')
                .map(|word| with_first(word, char::to_ascii_uppercase))
                .collect(),
            SerdeCase::Camel => {
                with_first(&SerdeCase::Pascal.field(name), char::to_ascii_lowercase)
            }
            SerdeCase::Kebab => name.replace('_', "-"),
            SerdeCase::UpperKebab => name.to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// The variant `name`, where serde takes each capital to begin a word.
    pub(crate) fn variant(self, name: &str) -> String {
        match self {
            SerdeCase::AsIs | SerdeCase::Pascal => name.to_owned(),
            SerdeCase::Lower => name.to_ascii_lowercase(),
            SerdeCase::Upper => name.to_ascii_uppercase(),
            SerdeCase::Camel => with_first(name, char::to_ascii_lowercase),
            SerdeCase::Snake => {
                let mut words = String::new();
                for (at, letter) in name.char_indices() {
                    if at > 0 && letter.is_uppercase() {
                        words.push('_');
                    }
                    words.push(letter.to_ascii_lowercase());
                }
                words
            }
            SerdeCase::UpperSnake => SerdeCase::Snake.variant(name).to_ascii_uppercase(),
            SerdeCase::Kebab => SerdeCase::Snake.variant(name).replace('_', "-"),
            SerdeCase::UpperKebab => {
                SerdeCase::UpperSnake.variant(name).replace('_', "-")
            }
        }
    }
}

/// `word` with `written` of its first letter.
fn with_first(word: &str, written: fn(&char) -> char) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|first| written(&first));
    first.into_iter().chain(letters).collect()
}
