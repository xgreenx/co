//! `recall.toml`: the company's own texts that `co recall` searches.

use std::{
    fs,
    io,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
};
use serde::Deserialize;

/// The file's name in the build folder.
const FILE: &str = "recall.toml";

/// `recall.toml`: files of the checkout, and folders whose Markdown files count.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecallFile {
    guides: Vec<String>,
}

/// One of the company's own texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guide {
    /// Its path in the checkout, `docs/org.md`.
    pub file: String,
    /// What it says.
    pub text: String,
}

impl Guide {
    /// The texts that `recall.toml` in `build` lists; none without the file.
    pub fn all(build: &Build) -> Result<Vec<Guide>, ConfigError> {
        let listed: RecallFile = build.read_if_there(FILE)?.unwrap_or_default();
        Ok(listed.read(&build.checkout()))
    }

    /// The places of `recall.toml` in `build` that hold no text.
    pub fn missing(build: &Build) -> Result<Vec<String>, ConfigError> {
        let listed: RecallFile = build.read_if_there(FILE)?.unwrap_or_default();
        let checkout = build.checkout();
        let empty = |place: &String| {
            let files = markdown(&checkout, place).unwrap_or_default();
            !files.iter().any(|file| checkout.join(file).is_file())
        };
        Ok(listed.guides.into_iter().filter(empty).collect())
    }
}

impl RecallFile {
    /// The listed texts under `checkout`, a folder's by name. One that does not read is left out with a warning, so a
    /// renamed file takes only itself from the search.
    fn read(&self, checkout: &Path) -> Vec<Guide> {
        let mut guides = Vec::new();
        for listed in &self.guides {
            let files = markdown(checkout, listed).unwrap_or_else(|error| {
                tracing::warn!(%listed, %error, "co recall: a folder of recall.toml was not read");
                Vec::new()
            });
            for file in files {
                match fs::read_to_string(checkout.join(&file)) {
                    Ok(text) => guides.push(Guide { file, text }),
                    Err(error) => {
                        tracing::warn!(%file, %error, "co recall: a file of recall.toml was not read")
                    }
                }
            }
        }
        guides
    }
}

/// The files `listed` names: the Markdown files right in it when it is a folder, sorted, else itself. `./docs/` names
/// them as `docs` does.
fn markdown(checkout: &Path, listed: &str) -> io::Result<Vec<String>> {
    let named = Path::new(listed)
        .components()
        .filter(|part| *part != Component::CurDir);
    let listed: PathBuf = named.collect();
    let path = checkout.join(&listed);
    if !path.is_dir() {
        return Ok(vec![listed.display().to_string()]);
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(path)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.ends_with(".md") {
            files.push(listed.join(name).display().to_string());
        }
    }
    files.sort();
    Ok(files)
}
