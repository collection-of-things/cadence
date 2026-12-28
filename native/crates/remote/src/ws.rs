use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use cadence_protocol::{PlaybackCommand, RemoteOutputReport, RemoteServerMessage, now_ms};
use futures_util::{FutureExt, SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use crate::http::bearer;
use crate::service::{ClientParts, Outbound, ServiceInner, heartbeat_interval};

pub(crate) async fn live(
    State(state): State<crate::http::AppState>,
    headers: HeaderMap,
    uri: Uri,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    // The Electron server answers a plain request to /v1/live as an unknown route, before any auth.
    let Ok(ws) = ws else { return crate::http::not_found().await };
    let Some(device) = state.service.devices.authenticate(&bearer(&headers, &uri)) else {
        return crate::http::unauthorized();
    };
    let service = state.service.clone();
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .max_write_buffer_size(256 * 1024)
        .on_upgrade(move |socket| run_socket(service, socket, device.id))
}

async fn run_socket(service: Arc<ServiceInner>, socket: WebSocket, device_id: String) {
    let ClientParts { id, outbound, close } = service.register_client(device_id.clone());
    let (sink, mut stream) = socket.split();
    let alive = Arc::new(AtomicBool::new(true));
    let mut writer =
        service.runtime.spawn(socket_writer(sink, outbound, alive.clone(), close.clone(), service.config.limits.write_timeout));
    let mut close_reader = close;

    loop {
        tokio::select! {
            changed = close_reader.changed() => {
                if changed.is_err() || *close_reader.borrow() {
                    break;
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        // As in the Electron server, each message starts here, in the order the
                        // phone sent them, and the reader does not wait for the coordinator.
                        let text = text.to_string();
                        let runtime = service.runtime.clone();
                        let service = service.clone();
                        let device_id = device_id.clone();
                        let mut handling = Box::pin(async move {
                            handle_text(service, id, &device_id, &text).await;
                        });
                        if (&mut handling).now_or_never().is_none() {
                            runtime.spawn(handling);
                        }
                    }
                    Some(Ok(Message::Binary(_))) | Some(Ok(Message::Ping(_))) => {}
                    Some(Ok(Message::Pong(_))) => alive.store(true, Ordering::Relaxed),
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                }
            }
            _ = &mut writer => break,
        }
    }

    service.finish_client(id, &device_id);
    if !writer.is_finished() {
        writer.abort();
    }
    let _ = writer.await;
}

