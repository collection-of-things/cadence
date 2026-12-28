use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use cadence_library::{Library, LibraryDeps};
use cadence_protocol::LibraryQuery;
use cadence_settings::SettingsStore;
use rusqlite::types::Value as SqlValue;
use serde_json::{Value as JsonValue, json};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().expect("repo root")
}

fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg").args(args).status().expect("run ffmpeg");
    assert!(status.success(), "ffmpeg failed: {args:?}");
}

fn make_audio(root: &Path) {
    ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "color=c=0x2244aa:size=512x512:duration=0.04",
        "-frames:v",
        "1",
        root.join("cover.png").to_str().expect("utf-8 test path"),
    ]);
    ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=500:duration=3:sample_rate=44100",
        "-i",
        root.join("cover.png").to_str().expect("utf-8 test path"),
        "-map",
        "0:a",
        "-map",
        "1:v",
        "-c:a",
        "flac",
        "-c:v",
        "png",
        "-metadata",
        "title=Fixture Title",
        "-metadata",
        "artist=Fixture Artist",
        "-metadata",
        "album=Fixture Album",
        "-metadata",
        "track=1",
        "-metadata",
        "date=2026",
        "-disposition:v",
        "attached_pic",
        root.join("tagged.flac").to_str().expect("utf-8 test path"),
    ]);
    ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=660:duration=3:sample_rate=44100",
        "-c:a",
        "libmp3lame",
        "-q:a",
        "2",
        root.join("tone-660.mp3").to_str().expect("utf-8 test path"),
    ]);
    ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=550:duration=3:sample_rate=44100",
        "-c:a",
        "alac",
        root.join("tone-550.m4a").to_str().expect("utf-8 test path"),
    ]);
    ffmpeg(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=880:duration=3:sample_rate=44100",
        "-c:a",
        "pcm_s16le",
        root.join("tone-880.wav").to_str().expect("utf-8 test path"),
    ]);
}

