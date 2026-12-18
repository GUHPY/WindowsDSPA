use super::models::{AlignmentSpec, RelativeEdge};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedStore {
    #[serde(default)]
    pairs: BTreeMap<String, Vec<AlignmentSpec>>,
}

/// Persists saved alignment presets per monitor-pair key in JSON format.
#[derive(Debug, Clone)]
pub struct LayoutMemory {
    pub pair_key: String,
    path: PathBuf,
    layouts: BTreeMap<RelativeEdge, AlignmentSpec>,
}

impl LayoutMemory {
    pub const SLOTS: [RelativeEdge; 4] = [
        RelativeEdge::Left,
        RelativeEdge::Bottom,
        RelativeEdge::Right,
        RelativeEdge::Top,
    ];

    pub fn default_storage_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("WindowsDSPA").join("layouts.json")
    }

    pub fn load(pair_key: impl Into<String>, path: impl AsRef<Path>) -> Self {
        let pair_key = pair_key.into();
        let path = path.as_ref().to_path_buf();
        let mut layouts = BTreeMap::new();

        if let Ok(content) = fs::read_to_string(&path)
            && let Ok(store) = serde_json::from_str::<PersistedStore>(&content)
            && let Some(saved) = store.pairs.get(&pair_key)
        {
            for &spec in saved {
                if Self::SLOTS.contains(&spec.reference_position()) {
                    layouts.insert(spec.reference_position(), spec);
                }
            }
        }

        Self {
            pair_key,
            path,
            layouts,
        }
    }

    pub fn get(&self, reference_position: RelativeEdge) -> Option<AlignmentSpec> {
        self.layouts.get(&reference_position).copied()
    }

    pub fn save(&mut self, spec: AlignmentSpec) -> io::Result<()> {
        let slot = spec.reference_position();
        if !Self::SLOTS.contains(&slot) {
            return Ok(());
        }

        let mut store = fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str::<PersistedStore>(&s).ok())
            .unwrap_or_default();

        let mut updated = self.layouts.clone();
        updated.insert(slot, spec);
        store
            .pairs
            .insert(self.pair_key.clone(), updated.values().copied().collect());

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&store)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(&self.path, json)?;
        self.layouts = updated;
        Ok(())
    }
}
