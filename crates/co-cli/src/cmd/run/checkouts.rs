//! What the settings that cargo reads for a checkout would have a light command start beside the toolchain.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
};

use co_core::Refusal;
use serde::{
    Deserialize,
    de::IgnoredAny,
};

/// The two names of a file of cargo's settings; cargo reads one of them in a folder.
const FILES: [&str; 2] = ["config.toml", "config"];
/// The beginnings of the variables by which the system's loader takes in a library.
const LOADERS: [&str; 2] = ["DYLD_", "LD_"];

/// The keys at the top of cargo's settings that start nothing in a light command and are not read here. A key that is neither
/// among them nor in [`Settings`] is refused, as a later cargo may start a program by it.
///
/// `net` alone has cargo start one: by `net.git-fetch-with-cli` the `git` of PATH fetches a dependency, the one that whoever
/// calls the command starts too. It passes, as the home above a checkout often sets it for all of them.
const HARMLESS: [&str; 16] = [
    "build",
    "cache",
    "cargo-new",
    "doc",
    "future-incompat-report",
    "http",
    "install",
    "net",
    "patch",
    "paths",
    "profile",
    "resolver",
    "source",
    "target",
    "term",
    "unstable",
];

/// What one file of cargo's settings says of programs and libraries. The toolchain's variables go before the wrappers,
/// the compiler and the flags that it names.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Settings {
    registry: Registry,
    registries: BTreeMap<String, Registry>,
    credential_alias: Option<IgnoredAny>,
    include: Option<IgnoredAny>,
    host: Option<IgnoredAny>,
    env: BTreeMap<String, IgnoredAny>,
    alias: BTreeMap<String, IgnoredAny>,
    #[serde(flatten)]
    others: BTreeMap<String, IgnoredAny>,
}

/// What they say of a registry.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Registry {
    credential_provider: Option<IgnoredAny>,
    global_credential_providers: Option<IgnoredAny>,
}

impl Settings {
    /// The first key by which cargo would start more than the toolchain, where it is called by `words`, a command as it is
    /// typed and its long name.
    fn starts(&self, words: &[&str]) -> Option<String> {
        let whole = [
            ("include", &self.include),
            ("host", &self.host),
            ("credential-alias", &self.credential_alias),
            (
                "registry.credential-provider",
                &self.registry.credential_provider,
            ),
            (
                "registry.global-credential-providers",
                &self.registry.global_credential_providers,
            ),
        ];
        let whole = whole
            .into_iter()
            .find_map(|(key, value)| value.is_some().then(|| key.to_owned()));
        let registry = || {
            let mut registries = self.registries.iter();
            let (name, _) = registries.find(|(_, r)| r.credential_provider.is_some())?;
            Some(format!("registries.{name}.credential-provider"))
        };
        let library = || {
            let is_loaders = |name: &&String| LOADERS.iter().any(|l| name.starts_with(l));
            Some(format!("env.{}", self.env.keys().find(is_loaders)?))
        };
        let alias = || {
            let word = words.iter().find(|word| self.alias.contains_key(**word))?;
            Some(format!("alias.{word}"))
        };
        whole.or_else(registry).or_else(library).or_else(alias)
    }

    /// The first key at the top that is neither read here nor [`HARMLESS`].
    fn unknown(&self) -> Option<&str> {
        let mut others = self.others.keys().map(String::as_str);
        others.find(|key| !HARMLESS.contains(key))
    }
}

/// The folder where cargo starts.
pub(crate) trait Checkout {
    /// Refuses `words`, cargo's command as it is typed and its long name, where a file of cargo's settings has it start more
    /// than the toolchain: one in the `.cargo` of this folder or of one above, or one in `cargo_home`.
    fn starts_no_more(&self, words: &[&str], cargo_home: &Path) -> Result<(), Refusal>;
}

impl Checkout for Path {
    fn starts_no_more(&self, words: &[&str], cargo_home: &Path) -> Result<(), Refusal> {
        let folders = self.ancestors().map(|folder| folder.join(".cargo"));
        let folders = folders.chain([cargo_home.to_owned()]);
        for file in folders.flat_map(|folder| FILES.map(|file| folder.join(file))) {
            // As cargo asks.
            if !file.exists() {
                continue;
            }
            let unread = |why: String| {
                Refusal::new(format!("co cargo: {}: {why}", file.display()))
            };
            let text =
                fs::read_to_string(&file).map_err(|error| unread(error.to_string()))?;
            let settings: Settings =
                toml::from_str(&text).map_err(|error| unread(error.to_string()))?;
            if let Some(key) = settings.starts(words) {
                return Err(unread(format!(
                    "`{key}` has cargo start more than the toolchain, and a light command starts that alone: leave it out"
                )));
            }
            if let Some(key) = settings.unknown() {
                return Err(unread(format!(
                    "co does not know whether `{key}` has cargo start more than the toolchain, and a light command starts \
                     that alone: leave it out"
                )));
            }
        }
        Ok(())
    }
}
