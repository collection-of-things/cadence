use std::collections::HashMap;
use std::path::Path;

use cadence_protocol::{
    ArtistRef, ArtworkRef, Availability, CadenceError, LibraryAlbum, LibraryArtist, LibraryCounts, LibraryQuery, Result, TrackRef,
    TrackSource,
};
use parking_lot::Mutex;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params_from_iter};

use crate::artwork_url_for_path;

/// What [`track_from_row`] reads, by position: looking 15 columns up by name in every row is slow.
const LIST_COLUMNS: &str = "id, path, title, artists_json, album, duration_ms, track_number, disc_number,
  year, genre_json, artwork_path, format, replay_gain_db, availability, lyrics_offset_ms";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tracks (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  artists_json TEXT NOT NULL,
  artists_text TEXT NOT NULL,
  primary_artist TEXT NOT NULL,
  album TEXT,
  album_artist TEXT,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  track_number INTEGER,
  disc_number INTEGER,
  year INTEGER,
  genre_json TEXT NOT NULL DEFAULT '[]',
  artwork_path TEXT,
  format TEXT,
  sample_rate_hz INTEGER,
  bit_depth INTEGER,
  channels INTEGER,
  replay_gain_db REAL,
  mtime_ms INTEGER NOT NULL,
  size INTEGER NOT NULL,
  availability TEXT NOT NULL DEFAULT 'available',
  lyrics TEXT,
  lyrics_override TEXT,
  lyrics_offset_ms INTEGER NOT NULL DEFAULT 0
);
CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(title, artists, album);
CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album, album_artist);
CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(primary_artist);
CREATE INDEX IF NOT EXISTS idx_tracks_sort ON tracks(album, disc_number, track_number, title);
";

#[derive(Clone, Debug)]
pub(crate) struct TrackRecord {
    pub id: String,
    pub path: String,
    pub title: String,
    pub artists: Vec<String>,
    pub artists_text: String,
    pub primary_artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_ms: i64,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub year: Option<i64>,
    pub genre: Vec<String>,
    pub artwork_path: Option<String>,
    pub format: Option<String>,
    pub sample_rate_hz: Option<i64>,
    pub bit_depth: Option<i64>,
    pub channels: Option<i64>,
    pub replay_gain_db: Option<f64>,
    pub mtime_ms: i64,
    pub size: i64,
    pub availability: &'static str,
    pub lyrics: Option<String>,
}

pub(crate) struct LibraryDb {
    write: Mutex<Connection>,
    read: Mutex<Connection>,
}

