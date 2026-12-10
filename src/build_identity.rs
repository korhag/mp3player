//! Shared by the Cargo build script and the installed player's workspace check.

use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::Path;

pub const INPUTS: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "src",
    "assets",
    "scripts",
    "packaging",
];

pub fn fingerprint(root: &Path, manifest: &[u8]) -> io::Result<String> {
    let mut files = Vec::new();
    for input in INPUTS {
        collect_files(root, input, &mut files)?;
    }
    files.sort_unstable();
    let mut hash = Sha256::new();
    for name in files {
        let bytes = if name == "Cargo.toml" {
            Cow::Borrowed(manifest)
        } else {
            Cow::Owned(fs::read(root.join(&name)).map_err(|e| with_path(&name, e))?)
        };
        // Use repository-relative names and canonical Git text line endings on every platform.
        let mut file_hash = Sha256::new();
        if text_input(&name) && bytes.contains(&b'\r') {
            for line in bytes.split_inclusive(|&byte| byte == b'\n') {
                if let Some(text) = line.strip_suffix(b"\r\n") {
                    file_hash.update(text);
                    file_hash.update(b"\n");
                } else {
                    file_hash.update(line);
                }
            }
        } else {
            file_hash.update(bytes.as_ref());
        }
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_bytes());
        hash.update(file_hash.finalize());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn collect_files(root: &Path, name: &str, files: &mut Vec<String>) -> io::Result<()> {
    let path = root.join(name);
    let metadata = fs::symlink_metadata(&path).map_err(|e| with_path(name, e))?;
    if metadata.is_dir() {
        for item in fs::read_dir(path).map_err(|e| with_path(name, e))? {
            let item = item?;
            let filename = item.file_name().into_string().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Invalid filename in {name}"),
                )
            })?;
            collect_files(root, &format!("{name}/{filename}"), files)?;
        }
    } else if !name.starts_with("src/") || name.ends_with(".rs") {
        files.push(name.to_owned());
    }
    Ok(())
}

fn text_input(name: &str) -> bool {
    matches!(
        Path::new(name).extension().and_then(|ext| ext.to_str()),
        Some("rs" | "toml" | "lock" | "svg" | "ps1" | "cmd" | "sh" | "desktop")
    )
}

fn with_path(name: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{name}: {error}"))
}
