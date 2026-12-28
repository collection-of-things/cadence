use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use cadence_library::{Library, LibraryDeps};
use cadence_protocol::LibraryQuery;
use cadence_settings::SettingsStore;
use rusqlite::params;
use serde_json::json;
use tempfile::TempDir;

fn fixture_dir() -> PathBuf {
    static GENERATE: Once = Once::new();
    GENERATE.call_once(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/fixtures/generated");
        if !dir.join("tagged.flac").exists() {
            let status = Command::new("bash")
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/gen-fixtures.sh"))
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
                .status()
                .expect("run fixture generator");
            assert!(status.success(), "fixture generator failed");
        }
    });
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/fixtures/generated").canonicalize().expect("generated fixtures")
}

fn rig(dir: &TempDir, roots: &[PathBuf]) -> Arc<Library> {
    let store = Arc::new(SettingsStore::new(dir.path()));
    store.save_section("library", json!({ "roots": roots.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() })).expect("write roots");
    Library::open(LibraryDeps { data_dir: dir.path().to_path_buf(), store, runtime: tokio::runtime::Handle::current() })
        .expect("open library")
}

fn max_rss_bytes() -> u64 {
    unsafe {
        let mut usage = std::mem::zeroed::<libc::rusage>();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
            return 0;
        }
        #[cfg(target_os = "macos")]
        {
            usage.ru_maxrss as u64
        }
        #[cfg(not(target_os = "macos"))]
        {
            usage.ru_maxrss as u64 * 1024
        }
    }
}

fn percentile(values: &[Duration], fraction: f64) -> Duration {
    let index = ((values.len() - 1) as f64 * fraction).round() as usize;
    values[index]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn twenty_thousand_track_query_performance() {
    let dir = tempfile::tempdir().expect("temp dir");
    let library = rig(&dir, &[]);
    let db_path = dir.path().join("library.db");
    let mut conn = rusqlite::Connection::open(&db_path).expect("open generated db");
    conn.pragma_update(None, "journal_mode", "WAL").expect("wal");
    conn.pragma_update(None, "synchronous", "NORMAL").expect("sync");
    let tx = conn.transaction().expect("transaction");
    {
        let mut upsert = tx
            .prepare(
                "INSERT INTO tracks (id, path, title, artists_json, artists_text, primary_artist,
                   album, album_artist, duration_ms, track_number, disc_number, year, genre_json,
                   artwork_path, format, sample_rate_hz, bit_depth, channels, replay_gain_db,
                   mtime_ms, size, availability, lyrics)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .expect("prepare insert");
        let mut fts = tx
            .prepare("INSERT INTO tracks_fts (rowid, title, artists, album) VALUES ((SELECT rowid FROM tracks WHERE path = ?), ?, ?, ?)")
            .expect("prepare fts");
        for i in 0..20_000u32 {
            let artist = format!("Artist {:03}", i % 500);
            let album = format!("Album {:04}", i % 1000);
            let title = format!("Song {:05}", i);
            let path = format!("/perf/{i:05}.flac");
            let artists_json = json!([artist]).to_string();
            let genre_json = json!(["Rock"]).to_string();
            upsert
                .execute(params![
                    format!("local:{i:024x}"),
                    path,
                    title,
                    artists_json,
                    artist,
                    artist,
                    album,
                    Option::<String>::None,
                    180_000i64,
                    i64::from(i % 12 + 1),
                    1i64,
                    2_000i64 + i64::from(i % 27),
                    genre_json,
                    Option::<String>::None,
                    "FLAC",
                    44_100i64,
                    16i64,
                    2i64,
                    Option::<f64>::None,
                    1i64,
                    1i64,
                    "available",
                    Option::<String>::None,
                ])
                .expect("insert track");
            fts.execute(params![
                format!("/perf/{i:05}.flac"),
                format!("Song {i:05}"),
                format!("Artist {:03}", i % 500),
                format!("Album {:04}", i % 1000)
            ])
            .expect("insert fts");
        }
    }
    tx.commit().expect("commit generated tracks");
    drop(conn);

    let baseline_rss = max_rss_bytes();
    let mut text_times = Vec::new();
    for _ in 0..40 {
        let start = Instant::now();
        let rows =
            library.tracks(LibraryQuery { text: Some("Song 19999".to_string()), ..LibraryQuery::default() }).await.expect("text query");
        assert_eq!(rows.len(), 1);
        text_times.push(start.elapsed());
    }
    text_times.sort();
    let text_median = percentile(&text_times, 0.5);
    let text_p95 = percentile(&text_times, 0.95);
    assert!(text_median < Duration::from_millis(10), "median text query {text_median:?}");

    let start = Instant::now();
    let all = library.tracks(LibraryQuery::default()).await.expect("all tracks");
    assert_eq!(all.len(), 20_000);
    let all_time = start.elapsed();
    drop(all);

    let start = Instant::now();
    let albums = library.albums(LibraryQuery::default()).await.expect("albums");
    assert_eq!(albums.len(), 1000);
    let album_time = start.elapsed();
    let start = Instant::now();
    let artists = library.artists(LibraryQuery::default()).await.expect("artists");
    assert_eq!(artists.len(), 500);
    let artist_time = start.elapsed();
    let peak_rss = max_rss_bytes();
    println!(
        "PERF_20K text_median_ms={:.3} text_p95_ms={:.3} all_20k_ms={:.3} albums_ms={:.3} artists_ms={:.3} baseline_rss_mb={:.1} peak_rss_mb={:.1}",
        text_median.as_secs_f64() * 1000.0,
        text_p95.as_secs_f64() * 1000.0,
        all_time.as_secs_f64() * 1000.0,
        album_time.as_secs_f64() * 1000.0,
        artist_time.as_secs_f64() * 1000.0,
        baseline_rss as f64 / 1_048_576.0,
        peak_rss as f64 / 1_048_576.0,
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scan_speed_with_real_tagged_files() {
    let music = tempfile::tempdir().expect("music dir");
    let src = fixture_dir().join("tagged.flac");
    for i in 0..100 {
        std::fs::copy(&src, music.path().join(format!("copy-{i:03}.flac"))).expect("copy fixture");
    }
    let data = tempfile::tempdir().expect("data dir");
    let library = rig(&data, &[music.path().to_path_buf()]);
    let start = Instant::now();
    library.rescan().await.expect("scan");
    let elapsed = start.elapsed();
    let count = library.counts().await.expect("counts").tracks;
    assert_eq!(count, 100);
    println!(
        "PERF_SCAN files={count} elapsed_ms={:.1} files_per_sec={:.1}",
        elapsed.as_secs_f64() * 1000.0,
        f64::from(count) / elapsed.as_secs_f64()
    );
}