impl LibraryDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CadenceError::new(format!("Could not create the library directory: {e}")))?;
        }
        let mut write = Connection::open(path).map_err(db_error)?;
        configure(&write, false).map_err(db_error)?;
        write.execute_batch(SCHEMA).map_err(db_error)?;
        migrate(&mut write).map_err(db_error)?;
        let read = Connection::open(path).map_err(db_error)?;
        configure(&read, true).map_err(db_error)?;
        Ok(Self { write: Mutex::new(write), read: Mutex::new(read) })
    }

    fn with_write<T>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut conn = self.write.lock();
        f(&mut conn).map_err(db_error)
    }

    fn with_read<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let conn = self.read.lock();
        f(&conn).map_err(db_error)
    }

    pub fn upsert_tracks(&self, recs: &[TrackRecord]) -> Result<()> {
        if recs.is_empty() {
            return Ok(());
        }
        self.with_write(|conn| {
            let tx = conn.transaction()?;
            {
                let mut upsert = tx.prepare(
                    "INSERT INTO tracks (id, path, title, artists_json, artists_text, primary_artist,
                       album, album_artist, duration_ms, track_number, disc_number, year, genre_json,
                       artwork_path, format, sample_rate_hz, bit_depth, channels, replay_gain_db,
                       mtime_ms, size, availability, lyrics)
                     VALUES (@id, @path, @title, @artistsJson, @artistsText, @primaryArtist,
                       @album, @albumArtist, @durationMs, @trackNumber, @discNumber, @year, @genreJson,
                       @artworkPath, @format, @sampleRateHz, @bitDepth, @channels, @replayGainDb,
                       @mtimeMs, @size, @availability, @lyrics)
                     ON CONFLICT(path) DO UPDATE SET
                       title=excluded.title, artists_json=excluded.artists_json,
                       artists_text=excluded.artists_text, primary_artist=excluded.primary_artist,
                       album=excluded.album, album_artist=excluded.album_artist,
                       duration_ms=excluded.duration_ms, track_number=excluded.track_number,
                       disc_number=excluded.disc_number, year=excluded.year, genre_json=excluded.genre_json,
                       artwork_path=excluded.artwork_path, format=excluded.format,
                       sample_rate_hz=excluded.sample_rate_hz, bit_depth=excluded.bit_depth,
                       channels=excluded.channels, replay_gain_db=excluded.replay_gain_db,
                       mtime_ms=excluded.mtime_ms, size=excluded.size, availability=excluded.availability,
                       lyrics=excluded.lyrics",
                )?;
                let mut rowid_of = tx.prepare("SELECT rowid FROM tracks WHERE path = ?")?;
                let mut fts_delete = tx.prepare("DELETE FROM tracks_fts WHERE rowid = ?")?;
                let mut fts_insert = tx.prepare("INSERT INTO tracks_fts (rowid, title, artists, album) VALUES (?, ?, ?, ?)")?;
                for rec in recs {
                    let artists_json = serde_json::to_string(&rec.artists).map_err(json_error)?;
                    let genre_json = serde_json::to_string(&rec.genre).map_err(json_error)?;
                    upsert.execute(named_params! {
                        "@id": rec.id,
                        "@path": rec.path,
                        "@title": rec.title,
                        "@artistsJson": artists_json,
                        "@artistsText": rec.artists_text,
                        "@primaryArtist": rec.primary_artist,
                        "@album": rec.album,
                        "@albumArtist": rec.album_artist,
                        "@durationMs": rec.duration_ms,
                        "@trackNumber": rec.track_number,
                        "@discNumber": rec.disc_number,
                        "@year": rec.year,
                        "@genreJson": genre_json,
                        "@artworkPath": rec.artwork_path,
                        "@format": rec.format,
                        "@sampleRateHz": rec.sample_rate_hz,
                        "@bitDepth": rec.bit_depth,
                        "@channels": rec.channels,
                        "@replayGainDb": rec.replay_gain_db,
                        "@mtimeMs": rec.mtime_ms,
                        "@size": rec.size,
                        "@availability": rec.availability,
                        "@lyrics": rec.lyrics,
                    })?;
                    let rowid: i64 = rowid_of.query_row([rec.path.as_str()], |row| row.get(0))?;
                    fts_delete.execute([rowid])?;
                    fts_insert.execute((rowid, rec.title.as_str(), rec.artists_text.as_str(), rec.album.as_deref().unwrap_or("")))?;
                }
            }
            tx.commit()
        })
    }

    /// When each indexed file was changed and how large it was, by path.
    pub fn file_stamps(&self) -> Result<HashMap<String, (i64, i64)>> {
        self.with_write(|conn| {
            let mut stmt = conn.prepare("SELECT path, mtime_ms, size FROM tracks")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?;
            rows.collect()
        })
    }

    pub fn scanned_lyrics(&self, path: &str) -> Result<Option<Option<String>>> {
        self.with_write(|conn| conn.query_row("SELECT lyrics FROM tracks WHERE path = ?", [path], |row| row.get(0)).optional())
    }

    pub fn set_scanned_lyrics(&self, path: &str, lyrics: &str) -> Result<()> {
        self.with_write(|conn| {
            conn.execute("UPDATE tracks SET lyrics = ? WHERE path = ?", (lyrics, path))?;
            Ok(())
        })
    }

    pub fn set_lyrics_override(&self, id: &str, lyrics: &str) -> Result<()> {
        self.with_write(|conn| {
            conn.execute("UPDATE tracks SET lyrics_override = ? WHERE id = ?", (lyrics, id))?;
            Ok(())
        })
    }

    pub fn set_lyrics_offset(&self, id: &str, offset_ms: f64) -> Result<()> {
        self.with_write(|conn| {
            conn.execute("UPDATE tracks SET lyrics_offset_ms = ? WHERE id = ?", (offset_ms, id))?;
            Ok(())
        })
    }

    pub fn delete_by_path(&self, path: &str) -> Result<()> {
        self.with_write(|conn| {
            let tx = conn.transaction()?;
            let rowid = tx.query_row("SELECT rowid FROM tracks WHERE path = ?", [path], |row| row.get::<_, i64>(0)).optional()?;
            if let Some(rowid) = rowid {
                tx.execute("DELETE FROM tracks_fts WHERE rowid = ?", [rowid])?;
                tx.execute("DELETE FROM tracks WHERE rowid = ?", [rowid])?;
            }
            tx.commit()
        })
    }

    pub fn tracks(&self, q: &LibraryQuery) -> Result<Vec<TrackRef>> {
        self.with_read(|conn| {
            let (where_clause, mut params) = build_where(q);
            params.push(Value::Integer(i64::from(q.limit.map_or(-1, |v| v as i32))));
            params.push(Value::Integer(i64::from(q.offset.map_or(0, |v| v as i32))));
            let sql = format!(
                "SELECT {LIST_COLUMNS} FROM tracks {where_clause} ORDER BY album, disc_number, track_number, title LIMIT ? OFFSET ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(params.iter()), |row| track_from_row(row, None))?;
            rows.collect()
        })
    }

    pub fn albums(&self, q: &LibraryQuery) -> Result<Vec<LibraryAlbum>> {
        self.with_read(|conn| {
            let (where_clause, mut params) = build_where(q);
            params.push(Value::Integer(i64::from(q.limit.map_or(-1, |v| v as i32))));
            params.push(Value::Integer(i64::from(q.offset.map_or(0, |v| v as i32))));
            let album_filter = if where_clause.is_empty() {
                "WHERE album IS NOT NULL".to_string()
            } else {
                format!("{where_clause} AND album IS NOT NULL")
            };
            let sql = format!(
                "SELECT album AS title,
                        COALESCE(album_artist, primary_artist) AS artist,
                        MIN(year) AS year,
                        MAX(artwork_path) AS artworkPath,
                        MAX(CASE WHEN genre_json <> '[]' THEN genre_json END) AS genreJson,
                        COUNT(*) AS trackCount
                 FROM tracks {album_filter}
                 GROUP BY album, artist
                 ORDER BY artist, year, album
                 LIMIT ? OFFSET ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
                let title: String = row.get("title")?;
                let artist: String = row.get("artist")?;
                let year: Option<i64> = row.get("year")?;
                let artwork_path: Option<String> = row.get("artworkPath")?;
                let genre_json: Option<String> = row.get("genreJson")?;
                let track_count: i64 = row.get("trackCount")?;
                let genre = match genre_json {
                    Some(json) => Some(serde_json::from_str::<Vec<String>>(&json).map_err(json_error)?),
                    None => None,
                };
                Ok(LibraryAlbum {
                    id: format!("album:{artist}::{title}"),
                    title,
                    artist,
                    year: year.map(|v| v as f64),
                    artwork: artwork_path.as_deref().map(artwork_ref_for_path),
                    track_count: track_count as u32,
                    genre,
                })
            })?;
            rows.collect()
        })
    }

    pub fn artists(&self, q: &LibraryQuery) -> Result<Vec<LibraryArtist>> {
        self.with_read(|conn| {
            let (where_clause, mut params) = build_where(q);
            params.push(Value::Integer(i64::from(q.limit.map_or(-1, |v| v as i32))));
            params.push(Value::Integer(i64::from(q.offset.map_or(0, |v| v as i32))));
            let sql = format!(
                "SELECT primary_artist AS name,
                        COUNT(DISTINCT album) AS albumCount,
                        COUNT(*) AS trackCount
                 FROM tracks {where_clause}
                 GROUP BY primary_artist
                 ORDER BY primary_artist
                 LIMIT ? OFFSET ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
                Ok(LibraryArtist {
                    name: row.get("name")?,
                    album_count: row.get::<_, i64>("albumCount")? as u32,
                    track_count: row.get::<_, i64>("trackCount")? as u32,
                })
            })?;
            rows.collect()
        })
    }

    pub fn counts(&self) -> Result<LibraryCounts> {
        self.with_read(|conn| {
            conn.query_row(
                "SELECT COUNT(*) AS tracks,
                        COUNT(DISTINCT CASE WHEN album IS NOT NULL
                          THEN album || char(0) || COALESCE(album_artist, primary_artist) END) AS albums
                 FROM tracks",
                [],
                |row| Ok(LibraryCounts { tracks: row.get::<_, i64>("tracks")? as u32, albums: row.get::<_, i64>("albums")? as u32 }),
            )
        })
    }

    pub fn track(&self, id: &str) -> Result<Option<TrackRef>> {
        self.with_read(|conn| {
            let sql = format!("SELECT {LIST_COLUMNS}, COALESCE(lyrics_override, lyrics) FROM tracks WHERE id = ?");
            conn.query_row(&sql, [id], |row| track_from_row(row, row.get(15)?)).optional()
        })
    }

    pub fn media_path(&self, id: &str) -> Result<Option<String>> {
        self.with_read(|conn| conn.query_row("SELECT path FROM tracks WHERE id = ?", [id], |row| row.get(0)).optional())
    }

    pub fn artwork_path(&self, id: &str) -> Result<Option<String>> {
        self.with_read(|conn| {
            conn.query_row("SELECT artwork_path FROM tracks WHERE id = ?", [id], |row| row.get::<_, Option<String>>(0))
                .optional()
                .map(|v| v.flatten())
        })
    }
}

