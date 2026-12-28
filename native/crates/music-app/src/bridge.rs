//! The `music-bridge` helper process: one JSON command per line in, frames of events and sound out.
//! `helpers/music-bridge/main.swift` describes the wire.

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cadence_protocol::{CadenceError, Result};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

/// Overrides where the helper is, for development and checks.
pub const BRIDGE_ENV: &str = "CADENCE_MUSIC_BRIDGE";
const QUIT_PATIENCE: Duration = Duration::from_millis(600);
/// No frame is larger; a longer one means that the stream is out of step.
const FRAME_LIMIT: usize = 16 * 1024 * 1024;

/// The packaged helper, or this repository's build of it. Only macOS 26 and later can run it: earlier ones
/// cannot tap an app by name.
pub fn discover() -> Option<PathBuf> {
    let version = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let (_, rest) = version.split_once("<key>ProductVersion</key>")?;
    let major: u32 = rest.split_once("<string>")?.1.split('.').next()?.parse().ok()?;
    if major < 26 {
        return None;
    }
    let packaged = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("Resources").join("music-bridge")));
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/music-bridge");
    [std::env::var_os(BRIDGE_ENV).map(PathBuf::from), packaged, Some(built)].into_iter().flatten().find(|path| path.is_file())
}

/// Samples of one session, stereo `f32`.
pub struct Sound {
    pub session: u32,
    pub rate: u32,
    pub first_frame: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "ev", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    /// Which place in the song a captured frame is, whenever that no longer follows from the one before.
    Place {
        session: u32,
        frame: f64,
        rate: u32,
        position_ms: f64,
        /// Music stands still from there on.
        #[serde(default)]
        still: bool,
    },
    /// Once a second, what the samples look like.
    Clock {
        session: u32,
        rate: u32,
        /// 16 or 24 when every sample was a whole step of that depth, 0 when not. A gain is allowed for.
        #[serde(default)]
        exact_bits: Option<u32>,
        /// What Music turned the whole song up or down by, for Sound Check or its volume slider.
        #[serde(default)]
        gain_db: Option<f64>,
    },
    /// The queued successor began at `frame`. Music may start it further in, when it mixes the two songs.
    Next {
        session: u32,
        frame: f64,
        rate: u32,
        duration_ms: f64,
        #[serde(default)]
        position_ms: f64,
    },
    Ended {
        session: u32,
    },
    /// Music went on with another song than the one it was given, and has been stopped.
    Wrong {
        session: u32,
    },
    /// Somebody paused Music itself.
    Paused {
        session: u32,
    },
    Output {
        rate: u32,
        wireless: bool,
    },
    Failed {
        message: String,
    },
    #[serde(other)]
    Other,
}

pub enum Message {
    Event(Event),
    Sound(Sound),
    /// The process is gone.
    Gone,
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

pub struct Bridge {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
    waiting: Waiting,
    next_id: AtomicU64,
}

impl Bridge {
    /// Start the helper. `receive` runs on its reader thread.
    pub fn start(program: &Path, receive: impl Fn(Message) + Send + 'static) -> Result<Arc<Self>> {
        let mut child = Command::new(program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| CadenceError::new(format!("Could not start the Music helper: {e}")))?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let waiting = Waiting::default();
        let answers = waiting.clone();
        std::thread::Builder::new()
            .name("music-bridge".into())
            .spawn(move || {
                if let Some(stdout) = stdout {
                    let mut stdout = BufReader::with_capacity(64 * 1024, stdout);
                    while let Ok((kind, payload)) = read_frame(&mut stdout) {
                        dispatch(kind, payload, &answers, &receive);
                    }
                }
                receive(Message::Gone);
                for (_, answer) in answers.lock().drain() {
                    let _ = answer.send(Err(CadenceError::new("The Music helper stopped.")));
                }
            })
            .map_err(|e| CadenceError::new(e.to_string()))?;
        Ok(Arc::new(Self { stdin: Mutex::new(stdin), child: Mutex::new(child), waiting, next_id: AtomicU64::new(1) }))
    }

    pub fn is_running(&self) -> bool {
        matches!(self.child.lock().try_wait(), Ok(None))
    }

    pub async fn call(&self, cmd: &str, mut fields: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        fields["cmd"] = json!(cmd);
        fields["id"] = json!(id);
        let (answer, answered) = oneshot::channel();
        self.waiting.lock().insert(id, answer);
        let sent = match self.stdin.lock().as_mut() {
            Some(stdin) => writeln!(stdin, "{fields}").and_then(|()| stdin.flush()).is_ok(),
            None => false,
        };
        if !sent {
            self.waiting.lock().remove(&id);
            return Err(CadenceError::new("The Music helper stopped."));
        }
        answered.await.unwrap_or_else(|_| Err(CadenceError::new("The Music helper stopped.")))
    }

    /// Close its input, which makes it pause Music, give the sound back and leave.
    pub fn quit(&self) {
        *self.stdin.lock() = None;
        let deadline = Instant::now() + QUIT_PATIENCE;
        let mut child = self.child.lock();
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.quit();
    }
}

fn read_frame(from: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    from.read_exact(&mut head)?;
    let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length > FRAME_LIMIT {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; length];
    from.read_exact(&mut payload)?;
    Ok((head[0], payload))
}

fn dispatch(kind: u8, mut payload: Vec<u8>, waiting: &Waiting, receive: &impl Fn(Message)) {
    if kind == b'A' {
        let Some((head, _)) = payload.split_first_chunk::<16>() else { return };
        let session = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let rate = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let first_frame = u64::from_le_bytes([head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15]]);
        payload.drain(..16);
        return receive(Message::Sound(Sound { session, rate, first_frame, bytes: payload }));
    }
    let Ok(value) = serde_json::from_slice::<Value>(&payload) else { return };
    if value["ev"] != "reply" {
        match serde_json::from_value(value) {
            Ok(event) => receive(Message::Event(event)),
            Err(error) => log::warn!("[music-app] unreadable event: {error}"),
        }
        return;
    }
    let answer = value["id"].as_u64().and_then(|id| waiting.lock().remove(&id));
    if let Some(answer) = answer {
        let result = match value["error"].as_str() {
            Some(message) => Err(CadenceError { code: value["code"].as_str().map(str::to_owned), ..CadenceError::new(message.to_owned()) }),
            None => Ok(value),
        };
        let _ = answer.send(result);
    }
}
