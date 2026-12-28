use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use cadence_protocol::{REMOTE_DEFAULT_PORT, RemotePairedDevice};
use cadence_settings::SettingsStore;
use constant_time_eq::constant_time_eq;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::util::{clean_device_name, hex_decode, hex_encode, random_pairing_code, random_token, random_uuid};

/// How long a pairing code stays valid.
pub const PAIRING_WINDOW_MS: f64 = 5.0 * 60_000.0;
/// Wrong codes allowed before the pairing window closes.
pub const PAIRING_MAX_ATTEMPTS: u32 = 5;
const SECTION: &str = "remote";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDevice {
    pub id: String,
    pub name: String,
    /// sha256 of the bearer token; the token itself is never stored.
    pub token_hash: String,
    pub paired_at_ms: f64,
    pub last_seen_at_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteSettings {
    enabled: bool,
    port: u16,
    host_id: String,
    devices: Vec<StoredDevice>,
}

#[derive(Clone, Debug)]
struct OpenPairing {
    code: String,
    expires_at_ms: f64,
    attempts: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PairResult {
    Paired { token: String, device: StoredDevice },
    NoPairing,
    WrongCode { attempts_left: u32 },
}

fn hash_token(token: &str) -> String {
    hex_encode(&Sha256::digest(token.as_bytes()))
}

fn is_lower_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn parse_settings(value: Option<Value>) -> io::Result<RemoteSettings> {
    let object = value.as_ref().and_then(Value::as_object);
    let port = object
        .and_then(|o| o.get("port"))
        .and_then(Value::as_f64)
        .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n < 65_536.0)
        .map(|n| n as u16)
        .unwrap_or(REMOTE_DEFAULT_PORT);
    let host_id = object.and_then(|o| o.get("hostId")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let host_id = match host_id {
        Some(id) => id,
        None => random_uuid()?,
    };
    let devices = object
        .and_then(|o| o.get("devices"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let d = item.as_object()?;
                    let id = d.get("id")?.as_str()?.to_owned();
                    let name = d.get("name")?.as_str()?.to_owned();
                    let token_hash = d.get("tokenHash")?.as_str()?.to_owned();
                    if !is_lower_sha256_hex(&token_hash) {
                        return None;
                    }
                    let paired_at_ms = d.get("pairedAtMs")?.as_f64()?;
                    let last_seen = d.get("lastSeenAtMs")?;
                    let last_seen_at_ms = if last_seen.is_null() { None } else { Some(last_seen.as_f64()?) };
                    Some(StoredDevice { id, name, token_hash, paired_at_ms, last_seen_at_ms })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(RemoteSettings { enabled: object.and_then(|o| o.get("enabled")) == Some(&Value::Bool(true)), port, host_id, devices })
}

/// Paired devices, their hashed tokens, and the short-lived pairing window.
/// The on-disk shape is the Electron app's `remote` settings section.
pub struct RemoteDevices {
    store: Arc<SettingsStore>,
    settings: Mutex<RemoteSettings>,
    pairing: Mutex<Option<OpenPairing>>,
}

impl RemoteDevices {
    pub fn new(store: Arc<SettingsStore>) -> Self {
        let settings = parse_settings(store.load_section(SECTION)).unwrap_or_else(|_| RemoteSettings {
            enabled: false,
            port: REMOTE_DEFAULT_PORT,
            host_id: "00000000-0000-4000-8000-000000000000".into(),
            devices: Vec::new(),
        });
        let this = Self { store, settings: Mutex::new(settings), pairing: Mutex::new(None) };
        // Persist a freshly minted hostId so it stays stable across launches. A read-only
        // settings file must not prevent pairing state already in memory from working.
        let _ = this.save();
        this
    }

    pub fn enabled(&self) -> bool {
        self.settings.lock().enabled
    }

    pub fn port(&self) -> u16 {
        self.settings.lock().port
    }

    pub fn host_id(&self) -> String {
        self.settings.lock().host_id.clone()
    }

    pub(crate) fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        self.settings.lock().enabled = enabled;
        if !enabled {
            *self.pairing.lock() = None;
        }
        self.save()
    }

    pub(crate) fn set_port(&self, port: u16) -> io::Result<()> {
        self.settings.lock().port = port;
        self.save()
    }

    /// Open (or restart) the pairing window with a fresh six-digit code.
    pub(crate) fn open_pairing(&self) -> io::Result<(String, f64)> {
        let code = random_pairing_code()?;
        let expires_at_ms = cadence_protocol::now_ms() + PAIRING_WINDOW_MS;
        *self.pairing.lock() = Some(OpenPairing { code: code.clone(), expires_at_ms, attempts: 0 });
        Ok((code, expires_at_ms))
    }

    pub(crate) fn close_pairing(&self) {
        *self.pairing.lock() = None;
    }

    pub fn current_pairing(&self) -> Option<(String, f64)> {
        let mut pairing = self.pairing.lock();
        let open = pairing.as_ref()?;
        if cadence_protocol::now_ms() >= open.expires_at_ms {
            *pairing = None;
            return None;
        }
        Some((open.code.clone(), open.expires_at_ms))
    }

    /// Exchange a pairing code for a token. Closes the window on success or after too many misses.
    pub(crate) fn pair(&self, code: &str, device_name: &str) -> io::Result<PairResult> {
        {
            let mut pairing = self.pairing.lock();
            let Some(open) = pairing.clone() else {
                return Ok(PairResult::NoPairing);
            };
            if cadence_protocol::now_ms() >= open.expires_at_ms {
                *pairing = None;
                return Ok(PairResult::NoPairing);
            }
            let given = code.trim().as_bytes();
            let want = open.code.as_bytes();
            if given.len() != want.len() || !constant_time_eq(given, want) {
                let attempts = open.attempts + 1;
                let attempts_left = PAIRING_MAX_ATTEMPTS.saturating_sub(attempts);
                if attempts_left == 0 {
                    *pairing = None;
                } else if let Some(current) = pairing.as_mut() {
                    current.attempts = attempts;
                }
                return Ok(PairResult::WrongCode { attempts_left });
            }
            *pairing = None;
        }

        let token = random_token()?;
        let now = cadence_protocol::now_ms();
        let device = StoredDevice {
            id: random_uuid()?,
            name: clean_device_name(device_name),
            token_hash: hash_token(&token),
            paired_at_ms: now,
            last_seen_at_ms: Some(now),
        };
        self.settings.lock().devices.push(device.clone());
        self.save()?;
        Ok(PairResult::Paired { token, device })
    }

    /// The device a bearer token belongs to. Hash comparison is constant-time.
    pub fn authenticate(&self, token: &str) -> Option<StoredDevice> {
        if token.is_empty() {
            return None;
        }
        let hash = Sha256::digest(token.as_bytes());
        for device in &self.settings.lock().devices {
            let stored = hex_decode(&device.token_hash)?;
            if constant_time_eq(hash.as_slice(), &stored) {
                return Some(device.clone());
            }
        }
        None
    }

    /// Record that a device was just seen.
    pub(crate) fn touch(&self, device_id: &str) -> io::Result<()> {
        let now = cadence_protocol::now_ms();
        let mut changed = false;
        for device in &mut self.settings.lock().devices {
            if device.id == device_id {
                device.last_seen_at_ms = Some(now);
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }

    /// Forget a device; its token stops working immediately.
    pub(crate) fn revoke(&self, device_id: &str) -> io::Result<bool> {
        let mut settings = self.settings.lock();
        let before = settings.devices.len();
        settings.devices.retain(|d| d.id != device_id);
        let removed = settings.devices.len() != before;
        drop(settings);
        self.save()?;
        Ok(removed)
    }

    pub(crate) fn list(&self, online: &HashSet<String>) -> Vec<RemotePairedDevice> {
        self.settings
            .lock()
            .devices
            .iter()
            .map(|d| RemotePairedDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                paired_at_ms: d.paired_at_ms,
                last_seen_at_ms: d.last_seen_at_ms,
                online: online.contains(&d.id),
            })
            .collect()
    }

    pub(crate) fn device_name(&self, device_id: &str) -> Option<String> {
        self.settings.lock().devices.iter().find(|d| d.id == device_id).map(|d| d.name.clone())
    }

    fn save(&self) -> io::Result<()> {
        let settings = self.settings.lock().clone();
        self.store.save_section(SECTION, serde_json::to_value(settings).map_err(io::Error::other)?)
    }
}
