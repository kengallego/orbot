//! What differs between macOS, Windows and Linux.

use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::{
    process::{Child, Command},
    time::timeout,
};

pub fn home() -> Result<PathBuf> {
    env::home_dir().context(crate::language::ui_text("No encuentro la carpeta personal", "Can't find the home folder"))
}

/// Where Orbot keeps its keys, settings and voices.
pub fn data() -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        return Ok(home()?.join("Library/Application Support/Orbot"));
    }
    let (variable, fallback) = if cfg!(windows) { ("LOCALAPPDATA", "AppData/Local") } else { ("XDG_DATA_HOME", ".local/share") };
    let base = env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    Ok(base.map_or_else(|| home().map(|c| c.join(fallback)), Ok)?.join("Orbot"))
}

/// Only for the computer's user. On Windows, everything under their home folder already is.
pub fn private_dir(path: &Path) -> io::Result<()> {
    let mut c = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut c, 0o700);
    c.recursive(true).create(path)
}

pub fn private_file() -> fs::OpenOptions {
    #[cfg(unix)]
    let o = std::os::unix::fs::OpenOptionsExt::mode(&mut fs::OpenOptions::new(), 0o600).clone();
    #[cfg(not(unix))]
    let o = fs::OpenOptions::new();
    o
}

/// When Orbot is opened with a double click, the system doesn't say where programs installed from the terminal are,
/// such as Claude Code. Can only be called before creating other threads.
pub fn find_programs() {
    let mut paths: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    #[cfg(unix)]
    if !io::IsTerminal::is_terminal(&io::stdin()) {
        paths.extend(env::split_paths(&terminal_path().unwrap_or_default()));
    }
    if let Ok(home) = home() {
        let usual = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin", "AppData/Roaming/npm"];
        paths.extend(usual.map(|r| home.join(r)));
    }
    if cfg!(unix) {
        paths.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|r| r.is_absolute() && seen.insert(r.clone()));
    if let Ok(path) = env::join_paths(paths) {
        unsafe { env::set_var("PATH", path) }; // no other threads yet
    }
}

/// The PATH a new terminal would have.
#[cfg(unix)]
fn terminal_path() -> Option<String> {
    use std::process::{Command, Stdio};
    const MARK: &str = "@@ORBOT@@";
    let mut child = Command::new(env::var_os("SHELL")?)
        .args(["-ilc", &format!("printf '\\n{MARK}%s\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    for _ in 0..100 {
        if child.try_wait().ok()?.is_some() {
            let output = String::from_utf8(child.wait_with_output().ok()?.stdout).ok()?;
            return output.lines().find_map(|l| l.strip_prefix(MARK)).map(str::to_owned);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill(); // a configuration waiting for something can't block startup
    let _ = child.wait();
    None
}

/// Prepares a program from PATH, including the `.cmd` ones npm installs on Windows, without opening black windows.
pub fn command<S: AsRef<OsStr>>(program: S, args: &[String]) -> Result<Command> {
    let path = which::which(program)?;
    let script = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut c = Command::new(path);
    for a in args {
        // A .cmd doesn't accept line breaks in its arguments; only the instructions for the AI have them.
        if script { c.arg(a.replace('\n', " ")) } else { c.arg(a) };
    }
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(unix)]
    c.process_group(0); // so that whatever it launches is closed too
    Ok(c)
}

/// Closes a program and everything it launched.
pub async fn close(child: &mut Child) {
    let Some(id) = child.id() else { return }; // it had already finished
    #[cfg(unix)]
    {
        use nix::{
            sys::signal::{Signal, killpg},
            unistd::Pid,
        };
        let group = Pid::from_raw(id as i32);
        let _ = killpg(group, Signal::SIGTERM);
        if timeout(Duration::from_secs(2), child.wait()).await.is_err() {
            let _ = killpg(group, Signal::SIGKILL);
            let _ = child.wait().await;
        }
    }
    #[cfg(windows)]
    {
        // Without input, Claude Code ends by itself and saves the chat.
        drop(child.stdin.take());
        if timeout(Duration::from_millis(500), child.wait()).await.is_err() {
            if let Ok(mut c) = command("taskkill", &["/T", "/F", "/PID", &id.to_string()].map(String::from)) {
                let _ = c.output().await;
            }
            let _ = child.kill().await;
        }
    }
}

/// Exits right now: unloading Whisper with a console connected makes Metal abort. Nothing is left to save.
pub fn exit() -> ! {
    #[cfg(unix)]
    unsafe {
        nix::libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}
