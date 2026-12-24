//! Small values that outlive a session: themes, screens, the logo.

use super::Database;
use anyhow::Result;
use rusqlite::OptionalExtension as _;
use serde::{Serialize, de::DeserializeOwned};

impl Database {
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let value: Option<String> = self
            .conn
            .query_row("SELECT value FROM setting WHERE key=?1", [key], |row| row.get(0))
            .optional()?;
        Ok(value.map(|value| serde_json::from_str(&value)).transpose()?)
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.conn.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value=excluded.value",
            (key, serde_json::to_string(value)?),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slide::Theme;

    #[test]
    fn settings_are_replaced_and_read_back() {
        let db = Database::in_memory().unwrap();
        assert_eq!(db.setting::<Vec<Theme>>("themes").unwrap(), None);
        db.set_setting("themes", &Theme::presets()).unwrap();
        db.set_setting("themes", &vec![Theme::default()]).unwrap();
        assert_eq!(db.setting("themes").unwrap(), Some(vec![Theme::default()]));
    }
}
