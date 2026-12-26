//! Runs the script that reads the accessibility tree of this window.
//!
//! The reading goes through Windows UI Automation, and the calls into the system are in the
//! script, not here. The script only reads: it neither moves the pointer nor takes the keyboard.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::tree::{ANCHOR, UiaDump};

/// How long each part may take before the script is stopped.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Until PowerShell runs the script. On a busy computer that alone takes 20 seconds.
    start: Duration,
    /// Until the tree holds the viewport. The script counts this one itself.
    ready: Duration,
    /// Until the script has answered.
    answer: Duration,
}

const LIMITS: Limits = Limits {
    start: Duration::from_secs(75),
    ready: Duration::from_secs(20),
    answer: Duration::from_secs(60),
};
/// The one that comes with Windows, then PowerShell 7. Windows starts a program from its store, as
/// PowerShell 7 often is, outside of the job of the program that asks for it. It would outlive a
/// scene_shot that is ended from outside, and keep the output files open.
const SHELLS: [&str; 2] = ["powershell", "pwsh"];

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

/// The running script. It starts once for a run and before the first step, because the start takes
/// longer than all the reading, and the scene would go on between a picture and its tree.
pub struct Reader {
    child: Child,
    questions: ChildStdin,
    answers: Receiver<String>,
    complaint: Option<JoinHandle<String>>,
    limits: Limits,
}

impl Reader {
    /// It blocks until the script says that it has started.
    pub fn start(script: &Path) -> Result<Self, String> {
        Self::start_within(script, LIMITS)
    }

    fn start_within(script: &Path, limits: Limits) -> Result<Self, String> {
        let mut child = spawn(script, limits.ready)?;
        let (Some(questions), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("the script that reads the geometry has no pipes".into());
        };
        let (sender, answers) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stdout).split(b'\n');
            while let Some(Ok(line)) = lines.next() {
                if sender
                    .send(String::from_utf8_lossy(&line).into_owned())
                    .is_err()
                {
                    return;
                }
            }
        });
        let complaint = thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        let mut reader = Self {
            child,
            questions,
            answers,
            complaint: Some(complaint),
            limits,
        };
        reader.line("start", limits.start)?;
        Ok(reader)
    }

    /// The accessibility tree of this process's window. It blocks until the script has answered,
    /// and the thread that draws the window is the one that answers the script, so call it from
    /// another. A tree that lost a node while it was read is read once more.
    pub fn read(&mut self) -> Result<UiaDump, String> {
        let first = parse(&self.ask()?);
        if first.as_ref().is_ok_and(|dump| dump.unreadable == 0) {
            return first;
        }
        self.ask().and_then(|line| parse(&line)).or(first)
    }

    fn ask(&mut self) -> Result<String, String> {
        // A script that has ended cannot be asked. The wait for its answer says why it ended.
        let _ = self.questions.write_all(b"read\n");
        self.line("answer", self.limits.answer)
    }

    fn line(&mut self, what: &str, limit: Duration) -> Result<String, String> {
        match self.answers.recv_timeout(limit) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => {
                self.kill();
                Err(format!(
                    "the script that reads the geometry did not {what} within {} s",
                    limit.as_secs()
                ))
            }
            Err(RecvTimeoutError::Disconnected) => {
                let code = self.ended();
                let said = self
                    .complaint
                    .take()
                    .and_then(|complaint| complaint.join().ok())
                    .unwrap_or_default();
                Err(failed(code, &said))
            }
        }
    }

    /// The exit code, when the script ended by itself.
    fn ended(&mut self) -> Option<i32> {
        // Its output ends a moment before the process does.
        for _ in 0..50 {
            match self.child.try_wait() {
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Ok(Some(status)) => return status.code(),
                Err(_) => break,
            }
        }
        self.kill();
        None
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.kill();
    }
}

fn spawn(script: &Path, ready: Duration) -> Result<Child, String> {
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
            .args(["-TimeoutMs", &ready.as_millis().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        without_a_console(&mut command);
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{shell} did not start: {error}")),
        }
    }
    Err("neither powershell nor pwsh is there to run the script that reads the geometry".into())
}

#[cfg(windows)]
fn without_a_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn without_a_console(_: &mut Command) {}

fn parse(line: &str) -> Result<UiaDump, String> {
    let text = line.trim();
    serde_json::from_str(text).map_err(|_| {
        let said: String = text.chars().take(400).collect();
        format!("the script that reads the geometry printed no tree: {said}")
    })
}

