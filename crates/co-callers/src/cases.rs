//! How clap writes a name of the code for whoever types it.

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
