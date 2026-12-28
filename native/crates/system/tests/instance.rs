use cadence_system::{Acquire, acquire_instance};
use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

const CHILD_MODE: &str = "CADENCE_SYSTEM_INSTANCE_CHILD";
const CHILD_DIR: &str = "CADENCE_SYSTEM_INSTANCE_DIR";
const HELD: &str = "profile held";

#[test]
fn instance_child_entry() {
    let Ok(mode) = env::var(CHILD_MODE) else { return };
    let dir = PathBuf::from(env::var(CHILD_DIR).expect("child data directory"));
    match mode.as_str() {
        "second" => match acquire_instance(&dir, || {}) {
            Ok(Acquire::AlreadyRunning) => {}
            other => panic!("second instance did not activate first: {}", outcome_name(other)),
        },
        "acquire-once" => match acquire_instance(&dir, || {}) {
            Ok(Acquire::Acquired(guard)) => drop(guard),
            other => panic!("independent instance was not acquired: {}", outcome_name(other)),
        },
        "hold" => {
            let Ok(Acquire::Acquired(_guard)) = acquire_instance(&dir, || {}) else { panic!("holder did not own the profile") };
            println!("{HELD}");
            thread::park();
        }
        "idle" => thread::park(),
        unknown => panic!("unknown child mode {unknown}"),
    }
}

fn outcome_name(result: Result<Acquire, std::io::Error>) -> &'static str {
    match result {
        Ok(Acquire::Acquired(_)) => "acquired",
        Ok(Acquire::AlreadyRunning) => "already-running",
        Ok(Acquire::ElectronRunning { .. }) => "electron-running",
        Err(_) => "error",
    }
}