fn configure(conn: &Connection, query_only: bool) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    if query_only {
        conn.pragma_update(None, "query_only", "ON")?;
    }
    Ok(())
}

fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("PRAGMA table_info(tracks)")?;
    let columns = stmt.query_map([], |row| row.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for (name, ty) in [("lyrics", "TEXT"), ("lyrics_override", "TEXT"), ("lyrics_offset_ms", "INTEGER NOT NULL DEFAULT 0")] {
        if !columns.iter().any(|c| c == name) {
            conn.execute_batch(&format!("ALTER TABLE tracks ADD COLUMN {name} {ty}"))?;
        }
    }
    Ok(())
}

fn build_where(q: &LibraryQuery) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    if let Some(text) = q.text.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        clauses.push("rowid IN (SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?)");
        params.push(Value::Text(fts_query(text)));
    }
    if let Some(artist) = q.artist.as_deref().filter(|v| !v.is_empty()) {
        clauses.push("(instr(';' || replace(artists_text, '; ', ';') || ';', ';' || ? || ';') > 0 OR album_artist = ?)");
        params.push(Value::Text(artist.to_string()));
        params.push(Value::Text(artist.to_string()));
    }
    if let Some(album) = q.album.as_deref().filter(|v| !v.is_empty()) {
        clauses.push("album = ?");
        params.push(Value::Text(album.to_string()));
    }
    if let Some(genre) = q.genre.as_deref().filter(|v| !v.is_empty()) {
        clauses.push("instr(genre_json, ?) > 0");
        params.push(Value::Text(genre.to_string()));
    }
    (if clauses.is_empty() { String::new() } else { format!("WHERE {}", clauses.join(" AND ")) }, params)
}

