//! Media and presentation storage, and the song usage report.

use super::Database;
use crate::{app::Item, media::{Media, MediaKind, adjust::Adjust}};
use anyhow::Result;
use rusqlite::params;

#[derive(Clone, Debug, PartialEq)]
pub struct MediaEntry {
    pub id: i64,
    pub title: String,
    pub media: Media,
}

impl Database {
    pub fn add_media(&self, title: &str, media: &Media) -> Result<i64> {
        let kind = match media.kind {
            MediaKind::Image => "image",
            MediaKind::Video => "video",
            MediaKind::Audio => "audio",
        };
        let path = media.path.to_string_lossy();
        let poster = media.poster.as_ref().map(|poster| poster.to_string_lossy());
        // Importing a file again refreshes it rather than listing it twice.
        Ok(self.conn.query_row(
            "INSERT INTO media (kind, title, path, poster) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (path) DO UPDATE SET title=excluded.title, poster=excluded.poster
             RETURNING id",
            params![kind, title, path, poster],
            |row| row.get(0),
        )?)
    }

    pub fn media(&self) -> Result<Vec<MediaEntry>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT id, title, kind, path, poster, trim_start_ms, trim_end_ms, adjust
             FROM media ORDER BY title COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            let kind: String = row.get(2)?;
            Ok(MediaEntry {
                id: row.get(0)?,
                title: row.get(1)?,
                media: Media {
                    kind: match kind.as_str() {
                        "video" => MediaKind::Video,
                        "audio" => MediaKind::Audio,
                        _ => MediaKind::Image,
                    },
                    path: row.get::<_, String>(3)?.into(),
                    poster: row.get::<_, Option<String>>(4)?.map(Into::into),
                    trim_start_ms: row.get::<_, i64>(5)?.max(0) as u64,
                    trim_end_ms: row.get::<_, Option<i64>>(6)?.map(|end| end.max(0) as u64),
                    adjust: row
                        .get::<_, Option<String>>(7)?
                        .and_then(|adjust| serde_json::from_str(&adjust).ok())
                        .unwrap_or_default(),
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn trim_media(&self, id: i64, start_ms: u64, end_ms: Option<u64>) -> Result<()> {
        anyhow::ensure!(
            end_ms.is_none_or(|end| end > start_ms),
            "the end must come after the start"
        );
        self.conn.execute(
            "UPDATE media SET trim_start_ms=?2, trim_end_ms=?3 WHERE id=?1",
            params![id, start_ms as i64, end_ms.map(|end| end as i64)],
        )?;
        Ok(())
    }

    pub fn adjust_media(&self, id: i64, adjust: Adjust) -> Result<()> {
        let adjust = (!adjust.is_plain()).then(|| serde_json::to_string(&adjust)).transpose()?;
        self.conn.execute("UPDATE media SET adjust=?2 WHERE id=?1", params![id, adjust])?;
        Ok(())
    }

    /// Forgets the entry; the user's own file stays where it is.
    pub fn delete_media(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM media WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn save_presentation(&self, id: Option<i64>, item: &Item) -> Result<i64> {
        let body = serde_json::to_string(item)?;
        Ok(self.conn.query_row(
            "INSERT INTO presentation (id, title, body) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET title=excluded.title, body=excluded.body
             RETURNING id",
            params![id, item.title, body],
            |row| row.get(0),
        )?)
    }

    pub fn presentations(&self) -> Result<Vec<(i64, Item)>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT id, body FROM presentation ORDER BY title COLLATE NOCASE")?;
        let rows =
            statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (id, body) = row?;
            Ok((id, serde_json::from_str(&body)?))
        })
        .collect()
    }

    pub fn delete_presentation(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM presentation WHERE id=?1", [id])?;
        Ok(())
    }

    /// How often each song was shown, as CSV for a licence report.
    pub fn usage_csv(&self) -> Result<String> {
        let quote = |text: String| format!("\"{}\"", text.replace('"', "\"\""));
        let mut out = String::from("title,ccli_number,times_shown,first_shown,last_shown\n");
        let mut statement = self.conn.prepare(
            "SELECT title, ccli, count(*), min(shown_at), max(shown_at)
             FROM usage_log GROUP BY title, ccli ORDER BY title COLLATE NOCASE",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            out.push_str(&format!(
                "{},{},{},{},{}\n",
                quote(row.get(0)?),
                quote(row.get(1)?),
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Kind;

    #[test]
    fn media_is_listed_once_and_keeps_its_trim() {
        let db = Database::in_memory().unwrap();
        let clip = Media::new("/tmp/clip.mp4".into(), MediaKind::Video);
        let id = db.add_media("Clip", &clip).unwrap();
        db.trim_media(id, 1500, Some(4000)).unwrap();
        assert_eq!(db.add_media("Renamed", &clip).unwrap(), id);
        let entries = db.media().unwrap();
        assert_eq!((entries.len(), entries[0].title.as_str()), (1, "Renamed"));
        assert_eq!(entries[0].media.trim_end_ms, Some(4000));
        assert!(db.trim_media(id, 5000, Some(4000)).is_err());
        let adjust = Adjust { brightness: 10, contrast: -20, color: 30, warmth: -40 };
        db.adjust_media(id, adjust).unwrap();
        assert_eq!(db.add_media("Again", &clip).unwrap(), id);
        assert_eq!(db.media().unwrap()[0].media.adjust, adjust);
        db.adjust_media(id, Adjust::default()).unwrap();
        assert!(db.media().unwrap()[0].media.adjust.is_plain());
    }

    #[test]
    fn presentations_round_trip() {
        let db = Database::in_memory().unwrap();
        let slides = vec![Media::new("/tmp/1.png".into(), MediaKind::Image); 2];
        let item = Item::from_media("Notes".into(), Kind::Presentation, slides);
        let id = db.save_presentation(None, &item).unwrap();
        assert_eq!(db.save_presentation(Some(id), &item).unwrap(), id);
        assert_eq!(db.presentations().unwrap(), [(id, item)]);
    }

    #[test]
    fn usage_report_counts_and_escapes() {
        let db = Database::in_memory().unwrap();
        for _ in 0..2 {
            let row = ("A \"quoted\", title", "42");
            db.conn.execute("INSERT INTO usage_log (title, ccli) VALUES (?1, ?2)", row).unwrap();
        }
        let csv = db.usage_csv().unwrap();
        assert!(csv.lines().nth(1).unwrap().starts_with("\"A \"\"quoted\"\", title\",\"42\",2,"));
    }
}
