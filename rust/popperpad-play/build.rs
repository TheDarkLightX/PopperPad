//! Puts every file of the web page into the program, with its address and its type.
//!
//! The table is made when the program is built, so no address that a request names is ever looked up on a disk.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=build.rs");
    let home = env::var_os("CARGO_MANIFEST_DIR").expect("cargo names the crate's folder");
    let mut found = Vec::new();
    collect(&PathBuf::from(home).join("web"), "", &mut found);
    found.sort();
    let mut table = String::from("&[\n");
    for (address, file) in &found {
        let kind = kind_of(file);
        writeln!(table, "({address:?}, {kind:?}, include_bytes!({file:?})),").expect("a string");
    }
    table.push(']');
    let out = env::var_os("OUT_DIR").expect("cargo names a folder for this");
    fs::write(PathBuf::from(out).join("files.rs"), table).expect("the table can be written");
}

/// Files whose names begin with a dot belong to somebody's editor or system.
fn collect(folder: &Path, address: &str, found: &mut Vec<(String, PathBuf)>) {
    let entries = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", folder.display()));
    for entry in entries {
        let path = entry.expect("an entry of a folder").path();
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.unwrap_or_else(|| panic!("{} has a strange name", path.display()));
        if name.starts_with('.') {
            continue;
        }
        // An address is compared letter by letter, so it must need no escapes.
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        assert!(name.chars().all(plain), "{name} would need escapes");
        let address = format!("{address}/{name}");
        if path.is_dir() {
            collect(&path, &address, found);
        } else if address == "/index.html" {
            found.push(("/".to_owned(), path));
        } else {
            found.push((address, path));
        }
    }
}

fn kind_of(file: &Path) -> &'static str {
    match file.extension().and_then(|end| end.to_str()) {
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("txt") => "text/plain; charset=utf-8",
        Some("woff2") => "font/woff2",
        _ => panic!("say in build.rs what type of file {} is", file.display()),
    }
}
