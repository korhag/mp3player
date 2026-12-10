use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::update::{check_workspace, source_root};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Clone, Debug)]
pub struct PreparedUpdate {
    expected: String,
    // Iced messages can be cloned. Exactly one handoff can take the directory.
    stage: Arc<Mutex<Option<(TempDir, Child)>>>,
}

pub async fn prepare(expected: String) -> Result<PreparedUpdate, String> {
    tokio::task::spawn_blocking(move || {
        let install = installed_directory()?;
        require_offer(&expected)?;
        let stage = tempfile::Builder::new()
            .prefix(".soundkeep-update-")
            .tempdir_in(install)
            .map_err(|e| format!("Could not stage the update: {e}"))?;
        let root = source_root();
        let output = powershell()
            .arg(root.join("scripts/install.ps1"))
            .arg("-StageUpdate")
            .arg(stage.path())
            .current_dir(root)
            .output()
            .map_err(|e| format!("Could not start the release build: {e}"))?;
        if !output.status.success() {
            let details = String::from_utf8_lossy(&output.stderr);
            return Err(build_error(&details));
        }
        require_offer(&expected)?;
        let candidate = stage.path().join("soundkeep.exe");
        let mut probe = Command::new(candidate)
            .arg("--print-build-fingerprint")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not verify the new player: {e}"))?;
        let timeout = Instant::now() + Duration::from_secs(15);
        while probe.try_wait().map_err(|e| e.to_string())?.is_none() {
            if Instant::now() >= timeout {
                let _ = probe.kill();
                let _ = probe.wait();
                return Err(
                    "The new player timed out during verification. Retry the update.".into(),
                );
            }
            std::thread::sleep(Duration::from_millis(75));
        }
        let check = probe.wait_with_output().map_err(|e| e.to_string())?;
        if !check.status.success() || String::from_utf8_lossy(&check.stdout).trim() != expected {
            return Err("The built player differs from the selected update. Check again.".into());
        }
        fs::write(
            stage.path().join("apply-update.ps1"),
            include_bytes!("../scripts/apply-update.ps1"),
        )
        .map_err(|e| format!("Could not stage the update helper: {e}"))?;
        let helper = start_helper(&stage, &expected)?;
        Ok(PreparedUpdate {
            expected,
            stage: Arc::new(Mutex::new(Some((stage, helper)))),
        })
    })
    .await
    .map_err(|e| format!("Update build stopped: {e}"))?
}

pub fn launch(prepared: PreparedUpdate) -> Result<(), String> {
    require_offer(&prepared.expected)?;
    let (stage, mut helper) = prepared
        .stage
        .lock()
        .map_err(|_| "Update state unavailable.")?
        .take()
        .ok_or("The update handoff has already started.")?;
    helper
        .stdin
        .take()
        .ok_or("Update helper unavailable.")?
        .write_all(b"apply\n")
        .map_err(|e| format!("Could not hand off the update: {e}"))?;
    // The helper now owns cleanup, including recovery of the previous player.
    let _ = stage.keep();
    Ok(())
}

fn start_helper(stage: &TempDir, fingerprint: &str) -> Result<Child, String> {
    let mut helper = powershell()
        .arg(stage.path().join("apply-update.ps1"))
        .arg("-CallerId")
        .arg(std::process::id().to_string())
        .arg("-Fingerprint")
        .arg(fingerprint)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start the update helper: {e}"))?;
    let timeout = Instant::now() + Duration::from_secs(20);
    while !stage.path().join("waiting.txt").is_file() {
        if helper.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err(fs::read_to_string(stage.path().join("prepare-error.txt"))
                .unwrap_or_else(|_| "The Windows update helper could not initialize.".into()));
        }
        if Instant::now() >= timeout {
            let _ = helper.kill();
            let _ = helper.wait();
            return Err("The Windows update helper timed out. Retry the update.".into());
        }
        std::thread::sleep(Duration::from_millis(75));
    }
    Ok(helper)
}

fn require_offer(expected: &str) -> Result<(), String> {
    if check_workspace()?.is_some_and(|offer| offer.source_fingerprint == expected) {
        Ok(())
    } else {
        Err("The project changed since the update was offered. Check again.".into())
    }
}

fn installed_directory() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("Windows user app folder unavailable.")?;
    let directory = Path::new(&local).join("Programs/Soundkeep");
    let installed = directory.join("soundkeep.exe");
    let current = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| format!("Could not identify the running player: {e}"))?;
    if fs::canonicalize(&installed).ok().as_ref() != Some(&current) {
        return Err(
            "Open the installed Soundkeep from the Start menu to apply this update.".into(),
        );
    }
    Ok(directory)
}

fn powershell() -> Command {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut process =
        Command::new(Path::new(&windows).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    process
        // Load Windows PowerShell's native modules even if the player's parent used PowerShell 7.
        .env_remove("PSModulePath")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .creation_flags(CREATE_NO_WINDOW);
    process
}

fn build_error(details: &str) -> String {
    let reason = details
        .lines()
        .find(|line| line.starts_with("error[") || line.starts_with("error:"))
        .or_else(|| {
            details
                .lines()
                .find_map(|line| line.strip_prefix("Soundkeep update error: "))
        })
        .unwrap_or_else(|| details.trim());
    if reason.is_empty() {
        "Update build failed. Run the installer to see the build diagnostics.".into()
    } else {
        format!(
            "Update build failed. {}",
            reason.chars().take(700).collect::<String>()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::build_error;

    #[test]
    fn footer_shows_the_underlying_build_or_staging_failure() {
        let staging = "    Finished release build\r\nSoundkeep update error: Could not read the staged executable.\r\n";
        assert_eq!(
            build_error(staging),
            "Update build failed. Could not read the staged executable."
        );
        let compiler = "error[E0425]: missing function\nerror: could not compile soundkeep\nSoundkeep update error: cargo build failed\n";
        assert_eq!(
            build_error(compiler),
            "Update build failed. error[E0425]: missing function"
        );
    }
}
