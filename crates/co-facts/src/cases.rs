//! How serde writes a name of the code.

/// How serde writes the names of a type.
#[derive(Clone, Copy, Debug, Default)]
pub enum SerdeCase {
    /// As the code has them.
    #[default]
    AsIs,
    /// `lowercase`.
    Lower,
    /// `UPPERCASE`.
    Upper,
    /// `PascalCase`.
    Pascal,
    /// `camelCase`.
    Camel,
    /// `snake_case`.
    Snake,
    /// `SCREAMING_SNAKE_CASE`.
    UpperSnake,
    /// `kebab-case`.
    Kebab,
    /// `SCREAMING-KEBAB-CASE`.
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
    pub fn field(self, name: &str) -> String {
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
    pub fn variant(self, name: &str) -> String {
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
