//! What the test needs from Windows: a desktop of its own, the programs that it started, and
//! hands that press and look.

use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::channel::oneshot;
use winsafe::{self as w, co, prelude::Handle};

use crate::TITLE;

/// Longer than any run takes, so that a test that hangs ends too.
const LIMIT: u32 = 600_000;

/// Set for the program that runs on the desktop of its own.
const MARK: &str = "AIRSHIP_WEBVIEW_APART";

/// Set for the program that stands for a browser which other code of the app started.
const OTHER: &str = "AIRSHIP_WEBVIEW_OTHER";

pub fn is_apart() -> bool {
    std::env::var_os(MARK).is_some()
}

pub fn is_another_browser() -> bool {
    std::env::var_os(OTHER).is_some()
}

/// Shows a box, as a browser does in which the user picks a file, until somebody ends it.
pub fn ask_the_user() {
    let answer = w::HWND::NULL.MessageBox("Pick a file", "Open", co::MB::OK);
    answer.expect("a box");
}

/// Starts this program under the name of a browser as soon as a real one starts. Gives it back
/// when its box shows.
pub fn start_another_browser(beside: &Path) -> io::Result<JoinHandle<io::Result<Child>>> {
    fs::create_dir_all(beside)?;
    let program = beside.join("msedgewebview2.exe");
    fs::copy(std::env::current_exe()?, &program)?;
    let mut command = Command::new(program);
    command
        .args(["pages_and_videos_behave_in_a_window", "--ignored"])
        .env(OTHER, "yes")
        .stdout(Stdio::null());
    Ok(thread::spawn(move || {
        while browsers().is_empty() {
            thread::sleep(Duration::from_millis(20));
        }
        let mut child = command.spawn()?;
        while !has_box(child.id()) && child.try_wait()?.is_none() {
            thread::sleep(Duration::from_millis(20));
        }
        Ok(child)
    }))
}

fn has_box(program: u32) -> bool {
    let mut is_found = false;
    let _ = w::EnumWindows(|window: w::HWND| {
        is_found |= window.GetWindowThreadProcessId().1 == program
            && window.IsWindowVisible()
            && window.GetClassName().is_ok_and(|class| class == "#32770");
        !is_found
    });
    is_found
}

/// Runs the ignored test `name` of this program on a desktop that nobody sees and whose keyboard
/// is not the user's. The browsers that it starts are there too. `variables` go to its environment.
pub fn run(name: &str, variables: &[(&str, &str)]) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let id = format!("{name}-{}", now.expect("a clock").as_millis());
    let desktop = format!("airship-webview-{id}");
    let _kept = w::HDESK::CreateDesktop(&desktop, None, co::DESKTOP_RIGHTS::GENERIC_ALL, None)
        .expect("a desktop");

    let program = std::env::current_exe().expect("the test program");
    let said = format!("{}/desktop-{id}.txt", env!("CARGO_TARGET_TMPDIR"));
    let set = |(name, value): &(&str, &str)| format!("set {name}={value}&& ");
    let set: String = variables.iter().chain(&[(MARK, "yes")]).map(set).collect();
    let line = format!(
        "cmd.exe /d /s /c \"{set}\"{}\" --exact {name} --ignored --nocapture > \"{said}\" 2>&1\"",
        program.display()
    );
    let mut place = w::WString::from_str(&desktop);
    let mut start = w::STARTUPINFO::default();
    start.set_lpDesktop(Some(&mut place));
    let started = w::CreateProcess(
        None,
        Some(&line),
        None,
        None,
        false,
        co::CREATE::NO_WINDOW,
        &[],
        None,
        &mut start,
    )
    .expect("the test program runs");
    let ended = started.hProcess.WaitForSingleObject(Some(LIMIT));
    let is_over = matches!(ended, Ok(co::WAIT::OBJECT_0));
    if !is_over {
        for id in family(started.dwProcessId) {
            stop(id);
        }
        stop(started.dwProcessId);
    }
    let code = started.hProcess.GetExitCodeProcess();
    let told = fs::read(&said).unwrap_or_default();
    let told = String::from_utf8_lossy(&told);
    // It is in the message below.
    let _ = fs::remove_file(&said);
    assert!(is_over && matches!(code, Ok(0)), "{told}");
    assert!(told.contains("1 passed"), "{told}");
}

/// Runs the ignored test `name` of this program once more, on the same desktop, with a variable
/// that is set and empty. The command line of Windows cannot set one.
pub fn run_again_with_empty(name: &str, variable: &str) {
    let ended = Command::new(std::env::current_exe().expect("the test program"))
        .args([name, "--exact", "--ignored", "--nocapture"])
        .env(variable, "")
        .status();
    assert!(ended.is_ok_and(|it| it.success()), "the inner run failed");
}

/// The process id, the one of its parent, and the file name of each program that runs.
fn programs() -> Vec<(u32, u32, String)> {
    let mut list = w::HPROCESSLIST::CreateToolhelp32Snapshot(co::TH32CS::SNAPPROCESS, None)
        .expect("the programs");
    list.iter_processes()
        .flatten()
        .map(|it| (it.th32ProcessID, it.th32ParentProcessID, it.szExeFile()))
        .collect()
}

