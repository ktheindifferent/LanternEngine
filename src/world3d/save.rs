use std::env;
use std::fs::{create_dir_all, read_dir, read_to_string, remove_file, write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{WorldRuntimeSnapshot, WorldSnapshotMigrationReport, WorldSnapshotMigrator};

const SAVE_SLOT_VERSION: &str = "lantern_save_slot 1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoragePaths {
    app_id: String,
    data_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveSlot {
    pub id: String,
    pub label: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub snapshot_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldSaveStore {
    root: PathBuf,
}

impl StoragePaths {
    pub fn for_app(app_id: impl Into<String>) -> Result<Self, String> {
        let app_id = app_id.into();
        if app_id.is_empty() {
            return Err("storage app id cannot be empty".to_string());
        }
        Ok(Self {
            data_dir: platform_data_dir(&app_id)?,
            app_id,
        })
    }

    pub fn with_data_dir(app_id: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            app_id: app_id.into(),
            data_dir: data_dir.into(),
        }
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn world_save_dir(&self) -> PathBuf {
        self.data_dir.join("world_saves")
    }
}

impl SaveSlot {
    pub fn snapshot(&self) -> Result<WorldRuntimeSnapshot, String> {
        WorldRuntimeSnapshot::from_text(&self.snapshot_text)
    }

    pub fn migrated_snapshot(
        &self,
        migrator: &WorldSnapshotMigrator,
    ) -> Result<(WorldRuntimeSnapshot, WorldSnapshotMigrationReport), String> {
        Ok(migrator.migrate(self.snapshot()?))
    }
}

impl WorldSaveStore {
    pub fn for_app(app_id: impl Into<String>) -> Result<Self, String> {
        Ok(Self::new(StoragePaths::for_app(app_id)?.world_save_dir()))
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn save_slot(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        snapshot: &WorldRuntimeSnapshot,
    ) -> Result<SaveSlot, String> {
        let id = id.into();
        validate_slot_id(&id)?;
        create_dir_all(&self.root).map_err(|err| {
            format!(
                "failed to create save directory '{}': {err}",
                self.root.display()
            )
        })?;
        let path = self.slot_path(&id);
        let created_at = if path.exists() {
            self.load_slot(&id)
                .map(|slot| slot.created_at)
                .unwrap_or_else(|_| unix_time())
        } else {
            unix_time()
        };
        let updated_at = unix_time();
        let slot = SaveSlot {
            id,
            label: label.into(),
            created_at,
            updated_at,
            snapshot_text: snapshot.to_text(),
        };
        write(&path, slot_to_text(&slot))
            .map_err(|err| format!("failed to write save slot '{}': {err}", path.display()))?;
        Ok(slot)
    }

    pub fn load_slot(&self, id: &str) -> Result<SaveSlot, String> {
        validate_slot_id(id)?;
        let path = self.slot_path(id);
        let text = read_to_string(&path)
            .map_err(|err| format!("failed to read save slot '{}': {err}", path.display()))?;
        slot_from_text(&text)
    }

    pub fn list_slots(&self) -> Result<Vec<SaveSlot>, String> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut slots = Vec::new();
        for entry in read_dir(&self.root).map_err(|err| {
            format!(
                "failed to read save directory '{}': {err}",
                self.root.display()
            )
        })? {
            let entry = entry.map_err(|err| err.to_string())?;
            if entry.path().extension().and_then(|ext| ext.to_str()) != Some("slot") {
                continue;
            }
            let text = read_to_string(entry.path()).map_err(|err| err.to_string())?;
            slots.push(slot_from_text(&text)?);
        }
        slots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(slots)
    }

    pub fn delete_slot(&self, id: &str) -> Result<bool, String> {
        validate_slot_id(id)?;
        let path = self.slot_path(id);
        if !path.exists() {
            return Ok(false);
        }
        remove_file(&path)
            .map_err(|err| format!("failed to delete save slot '{}': {err}", path.display()))?;
        Ok(true)
    }

    fn slot_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.slot"))
    }
}

fn slot_to_text(slot: &SaveSlot) -> String {
    format!(
        "{SAVE_SLOT_VERSION}\nid {}\nlabel {}\ncreated_at {}\nupdated_at {}\nsnapshot\n{}",
        slot.id, slot.label, slot.created_at, slot.updated_at, slot.snapshot_text
    )
}

fn slot_from_text(text: &str) -> Result<SaveSlot, String> {
    let mut lines = text.lines();
    let version = lines.next().unwrap_or_default();
    if version != SAVE_SLOT_VERSION {
        return Err("save slot has unsupported format".to_string());
    }
    let id = parse_meta_line(lines.next(), "id")?;
    validate_slot_id(&id)?;
    let label = parse_meta_line(lines.next(), "label")?;
    let created_at = parse_meta_line(lines.next(), "created_at")?
        .parse()
        .map_err(|_| "save slot has invalid created_at".to_string())?;
    let updated_at = parse_meta_line(lines.next(), "updated_at")?
        .parse()
        .map_err(|_| "save slot has invalid updated_at".to_string())?;
    if lines.next() != Some("snapshot") {
        return Err("save slot is missing snapshot body".to_string());
    }
    let snapshot_text = lines.collect::<Vec<_>>().join("\n");
    let snapshot_text = if snapshot_text.is_empty() {
        snapshot_text
    } else {
        format!("{snapshot_text}\n")
    };
    Ok(SaveSlot {
        id,
        label,
        created_at,
        updated_at,
        snapshot_text,
    })
}

fn parse_meta_line(line: Option<&str>, key: &str) -> Result<String, String> {
    let line = line.ok_or_else(|| format!("save slot is missing {key}"))?;
    let prefix = format!("{key} ");
    line.strip_prefix(&prefix)
        .map(str::to_string)
        .ok_or_else(|| format!("save slot is missing {key}"))
}

fn validate_slot_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("save slot id cannot be empty".to_string());
    }
    if id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        Ok(())
    } else {
        Err(format!(
            "save slot id '{id}' contains unsupported characters"
        ))
    }
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn platform_data_dir(app_id: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        return home_dir().map(|home| {
            home.join("Library")
                .join("Application Support")
                .join(app_id)
        });
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env::var_os("APPDATA") {
            return Ok(PathBuf::from(appdata).join(app_id));
        }
        return home_dir().map(|home| home.join("AppData").join("Roaming").join(app_id));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg_data_home) = env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(xdg_data_home).join(app_id));
        }
        home_dir().map(|home| home.join(".local").join("share").join(app_id))
    }
}

fn home_dir() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "could not resolve home directory".to_string())
}
