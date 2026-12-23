//! What someone chose for the whole app.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::temperatures::Unit;
use crate::work;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` goes by the unit printed on each photo.
    pub unit: Option<Unit>,
    /// Every time the app opens. It must not go online unless someone wants that.
    pub check_for_updates: bool,
}

impl Settings {
    /// The usual ones if there is no such file, or it is damaged.
    pub fn load(file: &Path) -> Self {
        let text = fs::read(file).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        work::write(file, &serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_and_never_go_online_by_accident() {
        let folder = std::env::temp_dir().join(format!("thermal-settings-{}", std::process::id()));
        let file = folder.join("Settings.json");
        let usual = Settings::load(&file);
        assert!(usual.unit.is_none() && !usual.check_for_updates);

        let chosen = Settings {
            unit: Some(Unit::Celsius),
            check_for_updates: true,
        };
        chosen.save(&file).unwrap();
        assert_eq!(Settings::load(&file), chosen);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        for damaged in [
            "",
            "{",
            "[]",
            r#"{ "check_for_updates": "yes" }"#,
            r#"{ "new": 1 }"#,
        ] {
            fs::write(&file, damaged).unwrap();
            assert_eq!(Settings::load(&file), usual, "{damaged}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