pub(crate) fn fts_query(text: &str) -> String {
    let terms = text.split_whitespace().map(|term| format!("\"{}\"*", term.replace('"', "\"\""))).collect::<Vec<_>>();
    if terms.is_empty() { "\"\"".to_string() } else { terms.join(" AND ") }
}

fn artwork_ref_for_path(path: &str) -> ArtworkRef {
    ArtworkRef { url: artwork_url_for_path(path), width: None, height: None }
}

fn track_from_row(row: &Row<'_>, lyrics: Option<String>) -> rusqlite::Result<TrackRef> {
    let artists = serde_json::from_str::<Vec<String>>(row.get_ref(3)?.as_str()?).map_err(json_error)?;
    let genre = serde_json::from_str::<Vec<String>>(row.get_ref(9)?.as_str()?).map_err(json_error)?;
    let lyrics_offset_ms: f64 = row.get(14)?;
    Ok(TrackRef {
        id: row.get(0)?,
        route: cadence_protocol::RouteId::Local,
        provider: cadence_protocol::ProviderId::Local,
        title: row.get(2)?,
        artists: artists.into_iter().map(|name| ArtistRef { name, provider_id: None }).collect(),
        album: row.get(4)?,
        duration_ms: row.get::<_, i64>(5)? as f64,
        track_number: row.get::<_, Option<i64>>(6)?.map(|v| v as f64),
        disc_number: row.get::<_, Option<i64>>(7)?.map(|v| v as f64),
        year: row.get::<_, Option<i64>>(8)?.map(|v| v as f64),
        genre: (!genre.is_empty()).then_some(genre),
        artwork: row.get_ref(10)?.as_str_or_null()?.map(artwork_ref_for_path),
        source: TrackSource::File { path: row.get(1)?, format: row.get(11)? },
        replay_gain_db: row.get(12)?,
        lyrics,
        lyrics_offset_ms: (lyrics_offset_ms != 0.0).then_some(lyrics_offset_ms),
        availability: if row.get_ref(13)?.as_str()? == "unavailable" { Availability::Unavailable } else { Availability::Available },
        availability_detail: None,
    })
}