fn sql_rows(db: &Path, sql: &str) -> Vec<JsonValue> {
    let conn = rusqlite::Connection::open(db).expect("open sqlite rows");
    let mut stmt = conn.prepare(sql).expect("prepare row query");
    let names = stmt.column_names().map(|name| (*name).to_string()).collect::<Vec<_>>();
    let rows = stmt
        .query_map([], |row| {
            let mut values = serde_json::Map::new();
            for (index, name) in names.iter().enumerate() {
                let value = match row.get::<_, SqlValue>(index)? {
                    SqlValue::Null => JsonValue::Null,
                    SqlValue::Integer(v) => json!(v),
                    SqlValue::Real(v) => json!(v),
                    SqlValue::Text(v) => json!(v),
                    SqlValue::Blob(v) => json!(format!("blob:{}", v.len())),
                };
                values.insert(name.clone(), value);
            }
            Ok(JsonValue::Object(values))
        })
        .expect("query rows");
    rows.collect::<rusqlite::Result<Vec<_>>>().expect("collect rows")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typescript_and_rust_scanners_write_the_same_rows() {
    let repo = repo_root();
    let temp = tempfile::tempdir().expect("temp dir");
    let music = temp.path().join("music");
    std::fs::create_dir_all(&music).expect("music dir");
    make_audio(&music);

    let data = temp.path().join("data");
    let thumbs = data.join("thumbnails");
    let ts_out = temp.path().join("ts-rows.json");
    let ts_test = temp.path().join("scan-compat.test.ts");
    let db_import = repo.join("apps/desktop/src/library/library-db.js");
    let scanner_import = repo.join("apps/desktop/src/library/scanner.js");
    std::fs::write(
        &ts_test,
        format!(
            r#"import {{ writeFileSync }} from "node:fs";
import {{ it }} from "vitest";
import {{ LibraryDb }} from {:?};
import {{ LibraryScanner }} from {:?};

it("scan compatibility fixture", async () => {{
  const db = new LibraryDb(":memory:");
  const scanner = new LibraryScanner(process.env.CADENCE_TS_THUMBS!, {{
    resize: async () => new Uint8Array([1]),
  }});
  for await (const file of scanner.walkAudioFiles(process.env.CADENCE_TS_SCAN_ROOT!)) {{
    const rec = await scanner.scanFile(file);
    if (rec) db.upsertTrack(rec);
  }}
  const inner = (db as any).db;
  writeFileSync(process.env.CADENCE_TS_SCAN_OUT!, JSON.stringify({{
    tracks: inner.prepare("select * from tracks order by path").all(),
    fts: inner.prepare("select rowid, title, artists, album from tracks_fts order by rowid").all(),
  }}));
  db.close();
}});
"#,
            db_import.to_string_lossy(),
            scanner_import.to_string_lossy()
        ),
    )
    .expect("write TypeScript compatibility test");
    let status = Command::new("pnpm")
        .args(["--filter", "@cadence/desktop", "exec", "vitest", "run"])
        .arg("scan-compat.test.ts")
        .arg("--root")
        .arg(temp.path().canonicalize().expect("canonical temp root"))
        .current_dir(&repo)
        .env("CADENCE_TS_SCAN_ROOT", &music)
        .env("CADENCE_TS_SCAN_OUT", &ts_out)
        .env("CADENCE_TS_THUMBS", &thumbs)
        .status()
        .expect("run TypeScript scanner through vitest");
    assert!(status.success(), "TypeScript scanner compatibility run failed");
    let ts_json: JsonValue = serde_json::from_slice(&std::fs::read(&ts_out).expect("read TypeScript rows")).expect("parse TypeScript rows");

    std::fs::create_dir_all(&data).expect("data dir");
    let store = Arc::new(SettingsStore::new(&data));
    store.save_section("library", json!({ "roots": [music.to_string_lossy()] })).expect("save root");
    let library = Library::open(LibraryDeps { data_dir: data.clone(), store, runtime: tokio::runtime::Handle::current() })
        .expect("open Rust library");
    library.rescan().await.expect("Rust scan");

    let rust_db = data.join("library.db");
    let rust_tracks = sql_rows(&rust_db, "select * from tracks order by path");
    let rust_fts = sql_rows(&rust_db, "select rowid, title, artists, album from tracks_fts order by rowid");
    assert_eq!(rust_tracks, serde_json::from_value::<Vec<JsonValue>>(ts_json["tracks"].clone()).expect("typescript rows shape"));
    assert_eq!(rust_fts, serde_json::from_value::<Vec<JsonValue>>(ts_json["fts"].clone()).expect("typescript fts shape"));
}

/// Runs a vitest file from `temp` against the Electron app's library code.
fn run_vitest(temp: &Path, name: &str, source: &str, env: &[(&str, &Path)]) {
    let repo = repo_root();
    std::fs::write(temp.join(name), source).expect("write TypeScript compatibility test");
    let mut command = Command::new("pnpm");
    command
        .args(["--filter", "@cadence/desktop", "exec", "vitest", "run"])
        .arg(name)
        .arg("--root")
        .arg(temp.canonicalize().expect("canonical temp root"))
        .current_dir(&repo);
    for (key, value) in env {
        command.env(key, value);
    }
    assert!(command.status().expect("run vitest").success(), "TypeScript run {name} failed");
}

fn ts_dump_source() -> String {
    let repo = repo_root();
    let db_import = repo.join("apps/desktop/src/library/library-db.js");
    let scanner_import = repo.join("apps/desktop/src/library/scanner.js");
    format!(
        r#"import {{ writeFileSync }} from "node:fs";
import {{ it }} from "vitest";
import {{ LibraryDb }} from {:?};
import {{ LibraryScanner }} from {:?};

it("dump the library the way the Electron app sees it", async () => {{
  const db = new LibraryDb(process.env.CADENCE_TS_DB!);
  if (process.env.CADENCE_TS_SCAN_ROOT) {{
    const scanner = new LibraryScanner(process.env.CADENCE_TS_THUMBS!, {{ resize: async () => new Uint8Array([1]) }});
    for await (const file of scanner.walkAudioFiles(process.env.CADENCE_TS_SCAN_ROOT)) {{
      const rec = await scanner.scanFile(file);
      if (rec) db.upsertTrack(rec);
    }}
  }}
  const inner = (db as any).db;
  const tracks = db.tracks({{}});
  writeFileSync(process.env.CADENCE_TS_OUT!, JSON.stringify({{
    tracks,
    full: tracks.map((t) => db.track(t.id)),
    albums: db.albums({{}}),
    artists: db.artists({{}}),
    counts: db.counts(),
    search: db.tracks({{ text: "Fixt" }}),
    byArtist: db.tracks({{ artist: "Fixture Artist" }}),
    schema: inner.prepare("select type, name, tbl_name, sql from sqlite_master where name not like 'sqlite_%' order by name").all(),
    columns: inner.prepare("pragma table_info(tracks)").all(),
  }}));
  db.close();
}});
"#,
        db_import.to_string_lossy(),
        scanner_import.to_string_lossy()
    )
}

/// JSON numbers from Rust floats and from JavaScript compare equal when they hold the same value.
fn normalize(value: JsonValue) -> JsonValue {
    match value {
        JsonValue::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => json!(f as i64),
            _ => JsonValue::Number(n),
        },
        JsonValue::Array(items) => JsonValue::Array(items.into_iter().map(normalize).collect()),
        JsonValue::Object(map) => JsonValue::Object(map.into_iter().map(|(k, v)| (k, normalize(v))).collect()),
        other => other,
    }
}