fn failed(code: Option<i32>, said: &str) -> String {
    let said = Some(said.trim())
        .filter(|said| !said.is_empty())
        .unwrap_or("it printed nothing");
    let said: String = said.chars().take(400).collect();
    let code = code.map_or("none".into(), |code| code.to_string());
    format!("the script that reads the geometry failed with code {code}: {said}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_script_prints_is_the_tree() {
        let printed = "{\"ready\":true,\"unreadable\":1,\"nodes\":[{\"depth\":0,\
                       \"type\":\"Window\",\"name\":\"\",\"x\":1,\"y\":2,\"w\":3,\"h\":4,\
                       \"enabled\":true,\"offscreen\":false,\"focused\":false,\"value\":null,\
                       \"toggle\":null,\"selected\":null}]}\r\n";

        let dump = parse(printed).unwrap();

        assert!(dump.ready);
        assert_eq!(dump.unreadable, 1);
        assert_eq!(dump.nodes[0].control, "Window");
        assert_eq!(dump.nodes[0].w, Some(3.0));
    }

    #[test]
    fn something_else_than_a_tree_is_an_error() {
        let error = parse("not a tree").unwrap_err();

        assert!(error.contains("not a tree"), "{error}");
    }

    #[cfg(windows)]
    mod with_a_script {
        use super::*;

        fn script(text: &str) -> (tempfile::TempDir, PathBuf) {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("script.ps1");
            std::fs::write(&file, text).unwrap();
            (folder, file)
        }

        #[test]
        fn a_window_that_never_shows_up_is_told_each_time() {
            let limits = Limits {
                ready: Duration::from_millis(300),
                ..LIMITS
            };
            let mut reader = Reader::start_within(&default_script(), limits).unwrap();

            assert!(!reader.read().unwrap().ready);
            assert!(!reader.read().unwrap().ready);
        }

        #[test]
        fn a_script_that_never_starts_is_stopped() {
            let (_folder, file) = script("Start-Sleep -Seconds 600");
            let limits = Limits {
                start: Duration::from_secs(1),
                ..LIMITS
            };

            let error = Reader::start_within(&file, limits).err().unwrap();

            assert!(error.contains("did not start within 1 s"), "{error}");
        }

        #[test]
        fn a_script_that_never_answers_is_stopped() {
            let (_folder, file) = script("'started'\nStart-Sleep -Seconds 600");
            let limits = Limits {
                answer: Duration::from_secs(1),
                ..LIMITS
            };
            let mut reader = Reader::start_within(&file, limits).unwrap();

            let error = reader.read().unwrap_err();

            assert!(error.contains("did not answer within 1 s"), "{error}");
        }

        #[test]
        fn a_node_that_vanishes_costs_one_more_reading_and_not_the_tree() {
            const WHOLE: &str = r#"{"ready":true,"unreadable":0,"nodes":[]}"#;
            const LACKING: &str = r#"{"ready":true,"unreadable":1,"nodes":[]}"#;
            const TORN: &str = r#"{"ready":true,"unreadable":0,"nodes":[{"depth":0,"type":null}]}"#;
            let answers = |said: [&str; 3]| {
                let (_folder, file) = script(&format!(
                    "'started'\nforeach ($it in '{}') {{ [void][Console]::In.ReadLine(); $it }}",
                    said.join("', '")
                ));
                let mut reader = Reader::start(&file).unwrap();
                reader.read().map(|dump| dump.unreadable)
            };

            assert_eq!(answers([WHOLE, LACKING, LACKING]), Ok(0));
            assert_eq!(answers([LACKING, WHOLE, LACKING]), Ok(0));
            assert_eq!(answers([TORN, WHOLE, LACKING]), Ok(0));
            assert_eq!(answers([LACKING, LACKING, WHOLE]), Ok(1), "one retry");
            assert_eq!(answers([LACKING, TORN, WHOLE]), Ok(1));
            assert!(answers([TORN, TORN, WHOLE]).is_err());
        }

        #[test]
        fn a_script_that_failed_says_why() {
            let (_folder, file) =
                script("[Console]::Error.WriteLine('cannot load the assembly'); exit 3");

            let error = Reader::start(&file).err().unwrap();

            assert!(error.contains("code 3"), "{error}");
            assert!(error.contains("cannot load the assembly"), "{error}");
        }
    }
}
