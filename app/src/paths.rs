//! Where the history database and settings live.
//!
//! Like Ditto, a file named `portable` next to the executable switches to portable mode
//! (Ditto's portable zip ships exactly such an empty marker file): data is then kept in a
//! `Ditto-RS Data` folder beside the executable. `DITTO_RS_DATA_DIR` overrides everything.

use std::path::{Path, PathBuf};

use ditto_core::database;
use ditto_core::settings::Settings;
use ditto_core::store::Store;

const OWN_DB: &str = "history.db";

#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub db: PathBuf,
    pub settings: PathBuf,
    pub portable: bool,
}

impl Paths {
    pub fn resolve() -> Paths {
        if let Some(dir) = std::env::var_os("DITTO_RS_DATA_DIR").filter(|d| !d.is_empty()) {
            return Paths::in_dir(PathBuf::from(dir), false);
        }
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        if let Some(dir) = exe_dir.filter(|d| d.join("portable").is_file()) {
            return Paths::in_dir(dir.join("Ditto-RS Data"), true);
        }
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Ditto-RS");
        Paths::in_dir(base, false)
    }

    fn in_dir(dir: PathBuf, portable: bool) -> Paths {
        let settings = dir.join("settings.json");
        // The place of the user's choice, if there is one (Ditto: "Database Path").
        let db = database::chosen_path(&settings).map_or_else(|| dir.join(OWN_DB), |typed| database::resolve(&typed, &dir));
        Paths { db, settings, data_dir: dir, portable }
    }

    /// Where the history is unless the user has chosen another place.
    pub fn own_db(&self) -> PathBuf {
        self.data_dir.join(OWN_DB)
    }

    /// Open the history where it is.
    pub fn open_store(&self) -> ditto_core::Result<Store> {
        self.open_at(&self.db)
    }

    /// Open the history at a path. One in our own folder that is not there is begun; at a place of
    /// the user's choice it has to be there.
    pub fn open_at(&self, db: &Path) -> ditto_core::Result<Store> {
        if db == self.own_db() { Store::open(db) } else { Store::open_chosen(db) }
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    /// The settings a new user of this copy begins with and "Reset to Defaults" leads back to.
    pub fn fresh_settings(&self) -> Settings {
        if self.portable { Settings::fresh_portable() } else { Settings::fresh() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portable_copy_begins_with_fewer_clips() {
        let dir = tempfile::tempdir().unwrap();
        let installed = Paths::in_dir(dir.path().join("installed"), false).fresh_settings();
        let portable = Paths::in_dir(dir.path().join("Ditto-RS Data"), true).fresh_settings();
        assert_eq!((installed, portable), (Settings::fresh(), Settings::fresh_portable()));
    }
}
