use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, Once};

use cadence_library::{Library, LibraryDeps};
use cadence_protocol::{Availability, LibraryQuery, ScanPhase, ScanProgress, TrackSource};
use cadence_settings::SettingsStore;
use serde_json::json;
use tempfile::TempDir;

struct Rig {
    library: Arc<Library>,
    dir: TempDir,
}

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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/fixtures/generated").canonicalize().expect("generated audio fixtures exist")
}

fn rig(roots: &[PathBuf]) -> Rig {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Arc::new(SettingsStore::new(dir.path()));
    store.save_section("library", json!({ "roots": roots.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() })).expect("write roots");
    let library = Library::open(LibraryDeps { data_dir: dir.path().to_path_buf(), store, runtime: tokio::runtime::Handle::current() })
        .expect("open library");
    Rig { library, dir }
}

async fn scanned_fixture_rig() -> Rig {
    let rig = rig(&[fixture_dir()]);
    rig.library.rescan().await.expect("scan fixtures");
    rig
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn indexes_real_fixture_files_and_parses_tags() {
    let rig = scanned_fixture_rig().await;
    let tracks = rig.library.tracks(LibraryQuery::default()).await.expect("tracks");
    assert!(tracks.len() >= 7);
    let tagged = tracks
        .iter()
        .find(|track| matches!(&track.source, TrackSource::File { path, .. } if path.ends_with("tagged.flac")))
        .expect("tagged fixture");
    assert_eq!(tagged.title, "Fixture Title");
    assert_eq!(tagged.artists.first().map(|a| a.name.as_str()), Some("Fixture Artist"));
    assert_eq!(tagged.album.as_deref(), Some("Fixture Album"));
    assert_eq!(tagged.track_number, Some(1.0));
    assert_eq!(tagged.year, Some(2026.0));
    assert_eq!(tagged.availability, Availability::Available);
    let artwork = tagged.artwork.as_ref().expect("artwork");
    assert!(artwork.url.starts_with("cadence-art://artwork/"));
    let artwork_file = rig.library.artwork_file(&tagged.id).expect("artwork file inside thumbnails");
    assert!(artwork_file.exists());
    assert!(artwork_file.starts_with(rig.dir.path().join("thumbnails")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_scan_progress_phases() {
    let rig = rig(&[fixture_dir()]);
    let progress = Arc::new(Mutex::new(Vec::<ScanProgress>::new()));
    let seen = progress.clone();
    rig.library.subscribe(Arc::new(move |p| seen.lock().expect("progress lock").push(p)));
    rig.library.rescan().await.expect("scan fixtures");
    let progress = progress.lock().expect("progress lock");
    let phases = progress.iter().map(|p| p.phase).collect::<Vec<_>>();
    assert!(phases.contains(&ScanPhase::Scanning));
    assert_eq!(phases.last(), Some(&ScanPhase::Idle));
    let scanning = progress.iter().find(|p| p.phase == ScanPhase::Scanning).expect("scanning progress");
    assert!(scanning.total.expect("total") > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fts5_text_search_finds_title_artist_album_and_prefixes() {
    let rig = scanned_fixture_rig().await;
    for text in ["Fixture Title", "Fixture Artist", "Fixture Album", "Fixt"] {
        let rows = rig.library.tracks(LibraryQuery { text: Some(text.to_string()), ..LibraryQuery::default() }).await.expect("text query");
        assert!(rows.iter().any(|track| track.title == "Fixture Title"), "query {text}");
    }
    let tone =
        rig.library.tracks(LibraryQuery { text: Some("tone-880".to_string()), ..LibraryQuery::default() }).await.expect("tone query");
    assert!(tone.iter().any(|track| matches!(&track.source, TrackSource::File { path, .. } if path.ends_with("tone-880.wav"))));
    let none = rig.library.tracks(LibraryQuery { text: Some("zzzqqq".to_string()), ..LibraryQuery::default() }).await.expect("empty query");
    assert!(none.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn albums_and_artists_aggregate() {
    let rig = scanned_fixture_rig().await;
    let albums = rig.library.albums(LibraryQuery::default()).await.expect("albums");
    let fixture_album = albums.iter().find(|album| album.title == "Fixture Album").expect("fixture album");
    assert_eq!(fixture_album.artist, "Fixture Artist");
    assert_eq!(fixture_album.track_count, 1);
    let counts = rig.library.counts().await.expect("counts");
    assert_eq!(counts.albums as usize, albums.len());
    assert_eq!(counts.tracks as usize, rig.library.tracks(LibraryQuery::default()).await.expect("tracks").len());
    let artists = rig.library.artists(LibraryQuery::default()).await.expect("artists");
    let fixture = artists.iter().find(|artist| artist.name == "Fixture Artist").expect("fixture artist");
    assert_eq!(fixture.track_count, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incremental_rescan_skips_unchanged_and_picks_up_changes() {
    let music = tempfile::tempdir().expect("music dir");
    let src = fixture_dir().join("tagged.flac");
    let dst = music.path().join("copy.flac");
    std::fs::copy(&src, &dst).expect("copy fixture");
    let rig = rig(&[music.path().to_path_buf()]);
    rig.library.rescan().await.expect("initial scan");
    assert_eq!(rig.library.tracks(LibraryQuery::default()).await.expect("tracks").len(), 1);
    rig.library.rescan().await.expect("unchanged rescan");
    assert_eq!(rig.library.tracks(LibraryQuery::default()).await.expect("tracks").len(), 1);
    let dst2 = music.path().join("copy2.flac");
    std::fs::copy(&src, &dst2).expect("copy second fixture");
    rig.library.rescan().await.expect("new-file rescan");
    assert_eq!(rig.library.tracks(LibraryQuery::default()).await.expect("tracks").len(), 2);
    std::fs::remove_file(&dst2).expect("delete second fixture");
    rig.library.rescan().await.expect("delete rescan");
    assert_eq!(rig.library.tracks(LibraryQuery::default()).await.expect("tracks").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sidecar_and_imported_lyrics_survive_rescans() {
    let music = tempfile::tempdir().expect("music dir");
    std::fs::copy(fixture_dir().join("tagged.flac"), music.path().join("song.flac")).expect("copy fixture");
    let imported_file = music.path().join("downloaded.lrc");
    std::fs::write(&imported_file, "\u{feff}[00:01.00]Imported line\n").expect("write imported lyrics");
    let rig = rig(&[music.path().to_path_buf()]);
    rig.library.rescan().await.expect("initial scan");
    let tracks = rig.library.tracks(LibraryQuery::default()).await.expect("tracks");
    let id = tracks[0].id.clone();

    std::fs::write(music.path().join("song.lrc"), "[00:02.00]Sidecar line\n").expect("write sidecar");
    rig.library.rescan().await.expect("sidecar rescan");
    assert_eq!(rig.library.track(&id).await.expect("track").expect("exists").lyrics.as_deref(), Some("[00:02.00]Sidecar line\n"));

    let imported = rig.library.import_lyrics(&id, &imported_file).await.expect("import lyrics");
    assert_eq!(imported.lyrics.as_deref(), Some("[00:01.00]Imported line\n"));
    let offset = rig.library.set_lyrics_offset(&id, -500.0).await.expect("lyrics offset");
    assert_eq!(offset.lyrics_offset_ms, Some(-500.0));
    std::fs::write(music.path().join("song.lrc"), "[00:03.00]Edited sidecar\n").expect("edit sidecar");
    rig.library.rescan().await.expect("final rescan");
    let track = rig.library.track(&id).await.expect("track").expect("exists");
    assert_eq!(track.lyrics.as_deref(), Some("[00:01.00]Imported line\n"));
    assert_eq!(track.lyrics_offset_ms, Some(-500.0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn roots_persist_and_removing_a_root_prunes_it() {
    let root = fixture_dir();
    let rig = rig(&[]);
    rig.library.add_roots(vec![root.clone()]).await.expect("add root");
    assert_eq!(rig.library.roots(), vec![root.clone()]);
    rig.library.rescan().await.expect("scan root");
    assert!(!rig.library.tracks(LibraryQuery::default()).await.expect("tracks").is_empty());
    let reopened = Library::open(LibraryDeps {
        data_dir: rig.dir.path().to_path_buf(),
        store: Arc::new(SettingsStore::new(rig.dir.path())),
        runtime: tokio::runtime::Handle::current(),
    })
    .expect("reopen");
    assert_eq!(reopened.roots(), vec![root.clone()]);
    rig.library.remove_roots(vec![root.clone()]).await.expect("remove root");
    assert!(rig.library.roots().is_empty());
    assert!(rig.library.tracks(LibraryQuery::default()).await.expect("tracks").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unparseable_audio_is_indexed_as_unavailable() {
    let music = tempfile::tempdir().expect("music dir");
    std::fs::write(music.path().join("broken.flac"), b"not audio").expect("write broken audio");
    let rig = rig(&[music.path().to_path_buf()]);
    rig.library.rescan().await.expect("scan");
    let track = rig.library.tracks(LibraryQuery::default()).await.expect("tracks").pop().expect("track");
    assert_eq!(track.title, "broken");
    assert_eq!(track.availability, Availability::Unavailable);
    assert!(matches!(&track.source, TrackSource::File { format: Some(format), .. } if format == "flac"));
    assert_eq!(track.duration_ms, 0.0);
}

async fn wait_until<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if check().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watcher_indexes_new_files_and_forgets_deleted_ones() {
    // The temp directory is under a symlink on macOS, so this also covers events reported with the resolved path.
    let music = tempfile::tempdir().expect("music dir");
    let rig = rig(&[music.path().to_path_buf()]);
    let phases = Arc::new(Mutex::new(Vec::<ScanPhase>::new()));
    let seen = phases.clone();
    rig.library.subscribe(Arc::new(move |p| seen.lock().expect("phase lock").push(p.phase)));
    rig.library.start();
    wait_until("the watcher to start", || async { phases.lock().expect("phase lock").contains(&ScanPhase::Watching) }).await;

    let song = music.path().join("song.flac");
    std::fs::copy(fixture_dir().join("tagged.flac"), &song).expect("copy fixture");
    wait_until("the new file to be indexed", || async { rig.library.tracks(LibraryQuery::default()).await.is_ok_and(|t| t.len() == 1) })
        .await;
    let id = rig.library.tracks(LibraryQuery::default()).await.expect("tracks")[0].id.clone();
    assert_eq!(rig.library.media_file(&id), Some(song.clone()));

    std::fs::write(music.path().join("song.lrc"), "[00:02.00]Dropped beside the song\n").expect("write sidecar");
    wait_until("the sidecar lyrics to appear", || async {
        rig.library.track(&id).await.is_ok_and(|t| t.is_some_and(|t| t.lyrics.as_deref() == Some("[00:02.00]Dropped beside the song\n")))
    })
    .await;

    std::fs::remove_file(&song).expect("delete song");
    wait_until("the deleted file to be forgotten", || async {
        rig.library.tracks(LibraryQuery::default()).await.is_ok_and(|t| t.is_empty())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn database_from_before_the_lyrics_columns_is_migrated_in_place() {
    let dir = tempfile::tempdir().expect("data dir");
    {
        let conn = rusqlite::Connection::open(dir.path().join("library.db")).expect("legacy db");
        conn.execute_batch(
            "CREATE TABLE tracks (
               id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, title TEXT NOT NULL, artists_json TEXT NOT NULL,
               artists_text TEXT NOT NULL, primary_artist TEXT NOT NULL, album TEXT, album_artist TEXT,
               duration_ms INTEGER NOT NULL DEFAULT 0, track_number INTEGER, disc_number INTEGER, year INTEGER,
               genre_json TEXT NOT NULL DEFAULT '[]', artwork_path TEXT, format TEXT, sample_rate_hz INTEGER,
               bit_depth INTEGER, channels INTEGER, replay_gain_db REAL, mtime_ms INTEGER NOT NULL,
               size INTEGER NOT NULL, availability TEXT NOT NULL DEFAULT 'available'
             );
             CREATE VIRTUAL TABLE tracks_fts USING fts5(title, artists, album);
             INSERT INTO tracks (id, path, title, artists_json, artists_text, primary_artist, mtime_ms, size)
             VALUES ('local:old', '/old/song.flac', 'Old Song', '[\"Old Artist\"]', 'Old Artist', 'Old Artist', 1, 1);
             INSERT INTO tracks_fts (rowid, title, artists, album) VALUES (1, 'Old Song', 'Old Artist', '');",
        )
        .expect("legacy rows");
    }
    let store = Arc::new(SettingsStore::new(dir.path()));
    let library =
        Library::open(LibraryDeps { data_dir: dir.path().to_path_buf(), store, runtime: tokio::runtime::Handle::current() }).expect("open");
    let old = library.track("local:old").await.expect("track").expect("legacy row kept");
    assert_eq!(old.title, "Old Song");
    assert_eq!(old.lyrics, None);
    assert_eq!(library.tracks(LibraryQuery { text: Some("Old".into()), ..LibraryQuery::default() }).await.expect("search").len(), 1);
    let updated = library.set_lyrics_offset("local:old", 120.0).await.expect("offset on migrated column");
    assert_eq!(updated.lyrics_offset_ms, Some(120.0));
}