/// All that the program `id` started, and what that started.
fn family(id: u32) -> Vec<u32> {
    let programs = programs();
    let mut found = vec![id];
    let mut next = 0;
    while let Some(parent) = found.get(next).copied() {
        let children = programs.iter().filter(|(_, of, _)| *of == parent);
        found.extend(children.map(|(child, _, _)| *child));
        next += 1;
    }
    found.split_off(1)
}

fn stop(id: u32) {
    if let Ok(program) = w::HPROCESS::OpenProcess(co::PROCESS::TERMINATE, false, id) {
        // It may have ended by itself.
        let _ = program.TerminateProcess(1);
    }
}

/// The browsers that this program started.
pub fn browsers() -> Vec<u32> {
    let own = w::GetCurrentProcessId();
    let is_browser = |name: &str| name.eq_ignore_ascii_case("msedgewebview2.exe");
    programs()
        .into_iter()
        .filter(|(_, parent, name)| *parent == own && is_browser(name))
        .map(|(id, _, _)| id)
        .collect()
}

pub fn stop_browsers() {
    browsers().into_iter().for_each(stop);
}

/// Turns true when this program starts a browser, until the caller drops it. The main thread
/// stands still while a browser starts, so another one looks.
pub fn watch_for_a_browser() -> Arc<AtomicBool> {
    let has_started = Arc::new(AtomicBool::new(false));
    let told = Arc::downgrade(&has_started);
    thread::spawn(move || {
        while let Some(told) = told.upgrade() {
            if !browsers().is_empty() {
                told.store(true, Ordering::Relaxed);
            }
            drop(told);
            thread::sleep(Duration::from_millis(50));
        }
    });
    has_started
}

/// Presses and looks in the window of the test, with pixels of the window's inside.
///
/// The window has to answer while they work, so a thread waits for them.
pub struct Hands(mpsc::Sender<(String, oneshot::Sender<String>)>);

impl Hands {
    pub fn start() -> Result<Self, String> {
        let (asks, asked) = mpsc::channel::<(String, oneshot::Sender<String>)>();
        let mut program = Program::start().map_err(|error| error.to_string())?;
        thread::spawn(move || {
            for (words, answer) in asked {
                let said = program.ask(&words);
                // Nobody listens any more when the test is over.
                let _ = answer.send(said.unwrap_or_else(|error| error.to_string()));
            }
        });
        Ok(Self(asks))
    }

    pub async fn press(&self, x: i32, y: i32) -> Result<(), String> {
        self.press_often((x, y), 0, 1).await
    }

    /// Presses the left, right, middle, back or forward button, which are 0 to 4.
    pub async fn press_often(
        &self,
        (x, y): (i32, i32),
        button: usize,
        times: usize,
    ) -> Result<(), String> {
        self.act(format!("press {x} {y} {button} {times}")).await
    }

    pub async fn move_to(&self, (x, y): (i32, i32)) -> Result<(), String> {
        self.act(format!("move {x} {y}")).await
    }

    /// Turns the wheel of `message` by `way`, of which a notch has 120.
    pub async fn turn(
        &self,
        (x, y): (i32, i32),
        message: co::WM,
        way: i16,
        times: usize,
    ) -> Result<(), String> {
        let message = message.raw();
        self.act(format!("turn {x} {y} {message} {way} {times}"))
            .await
    }

    async fn act(&self, words: String) -> Result<(), String> {
        match self.ask(words).await.as_str() {
            "done" => Ok(()),
            other => Err(other.to_owned()),
        }
    }

    /// Red, green and blue at this point.
    pub async fn color(&self, x: i32, y: i32) -> Result<[u8; 3], String> {
        let answer = self.ask(format!("color {x} {y}")).await;
        let parts = answer.split(' ').filter_map(|it| it.parse().ok());
        let parts: Vec<_> = parts.collect();
        parts.try_into().map_err(|_| answer)
    }

    async fn ask(&self, words: String) -> String {
        let (answer, answered) = oneshot::channel();
        self.0.send((words, answer)).expect("the hands");
        answered.await.expect("an answer")
    }
}

struct Program {
    child: Child,
    asks: ChildStdin,
    answers: BufReader<ChildStdout>,
}

impl Program {
    fn start() -> io::Result<Self> {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/desktop/hands.ps1");
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
            ])
            .args(["-File", script, "-Title", TITLE])
            .creation_flags(co::CREATE::NO_WINDOW.raw())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let asks = child.stdin.take().expect("its input");
        let answers = BufReader::new(child.stdout.take().expect("its output"));
        Ok(Self {
            child,
            asks,
            answers,
        })
    }

    fn ask(&mut self, words: &str) -> io::Result<String> {
        writeln!(self.asks, "{words}")?;
        let mut line = String::new();
        self.answers.read_line(&mut line)?;
        Ok(line.trim().to_owned())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // It ends with its input too, only later.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
