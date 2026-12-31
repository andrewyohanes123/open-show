//! Song storage and search.

use super::{Database, Table, fts_query};
use crate::{import::ImportedSong, text::model::Document};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub label: String,
    pub document: Document,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    /// `None` until the song is stored.
    pub id: Option<i64>,
    pub title: String,
    pub author: String,
    pub copyright: String,
    pub ccli: String,
    pub songbook: String,
    pub number: String,
    pub source: String,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongSummary {
    pub id: i64,
    pub title: String,
    pub author: String,
    pub songbook: String,
    pub number: String,
}

fn summary(row: &Row) -> rusqlite::Result<SongSummary> {
    Ok(SongSummary {
        id: row.get(0)?,
        title: row.get(1)?,
        author: row.get(2)?,
        songbook: row.get(3)?,
        number: row.get(4)?,
    })
}

impl From<ImportedSong> for Song {
    fn from(song: ImportedSong) -> Self {
        Self {
            id: None,
            title: song.title,
            author: song.author,
            copyright: song.copyright,
            ccli: song.ccli,
            songbook: song.songbook,
            number: song.number,
            source: song.source,
            sections: song
                .sections
                .into_iter()
                .map(|(label, text)| Section { label, document: Document::from_plain(&text) })
                .collect(),
        }
    }
}

impl Song {
    /// Everything that is sung, as the search index holds it.
    fn words(&self) -> String {
        self.sections.iter().map(|section| section.document.to_plain() + "\n").collect()
    }
}

fn write_song(tx: &Transaction, song: &Song) -> Result<i64> {
    let id = match song.id {
        Some(id) => id,
        None => Database::free_id(tx, Table::Song)?,
    };
    // One that was deleted comes back under its old id.
    tx.execute(
        "INSERT INTO song (id, title, author, copyright, ccli, songbook, number, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE SET title=excluded.title, author=excluded.author,
         copyright=excluded.copyright, ccli=excluded.ccli, songbook=excluded.songbook,
         number=excluded.number, source=excluded.source, updated_at=CURRENT_TIMESTAMP",
        params![
            id,
            song.title,
            song.author,
            song.copyright,
            song.ccli,
            song.songbook,
            song.number,
            song.source
        ],
    )?;
    tx.execute("DELETE FROM song_section WHERE song_id=?1", [id])?;
    tx.execute("DELETE FROM song_fts WHERE rowid=?1", [id])?;
    for (position, section) in song.sections.iter().enumerate() {
        tx.execute(
            "INSERT INTO song_section (song_id, position, label, document)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                id,
                position as i64,
                section.label,
                serde_json::to_string(&section.document)?
            ],
        )?;
    }
    tx.execute(
        "INSERT INTO song_fts (rowid, title, author, number, words) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, song.title, song.author, song.number, song.words()],
    )?;
    Ok(id)
}

