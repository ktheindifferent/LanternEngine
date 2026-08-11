use std::collections::HashMap;
use std::env;
use std::fs::{create_dir_all, read, read_dir, remove_file, write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageScope {
    UserData,
    UserConfig,
    Cache,
    SharedData,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoragePaths {
    app_id: String,
    data_dir: PathBuf,
    config_dir: PathBuf,
    cache_dir: PathBuf,
    shared_data_dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStorage {
    root: PathBuf,
}

pub trait StorageBackend {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String>;
    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String>;
    fn delete(&self, key: &str) -> Result<bool, String>;
    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String>;

    fn write_string(&self, key: &str, value: &str) -> Result<(), String> {
        self.write_bytes(key, value.as_bytes())
    }

    fn read_string(&self, key: &str) -> Result<Option<String>, String> {
        self.read_bytes(key)?
            .map(|bytes| String::from_utf8(bytes).map_err(|err| err.to_string()))
            .transpose()
    }
}

#[derive(Clone, Debug, Default)]
pub struct MemoryStorage {
    entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl StoragePaths {
    pub fn for_app(app_id: impl Into<String>) -> Result<Self, String> {
        let app_id = app_id.into();
        validate_app_id(&app_id)?;
        Ok(Self {
            data_dir: platform_dir(StorageScope::UserData, &app_id)?,
            config_dir: platform_dir(StorageScope::UserConfig, &app_id)?,
            cache_dir: platform_dir(StorageScope::Cache, &app_id)?,
            shared_data_dir: platform_dir(StorageScope::SharedData, &app_id)?,
            app_id,
        })
    }

    pub fn with_data_dir(app_id: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            app_id: app_id.into(),
            config_dir: data_dir.join("config"),
            cache_dir: data_dir.join("cache"),
            shared_data_dir: data_dir.join("shared"),
            data_dir,
        }
    }

    pub fn with_dirs(
        app_id: impl Into<String>,
        data_dir: impl Into<PathBuf>,
        config_dir: impl Into<PathBuf>,
        cache_dir: impl Into<PathBuf>,
        shared_data_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            data_dir: data_dir.into(),
            config_dir: config_dir.into(),
            cache_dir: cache_dir.into(),
            shared_data_dir: shared_data_dir.into(),
        }
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn shared_data_dir(&self) -> &Path {
        &self.shared_data_dir
    }

    pub fn dir(&self, scope: StorageScope) -> &Path {
        match scope {
            StorageScope::UserData => &self.data_dir,
            StorageScope::UserConfig => &self.config_dir,
            StorageScope::Cache => &self.cache_dir,
            StorageScope::SharedData => &self.shared_data_dir,
        }
    }

    pub fn store(&self, scope: StorageScope) -> FileStorage {
        FileStorage::new(self.dir(scope))
    }

    pub fn data_store(&self) -> FileStorage {
        self.store(StorageScope::UserData)
    }

    pub fn config_store(&self) -> FileStorage {
        self.store(StorageScope::UserConfig)
    }

    pub fn cache_store(&self) -> FileStorage {
        self.store(StorageScope::Cache)
    }

    pub fn shared_data_store(&self) -> FileStorage {
        self.store(StorageScope::SharedData)
    }

    pub fn world_save_dir(&self) -> PathBuf {
        self.data_dir.join("world_saves")
    }
}

impl FileStorage {
    pub fn for_app(app_id: impl Into<String>, scope: StorageScope) -> Result<Self, String> {
        Ok(StoragePaths::for_app(app_id)?.store(scope))
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn write(&self, key: impl AsRef<Path>, bytes: &[u8]) -> Result<(), String> {
        let path = self.key_path(key)?;
        if let Some(parent) = path.parent() {
            create_dir_all(parent).map_err(|err| {
                format!(
                    "failed to create storage directory '{}': {err}",
                    parent.display()
                )
            })?;
        }
        write(&path, bytes)
            .map_err(|err| format!("failed to write storage key '{}': {err}", path.display()))
    }

    pub fn write_string(&self, key: impl AsRef<Path>, value: &str) -> Result<(), String> {
        self.write(key, value.as_bytes())
    }

    pub fn read(&self, key: impl AsRef<Path>) -> Result<Option<Vec<u8>>, String> {
        let path = self.key_path(key)?;
        if !path.exists() {
            return Ok(None);
        }
        read(&path)
            .map(Some)
            .map_err(|err| format!("failed to read storage key '{}': {err}", path.display()))
    }

    pub fn read_string(&self, key: impl AsRef<Path>) -> Result<Option<String>, String> {
        self.read(key)?
            .map(|bytes| String::from_utf8(bytes).map_err(|err| err.to_string()))
            .transpose()
    }

    pub fn delete(&self, key: impl AsRef<Path>) -> Result<bool, String> {
        let path = self.key_path(key)?;
        if !path.exists() {
            return Ok(false);
        }
        remove_file(&path)
            .map_err(|err| format!("failed to delete storage key '{}': {err}", path.display()))?;
        Ok(true)
    }

    pub fn list(&self, prefix: impl AsRef<Path>) -> Result<Vec<String>, String> {
        let prefix = storage_prefix(prefix)?;
        let root = self.root.join(&prefix);
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut keys = Vec::new();
        collect_keys(&root, &self.root, &mut keys)?;
        keys.sort();
        Ok(keys)
    }

    fn key_path(&self, key: impl AsRef<Path>) -> Result<PathBuf, String> {
        Ok(self.root.join(storage_key(key)?))
    }
}

impl StorageBackend for FileStorage {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        self.write(key, bytes)
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        self.read(key)
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        self.delete(key)
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        self.list(prefix)
    }
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }
}

impl StorageBackend for MemoryStorage {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let key = storage_key_string(key)?;
        self.entries
            .lock()
            .map_err(|_| "memory storage lock is poisoned".to_string())?
            .insert(key, bytes.to_vec());
        Ok(())
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let key = storage_key_string(key)?;
        Ok(self
            .entries
            .lock()
            .map_err(|_| "memory storage lock is poisoned".to_string())?
            .get(&key)
            .cloned())
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        let key = storage_key_string(key)?;
        Ok(self
            .entries
            .lock()
            .map_err(|_| "memory storage lock is poisoned".to_string())?
            .remove(&key)
            .is_some())
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let prefix = storage_prefix_string(prefix)?;
        let mut keys = self
            .entries
            .lock()
            .map_err(|_| "memory storage lock is poisoned".to_string())?
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        Ok(keys)
    }
}

fn validate_app_id(app_id: &str) -> Result<(), String> {
    if app_id.is_empty() {
        return Err("storage app id cannot be empty".to_string());
    }
    if app_id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.')
    {
        Ok(())
    } else {
        Err(format!(
            "storage app id '{app_id}' contains unsupported characters"
        ))
    }
}

fn storage_key(key: impl AsRef<Path>) -> Result<PathBuf, String> {
    let key = key.as_ref();
    if key.as_os_str().is_empty() {
        return Err("storage key cannot be empty".to_string());
    }
    if key.is_absolute() {
        return Err(format!(
            "storage key '{}' must be relative",
            key.to_string_lossy()
        ));
    }
    for component in key.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(format!(
                "storage key '{}' contains unsupported path components",
                key.to_string_lossy()
            ));
        }
    }
    Ok(key.to_path_buf())
}

