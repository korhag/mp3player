//! Detect changes to the workspace used to build the running player.

#[path = "build_identity.rs"]
mod build_identity;

use crate::config;
use semver::Version;
use std::fs;
use std::path::Path;
#[cfg(not(windows))]
use std::{
    io,
    process::{Command, Stdio},
};

pub const BUILD_FINGERPRINT: &str = env!("SOUNDKEEP_BUILD_FINGERPRINT");

pub fn source_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub source_version: String,
    pub source_fingerprint: String,
    pub notes: String,
}

pub fn check_workspace() -> Result<Option<Offer>, String> {
    check_at(source_root(), config::VERSION, BUILD_FINGERPRINT)
}

fn check_at(
    root: &Path,
    running_version: &str,
    running_fingerprint: &str,
) -> Result<Option<Offer>, String> {
    let manifest = fs::read_to_string(root.join("Cargo.toml")).map_err(|error| {
        format!(
            "Could not read the Soundkeep workspace at {}: {error}",
            root.display()
        )
    })?;
    let parsed = manifest
        .parse::<toml::Table>()
        .map_err(|error| format!("Invalid Cargo.toml: {error}"))?;
    let package = parsed
        .get("package")
        .and_then(toml::Value::as_table)
        .filter(|package| package.get("name").and_then(toml::Value::as_str) == Some("soundkeep"))
        .ok_or("The workspace Cargo.toml does not describe Soundkeep.")?;
    let source_version = package
        .get("version")
        .and_then(toml::Value::as_str)
        .ok_or("No Soundkeep version in the workspace Cargo.toml.")?;
    let version = Version::parse(source_version)
        .map_err(|error| format!("Invalid workspace version: {error}"))?;
    let running = Version::parse(running_version)
        .map_err(|error| format!("Invalid installed version: {error}"))?;
    let precedence = version.cmp_precedence(&running);
    if precedence.is_lt() {
        return Ok(None);
    }
    let source_fingerprint = build_identity::fingerprint(root, manifest.as_bytes())
        .map_err(|error| format!("Could not check the workspace files: {error}"))?;
    if precedence.is_eq() && source_fingerprint == running_fingerprint {
        return Ok(None);
    }
    let changelog = fs::read_to_string(root.join("CHANGELOG.md")).unwrap_or_default();
    let notes = if precedence.is_eq() {
        release_notes(&changelog, "Unreleased")
    } else {
        release_notes(&changelog, source_version)
    };
    Ok(Some(Offer {
        source_version: source_version.to_owned(),
        source_fingerprint,
        notes,
    }))
}

