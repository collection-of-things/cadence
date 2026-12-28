//! Plays files through the real engine into the null sink, all at once and in real time, and writes
//! what a listener of the spectrum gets: `spectrum <out-dir> <seconds> <file>...`. One line per
//! frame with its place in the song in milliseconds, then its bands in dB. No device is opened.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cadence_engine::{AudioEngine, EngineOptions};
use cadence_protocol::{
    AdapterEvent, ArtistRef, Availability, PlaybackLease, ProviderId, QueueItem, Result, RouteId, TrackRef, TrackSource, now_ms,
};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(out), Some(seconds)) = (args.next().map(PathBuf::from), args.next().and_then(|s| s.parse::<u64>().ok())) else {
        eprintln!("usage: spectrum <out-dir> <seconds> <file>...");
        std::process::exit(2);
    };
    let mut playing = Vec::new();
    for path in args.map(PathBuf::from) {
        let engine = AudioEngine::new(EngineOptions { null_sink: true, null_rate: 44_100, ..Default::default() });
        let adapter = engine.local_adapter();
        // Frames say when they are heard. Every position says which moment of the song that is.
        let heard = Arc::new(Mutex::new((Vec::new(), Vec::new())));
        let sink = heard.clone();
        adapter.set_event_sink(Arc::new(move |event| {
            let Ok(mut heard) = sink.lock() else { return };
            match event {
                AdapterEvent::Fft(frame) => heard.0.push(frame),
                AdapterEvent::Position { position_ms, at_ms, .. } => heard.1.push(at_ms - position_ms),
                _ => {}
            }
        }));
        let lease = PlaybackLease { generation_id: 1, route: RouteId::Local, queue_id: Arc::from("q"), issued_at_ms: now_ms() };
        engine.set_spectrum_enabled(true);
        adapter.play(&item(&path), &lease, None).await?;
        playing.push((path, engine, adapter, heard));
    }
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    for (path, engine, _adapter, heard) in playing {
        engine.shutdown();
        let Ok(mut heard) = heard.lock() else { continue };
        let (frames, starts) = &mut *heard;
        starts.sort_by(f64::total_cmp);
        let start = starts.get(starts.len() / 2).copied().unwrap_or_default();
        let spread = starts.last().zip(starts.first()).map_or(0.0, |(last, first)| last - first);
        let mut text = String::new();
        for frame in frames.iter() {
            let _ = write!(text, "{:.1}", frame.at_ms - start);
            for band in frame.bands.iter() {
                let _ = write!(text, " {band:.1}");
            }
            text.push('\n');
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        println!("{name}: {} frames, the song's clock moved by {spread:.0} ms", frames.len());
        std::fs::write(out.join(name + ".txt"), text).map_err(|error| cadence_protocol::CadenceError::new(error.to_string()))?;
    }
    Ok(())
}

fn item(path: &Path) -> QueueItem {
    QueueItem {
        queue_id: Arc::from("q"),
        track: Arc::new(TrackRef {
            id: "local:q".into(),
            route: RouteId::Local,
            provider: ProviderId::Local,
            title: "spectrum".into(),
            artists: vec![ArtistRef { name: "spectrum".into(), provider_id: None }],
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
