#[cfg(unix)]
use crate::host_name;
use interprocess::ConnectWaitMode;
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ConnectOptions, Listener, ListenerOptions, Name};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const STARTUP_LOCK_NAME: &str = "cadence-native-startup.lock";
const INSTANCE_LOCK_NAME: &str = "cadence-native-instance.lock";
const LOCK_MAGIC: &[u8; 16] = b"cadence-instance";
const ACTIVATE_MAGIC: &[u8; 8] = b"CDNCACT1";
const TOKEN_AT: usize = 16;
const ADDRESS_AT: usize = TOKEN_AT + 16;
const MESSAGE_LEN: usize = 8 + 16;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The outcome of claiming a profile for this process.
pub enum Acquire {
    /// This process is the first native Cadence using the profile. Keep the guard alive.
    Acquired(InstanceGuard),
    /// A native Cadence already owns the profile and was asked to activate/show itself.
    AlreadyRunning,
    /// An Electron Cadence appears to be running on the same profile. Both apps write the same
    /// files, so the native app must not take ownership. Windows does not say which process it is.
    ElectronRunning { pid: Option<i32> },
}

/// Owns the single-instance lock and activation listener.
///
/// Drop this during shutdown. The OS also releases the lock if the process dies.
pub struct InstanceGuard {
    _instance_lock: File,
    socket_name: Name<'static>,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Connect once and close immediately. That is not an activation token, but it wakes the
        // accept call so shutdown does not wait on a thread parked in the kernel.
        let woken = ConnectOptions::new()
            .name(self.socket_name.borrow())
            .wait_mode(ConnectWaitMode::Timeout(Duration::from_millis(100)))
            .connect_sync()
            .is_ok();
        // macOS clears old files from `$TMPDIR`. Without its socket file the listener cannot be
        // woken, and joining it would hang the quit.
        if woken && let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

/// Claim `data_dir` for this process.
///
/// The first instance acquires an OS file lock and starts a local-socket listener. A second
/// instance authenticates to that listener with a random token written while the first instance
/// held a startup lock, then exits with [`Acquire::AlreadyRunning`]. Chromium/Electron's
/// `SingletonLock` is checked before and after the native claim.
pub fn acquire_instance(data_dir: &Path, on_activate: impl Fn() + Send + Sync + 'static) -> io::Result<Acquire> {
    fs::create_dir_all(data_dir)?;
    let data_dir = fs::canonicalize(data_dir)?;

    if let Some(Electron { pid }) = running_electron(&data_dir)? {
        return Ok(Acquire::ElectronRunning { pid });
    }

    let startup_path = data_dir.join(STARTUP_LOCK_NAME);
    let instance_path = data_dir.join(INSTANCE_LOCK_NAME);
    let startup_file = open_lock_file(&startup_path)?;
    let mut instance_file = open_lock_file(&instance_path)?;

    // A tiny OS-held startup lock serializes token generation, listener binding and metadata
    // publication. It is never held across activation messages or application lifetime.
    startup_file.lock()?;

    if let Some(Electron { pid }) = running_electron(&data_dir)? {
        let _ = startup_file.unlock();
        return Ok(Acquire::ElectronRunning { pid });
    }

    match instance_file.try_lock() {
        Ok(()) => {
            if let Some(Electron { pid }) = running_electron(&data_dir)? {
                let _ = startup_file.unlock();
                return Ok(Acquire::ElectronRunning { pid });
            }
            let result = acquire_locked(&data_dir, instance_file, on_activate);
            let _ = startup_file.unlock();
            result.map(Acquire::Acquired)
        }
        Err(TryLockError::WouldBlock) => {
            // The profile is taken even when its owner hangs and cannot be asked to show itself.
            let _ = read_token(&mut instance_file).and_then(|token| send_activation(&socket_key(&data_dir), &token));
            let _ = startup_file.unlock();
            Ok(Acquire::AlreadyRunning)
        }
        Err(TryLockError::Error(error)) => {
            let _ = startup_file.unlock();
            Err(error)
        }
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// Magic, activation token, then the socket's address as Node's `net.connect` takes it. The
/// Electron app reads this too (`apps/desktop/src/native-instance.ts`).
fn write_metadata(file: &mut File, token: &[u8; 16], address: &str) -> io::Result<()> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(LOCK_MAGIC)?;
    file.write_all(token)?;
    file.write_all(address.as_bytes())?;
    file.flush()
}

fn read_token(file: &mut File) -> io::Result<[u8; 16]> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = [0_u8; ADDRESS_AT];
    file.read_exact(&mut bytes).map_err(invalid_lock_metadata)?;
    if bytes[..TOKEN_AT] != LOCK_MAGIC[..] {
        return Err(invalid_lock_metadata(io::Error::new(ErrorKind::InvalidData, "bad instance-lock magic")));
    }
    let mut token = [0_u8; 16];
    token.copy_from_slice(&bytes[TOKEN_AT..]);
    Ok(token)
}

fn invalid_lock_metadata(error: io::Error) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, format!("invalid native instance lock metadata: {error}"))
}