fn release_notes(changelog: &str, version: &str) -> String {
    let heading = format!("## [{version}]");
    let mut lines = changelog
        .lines()
        .skip_while(|line| !line.starts_with(&heading));
    lines.next();
    lines
        .take_while(|line| !line.starts_with("## "))
        .map(|line| match line.strip_prefix("- ") {
            Some(bullet) => format!("• {bullet}"),
            None => line.trim_start_matches("### ").to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

#[cfg(not(windows))]
pub fn launch_installer() -> io::Result<()> {
    let script = source_root().join("scripts/install.sh");
    if !script.is_file() {
        return Err(io::Error::other("installer script is missing"));
    }
    launch_unix(&script)
}

#[cfg(not(windows))]
fn launch_unix(script: &Path) -> io::Result<()> {
    for program in terminal_programs() {
        if spawn_terminal(&program, script).is_ok() {
            return Ok(());
        }
    }
    spawn_logged(script)
}

#[cfg(not(windows))]
fn terminal_programs() -> Vec<String> {
    let mut programs = Vec::new();
    if let Ok(terminal) = std::env::var("TERMINAL") {
        if let Some(program) = terminal.split_whitespace().next() {
            if !program.is_empty() {
                programs.push(program.to_string());
            }
        }
    }
    for name in [
        "foot",
        "kitty",
        "alacritty",
        "ghostty",
        "gnome-terminal",
        "konsole",
        "xterm",
    ] {
        if !programs.iter().any(|program| program == name) {
            programs.push(name.to_string());
        }
    }
    programs
}

#[cfg(not(windows))]
fn spawn_terminal(program: &str, script: &Path) -> io::Result<()> {
    let mut command = Command::new(program);
    let base = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    match base {
        "gnome-terminal" => {
            command.arg("--").arg("bash").arg(script).arg("--from-app");
        }
        "foot" | "kitty" => {
            command.arg("bash").arg(script).arg("--from-app");
        }
        _ => {
            command.arg("-e").arg("bash").arg(script).arg("--from-app");
        }
    }
    spawn_detached(command)
}

// ------------------------------------------------------------
// Function: spawn_detached
// Purpose: The installer keeps running after this program exits.
// ------------------------------------------------------------
#[cfg(not(windows))]
fn spawn_detached(mut command: Command) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()?;
    Ok(())
}

#[cfg(not(windows))]
fn spawn_logged(script: &Path) -> io::Result<()> {
    let dir = config::data_dir();
    std::fs::create_dir_all(&dir)?;
    let log = std::fs::File::create(dir.join("install.log"))?;
    let error_log = log.try_clone()?;
    let mut command = Command::new("bash");
    command
        .arg(script)
        .arg("--from-app")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(error_log));
    spawn_detached(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(version: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for folder in ["src", "assets", "scripts", "packaging"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        for (name, contents) in [
            ("build.rs", "fn main() {}\n"),
            ("Cargo.lock", "version = 4\n"),
            ("src/main.rs", "fn main() {}\n"),
            ("assets/icon.png", "binary\r\n"),
            ("scripts/install.ps1", "# install\n"),
            ("scripts/install.sh", "# install\n"),
            (
                "CHANGELOG.md",
                "## [Unreleased]\nWorkspace edits\n## [1.0.10]\nPublished edits\n## [1.0.9]\nOlder changes",
            ),
        ] {
            fs::write(root.join(name), contents).unwrap();
        }
        fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname = 'soundkeep'\nversion = '{version}' # package version\n"),
        )
        .unwrap();
        dir
    }

    fn identity(root: &Path) -> String {
        build_identity::fingerprint(root, &fs::read(root.join("Cargo.toml")).unwrap()).unwrap()
    }

    #[test]
    fn latest_changelog_entry_has_a_date_and_notes_for_the_current_version() {
        let changelog = include_str!("../CHANGELOG.md");
        let mut headings = changelog.lines().filter(|line| line.starts_with("## "));
        assert_eq!(headings.next(), Some("## [Unreleased]"));
        let prefix = format!("## [{}] - ", config::VERSION);
        let date = headings
            .next()
            .and_then(|heading| heading.strip_prefix(&prefix))
            .expect("the newest CHANGELOG.md entry must match Cargo.toml");
        let parsed = date
            .parse::<chrono::NaiveDate>()
            .expect("invalid release date");
        assert_eq!(date, parsed.to_string(), "use YYYY-MM-DD for release dates");
        let notes = release_notes(changelog, config::VERSION);
        assert!(
            notes.lines().any(|line| line.starts_with("• ")),
            "missing release notes"
        );
    }

    #[test]
    fn identity_tracks_build_inputs_independently_of_checkout_path_and_text_line_endings() {
        let first = workspace("1.0.10");
        let other = workspace("1.0.10");
        let root = other.path();
        let original = identity(first.path());
        fs::write(root.join("src/main.rs"), "fn main() {}\r\n").unwrap();
        fs::write(root.join("README.md"), "edited docs").unwrap();
        assert_eq!(original, identity(root));
        fs::write(root.join("src/new.rs"), "fn new() {}").unwrap();
        assert_ne!(original, identity(root));
        fs::remove_file(root.join("src/new.rs")).unwrap();
        fs::write(root.join("assets/icon.png"), "binary\n").unwrap();
        assert_ne!(original, identity(root));
    }

    #[test]
    fn checks_edited_sources_and_compares_release_precedence() {
        let dir = workspace("1.0.10");
        let root = dir.path();
        let original = identity(root);
        assert_eq!(check_at(root, "1.0.10", &original).unwrap(), None);
        // Build metadata has no precedence under SemVer.
        assert_eq!(check_at(root, "1.0.10+local", &original).unwrap(), None);
        fs::write(root.join("src/main.rs"), "fn main() { added(); }\n").unwrap();
        let changed = check_at(root, "1.0.10", &original).unwrap().unwrap();
        assert_ne!(changed.source_fingerprint, original);
        assert_eq!(changed.notes, "Workspace edits");
        for installed in ["1.0.9", "1.0.10-rc.11"] {
            let offer = check_at(root, installed, &original).unwrap().unwrap();
            assert_eq!(offer.source_version, "1.0.10");
            assert_eq!(offer.notes, "Published edits");
        }
        assert!(
            check_at(root, "1.1.0-alpha.1", &original)
                .unwrap()
                .is_none()
        );
        assert!(
            check_at(
                workspace("1.0.10-beta.2").path(),
                "1.0.10-beta.11",
                &original
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn unavailable_workspace_or_invalid_version_is_a_check_error() {
        let dir = workspace("bad-version");
        assert!(check_at(dir.path(), "1.0.10", "").is_err());
        assert!(check_at(&dir.path().join("missing"), "1.0.10", "").is_err());
    }
}