fn storage_prefix(prefix: impl AsRef<Path>) -> Result<PathBuf, String> {
    let prefix = prefix.as_ref();
    if prefix.as_os_str().is_empty() {
        return Ok(PathBuf::new());
    }
    storage_key(prefix)
}

fn storage_key_string(key: &str) -> Result<String, String> {
    storage_key(key).map(|key| key.to_string_lossy().replace('\\', "/"))
}

fn storage_prefix_string(prefix: &str) -> Result<String, String> {
    storage_prefix(prefix).map(|prefix| prefix.to_string_lossy().replace('\\', "/"))
}

fn collect_keys(root: &Path, base: &Path, keys: &mut Vec<String>) -> Result<(), String> {
    if root.is_file() {
        let key = root
            .strip_prefix(base)
            .map_err(|err| err.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        keys.push(key);
        return Ok(());
    }
    for entry in read_dir(root).map_err(|err| {
        format!(
            "failed to list storage directory '{}': {err}",
            root.display()
        )
    })? {
        let entry = entry.map_err(|err| err.to_string())?;
        collect_keys(&entry.path(), base, keys)?;
    }
    Ok(())
}

fn platform_dir(scope: StorageScope, app_id: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        return home_dir().map(|home| match scope {
            StorageScope::UserData => home
                .join("Library")
                .join("Application Support")
                .join(app_id),
            StorageScope::UserConfig => home.join("Library").join("Preferences").join(app_id),
            StorageScope::Cache => home.join("Library").join("Caches").join(app_id),
            StorageScope::SharedData => PathBuf::from("/Library")
                .join("Application Support")
                .join(app_id),
        });
    }
    #[cfg(target_os = "windows")]
    {
        let var = match scope {
            StorageScope::Cache => env::var_os("LOCALAPPDATA").or_else(|| env::var_os("APPDATA")),
            StorageScope::SharedData => env::var_os("PROGRAMDATA"),
            StorageScope::UserData | StorageScope::UserConfig => env::var_os("APPDATA"),
        };
        if let Some(root) = var {
            return Ok(PathBuf::from(root).join(app_id));
        }
        return home_dir().map(|home| match scope {
            StorageScope::Cache => home.join("AppData").join("Local").join(app_id),
            StorageScope::SharedData => home.join("ProgramData").join(app_id),
            StorageScope::UserData | StorageScope::UserConfig => {
                home.join("AppData").join("Roaming").join(app_id)
            }
        });
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let root = match scope {
            StorageScope::UserData => {
                env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| {
                    home_dir()
                        .ok()
                        .map(|home| home.join(".local").join("share"))
                })
            }
            StorageScope::UserConfig => env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home_dir().ok().map(|home| home.join(".config"))),
            StorageScope::Cache => env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| home_dir().ok().map(|home| home.join(".cache"))),
            StorageScope::SharedData => Some(PathBuf::from("/var/lib")),
        };
        root.map(|root| root.join(app_id))
            .ok_or_else(|| "could not resolve storage directory".to_string())
    }
}

