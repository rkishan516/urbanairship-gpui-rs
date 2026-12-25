//! Runs the script that reads the accessibility tree of this window.
//!
//! The reading goes through Windows UI Automation, and the calls into the system are in the
//! script, not here. The script only reads: it neither moves the pointer nor takes the keyboard.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use crate::tree::{ANCHOR, UiaDump};

/// How long the script waits for the tree to hold the viewport.
const READY_TIMEOUT_MS: u32 = 5000;
/// How long the script may take in all before it is stopped.
const HELPER_TIMEOUT: Duration = Duration::from_secs(25);
/// PowerShell 7, then the one that comes with Windows.
const SHELLS: [&str; 2] = ["pwsh", "powershell"];

pub fn default_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/scene-parity/uia_tree.ps1")
}

/// Why this run cannot read geometry at all, if so.
pub fn unusable(script: &Path) -> Option<String> {
    if cfg!(windows) && !script.is_file() {
        return Some(format!(
            "{} is not there. It reads the geometry of the scene, and --uia-helper says where it is",
            script.display()
        ));
    }
    None
}

/// The accessibility tree of this process's window. It blocks until the script has answered, and
/// the thread that draws the window is the one that answers the script, so call it from another.
pub fn read(script: &Path) -> Result<UiaDump, String> {
    if !cfg!(windows) {
        return Err(
            "the geometry of the scene is read through Windows UI Automation, which this system \
             does not have"
                .into(),
        );
    }
    for shell in SHELLS {
        let mut command = Command::new(shell);
        command
            // The policy holds for this one process and lets a script run that is not signed.
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(script)
            .args(["-ProcessId", &std::process::id().to_string()])
            .args(["-Anchor", ANCHOR])
            .args(["-TimeoutMs", &READY_TIMEOUT_MS.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        without_a_console(&mut command);
        match command.spawn() {
            Ok(child) => return parse(&finish(child)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{shell} did not start: {error}")),
        }
    }
    Err("neither pwsh nor powershell is there to run the script that reads the geometry".into())
}

#[cfg(windows)]
fn without_a_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn without_a_console(_: &mut Command) {}

struct Finished {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn finish(mut child: Child) -> Result<Finished, String> {
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
            text
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );

    let deadline = Instant::now() + HELPER_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "the script that reads the geometry did not answer within {} s",
                    HELPER_TIMEOUT.as_secs()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "the script that reads the geometry was lost: {error}"
                ));
            }
        }
    };
    Ok(Finished {
        code: status.code(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// The script exits with 2 when the viewport never showed up in the tree. It still prints what
/// it saw then, and `ready` says so.
fn parse(finished: &Finished) -> Result<UiaDump, String> {
    let text = finished.stdout.trim().trim_start_matches('\u{feff}');
    if matches!(finished.code, Some(0 | 2))
        && let Ok(dump) = serde_json::from_str::<UiaDump>(text)
    {
        return Ok(dump);
    }
    let said = [finished.stderr.trim(), text]
        .into_iter()
        .find(|said| !said.is_empty())
        .unwrap_or("it printed nothing");
    let said: String = said.chars().take(400).collect();
    Err(format!(
        "the script that reads the geometry failed with code {}: {said}",
        finished.code.map_or("none".into(), |code| code.to_string())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(code: i32, stdout: &str, stderr: &str) -> Finished {
        Finished {
            code: Some(code),
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    #[test]
    fn what_the_script_prints_is_the_tree() {
        let printed = "\u{feff}{\"ready\":true,\"unreadable\":1,\"nodes\":[{\"depth\":0,\
                       \"type\":\"Window\",\"name\":\"\",\"x\":1,\"y\":2,\"w\":3,\"h\":4,\
                       \"enabled\":true,\"offscreen\":false,\"focused\":false,\"value\":null,\
                       \"toggle\":null,\"selected\":null}]}\r\n";

        let dump = parse(&finished(0, printed, "")).unwrap();

        assert!(dump.ready);
        assert_eq!(dump.unreadable, 1);
        assert_eq!(dump.nodes[0].control, "Window");
        assert_eq!(dump.nodes[0].w, Some(3.0));
    }

    #[test]
    fn a_tree_that_was_not_ready_is_still_read() {
        let printed = r#"{"ready":false,"unreadable":0,"nodes":[]}"#;

        let dump = parse(&finished(2, printed, "")).unwrap();

        assert!(!dump.ready);
    }

    #[test]
    fn a_script_that_failed_says_why() {
        let error = parse(&finished(1, "", "Add-Type : cannot load the assembly")).unwrap_err();

        assert!(error.contains("code 1"), "{error}");
        assert!(error.contains("cannot load the assembly"), "{error}");
    }

    #[test]
    fn a_script_that_printed_something_else_is_an_error() {
        let error = parse(&finished(0, "not a tree", "")).unwrap_err();

        assert!(error.contains("not a tree"), "{error}");
    }
}