fn acquire_locked(data_dir: &Path, mut instance_file: File, on_activate: impl Fn() + Send + Sync + 'static) -> io::Result<InstanceGuard> {
    let key = socket_key(data_dir);
    #[cfg(all(unix, not(target_os = "linux")))]
    remove_stale_socket_file(&key)?;

    let socket_name = make_socket_name(&key)?;
    let listener = ListenerOptions::new().name(socket_name.borrow()).create_sync()?;

    let mut token = [0_u8; 16];
    getrandom::fill(&mut token).map_err(io::Error::other)?;
    write_metadata(&mut instance_file, &token, &node_address(&key))?;

    let stop = Arc::new(AtomicBool::new(false));
    let listener_stop = Arc::clone(&stop);
    let handle = thread::Builder::new()
        .name("cadence-instance-listener".into())
        .spawn(move || listen_for_activation(listener, token, listener_stop, on_activate))?;

    Ok(InstanceGuard { _instance_lock: instance_file, socket_name, stop, listener: Some(handle) })
}

fn listen_for_activation(listener: Listener, token: [u8; 16], stop: Arc<AtomicBool>, on_activate: impl Fn() + Send + Sync + 'static) {
    while !stop.load(Ordering::SeqCst) {
        let mut stream = match listener.accept() {
            Ok(stream) => stream,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        // An unauthenticated or stalled client must not prevent later second instances (or the
        // shutdown self-connect) from being accepted. This is a kernel socket timeout, not a
        // polling loop.
        let _ = stream.set_recv_timeout(Some(Duration::from_millis(250)));
        let mut message = [0_u8; MESSAGE_LEN];
        if stream.read_exact(&mut message).is_err() {
            continue;
        }
        if message[..8] == ACTIVATE_MAGIC[..] && message[8..] == token[..] {
            on_activate();
        }
    }
}

fn send_activation(key: &str, token: &[u8; 16]) -> io::Result<()> {
    let name = make_socket_name(key)?;
    let mut stream =
        ConnectOptions::new().name(name.borrow()).wait_mode(ConnectWaitMode::Timeout(Duration::from_secs(1))).connect_sync()?;
    let mut message = [0_u8; MESSAGE_LEN];
    message[..8].copy_from_slice(ACTIVATE_MAGIC);
    message[8..].copy_from_slice(token);
    stream.write_all(&message)?;
    stream.flush()
}

fn make_socket_name(key: &str) -> io::Result<Name<'static>> {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        key.to_owned().to_ns_name::<interprocess::local_socket::GenericNamespaced>().map(Name::into_owned)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        socket_file_path(key).to_fs_name::<interprocess::local_socket::GenericFilePath>().map(Name::into_owned)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        key.to_owned().to_ns_name::<interprocess::local_socket::GenericNamespaced>().map(Name::into_owned)
    }
}

fn node_address(key: &str) -> String {
    #[cfg(target_os = "linux")]
    return format!("\0{key}");
    #[cfg(target_os = "windows")]
    return format!(r"\\.\pipe\{key}");
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    return socket_file_path(key).to_string_lossy().into_owned();
}

fn socket_key(data_dir: &Path) -> String {
    let mut hash = FNV_OFFSET;
    fnv_update(&mut hash, b"cadence-system-instance-v1");
    fnv_update(&mut hash, data_dir.as_os_str().as_encoded_bytes());
    #[cfg(unix)]
    {
        let uid = unsafe { libc::geteuid() };
        fnv_update(&mut hash, &uid.to_le_bytes());
    }
    format!("cadence-{hash:016x}.sock")
}

