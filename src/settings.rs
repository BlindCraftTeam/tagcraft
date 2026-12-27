//! What TagCraft remembers from one start to the next: the size chosen with Ctrl and plus or minus.
//! One small JSON file in the person's own settings folder; other keys in it are left alone.

use std::path::{Path, PathBuf};

fn file() -> PathBuf {
    crate::platform::config_home().join(crate::platform::DIR_NAME).join("settings.json")
}

/// The size chosen last (1 is normal).
pub fn size() -> f32 {
    size_in(&file())
}

/// Keeps the size for the next start.
pub fn keep_size(size: f32) -> Result<(), String> {
    keep_size_in(&file(), size)
}

fn read(path: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn size_in(path: &Path) -> f32 {
    read(path).get("size_percent").and_then(|v| v.as_f64()).filter(|p| *p > 0.0).map_or(1.0, |p| p as f32 / 100.0)
}

fn keep_size_in(path: &Path, size: f32) -> Result<(), String> {
    let mut all = read(path);
    all.insert("size_percent".into(), ((size * 100.0).round() as i64).into());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // written beside it first, so a stop halfway leaves the old file whole
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::Value::Object(all).to_string()).and_then(|_| std::fs::rename(&new, path)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_kept() {
        let dir = std::env::temp_dir().join(format!("tagcraft-settings-{}", std::process::id()));
        let path = dir.join("deep").join("settings.json");
        assert_eq!(size_in(&path), 1.0);
        keep_size_in(&path, 1.3).unwrap();
        assert_eq!(size_in(&path), 1.3);
        std::fs::write(&path, r#"{"other": 1, "size_percent": 130}"#).unwrap();
        keep_size_in(&path, 0.7).unwrap();
        assert_eq!(size_in(&path), 0.7);
        assert!(std::fs::read_to_string(&path).unwrap().contains("other"));
        for bad in ["", "[]", r#"{"size_percent": "big"}"#, r#"{"size_percent": -4}"#] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(size_in(&path), 1.0, "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