fn json_error(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
}

fn db_error(error: rusqlite::Error) -> CadenceError {
    CadenceError::new(format!("The library database could not be read or written: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(i: u32) -> TrackRecord {
        TrackRecord {
            id: format!("t{i}"),
            path: format!("/m/{i}.flac"),
            title: format!("Song {i}"),
            artists: vec!["A".to_string()],
            artists_text: "A".to_string(),
            primary_artist: "A".to_string(),
            album: Some("Al".to_string()),
            album_artist: None,
            duration_ms: 1000,
            track_number: Some(i64::from(i)),
            disc_number: Some(1),
            year: None,
            genre: Vec::new(),
            artwork_path: None,
            format: Some("flac".to_string()),
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            replay_gain_db: None,
            mtime_ms: 1,
            size: 1,
            availability: "available",
            lyrics: Some("la".to_string()),
        }
    }

    #[test]
    fn batch_upserts_and_unbounded_lists_match_the_electron_contract() {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = LibraryDb::open(&dir.path().join("library.db")).expect("open db");
        db.upsert_tracks(&(0..600).map(record).collect::<Vec<_>>()).expect("upsert");
        let all = LibraryQuery::default();
        assert_eq!(db.tracks(&all).expect("tracks").len(), 600);
        let limited = LibraryQuery { limit: Some(10), ..LibraryQuery::default() };
        assert_eq!(db.tracks(&limited).expect("limited").len(), 10);
        assert_eq!(db.tracks(&all).expect("tracks")[0].lyrics, None);
        assert_eq!(db.track("t1").expect("track").and_then(|t| t.lyrics).as_deref(), Some("la"));
    }

    #[test]
    fn fts_query_matches_the_electron_builder() {
        assert_eq!(fts_query("hello world"), "\"hello\"* AND \"world\"*");
        assert_eq!(fts_query("say \"hi\""), "\"say\"* AND \"\"\"hi\"\"\"*");
        assert_eq!(fts_query("   "), "\"\"");
    }
}