impl Database {
    /// Inserts or replaces a song and its search entry, returning its id.
    pub fn save_song(&mut self, song: &Song) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let id = write_song(&tx, song)?;
        tx.commit()?;
        Ok(id)
    }

    /// Adds all songs or, if one fails, none. Songs that are already in the
    /// library with the same words are left out. Returns how many were added.
    pub fn import_songs(&mut self, songs: Vec<ImportedSong>) -> Result<usize> {
        let tx = self.conn.transaction()?;
        // Spacing is no difference; other programs change it.
        let key = |title: &str, number: &str, words: &str| {
            let words: Vec<&str> = words.split_whitespace().collect();
            (title.to_owned(), number.to_owned(), words.join(" "))
        };
        let mut known: HashSet<(String, String, String)> = tx
            .prepare("SELECT title, number, words FROM song_fts")?
            .query_map([], |row| {
                let text = |index| row.get::<_, String>(index);
                Ok(key(&text(0)?, &text(1)?, &text(2)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut added = 0;
        for song in songs.into_iter().map(Song::from) {
            if known.insert(key(&song.title, &song.number, &song.words())) {
                write_song(&tx, &song)?;
                added += 1;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// The whole library, in the order it is listed.
    pub fn all_songs(&self) -> Result<Vec<Song>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM song ORDER BY title COLLATE NOCASE, id")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.into_iter().filter_map(|id| self.song(id).transpose()).collect()
    }

    pub fn song(&self, id: i64) -> Result<Option<Song>> {
        let song = self
            .conn
            .query_row(
                "SELECT title, author, copyright, ccli, songbook, number, source
                 FROM song WHERE id=?1",
                [id],
                |row| {
                    Ok(Song {
                        id: Some(id),
                        title: row.get(0)?,
                        author: row.get(1)?,
                        copyright: row.get(2)?,
                        ccli: row.get(3)?,
                        songbook: row.get(4)?,
                        number: row.get(5)?,
                        source: row.get(6)?,
                        sections: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut song) = song else { return Ok(None) };
        let mut statement = self.conn.prepare_cached(
            "SELECT label, document FROM song_section WHERE song_id=?1 ORDER BY position",
        )?;
        let rows =
            statement.query_map([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        for row in rows {
            let (label, document) = row?;
            song.sections.push(Section { label, document: serde_json::from_str(&document)? });
        }
        Ok(Some(song))
    }

    pub fn delete_song(&mut self, id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM song_fts WHERE rowid=?1", [id])?;
        Self::delete_row(&tx, Table::Song, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Lists every song for an empty query; otherwise ranks title matches first.
    pub fn search_songs(&self, query: &str) -> Result<Vec<SongSummary>> {
        const COLUMNS: &str = "s.id, s.title, s.author, s.songbook, s.number";
        match fts_query(query) {
            None => {
                let sql = format!("SELECT {COLUMNS} FROM song s ORDER BY s.title COLLATE NOCASE");
                let mut statement = self.conn.prepare_cached(&sql)?;
                Ok(statement.query_map([], summary)?.collect::<Result<_, _>>()?)
            }
            Some(fts) => {
                // A hymn asked for by its number, as in "KJ 2", comes first.
                let sql = format!(
                    "SELECT {COLUMNS} FROM song_fts f JOIN song s ON s.id = f.rowid
                     WHERE song_fts MATCH ?1
                     ORDER BY REPLACE(s.number, ' ', '') <> REPLACE(?2, ' ', '') COLLATE NOCASE,
                              bm25(song_fts, 10.0, 3.0, 8.0, 1.0), s.title"
                );
                let mut statement = self.conn.prepare_cached(&sql)?;
                let found = statement.query_map([&fts, query], summary)?;
                Ok(found.collect::<Result<_, _>>()?)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::model::Align;

    fn sample(title: &str, words: &str) -> Song {
        Song {
            title: title.into(),
            sections: vec![Section {
                label: "Verse 1".into(),
                document: Document::from_plain(words),
            }],
            ..Song::default()
        }
    }

    #[test]
    fn a_hymn_number_finds_that_hymn_first() {
        let mut db = Database::in_memory().unwrap();
        for number in ["KJ 21", "KJ 2", "KJ 200"] {
            // The shorter text would otherwise win.
            let words = if number == "KJ 2" { "satu dua tiga empat lima" } else { "2x" };
            let song = Song { number: number.into(), ..sample("Suci", words) };
            db.save_song(&song).unwrap();
        }
        let found = db.search_songs(" kj 2 ").unwrap();
        assert_eq!((found.len(), found[0].number.as_str()), (3, "KJ 2"));
    }

    #[test]
    fn importing_twice_adds_nothing_new() {
        let mut db = Database::in_memory().unwrap();
        let song = |title: &str, words: &str| ImportedSong {
            title: title.into(),
            sections: vec![("Verse 1".into(), words.into())],
            ..ImportedSong::default()
        };
        let songs = vec![song("Suci", "satu  a"), song("Suci", "dua"), song("Suci", "satu a")];
        assert_eq!(db.import_songs(songs.clone()).unwrap(), 2);
        assert_eq!(db.import_songs(songs).unwrap(), 0);
        let titles: Vec<String> = db.all_songs().unwrap().into_iter().map(|s| s.title).collect();
        assert_eq!(titles, ["Suci", "Suci"]);
    }

    #[test]
    fn formatting_survives_save_and_load() {
        let mut db = Database::in_memory().unwrap();
        let mut song = sample("Morning", "first line\nsecond line");
        song.sections[0].document.update_paragraphs(1..2, |style| {
            style.align = Align::Justify;
            style.first_line = -24.0;
            style.tab_stops = vec![72.0];
        });
        let id = db.save_song(&song).unwrap();
        song.id = Some(id);
        assert_eq!(db.song(id).unwrap().unwrap(), song);
    }

    #[test]
    fn search_ranks_titles_and_follows_edits() {
        let mut db = Database::in_memory().unwrap();
        db.save_song(&sample("Evening", "a river in the valley")).unwrap();
        let river = db.save_song(&sample("River Song", "still water")).unwrap();
        assert_eq!(db.search_songs("riv").unwrap()[0].id, river);
        assert_eq!(db.search_songs("riv").unwrap().len(), 2);
        let mut edited = sample("Harbour", "still water");
        edited.id = Some(river);
        db.save_song(&edited).unwrap();
        assert_eq!(db.search_songs("river").unwrap().len(), 1);
        db.delete_song(river).unwrap();
        assert!(db.search_songs("harbour").unwrap().is_empty());
    }

    #[test]
    fn a_deleted_song_comes_back_whole_and_nothing_takes_its_id() {
        let mut db = Database::in_memory().unwrap();
        db.save_song(&sample("Evening", "a river in the valley")).unwrap();
        let song = Song {
            author: "Ana".into(),
            copyright: "Public domain".into(),
            ccli: "42".into(),
            number: "KJ 2".into(),
            ..sample("Harbour", "still water")
        };
        let id = db.save_song(&song).unwrap();
        let song = db.song(id).unwrap().unwrap();
        db.delete_song(id).unwrap();
        assert_eq!(db.song(id).unwrap(), None);
        // Schedules may still refer to the one that is gone.
        let other = db.save_song(&sample("Other", "words")).unwrap();
        assert_ne!(other, id);

        assert_eq!(db.save_song(&song).unwrap(), id);
        assert_eq!(db.song(id).unwrap(), Some(song));
        assert_eq!(db.search_songs("still").unwrap()[0].id, id);
        assert_eq!(db.all_songs().unwrap().len(), 3);
    }
}
