// The vault is replaced during sync. Its mtime is not an open timestamp.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, time::SystemTime};

const FILE: &str = "recent.json";

#[derive(Default, Serialize, Deserialize)]
pub struct Times {
    pub created: Option<SystemTime>,
    pub opened: Option<SystemTime>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Recent(BTreeMap<String, Times>);

impl Recent {
    pub fn load(home: &Path) -> Self {
        read_json(home, FILE)
    }
    pub fn get(&self, path: &Path) -> Option<&Times> {
        self.0.get(path.file_name()?.to_str()?)
    }
    pub fn record(&mut self, home: &Path, path: &Path, created: bool) {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { return };
        let now = SystemTime::now();
        let row = self.0.entry(name.to_owned()).or_default();
        row.opened = (!created).then_some(now);
        if created {
            row.created = Some(now);
        }

        write_json(home, FILE, self);
    }
    pub fn forget(&mut self, home: &Path, path: &Path) {
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            self.0.remove(name);
            write_json(home, FILE, self);
        }
    }
}

pub fn read_json<T: Default + serde::de::DeserializeOwned>(home: &Path, file: &str) -> T {
    std::fs::read(home.join(file)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn write_json(home: &Path, file: &str, value: &impl Serialize) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        let _ = hollow_core::vault::write_atomic(&home.join(file), &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_history_survives_reload_and_removal() {
        let home = std::env::temp_dir().join(format!(
            "hollow-recent-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&home).unwrap();
        let path = home.join("example.wallet");
        let mut recent = Recent::load(&home);
        recent.record(&home, &path, true);
        let created = recent.get(&path).unwrap().created.unwrap();
        assert!(recent.get(&path).unwrap().opened.is_none());
        recent.record(&home, &path, false);
        let mut loaded = Recent::load(&home);
        assert_eq!(loaded.get(&path).unwrap().created, Some(created));
        assert!(loaded.get(&path).unwrap().opened.is_some());
        loaded.forget(&home, &path);
        assert!(Recent::load(&home).get(&path).is_none());
        std::fs::remove_file(home.join("recent.json")).unwrap();
        std::fs::remove_dir(home).unwrap();
    }
}