async fn socket_writer(
    mut sink: futures_util::stream::SplitSink<WebSocket, Message>,
    mut outbound: mpsc::Receiver<Outbound>,
    alive: Arc<AtomicBool>,
    mut close: watch::Receiver<bool>,
    write_timeout: Duration,
) {
    let start = tokio::time::Instant::now() + heartbeat_interval();
    let mut heartbeat = tokio::time::interval_at(start, heartbeat_interval());
    loop {
        tokio::select! {
            biased;
            changed = close.changed() => {
                if changed.is_err() || *close.borrow() {
                    break;
                }
            }
            _ = heartbeat.tick() => {
                if !alive.swap(false, Ordering::Relaxed) {
                    break;
                }
                if send_timed(&mut sink, write_timeout, Message::Ping(bytes::Bytes::new())).await.is_err() {
                    break;
                }
            }
            msg = outbound.recv() => {
                match msg {
                    Some(Outbound::Text(text)) => {
                        if send_timed(&mut sink, write_timeout, Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Outbound::Close { code, reason }) => {
                        let _ = send_timed(&mut sink, write_timeout, Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await;
                        break;
                    }
                    None => break,
                }
            }
        }
    }
}

async fn send_timed(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    write_timeout: Duration,
    msg: Message,
) -> Result<(), ()> {
    match tokio::time::timeout(write_timeout, sink.send(msg)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

fn send_error(service: &ServiceInner, client_id: u64, message: impl Into<String>) {
    service.queue_message_to_client_id(client_id, &RemoteServerMessage::Error { message: message.into(), server_now_ms: now_ms() }, true);
}

async fn handle_text(service: Arc<ServiceInner>, client_id: u64, device_id: &str, text: &str) {
    let msg = match serde_json::from_str::<Value>(text) {
        Ok(msg) => msg,
        Err(_) => {
            send_error(&service, client_id, "messages must be JSON");
            return;
        }
    };
    let Some(kind) = msg.get("kind").and_then(Value::as_str) else {
        send_error(&service, client_id, "unknown message kind");
        return;
    };
    match kind {
        "ping" => {}
        "output" => {
            let Some(report) = msg.get("output").and_then(parse_output_report) else {
                send_error(&service, client_id, "output report is malformed");
                return;
            };
            service.output_report(device_id, report);
        }
        "release" => service.release(device_id),
        "command" => {
            let command_value = msg.get("command").cloned().unwrap_or(Value::Null);
            let command = match serde_json::from_value::<PlaybackCommand>(command_value) {
                Ok(command) => command,
                Err(e) => {
                    send_error(&service, client_id, format!("invalid IPC payload: {e}"));
                    return;
                }
            };
            if !is_remote_command(&command) {
                send_error(&service, client_id, format!("\"{}\" is not allowed from a phone", playback_kind(&command)));
                return;
            }
            let _ = service.devices.touch(device_id);
            if service.route_command(&command) {
                return;
            }
            if let Err(e) = service.host.handle_command(command).await {
                send_error(&service, client_id, e.message);
            }
        }
        _ => send_error(&service, client_id, "unknown message kind"),
    }
}

fn parse_output_report(value: &Value) -> Option<RemoteOutputReport> {
    let object = value.as_object()?;
    let queue_id = object.get("queueId")?.as_str().filter(|s| !s.is_empty())?;
    let playing = object.get("playing")?.as_bool()?;
    let position_ms = object.get("positionMs")?.as_f64()?.max(0.0);
    let duration_ms = object.get("durationMs")?.as_f64()?.max(0.0);
    let volume = object.get("volume")?.as_f64()?.clamp(0.0, 1.0);
    Some(RemoteOutputReport { queue_id: queue_id.into(), playing, position_ms, duration_ms, volume })
}

fn is_remote_command(command: &PlaybackCommand) -> bool {
    matches!(
        command,
        PlaybackCommand::Play { .. }
            | PlaybackCommand::Pause
            | PlaybackCommand::Resume
            | PlaybackCommand::Stop
            | PlaybackCommand::Next
            | PlaybackCommand::Previous
            | PlaybackCommand::Seek { .. }
            | PlaybackCommand::SetVolume { .. }
            | PlaybackCommand::SetMuted { .. }
            | PlaybackCommand::SetRepeat { .. }
            | PlaybackCommand::SetShuffle { .. }
    )
}

fn playback_kind(command: &PlaybackCommand) -> &'static str {
    match command {
        PlaybackCommand::SetQueue { .. } => "setQueue",
        PlaybackCommand::InsertNext { .. } => "insertNext",
        PlaybackCommand::Append { .. } => "append",
        PlaybackCommand::Remove { .. } => "remove",
        PlaybackCommand::Move { .. } => "move",
        PlaybackCommand::Play { .. } => "play",
        PlaybackCommand::Pause => "pause",
        PlaybackCommand::Resume => "resume",
        PlaybackCommand::Stop => "stop",
        PlaybackCommand::Next => "next",
        PlaybackCommand::Previous => "previous",
        PlaybackCommand::Seek { .. } => "seek",
        PlaybackCommand::SetVolume { .. } => "setVolume",
        PlaybackCommand::SetMuted { .. } => "setMuted",
        PlaybackCommand::SetRepeat { .. } => "setRepeat",
        PlaybackCommand::SetShuffle { .. } => "setShuffle",
        PlaybackCommand::SwitchRoute { .. } => "switchRoute",
        PlaybackCommand::SetFidelityMode { .. } => "setFidelityMode",
        PlaybackCommand::SetReplayGain { .. } => "setReplayGain",
    }
}
