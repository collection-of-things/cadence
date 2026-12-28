use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

/// A request head (line and headers) larger than this is refused, as Node does at 16 KiB.
const MAX_HEAD_BYTES: usize = 16 * 1024;

/// Bounds on what the LAN listener accepts. The Electron server leaves these to Node's defaults;
/// every one here is stricter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerLimits {
    /// Open connections across all clients, WebSockets included.
    pub max_connections: usize,
    /// Open connections from one client address, so one device cannot use every slot.
    pub max_connections_per_ip: usize,
    /// How long a client may take to send a request head, which also closes idle keep-alive connections.
    pub header_read_timeout: Duration,
    /// How long a pairing request body may take to arrive.
    pub body_read_timeout: Duration,
    /// How long one WebSocket write may stall before the phone is dropped as too slow.
    pub write_timeout: Duration,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            max_connections: 128,
            max_connections_per_ip: 32,
            header_read_timeout: Duration::from_secs(10),
            body_read_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Default)]
struct SlotTable {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

struct Slots {
    limits: ServerLimits,
    table: Mutex<SlotTable>,
}

/// One connection's claim on the limits. It lives inside the IO object, so an upgraded
/// WebSocket keeps its slot until the socket closes.
struct Slot {
    slots: Arc<Slots>,
    ip: IpAddr,
}

impl Slots {
    fn acquire(self: &Arc<Self>, ip: IpAddr) -> Option<Slot> {
        let ip = ip.to_canonical();
        let mut table = self.table.lock();
        if table.total >= self.limits.max_connections || table.per_ip.get(&ip).copied().unwrap_or(0) >= self.limits.max_connections_per_ip {
            return None;
        }
        table.total += 1;
        *table.per_ip.entry(ip).or_insert(0) += 1;
        Some(Slot { slots: self.clone(), ip })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut table = self.slots.table.lock();
        table.total = table.total.saturating_sub(1);
        if let Some(count) = table.per_ip.get_mut(&self.ip) {
            *count -= 1;
            if *count == 0 {
                table.per_ip.remove(&self.ip);
            }
        }
    }
}

struct CountedStream {
    stream: TcpStream,
    _slot: Slot,
}

impl AsyncRead for CountedStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for CountedStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }

    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bufs: &[io::IoSlice<'_>]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

/// Accept connections until `shutdown` fires or its sender is dropped. Connections over a limit are
/// closed before any byte is read. Dropping the task aborts every connection still open.
pub(crate) async fn serve(listener: TcpListener, app: Router, limits: ServerLimits, mut shutdown: oneshot::Receiver<()>) {
    let slots = Arc::new(Slots { limits, table: Mutex::new(SlotTable::default()) });
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => {
                let (stream, peer) = match accepted {
                    Ok(accepted) => accepted,
                    Err(_) => {
                        // Out of descriptors or a reset during accept: back off instead of spinning.
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let Some(slot) = slots.acquire(peer.ip()) else { continue };
                let _ = stream.set_nodelay(true);
                let io = TokioIo::new(CountedStream { stream, _slot: slot });
                let service = TowerToHyperService::new(app.clone());
                connections.spawn(async move {
                    let mut builder = http1::Builder::new();
                    builder.timer(TokioTimer::new()).header_read_timeout(limits.header_read_timeout).max_buf_size(MAX_HEAD_BYTES);
                    let _ = builder.serve_connection(io, service).with_upgrades().await;
                });
            }
        }
    }
}
