//! Lo que cambia entre macOS, Windows y Linux.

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

pub fn casa() -> Result<PathBuf> {
    env::home_dir().context("no encuentro la carpeta personal")
}

/// Dónde guarda Orbot sus claves, ajustes y voces.
pub fn datos() -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        return Ok(casa()?.join("Library/Application Support/Orbot"));
    }
    let (variable, defecto) = if cfg!(windows) { ("LOCALAPPDATA", "AppData/Local") } else { ("XDG_DATA_HOME", ".local/share") };
    let base = env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    Ok(base.map_or_else(|| casa().map(|c| c.join(defecto)), Ok)?.join("Orbot"))
}

/// Solo para quien usa el ordenador. En Windows ya lo es todo lo que cuelga de su carpeta personal.
pub fn carpeta_privada(ruta: &Path) -> io::Result<()> {
    let mut c = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut c, 0o700);
    c.recursive(true).create(ruta)
}

pub fn archivo_privado() -> fs::OpenOptions {
    #[cfg(unix)]
    let o = std::os::unix::fs::OpenOptionsExt::mode(&mut fs::OpenOptions::new(), 0o600).clone();
    #[cfg(not(unix))]
    let o = fs::OpenOptions::new();
    o
}

/// Al abrir Orbot con doble clic, el sistema no dice dónde están los programas instalados desde la terminal, como
/// Claude Code. Solo se puede llamar antes de crear otros hilos.
pub fn encontrar_programas() {
    let mut rutas: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    #[cfg(unix)]
    if !io::IsTerminal::is_terminal(&io::stdin()) {
        rutas.extend(env::split_paths(&path_de_la_terminal().unwrap_or_default()));
    }
    if let Ok(casa) = casa() {
        let habituales = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin", "AppData/Roaming/npm"];
        rutas.extend(habituales.map(|r| casa.join(r)));
    }
    if cfg!(unix) {
        rutas.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let mut vistas = std::collections::HashSet::new();
    rutas.retain(|r| r.is_absolute() && vistas.insert(r.clone()));
    if let Ok(path) = env::join_paths(rutas) {
        unsafe { env::set_var("PATH", path) }; // aún no hay más hilos
    }
}

/// El PATH que tendría una terminal nueva.
#[cfg(unix)]
fn path_de_la_terminal() -> Option<String> {
    use std::process::{Command, Stdio};
    const MARCA: &str = "@@ORBOT@@";
    let mut hijo = Command::new(env::var_os("SHELL")?)
        .args(["-ilc", &format!("printf '\\n{MARCA}%s\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    for _ in 0..100 {
        if hijo.try_wait().ok()?.is_some() {
            let salida = String::from_utf8(hijo.wait_with_output().ok()?.stdout).ok()?;
            return salida.lines().find_map(|l| l.strip_prefix(MARCA)).map(str::to_owned);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = hijo.kill(); // una configuración que espera algo no puede bloquear el arranque
    let _ = hijo.wait();
    None
}

/// Prepara un programa del PATH, también los `.cmd` que instala npm en Windows, sin abrir ventanas negras.
pub fn orden<S: AsRef<OsStr>>(programa: S, args: &[String]) -> Result<Command> {
    let ruta = which::which(programa)?;
    let guion = ruta.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut c = Command::new(ruta);
    for a in args {
        // Un .cmd no admite saltos de línea en sus argumentos; solo los llevan las instrucciones para la IA.
        if guion { c.arg(a.replace('\n', " ")) } else { c.arg(a) };
    }
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(unix)]
    c.process_group(0); // para cerrar también lo que lance
    Ok(c)
}

/// Cierra un programa y todo lo que haya lanzado.
pub async fn cerrar(hijo: &mut Child) {
    let Some(id) = hijo.id() else { return }; // ya había terminado
    #[cfg(unix)]
    {
        use nix::{
            sys::signal::{Signal, killpg},
            unistd::Pid,
        };
        let grupo = Pid::from_raw(id as i32);
        let _ = killpg(grupo, Signal::SIGTERM);
        if timeout(Duration::from_secs(2), hijo.wait()).await.is_err() {
            let _ = killpg(grupo, Signal::SIGKILL);
            let _ = hijo.wait().await;
        }
    }
    #[cfg(windows)]
    {
        // Sin entrada, Claude Code termina solo y guarda la charla.
        drop(hijo.stdin.take());
        if timeout(Duration::from_millis(500), hijo.wait()).await.is_err() {
            if let Ok(mut c) = orden("taskkill", &["/T", "/F", "/PID", &id.to_string()].map(String::from)) {
                let _ = c.output().await;
            }
            let _ = hijo.kill().await;
        }
    }
}

/// Termina ya: al descargar Whisper con una consola conectada, Metal aborta. No queda nada por guardar.
pub fn salir() -> ! {
    #[cfg(unix)]
    unsafe {
        nix::libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}