fn fnv_update(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn socket_file_path(key: &str) -> std::path::PathBuf {
    let temp = std::env::temp_dir().join(key);
    // Unix socket paths have a small fixed limit. `$TMPDIR` is per-user on macOS but can be long;
    // use it when comfortably inside that limit and otherwise fall back to the traditional path.
    if temp.as_os_str().as_encoded_bytes().len() < 90 { temp } else { std::path::PathBuf::from("/tmp").join(key) }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn remove_stale_socket_file(key: &str) -> io::Result<()> {
    match fs::remove_file(socket_file_path(key)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// A live Electron Cadence on this profile.
#[derive(Debug, PartialEq, Eq)]
struct Electron {
    pid: Option<i32>,
}

/// Chromium keeps a `SingletonLock` symlink, `<host>-<pid>`, which outlives a crash.
#[cfg(unix)]
fn running_electron(data_dir: &Path) -> io::Result<Option<Electron>> {
    let target = match fs::read_link(data_dir.join("SingletonLock")) {
        Ok(target) => target,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let target = target.to_string_lossy();
    let Some((host, pid_text)) = target.rsplit_once('-') else { return Ok(None) };
    let Ok(pid) = pid_text.parse::<i32>() else { return Ok(None) };
    let this_host = host_name().as_deref() == Some(host);
    if pid <= 0 || (this_host && !process_alive(pid)) {
        return Ok(None);
    }
    // After a crash the pid can belong to another process, and a network change can rename this
    // computer, so Chromium's socket decides when there is one.
    let running = singleton_socket_answers(data_dir).unwrap_or(this_host);
    Ok(running.then_some(Electron { pid: Some(pid) }))
}

/// Whether the socket behind `SingletonSocket` accepts a connection. `None` when that cannot tell.
#[cfg(unix)]
fn singleton_socket_answers(data_dir: &Path) -> Option<bool> {
    // The link's target is connected to directly: the profile path can be too long for a socket.
    let target = fs::read_link(data_dir.join("SingletonSocket")).ok()?;
    match std::os::unix::net::UnixStream::connect(data_dir.join(target)) {
        Ok(_) => Some(true),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => Some(false),
        Err(_) => None,
    }
}

/// Chromium holds `lockfile` open without write sharing, and Windows deletes it with the process.
#[cfg(windows)]
fn running_electron(data_dir: &Path) -> io::Result<Option<Electron>> {
    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

    match OpenOptions::new().write(true).open(data_dir.join("lockfile")) {
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => Ok(Some(Electron { pid: None })),
        _ => Ok(None),
    }
}

#[cfg(unix)]
fn process_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::process;

    #[cfg(unix)]
    #[test]
    fn electron_lock_requires_live_process() {
        let temp = tempfile::tempdir().unwrap();
        let lock = format!("{}-{}", host_name().unwrap(), process::id());
        std::os::unix::fs::symlink(lock, temp.path().join("SingletonLock")).unwrap();
        assert_eq!(running_electron(temp.path()).unwrap(), Some(Electron { pid: Some(process::id() as i32) }));
    }

    #[cfg(unix)]
    #[test]
    fn dead_or_malformed_electron_lock_is_not_running() {
        for lock in [format!("{}-99999999", host_name().unwrap()), "nonsense".into(), format!("elsewhere-{}", process::id())] {
            let temp = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(lock, temp.path().join("SingletonLock")).unwrap();
            assert_eq!(running_electron(temp.path()).unwrap(), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_singleton_socket_decides_over_the_pid_and_the_host_name() {
        use std::os::unix::fs::symlink;
        use std::os::unix::net::UnixListener;

        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("s");
        symlink(&socket, temp.path().join("SingletonSocket")).unwrap();
        let lock = temp.path().join("SingletonLock");
        let own = |host: &str| {
            let _ = fs::remove_file(&lock);
            symlink(format!("{host}-{}", process::id()), &lock).unwrap();
            running_electron(temp.path()).unwrap()
        };
        let here = host_name().unwrap();
        let running = Some(Electron { pid: Some(process::id() as i32) });

        // The socket went with a reboot, and the pid is someone else's now.
        assert_eq!(own(&here), None);
        let listener = UnixListener::bind(&socket).unwrap();
        assert_eq!(own(&here), running);
        assert_eq!(own("renamed-since"), running);
        // The file a crash leaves refuses the connection.
        drop(listener);
        assert_eq!(own(&here), None);
    }

    #[cfg(windows)]
    #[test]
    fn an_electron_lockfile_counts_only_while_it_is_held() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;

        let temp = tempfile::tempdir().unwrap();
        assert_eq!(running_electron(temp.path()).unwrap(), None);
        let lock = OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(temp.path().join("lockfile")).unwrap();
        assert_eq!(running_electron(temp.path()).unwrap(), Some(Electron { pid: None }));
        drop(lock);
        assert_eq!(running_electron(temp.path()).unwrap(), None);
    }

    #[test]
    fn socket_key_is_stable_per_path() {
        let a = socket_key(Path::new("/tmp/cadence-profile"));
        let b = socket_key(Path::new("/tmp/cadence-profile"));
        let c = socket_key(Path::new("/tmp/other-profile"));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
