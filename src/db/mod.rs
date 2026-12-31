//! SQLite storage: schema, migrations and typed access.

pub mod bibles;
pub mod media;
pub mod settings;
pub mod songs;

use anyhow::{Context as _, Result};
use rusqlite::{Connection, ErrorCode};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const SCHEMA_VERSION: i64 = 1;

/// How long a change waits while another thread writes to the library.
const WAIT_FOR_OTHERS: Duration = Duration::from_secs(5);

const SCHEMA: &str = r#"
CREATE TABLE song (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    author TEXT NOT NULL DEFAULT '',
    copyright TEXT NOT NULL DEFAULT '',
    ccli TEXT NOT NULL DEFAULT '',
    songbook TEXT NOT NULL DEFAULT '',
    number TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE song_section (
    id INTEGER PRIMARY KEY,
    song_id INTEGER NOT NULL REFERENCES song(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    label TEXT NOT NULL,
    document TEXT NOT NULL
);
CREATE INDEX song_section_song ON song_section(song_id, position);
CREATE VIRTUAL TABLE song_fts USING fts5(title, author, number, words, tokenize='unicode61 remove_diacritics 2');

CREATE TABLE bible (
    id INTEGER PRIMARY KEY,
    abbreviation TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    language TEXT NOT NULL,
    license TEXT NOT NULL,
    attribution TEXT NOT NULL DEFAULT ''
);
CREATE TABLE verse (
    id INTEGER PRIMARY KEY,
    bible_id INTEGER NOT NULL REFERENCES bible(id) ON DELETE CASCADE,
    book INTEGER NOT NULL,
    chapter INTEGER NOT NULL,
    verse INTEGER NOT NULL,
    text TEXT NOT NULL,
    UNIQUE (bible_id, book, chapter, verse)
);
CREATE VIRTUAL TABLE verse_fts USING fts5(text, content='verse', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER verse_ai AFTER INSERT ON verse BEGIN
    INSERT INTO verse_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER verse_ad AFTER DELETE ON verse BEGIN
    INSERT INTO verse_fts(verse_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;

CREATE TABLE media (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('image','video','audio')),
    title TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    poster TEXT,
    trim_start_ms INTEGER NOT NULL DEFAULT 0,
    trim_end_ms INTEGER
);
CREATE TABLE presentation (id INTEGER PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL);
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE usage_log (
    id INTEGER PRIMARY KEY,
    song_id INTEGER,
    title TEXT NOT NULL,
    ccli TEXT NOT NULL DEFAULT '',
    shown_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
"#;

pub struct Database {
    pub conn: Connection,
}

/// Those whose rows can be deleted and brought back.
#[derive(Clone, Copy)]
enum Table {
    Song,
    Media,
    Presentation,
}

impl Table {
    fn name(self) -> &'static str {
        match self {
            Self::Song => "song",
            Self::Media => "media",
            Self::Presentation => "presentation",
        }
    }

    /// The setting with the highest id that was deleted.
    fn key(self) -> &'static str {
        match self {
            Self::Song => "last-song",
            Self::Media => "last-media",
            Self::Presentation => "last-presentation",
        }
    }
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("cannot open database {}", path.display()))?;
        Self::prepare(conn)
    }

    /// Where the library is, unless it is only in memory.
    pub fn path(&self) -> Option<PathBuf> {
        self.conn.path().filter(|path| !path.is_empty()).map(PathBuf::from)
    }

    /// Opens a library that the window has open too, for long work on another
    /// thread. The window can read on until the work is written at the end.
    pub fn open_beside(path: &Path) -> Result<Self> {
        let database = Self::open(path)?;
        // 64 MB: with less room SQLite would lock the file half-way.
        database.conn.execute_batch("PRAGMA cache_size = -65536;")?;
        Ok(database)
    }

    /// An id for a new row that no other row of the table ever had. SQLite
    /// itself would give that of the last one again once it is deleted, but
    /// undo may bring that one back, and schedules may still refer to it.
    fn free_id(conn: &Connection, table: Table) -> Result<i64> {
        let (name, key) = (table.name(), table.key());
        let last = format!(
            "SELECT max(coalesce((SELECT max(id) FROM {name}), 0),
                        coalesce((SELECT CAST(value AS INTEGER) FROM setting WHERE key=?1), 0))"
        );
        Ok(conn.query_row(&last, [key], |row| row.get::<_, i64>(0))? + 1)
    }

    /// Deletes a row and remembers its id for [`Self::free_id`].
    fn delete_row(conn: &Connection, table: Table, id: i64) -> Result<()> {
        conn.execute(&format!("DELETE FROM {} WHERE id=?1", table.name()), [id])?;
        conn.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE
             SET value=max(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))",
            (table.key(), id.to_string()),
        )?;
        Ok(())
    }

    /// Adds a line to the usage report. `false` means that the library is busy
    /// with other work, such as saving a Bible. This never waits for that, as
    /// the screens would stand still.
    pub fn log_usage(&self, song: Option<i64>, title: &str, ccli: &str) -> Result<bool> {
        self.conn.busy_timeout(Duration::ZERO)?;
        let added = self.conn.execute(
            "INSERT INTO usage_log (song_id, title, ccli) VALUES (?1, ?2, ?3)",
            (song, title, ccli),
        );
        self.conn.busy_timeout(WAIT_FOR_OTHERS)?;
        match added {
            Ok(_) => Ok(true),
            Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match version {
            0 => conn.execute_batch(&format!(
                "BEGIN; {SCHEMA} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
            ))?,
            SCHEMA_VERSION => {}
            other => anyhow::bail!(
                "database version {other} is newer than this build supports ({SCHEMA_VERSION})"
            ),
        }
        // Older versions neither need it nor mind it.
        let adjusted = conn.column_exists(None, "media", "adjust")?;
        if !adjusted {
            conn.execute_batch("ALTER TABLE media ADD COLUMN adjust TEXT;")?;
        }
        Ok(Self { conn })
    }

    /// Opens the user's library, writing the preset data out on first launch.
    pub fn open_user_library(preset: &[u8]) -> Result<Self> {
        let dir = data_dir()?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("library.db");
        if !path.exists() {
            // Written under another name first, so an interrupted copy is
            // never mistaken for a library.
            let partial = dir.join("library.db.partial");
            std::fs::write(&partial, preset).context("cannot write the preset library")?;
            std::fs::rename(&partial, &path)?;
        }
        Self::open(&path)
    }
}

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("OPENSHOW_DATA_DIR") {
        return Ok(dir.into());
    }
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("openshow"));
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
        return Ok(PathBuf::from(local).join("OpenShow"));
    }
    let home = std::env::home_dir().context("there is no home folder")?;
    Ok(home.join(".local/share/openshow"))
}

/// Turns free text into an FTS5 prefix query, quoting each term so user input
/// can never be parsed as query syntax.
pub fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_applies_and_reopens() {
        let dir = std::env::temp_dir().join(format!("openshow-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let _ = std::fs::remove_file(&path);
        drop(Database::open(&path).unwrap());
        drop(Database::open(&path).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fts_query_neutralises_syntax() {
        assert_eq!(fts_query("  "), None);
        assert_eq!(
            fts_query("grace AND \"x\"*").as_deref(),
            Some("\"grace\"* \"AND\"* \"x\"*")
        );
    }
}
