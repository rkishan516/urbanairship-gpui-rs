//! What keeps a browser that cannot start from holding the app.
//!
//! A browser that cannot use its data directory shows a box that says so and lives until the
//! user presses OK. WebView2 waits a minute for it, the main thread waits for WebView2, and the
//! box stays after that.

use std::{
    env, fs, io,
    path::{self, Path, PathBuf},
    process,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use winsafe::{EnumWindows, GetCurrentProcessId, HPROCESS, HPROCESSLIST, HWND, SysResult, co};

/// Where a browser keeps its data when the app names `directory`. `None` when nobody names one.
pub(super) fn profile(directory: Option<&Path>) -> io::Result<Option<PathBuf>> {
    // With this variable WebView2 does not look at what the app names, not even when it is empty.
    let of_the_machine = env::var_os("WEBVIEW2_USER_DATA_FOLDER");
    let Some(directory) = of_the_machine.as_deref().map(Path::new).or(directory) else {
        return Ok(None);
    };
    let mut program = env::current_exe()?;
    let directory = if directory.as_os_str().is_empty() {
        program.as_mut_os_string().push(".WebView2");
        program
    } else {
        // WebView2 takes a relative path from the program, not from the current directory.
        program.with_file_name(directory)
    };
    path::absolute(directory.join("EBWebView")).map(Some)
}

/// Whether a browser can write to `profile`, which is made if it is not there.
pub(super) fn check(profile: &Path) -> io::Result<()> {
    fs::create_dir_all(profile)?;
    let attempt = profile.join(format!("airship-{}", process::id()));
    fs::write(&attempt, [])?;
    if let Err(error) = fs::remove_file(attempt) {
        // Another program may hold it, such as one that looks for viruses.
        tracing::debug!(%error, "an empty file stays in the directory of the browser");
    }
    Ok(())
}

/// While it lives, a browser of this app that starts and shows a box about its data is ended.
/// WebView2 then gives its error at once.
pub(super) struct Watch {
    _ends_with: Sender<()>,
}

impl Watch {
    /// Looks for a box that names `profile`. Another one can be from a browser that other code of
    /// the app started, such as one in which the user picks a file.
    pub(super) fn start(profile: &Path) -> Self {
        let named = name_in_box(&profile.to_string_lossy());
        let (_ends_with, end) = mpsc::channel();
        thread::spawn(move || {
            while end.recv_timeout(Duration::from_millis(250)) == Err(RecvTimeoutError::Timeout) {
                if let Err(error) = end_those_that_name(&named) {
                    tracing::debug!(%error, "no look at the browser that starts");
                }
            }
        });
        Self { _ends_with }
    }
}

/// How a box writes a path, apart from the end of a long one: it cuts that after 258 characters.
fn name_in_box(path: &str) -> String {
    let same = |it: char| {
        if it == '/' {
            '\\'
        } else {
            it.to_ascii_lowercase()
        }
    };
    path.chars().take(200).map(same).collect()
}

fn names(window: &HWND, profile: &str) -> bool {
    let mut is_named = false;
    window.EnumChildWindows(|part: HWND| {
        let text = part.GetWindowText().unwrap_or_default();
        is_named = text
            .replace('/', "\\")
            .to_ascii_lowercase()
            .contains(profile);
        !is_named
    });
    is_named
}

fn end_those_that_name(profile: &str) -> SysResult<()> {
    let mut asking = Vec::new();
    EnumWindows(|window: HWND| {
        let is_box = window.GetClassName().is_ok_and(|class| class == "#32770");
        if is_box && window.IsWindowVisible() && names(&window, profile) {
            asking.push(window.GetWindowThreadProcessId().1);
        }
        true
    })?;
    if asking.is_empty() {
        return Ok(());
    }
    for browser in browsers()? {
        if asking.contains(&browser) {
            tracing::warn!("the browser cannot start: it asks the user something");
            HPROCESS::OpenProcess(co::PROCESS::TERMINATE, false, browser)?.TerminateProcess(1)?;
        }
    }
    Ok(())
}

/// The browsers that this app started.
fn browsers() -> SysResult<Vec<u32>> {
    let own = GetCurrentProcessId();
    let mut programs = HPROCESSLIST::CreateToolhelp32Snapshot(co::TH32CS::SNAPPROCESS, None)?;
    Ok(programs
        .iter_processes()
        .flatten()
        .filter(|it| it.th32ParentProcessID == own)
        .filter(|it| it.szExeFile().eq_ignore_ascii_case("msedgewebview2.exe"))
        .map(|it| it.th32ProcessID)
        .collect())
}
