//! Holds the engine in one state against the null sink so memory, CPU and
//! wakeups can be sampled from outside. Never opens a device.
//!
//! `measure <idle|playing|playing-nofft|paused|stopped> <file>`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cadence_engine::{AudioEngine, EngineOptions};
use cadence_protocol::{ArtistRef, Availability, PlaybackLease, ProviderId, QueueItem, Result, RouteId, TrackRef, TrackSource, now_ms};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(mode), Some(path)) = (args.next(), args.next().map(PathBuf::from)) else {
        eprintln!("usage: measure <idle|playing|playing-nofft|paused|stopped> <file>");
        std::process::exit(2);
    };
    let engine = AudioEngine::new(EngineOptions { null_sink: true, null_rate: 44_100, ..Default::default() });
    let adapter = engine.local_adapter();
    adapter.set_event_sink(Arc::new(|_| {}));
    let lease = PlaybackLease { generation_id: 1, route: RouteId::Local, queue_id: Arc::from("q"), issued_at_ms: now_ms() };
    let item = item(&path);
    match mode.as_str() {
        "idle" => {}
        "playing" | "playing-nofft" | "paused" | "stopped" => {
            engine.set_spectrum_enabled(mode != "playing-nofft");
            adapter.play(&item, &lease, None).await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
            if mode == "paused" {
                adapter.pause(&lease).await?;
            } else if mode == "stopped" {
                adapter.stop(&lease).await?;
            }
        }
        other => {
            eprintln!("unknown mode {other}");
            std::process::exit(2);
        }
    }
    println!("ready");
    tokio::time::sleep(Duration::from_secs(120)).await;
    engine.shutdown();
    Ok(())
}

fn item(path: &std::path::Path) -> QueueItem {
    QueueItem {
        queue_id: Arc::from("q"),
        track: Arc::new(TrackRef {
            id: "local:q".into(),
            route: RouteId::Local,
            provider: ProviderId::Local,
            title: "measure".into(),
            artists: vec![ArtistRef { name: "measure".into(), provider_id: None }],
            album: None,
            duration_ms: 0.0,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
            artwork: None,
            source: TrackSource::File { path: path.to_string_lossy().into_owned(), format: None },
            replay_gain_db: None,
            lyrics: None,
            lyrics_offset_ms: None,
            availability: Availability::Available,
            availability_detail: None,
        }),
        origin: None,
    }
}
