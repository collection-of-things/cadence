use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_IDLE_EXIT: Duration = Duration::from_secs(5 * 60);
pub const ELECTRON_ENV: &str = "CADENCE_SIDECAR_ELECTRON";
pub const SCRIPT_ENV: &str = "CADENCE_SIDECAR_SCRIPT";

/// How to launch the DRM provider sidecar. `env` entries are overlaid on the host process
/// environment; the rest of the environment is inherited so provider experimentation variables
/// keep the same meaning they have in the Electron app.
#[derive(Clone, Debug)]
pub struct SidecarOptions {
    pub electron: PathBuf,
    pub script: PathBuf,
    pub user_data: PathBuf,
    pub idle_exit: Duration,
    pub env: BTreeMap<String, String>,
}

impl SidecarOptions {
    /// Find a usable sidecar without starting it. Environment variables win, then packaged
    /// resource layouts, then this repository's `apps/desktop` build. Both files must exist:
    /// a missing or partial installation is reported as no sidecar rather than failing later
    /// with a misleading launch error.
    pub fn discover(user_data: PathBuf) -> Option<Self> {
        let electron = first_existing(
            [std::env::var_os(ELECTRON_ENV).map(PathBuf::from), packaged_electron(), repository_electron()].into_iter().flatten(),
        )?;
        let script = first_existing(
            [std::env::var_os(SCRIPT_ENV).map(PathBuf::from), packaged_script(), repository_script()].into_iter().flatten(),
        )?;
        Some(Self { electron, script, user_data, idle_exit: DEFAULT_IDLE_EXIT, env: BTreeMap::new() })
    }
}

fn first_existing(mut paths: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    paths.find(|path| path.is_file())
}

fn executable_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(dir.to_path_buf());
        // macOS: Contents/MacOS/cadence -> Contents/Resources.
        if let Some(contents) = dir.parent() {
            out.push(contents.join("Resources"));
        }
    }
    out
}

fn packaged_electron() -> Option<PathBuf> {
    for dir in executable_dirs() {
        for candidate in [
            dir.join("sidecar-electron").join("electron"),
            dir.join("sidecar-electron").join("electron.exe"),
            dir.join("sidecar-electron").join("Electron.app").join("Contents").join("MacOS").join("Electron"),
            dir.join("electron"),
            dir.join("electron.exe"),
            dir.join("Electron.app").join("Contents").join("MacOS").join("Electron"),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn packaged_script() -> Option<PathBuf> {
    for dir in executable_dirs() {
        for candidate in [dir.join("sidecar").join("sidecar.cjs"), dir.join("sidecar.cjs")] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn repository_root() -> PathBuf {
    // native/crates/providers -> repository root at development time.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..")
}

fn repository_script() -> Option<PathBuf> {
    let path = repository_root().join("apps").join("desktop").join("dist").join("sidecar.cjs");
    path.is_file().then_some(path)
}

fn repository_electron() -> Option<PathBuf> {
    let dist = repository_root().join("apps").join("desktop").join("node_modules").join("electron").join("dist");
    [dist.join("Electron.app").join("Contents").join("MacOS").join("Electron"), dist.join("electron"), dist.join("electron.exe")]
        .into_iter()
        .find(|candidate| candidate.is_file())
}
