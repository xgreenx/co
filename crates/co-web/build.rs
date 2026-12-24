//! Writes the list of the page's files from the folder `web`: each style, script and picture in it, and `index.html` as `/`.

use std::env;
use std::ffi::OsStr;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The folders in `web` that hold no file of the page: its tests, and what the tools leave behind.
const APART: [&str; 4] = ["node_modules", "playwright-report", "test-results", "tests"];

fn main() -> io::Result<()> {
    let crate_folder = env::var_os("CARGO_MANIFEST_DIR").ok_or_else(|| io::Error::other("no CARGO_MANIFEST_DIR"))?;
    let out = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("no OUT_DIR"))?;
    let web = fs::canonicalize(PathBuf::from(crate_folder).join("../../web"))?;
    println!("cargo::rerun-if-changed={}", web.display());
    let mut files = Vec::new();
    let mut folders = vec![web.clone()];
    while let Some(folder) = folders.pop() {
        for found in fs::read_dir(&folder)? {
            let path = found?.path();
            let apart = path.file_name().is_some_and(|name| {
                name.as_encoded_bytes().starts_with(b".") || folder == web && APART.iter().any(|apart| name == *apart)
            });
            if apart {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut list = String::from("&[\n");
    for file in &files {
        if let Some(kind) = kind(file)? {
            let path = served(&web, file)?;
            writeln!(
                list,
                "File {{ path: {path:?}, kind: Kind::{kind}, body: include_bytes!({file:?}) }},"
            )
            .map_err(io::Error::other)?;
        }
    }
    list.push_str("]\n");
    fs::write(PathBuf::from(out).join("files.rs"), list)
}

/// The kind of a file of the page; none for its types and for the settings of its tools. An ending that has no kind
/// yet stops the build, since the browser would be told nothing true about it.
fn kind(file: &Path) -> io::Result<Option<&'static str>> {
    match file.extension().and_then(OsStr::to_str) {
        Some("html") => Ok(Some("Html")),
        Some("css") => Ok(Some("Css")),
        Some("js") => Ok(Some("Js")),
        Some("webp") => Ok(Some("Webp")),
        Some("ts" | "json") => Ok(None),
        _ => Err(io::Error::other(format!(
            "{}: the page's server knows no kind for this ending",
            file.display()
        ))),
    }
}

/// The path a browser asks for.
fn served(web: &Path, file: &Path) -> io::Result<String> {
    let path = file.strip_prefix(web).map_err(io::Error::other)?;
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::other(format!("{}: a name that is no text", file.display())))?;
    Ok(match path {
        "index.html" => "/".to_owned(),
        path => format!("/{path}"),
    })
}