fn home_dir() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "could not resolve home directory".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_paths_derive_scope_dirs_from_data_dir() {
        let paths = StoragePaths::with_data_dir("LanternTest", "/tmp/lantern_test_data");

        assert_eq!(paths.app_id(), "LanternTest");
        assert_eq!(
            paths.world_save_dir(),
            Path::new("/tmp/lantern_test_data").join("world_saves")
        );
        assert_eq!(
            paths.config_dir(),
            Path::new("/tmp/lantern_test_data").join("config")
        );
        assert_eq!(
            paths.cache_dir(),
            Path::new("/tmp/lantern_test_data").join("cache")
        );
    }

    #[test]
    fn file_storage_writes_lists_reads_and_deletes_keys() {
        let root = env::temp_dir().join(format!("lantern_file_storage_{}", std::process::id()));
        let store = FileStorage::new(&root);

        store.write_string("saves/quick.txt", "snapshot").unwrap();
        store.write_string("notes/todo.txt", "find key").unwrap();

        assert_eq!(
            store.read_string("saves/quick.txt").unwrap().as_deref(),
            Some("snapshot")
        );
        assert_eq!(
            store.list("saves").unwrap(),
            vec!["saves/quick.txt".to_string()]
        );
        assert_eq!(
            store.list("").unwrap(),
            vec!["notes/todo.txt".to_string(), "saves/quick.txt".to_string()]
        );
        assert!(store.delete("saves/quick.txt").unwrap());
        assert!(!store.delete("saves/quick.txt").unwrap());
        assert!(store.read_string("saves/quick.txt").unwrap().is_none());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn file_storage_rejects_unsafe_keys() {
        let store = FileStorage::new("/tmp/lantern_storage_rejects");

        assert!(
            store
                .write_string("../bad", "x")
                .unwrap_err()
                .contains("unsupported")
        );
        assert!(
            store
                .write_string("/tmp/bad", "x")
                .unwrap_err()
                .contains("relative")
        );
    }

    #[test]
    fn memory_storage_round_trips_backend_data() {
        let store = MemoryStorage::new();
        let backend: &dyn StorageBackend = &store;

        backend.write_string("app/state.txt", "running").unwrap();

        assert_eq!(
            backend.read_string("app/state.txt").unwrap().as_deref(),
            Some("running")
        );
        assert_eq!(
            backend.list_keys("app").unwrap(),
            vec!["app/state.txt".to_string()]
        );
        assert_eq!(
            backend.list_keys("").unwrap(),
            vec!["app/state.txt".to_string()]
        );
        assert!(backend.delete("app/state.txt").unwrap());
        assert!(backend.read_string("app/state.txt").unwrap().is_none());
    }
}