async fn rust_dump(library: &Library) -> JsonValue {
    let tracks = library.tracks(LibraryQuery::default()).await.expect("tracks");
    let mut full = Vec::new();
    for track in &tracks {
        full.push(library.track(&track.id).await.expect("track").expect("indexed"));
    }
    normalize(json!({
        "tracks": tracks,
        "full": full,
        "albums": library.albums(LibraryQuery::default()).await.expect("albums"),
        "artists": library.artists(LibraryQuery::default()).await.expect("artists"),
        "counts": library.counts().await.expect("counts"),
        "search": library.tracks(LibraryQuery { text: Some("Fixt".into()), ..LibraryQuery::default() }).await.expect("search"),
        "byArtist": library.tracks(LibraryQuery { artist: Some("Fixture Artist".into()), ..LibraryQuery::default() }).await.expect("by artist"),
    }))
}

fn open_library(data: &Path, music: &Path) -> Arc<Library> {
    let store = Arc::new(SettingsStore::new(data));
    store.save_section("library", json!({ "roots": [music.to_string_lossy()] })).expect("save root");
    Library::open(LibraryDeps { data_dir: data.to_path_buf(), store, runtime: tokio::runtime::Handle::current() })
        .expect("open Rust library")
}

fn assert_same_api(rust: &JsonValue, ts: &JsonValue) {
    assert_eq!(rust["tracks"].as_array().map(Vec::len), Some(4), "the fixture set was not indexed");
    for key in ["tracks", "full", "albums", "artists", "counts", "search", "byArtist"] {
        assert_eq!(rust[key], normalize(ts[key].clone()), "{key} differs between the Rust and Electron readers");
    }
}

/// A database the Electron app wrote must open, read and survive a rescan in Rust unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn electron_database_opens_in_rust_and_a_rescan_leaves_it_unchanged() {
    let temp = tempfile::tempdir().expect("temp dir");
    let music = temp.path().join("music");
    std::fs::create_dir_all(&music).expect("music dir");
    make_audio(&music);
    let data = temp.path().join("data");
    std::fs::create_dir_all(&data).expect("data dir");
    let out = temp.path().join("ts-dump.json");
    run_vitest(
        temp.path(),
        "electron-writes.test.ts",
        &ts_dump_source(),
        &[
            ("CADENCE_TS_DB", &data.join("library.db")),
            ("CADENCE_TS_SCAN_ROOT", &music),
            ("CADENCE_TS_THUMBS", &data.join("thumbnails")),
            ("CADENCE_TS_OUT", &out),
        ],
    );
    let ts: JsonValue = serde_json::from_slice(&std::fs::read(&out).expect("read dump")).expect("parse dump");

    let library = open_library(&data, &music);
    assert_same_api(&rust_dump(&library).await, &ts);
    let before = sql_rows(&data.join("library.db"), "select * from tracks order by path");
    library.rescan().await.expect("Rust rescan");
    assert_eq!(sql_rows(&data.join("library.db"), "select * from tracks order by path"), before, "rescan rewrote unchanged rows");
}

/// A database Rust wrote must open in the Electron app with the same schema and the same answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rust_database_opens_in_electron_with_the_same_schema_and_answers() {
    let temp = tempfile::tempdir().expect("temp dir");
    let music = temp.path().join("music");
    std::fs::create_dir_all(&music).expect("music dir");
    make_audio(&music);
    let rust_data = temp.path().join("rust-data");
    let ts_data = temp.path().join("ts-data");
    std::fs::create_dir_all(&rust_data).expect("data dir");
    std::fs::create_dir_all(&ts_data).expect("data dir");

    let library = open_library(&rust_data, &music);
    library.rescan().await.expect("Rust scan");
    let id = library.tracks(LibraryQuery::default()).await.expect("tracks")[0].id.clone();
    let lyrics = temp.path().join("lyrics.lrc");
    std::fs::write(&lyrics, "[00:01.00]Imported\n").expect("lyrics file");
    library.import_lyrics(&id, &lyrics).await.expect("import lyrics");
    library.set_lyrics_offset(&id, -250.0).await.expect("lyrics offset");
    let rust = rust_dump(&library).await;
    drop(library);

    let read_out = temp.path().join("ts-reads-rust.json");
    run_vitest(
        temp.path(),
        "electron-reads.test.ts",
        &ts_dump_source(),
        &[("CADENCE_TS_DB", &rust_data.join("library.db")), ("CADENCE_TS_OUT", &read_out)],
    );
    let ts_read: JsonValue = serde_json::from_slice(&std::fs::read(&read_out).expect("read dump")).expect("parse dump");
    assert_same_api(&rust, &ts_read);

    // The schema Electron creates itself is the one Rust created.
    let fresh_out = temp.path().join("ts-fresh.json");
    run_vitest(
        temp.path(),
        "electron-fresh.test.ts",
        &ts_dump_source(),
        &[("CADENCE_TS_DB", &ts_data.join("library.db")), ("CADENCE_TS_OUT", &fresh_out)],
    );
    let ts_fresh: JsonValue = serde_json::from_slice(&std::fs::read(&fresh_out).expect("read dump")).expect("parse dump");
    assert_eq!(ts_read["schema"], ts_fresh["schema"]);
    assert_eq!(ts_read["columns"], ts_fresh["columns"]);
}