fn child_command(mode: &str, data_dir: &Path) -> Command {
    let mut command = Command::new(env::current_exe().expect("test executable"));
    command
        .arg("instance_child_entry")
        .arg("--exact")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .env(CHILD_MODE, mode)
        .env(CHILD_DIR, data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn run_child(mode: &str, data_dir: &Path) -> Output {
    child_command(mode, data_dir).output().expect("spawn instance child")
}

fn assert_child_success(output: &Output) {
    assert!(
        output.status.success(),
        "child failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

type ActivationState = Arc<(Mutex<usize>, Condvar)>;

fn activation_state() -> ActivationState {
    Arc::new((Mutex::new(0), Condvar::new()))
}

fn record_activation(state: &ActivationState) {
    let (lock, condvar) = &**state;
    *lock.lock().expect("activation lock") += 1;
    condvar.notify_one();
}

fn wait_for_activations(state: &ActivationState, expected: usize) {
    let (lock, condvar) = &**state;
    let mut count = lock.lock().expect("activation lock");
    while *count < expected {
        let (next, timeout) = condvar.wait_timeout(count, Duration::from_secs(5)).expect("activation lock");
        assert!(!timeout.timed_out(), "timed out waiting for activation {expected}; count is {}", *next);
        count = next;
    }
}

#[test]
fn second_process_activates_first_and_ownership_can_move_after_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let state = activation_state();
    let callback_state = Arc::clone(&state);
    let first = acquire_instance(temp.path(), move || record_activation(&callback_state)).expect("first acquire");
    let Acquire::Acquired(first_guard) = first else {
        panic!("first acquire did not own the profile");
    };

    assert_child_success(&run_child("second", temp.path()));
    wait_for_activations(&state, 1);

    drop(first_guard);
    assert_child_success(&run_child("acquire-once", temp.path()));
}

#[test]
fn the_lock_of_a_killed_instance_does_not_block_the_next() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut holder = ChildGuard::spawn("hold", temp.path());
    holder.wait_until_held();
    assert!(matches!(acquire_instance(temp.path(), || {}).expect("second acquire"), Acquire::AlreadyRunning));

    // A kill, not a quit: the lock file and, on macOS, the socket file stay behind.
    drop(holder);
    assert!(temp.path().join("cadence-native-instance.lock").exists());
    assert!(matches!(acquire_instance(temp.path(), || {}).expect("acquire after the crash"), Acquire::Acquired(_)));
}

/// `apps/desktop/src/native-instance.ts` reads this file to find a running native Cadence.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_lock_file_leads_the_electron_app_to_the_running_instance() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let temp = tempfile::tempdir().expect("tempdir");
    let state = activation_state();
    let callback_state = Arc::clone(&state);
    let guard = acquire_instance(temp.path(), move || record_activation(&callback_state)).expect("acquire");
    assert!(matches!(guard, Acquire::Acquired(_)));

    let lock = std::fs::read(temp.path().join("cadence-native-instance.lock")).expect("lock file");
    assert_eq!(&lock[..16], b"cadence-instance");
    let (token, address) = lock[16..].split_at(16);
    let address = std::str::from_utf8(address).expect("utf-8 address");

    #[cfg(target_os = "macos")]
    let mut stream = UnixStream::connect(address).expect("connect");
    #[cfg(target_os = "linux")]
    let mut stream = {
        use std::os::linux::net::SocketAddrExt;
        let name = address.strip_prefix('\0').expect("abstract address");
        let name = std::os::unix::net::SocketAddr::from_abstract_name(name).expect("socket name");
        UnixStream::connect_addr(&name).expect("connect")
    };
    stream.write_all(b"CDNCACT1").and_then(|()| stream.write_all(token)).expect("send");
    wait_for_activations(&state, 1);
}

/// macOS clears old files from `$TMPDIR` while an app is left running.
#[cfg(target_os = "macos")]
#[test]
fn quitting_does_not_hang_when_the_socket_file_is_gone() {
    let temp = tempfile::tempdir().expect("tempdir");
    let Acquire::Acquired(guard) = acquire_instance(temp.path(), || {}).expect("acquire") else { panic!("not acquired") };
    let lock = std::fs::read(temp.path().join("cadence-native-instance.lock")).expect("lock file");
    std::fs::remove_file(std::str::from_utf8(&lock[32..]).expect("utf-8 address")).expect("remove socket");
    drop(guard);
}

#[test]
fn different_temporary_profiles_are_independent() {
    let first_dir = tempfile::tempdir().expect("first tempdir");
    let second_dir = tempfile::tempdir().expect("second tempdir");
    let first = acquire_instance(first_dir.path(), || {}).expect("first acquire");
    assert!(matches!(first, Acquire::Acquired(_)));

    assert_child_success(&run_child("acquire-once", second_dir.path()));
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn spawn(mode: &str, data_dir: &Path) -> Self {
        Self(Some(child_command(mode, data_dir).spawn().expect("spawn idle child")))
    }

    /// Returns once the child in `hold` mode owns the profile.
    fn wait_until_held(&mut self) {
        let stdout = self.0.as_mut().and_then(|child| child.stdout.take()).expect("child stdout");
        let held = BufReader::new(stdout).lines().map_while(Result::ok).any(|line| line.contains(HELD));
        assert!(held, "the holder exited without the profile");
    }

    #[cfg(unix)]
    fn pid(&self) -> u32 {
        self.0.as_ref().expect("child").id()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(unix)]
fn host_name() -> String {
    #[cfg(unix)]
    {
        let mut bytes = [0 as libc::c_char; 256];
        assert_eq!(unsafe { libc::gethostname(bytes.as_mut_ptr(), bytes.len()) }, 0);
        let len = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
        let bytes = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u8>(), len) };
        String::from_utf8_lossy(bytes).into_owned()
    }
    #[cfg(windows)]
    {
        env::var("COMPUTERNAME").expect("computer name")
    }
}

#[cfg(unix)]
fn symlink_electron_lock(data_dir: &Path, pid: u32) {
    let target = format!("{}-{pid}", host_name());
    std::os::unix::fs::symlink(target, data_dir.join("SingletonLock")).expect("electron singleton symlink");
}

#[cfg(unix)]
#[test]
fn live_electron_singleton_lock_wins_over_native_instance() {
    let temp = tempfile::tempdir().expect("tempdir");
    let electron = ChildGuard::spawn("idle", temp.path());
    symlink_electron_lock(temp.path(), electron.pid());

    match acquire_instance(temp.path(), || {}).expect("acquire with electron lock") {
        Acquire::ElectronRunning { pid } => assert_eq!(pid, Some(electron.pid() as i32)),
        other => panic!("electron lock was not reported: {}", outcome_name(Ok(other))),
    }
}

#[cfg(unix)]
#[test]
fn stale_electron_singleton_lock_is_ignored() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dead_pid = {
        let electron = ChildGuard::spawn("idle", temp.path());
        let pid = electron.pid();
        drop(electron);
        pid
    };
    symlink_electron_lock(temp.path(), dead_pid);

    let acquired = acquire_instance(temp.path(), || {}).expect("acquire over stale electron lock");
    assert!(matches!(acquired, Acquire::Acquired(_)));
}
