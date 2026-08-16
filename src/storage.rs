use std::collections::HashMap;
use std::env;
use std::fs::{create_dir_all, read, read_dir, remove_file, write};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const STORAGE_NS_SAVES: &str = "saves";
pub const STORAGE_NS_NOTES: &str = "notes";
pub const STORAGE_NS_APP_STATE: &str = "app_state";
pub const STORAGE_NS_SETTINGS: &str = "settings";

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageNamespace {
    prefix: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalStorageBackend {
    prefix: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanternApiMethod {
    Get,
    Put,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanternApiRequest {
    pub method: LanternApiMethod,
    pub url: String,
    pub bearer_token: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanternApiResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct LanternApiStorage<C> {
    base_url: String,
    app_id: String,
    bearer_token: Option<String>,
    client: C,
}

#[derive(Clone, Debug)]
pub enum StorageProvider<C> {
    File(FileStorage),
    LocalStorage(LocalStorageBackend),
    LanternApi(LanternApiStorage<C>),
}

#[derive(Clone, Debug, Default)]
pub struct NoopLanternApiClient;

#[derive(Clone, Debug)]
pub struct BlockingHttpLanternApiClient {
    timeout: Duration,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageDocument {
    entries: Vec<(String, String)>,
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

pub trait LanternApiClient {
    fn send(&self, request: LanternApiRequest) -> Result<LanternApiResponse, String>;
}

#[derive(Clone, Debug, Default)]
pub struct MemoryStorage {
    entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl StorageNamespace {
    pub fn saves() -> Self {
        Self::unchecked(STORAGE_NS_SAVES)
    }

    pub fn notes() -> Self {
        Self::unchecked(STORAGE_NS_NOTES)
    }

    pub fn app_state() -> Self {
        Self::unchecked(STORAGE_NS_APP_STATE)
    }

    pub fn settings() -> Self {
        Self::unchecked(STORAGE_NS_SETTINGS)
    }

    pub fn custom(prefix: impl AsRef<Path>) -> Result<Self, String> {
        Ok(Self {
            prefix: storage_key_string(prefix.as_ref().to_string_lossy().as_ref())?,
        })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn key(&self, name: impl AsRef<Path>) -> Result<String, String> {
        let name = storage_key_string(name.as_ref().to_string_lossy().as_ref())?;
        Ok(format!("{}/{name}", self.prefix))
    }

    fn unchecked(prefix: &str) -> Self {
        Self {
            prefix: prefix.to_string(),
        }
    }
}

impl StorageDocument {
    pub fn load(storage: &impl StorageBackend, key: &str) -> Result<Option<Self>, String> {
        storage
            .read_string(key)?
            .map(|text| Self::parse(&text))
            .transpose()
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut document = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            document.set(key.trim(), value.trim());
        }
        Ok(document)
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (key, value) in &self.entries {
            text.push_str(key);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        text
    }

    pub fn save(&self, storage: &impl StorageBackend, key: &str) -> Result<(), String> {
        storage.write_string(key, &self.to_text())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(entry, _)| entry == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn parse_value<T: std::str::FromStr>(&self, key: &str, fallback: T) -> T {
        self.get(key)
            .and_then(|value| value.parse().ok())
            .unwrap_or(fallback)
    }

    pub fn set(&mut self, key: &str, value: impl ToString) {
        let key = key.trim();
        if key.is_empty() || key.contains('=') || key.chars().any(char::is_whitespace) {
            return;
        }
        if let Some((_, slot)) = self.entries.iter_mut().find(|(entry, _)| entry == key) {
            *slot = value.to_string();
        } else {
            self.entries.push((key.to_string(), value.to_string()));
        }
    }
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

impl StorageProvider<NoopLanternApiClient> {
    pub fn for_app(app_id: impl Into<String>, scope: StorageScope) -> Result<Self, String> {
        let app_id = app_id.into();
        #[cfg(target_arch = "wasm32")]
        {
            let _ = scope;
            return Ok(Self::LocalStorage(LocalStorageBackend::for_app(app_id)?));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(Self::File(FileStorage::for_app(app_id, scope)?))
        }
    }

    pub fn file_for_app(app_id: impl Into<String>, scope: StorageScope) -> Result<Self, String> {
        Ok(Self::File(FileStorage::for_app(app_id, scope)?))
    }
}

impl<C> StorageProvider<C> {
    pub fn file(root: impl Into<PathBuf>) -> Self {
        Self::File(FileStorage::new(root))
    }

    pub fn local_storage(app_id: impl AsRef<str>) -> Result<Self, String> {
        Ok(Self::LocalStorage(LocalStorageBackend::for_app(app_id)?))
    }

    pub fn lantern_api(base_url: impl Into<String>, app_id: impl Into<String>, client: C) -> Self {
        Self::LanternApi(LanternApiStorage::new(base_url, app_id, client))
    }
}

impl<C: LanternApiClient> StorageBackend for StorageProvider<C> {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::File(storage) => storage.write_bytes(key, bytes),
            Self::LocalStorage(storage) => storage.write_bytes(key, bytes),
            Self::LanternApi(storage) => storage.write_bytes(key, bytes),
        }
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        match self {
            Self::File(storage) => storage.read_bytes(key),
            Self::LocalStorage(storage) => storage.read_bytes(key),
            Self::LanternApi(storage) => storage.read_bytes(key),
        }
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        match self {
            Self::File(storage) => storage.delete(key),
            Self::LocalStorage(storage) => storage.delete(key),
            Self::LanternApi(storage) => storage.delete(key),
        }
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        match self {
            Self::File(storage) => storage.list_keys(prefix),
            Self::LocalStorage(storage) => storage.list_keys(prefix),
            Self::LanternApi(storage) => storage.list_keys(prefix),
        }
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

impl LocalStorageBackend {
    pub fn for_app(app_id: impl AsRef<str>) -> Result<Self, String> {
        validate_app_id(app_id.as_ref())?;
        Ok(Self {
            prefix: format!("lantern:{}:", app_id.as_ref()),
        })
    }

    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }
}

#[cfg(all(target_arch = "wasm32", not(target_os = "emscripten")))]
impl StorageBackend for LocalStorageBackend {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let key = storage_key_string(key)?;
        web_local_storage()?
            .set_item(&format!("{}{}", self.prefix, key), &encode_hex(bytes))
            .map_err(|err| format!("{err:?}"))
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let key = storage_key_string(key)?;
        web_local_storage()?
            .get_item(&format!("{}{}", self.prefix, key))
            .map_err(|err| format!("{err:?}"))?
            .map(|value| decode_hex(&value))
            .transpose()
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        let key = storage_key_string(key)?;
        let storage = web_local_storage()?;
        let key = format!("{}{}", self.prefix, key);
        let existed = storage
            .get_item(&key)
            .map_err(|err| format!("{err:?}"))?
            .is_some();
        storage
            .remove_item(&key)
            .map_err(|err| format!("{err:?}"))?;
        Ok(existed)
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let prefix = storage_prefix_string(prefix)?;
        let storage = web_local_storage()?;
        let storage_prefix = format!("{}{}", self.prefix, prefix);
        let mut keys = Vec::new();
        for index in 0..storage.length().map_err(|err| format!("{err:?}"))? {
            let Some(key) = storage.key(index).map_err(|err| format!("{err:?}"))? else {
                continue;
            };
            if let Some(stripped) = key.strip_prefix(&storage_prefix) {
                keys.push(format!("{prefix}{stripped}"));
            }
        }
        keys.sort();
        Ok(keys)
    }
}

#[cfg(target_os = "emscripten")]
impl StorageBackend for LocalStorageBackend {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let key = storage_key_string(key)?;
        let key = format!("{}{}", self.prefix, key);
        let response = emscripten_eval(&format!(
            "(function(){{try{{window.localStorage.setItem({},{});return 'ok';}}catch(error){{return 'error:'+String(error);}}}})()",
            js_string_literal(&key),
            js_string_literal(&encode_hex(bytes))
        ))?;
        emscripten_status(response)
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let key = storage_key_string(key)?;
        let key = format!("{}{}", self.prefix, key);
        let response = emscripten_eval(&format!(
            "(function(){{try{{var value=window.localStorage.getItem({});return value===null?'none':'value:'+value;}}catch(error){{return 'error:'+String(error);}}}})()",
            js_string_literal(&key)
        ))?;
        if response == "none" {
            return Ok(None);
        }
        if let Some(value) = response.strip_prefix("value:") {
            return decode_hex(value).map(Some);
        }
        Err(emscripten_error(response))
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        let key = storage_key_string(key)?;
        let key = format!("{}{}", self.prefix, key);
        let response = emscripten_eval(&format!(
            "(function(){{try{{var storage=window.localStorage;var key={};var existed=storage.getItem(key)!==null;storage.removeItem(key);return existed?'true':'false';}}catch(error){{return 'error:'+String(error);}}}})()",
            js_string_literal(&key)
        ))?;
        match response.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(emscripten_error(response)),
        }
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let prefix = storage_prefix_string(prefix)?;
        let storage_prefix = format!("{}{}", self.prefix, prefix);
        let response = emscripten_eval(&format!(
            "(function(){{try{{var storage=window.localStorage;var root={};var app={};var keys=[];var hex=function(value){{var bytes=new TextEncoder().encode(value);var output='';for(var j=0;j<bytes.length;j++){{output+=bytes[j].toString(16).padStart(2,'0');}}return output;}};for(var i=0;i<storage.length;i++){{var key=storage.key(i);if(key!==null&&key.indexOf(root)===0){{keys.push(hex(key.slice(app.length)));}}}}keys.sort();return 'value:'+keys.join(',');}}catch(error){{return 'error:'+String(error);}}}})()",
            js_string_literal(&storage_prefix),
            js_string_literal(&self.prefix)
        ))?;
        let Some(value) = response.strip_prefix("value:") else {
            return Err(emscripten_error(response));
        };
        if value.is_empty() {
            return Ok(Vec::new());
        }
        value
            .split(',')
            .map(|key| {
                let bytes = decode_hex(key)?;
                String::from_utf8(bytes).map_err(|err| err.to_string())
            })
            .collect()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl StorageBackend for LocalStorageBackend {
    fn write_bytes(&self, _key: &str, _bytes: &[u8]) -> Result<(), String> {
        Err("localStorage is only available on wasm32 web targets".to_string())
    }

    fn read_bytes(&self, _key: &str) -> Result<Option<Vec<u8>>, String> {
        Err("localStorage is only available on wasm32 web targets".to_string())
    }

    fn delete(&self, _key: &str) -> Result<bool, String> {
        Err("localStorage is only available on wasm32 web targets".to_string())
    }

    fn list_keys(&self, _prefix: &str) -> Result<Vec<String>, String> {
        Err("localStorage is only available on wasm32 web targets".to_string())
    }
}

impl<C> LanternApiStorage<C> {
    pub fn new(base_url: impl Into<String>, app_id: impl Into<String>, client: C) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            app_id: app_id.into(),
            bearer_token: None,
            client,
        }
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    fn key_url(&self, key: &str) -> Result<String, String> {
        Ok(format!(
            "{}/storage/{}/{}",
            self.base_url,
            url_encode(&self.app_id),
            url_encode(&storage_key_string(key)?)
        ))
    }

    fn list_url(&self, prefix: &str) -> Result<String, String> {
        Ok(format!(
            "{}/storage/{}?prefix={}",
            self.base_url,
            url_encode(&self.app_id),
            url_encode(&storage_prefix_string(prefix)?)
        ))
    }

    fn request(&self, method: LanternApiMethod, url: String, body: Vec<u8>) -> LanternApiRequest {
        LanternApiRequest {
            method,
            url,
            bearer_token: self.bearer_token.clone(),
            body,
        }
    }
}

impl<C: LanternApiClient> StorageBackend for LanternApiStorage<C> {
    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let request = self.request(LanternApiMethod::Put, self.key_url(key)?, bytes.to_vec());
        let response = self.client.send(request)?;
        match response.status {
            200 | 201 | 204 => Ok(()),
            status => Err(format!("lantern-api write failed with status {status}")),
        }
    }

    fn read_bytes(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let request = self.request(LanternApiMethod::Get, self.key_url(key)?, Vec::new());
        let response = self.client.send(request)?;
        match response.status {
            200 => Ok(Some(response.body)),
            404 => Ok(None),
            status => Err(format!("lantern-api read failed with status {status}")),
        }
    }

    fn delete(&self, key: &str) -> Result<bool, String> {
        let request = self.request(LanternApiMethod::Delete, self.key_url(key)?, Vec::new());
        let response = self.client.send(request)?;
        match response.status {
            200 | 204 => Ok(true),
            404 => Ok(false),
            status => Err(format!("lantern-api delete failed with status {status}")),
        }
    }

    fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let request = self.request(LanternApiMethod::Get, self.list_url(prefix)?, Vec::new());
        let response = self.client.send(request)?;
        match response.status {
            200 => {
                let text = String::from_utf8(response.body).map_err(|err| err.to_string())?;
                let mut keys = text
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(str::trim)
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                keys.sort();
                Ok(keys)
            }
            404 => Ok(Vec::new()),
            status => Err(format!("lantern-api list failed with status {status}")),
        }
    }
}

impl LanternApiClient for NoopLanternApiClient {
    fn send(&self, _request: LanternApiRequest) -> Result<LanternApiResponse, String> {
        Err("lantern-api storage provider has no HTTP client".to_string())
    }
}

impl Default for BlockingHttpLanternApiClient {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
        }
    }
}

impl BlockingHttpLanternApiClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

impl LanternApiClient for BlockingHttpLanternApiClient {
    fn send(&self, request: LanternApiRequest) -> Result<LanternApiResponse, String> {
        let url = parse_http_url(&request.url)?;
        let mut stream = TcpStream::connect((&*url.host, url.port))
            .map_err(|err| format!("failed to connect to lantern-api '{}': {err}", url.host))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|err| err.to_string())?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|err| err.to_string())?;

        let method = match request.method {
            LanternApiMethod::Get => "GET",
            LanternApiMethod::Put => "PUT",
            LanternApiMethod::Delete => "DELETE",
        };
        let auth = request
            .bearer_token
            .as_deref()
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        let http = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
            url.path,
            url.host_header(),
            auth,
            request.body.len()
        );
        stream
            .write_all(http.as_bytes())
            .and_then(|_| stream.write_all(&request.body))
            .map_err(|err| format!("failed to write lantern-api request: {err}"))?;

        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .map_err(|err| format!("failed to read lantern-api response: {err}"))?;
        parse_http_response(&response)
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

#[cfg(target_arch = "wasm32")]
fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[cfg(target_arch = "wasm32")]
fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    if !value.len().is_multiple_of(2) {
        return Err("storage hex payload has odd length".to_string());
    }
    let mut bytes = Vec::with_capacity(value.len() / 2);
    let mut chars = value.bytes();
    while let Some(high) = chars.next() {
        let low = chars.next().unwrap_or_default();
        bytes.push((hex_value(high)? << 4) | hex_value(low)?);
    }
    Ok(bytes)
}

#[cfg(target_arch = "wasm32")]
fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("storage hex payload contains invalid digits".to_string()),
    }
}

fn url_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

struct ParsedHttpUrl {
    host: String,
    port: u16,
    path: String,
}

impl ParsedHttpUrl {
    fn host_header(&self) -> String {
        if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn parse_http_url(url: &str) -> Result<ParsedHttpUrl, String> {
    if url.starts_with("https://") {
        return Err("blocking lantern-api client only supports plain http:// URLs".to_string());
    }
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "lantern-api URL must start with http://".to_string())?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.is_empty() {
        return Err("lantern-api URL is missing host".to_string());
    }
    let (host, port) = if let Some((host, port)) = authority.rsplit_once(':') {
        let port = port
            .parse()
            .map_err(|_| "lantern-api URL has invalid port".to_string())?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };
    if host.is_empty() {
        return Err("lantern-api URL is missing host".to_string());
    }
    Ok(ParsedHttpUrl {
        host,
        port,
        path: format!("/{path}"),
    })
}

fn parse_http_response(response: &[u8]) -> Result<LanternApiResponse, String> {
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "lantern-api response is missing headers".to_string())?;
    let header = std::str::from_utf8(&response[..split]).map_err(|err| err.to_string())?;
    let status = header
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .ok_or_else(|| "lantern-api response is missing status".to_string())?
        .parse()
        .map_err(|_| "lantern-api response has invalid status".to_string())?;
    Ok(LanternApiResponse {
        status,
        body: response[split + 4..].to_vec(),
    })
}

#[cfg(all(target_arch = "wasm32", not(target_os = "emscripten")))]
fn web_local_storage() -> Result<web_sys::Storage, String> {
    web_sys::window()
        .ok_or_else(|| "web window is unavailable".to_string())?
        .local_storage()
        .map_err(|err| format!("{err:?}"))?
        .ok_or_else(|| "web localStorage is unavailable".to_string())
}

#[cfg(target_os = "emscripten")]
fn emscripten_eval(script: &str) -> Result<String, String> {
    use std::ffi::{CStr, CString, c_char};

    unsafe extern "C" {
        fn emscripten_run_script_string(script: *const c_char) -> *const c_char;
    }

    let script =
        CString::new(script).map_err(|_| "browser script contains a NUL byte".to_string())?;
    // Emscripten owns the returned buffer, so copy it before the next JS call.
    let result = unsafe { emscripten_run_script_string(script.as_ptr()) };
    if result.is_null() {
        return Err("browser script returned no result".to_string());
    }
    Ok(unsafe { CStr::from_ptr(result) }
        .to_string_lossy()
        .into_owned())
}

#[cfg(target_os = "emscripten")]
fn emscripten_status(response: String) -> Result<(), String> {
    if response == "ok" {
        Ok(())
    } else {
        Err(emscripten_error(response))
    }
}

#[cfg(target_os = "emscripten")]
fn emscripten_error(response: String) -> String {
    response
        .strip_prefix("error:")
        .unwrap_or(&response)
        .to_string()
}

#[cfg(target_os = "emscripten")]
fn js_string_literal(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\u{08}' => escaped.push_str("\\b"),
            '\u{0c}' => escaped.push_str("\\f"),
            '\u{2028}' => escaped.push_str("\\u2028"),
            '\u{2029}' => escaped.push_str("\\u2029"),
            character if character.is_control() => {
                escaped.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => escaped.push(character),
        }
    }
    escaped.push('"');
    escaped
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
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join("lantern-storage-paths");
        let paths = StoragePaths::with_data_dir("LanternTest", &data_dir);

        assert_eq!(paths.app_id(), "LanternTest");
        assert_eq!(paths.world_save_dir(), data_dir.join("world_saves"));
        assert_eq!(paths.config_dir(), data_dir.join("config"));
        assert_eq!(paths.cache_dir(), data_dir.join("cache"));
    }

    #[test]
    fn storage_namespace_builds_conventional_keys() {
        let saves = StorageNamespace::saves();
        let notes = StorageNamespace::notes();

        assert_eq!(saves.key("slot1.sav").unwrap(), "saves/slot1.sav");
        assert_eq!(
            notes.key("journal/day1.txt").unwrap(),
            "notes/journal/day1.txt"
        );
        assert!(StorageNamespace::custom("../bad").is_err());
    }

    #[test]
    fn file_storage_writes_lists_reads_and_deletes_keys() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-data")
            .join(format!("lantern-file-storage-{}", std::process::id()));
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
        let store = FileStorage::new(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-data")
                .join("lantern-storage-rejects"),
        );

        assert!(
            store
                .write_string("../bad", "x")
                .unwrap_err()
                .contains("unsupported")
        );
        assert!(
            store
                .write_string("/absolute/bad", "x")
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

    #[test]
    fn storage_document_parses_typed_values_and_writes_text() {
        let mut document =
            StorageDocument::parse("# comment\nfullscreen=true\nscale=4\nbad line\n").unwrap();

        assert_eq!(document.get("fullscreen"), Some("true"));
        assert_eq!(document.parse_value("scale", 1), 4);
        assert_eq!(document.parse_value("missing", 7), 7);
        document.set("scale", 5);
        document.set("volume", format!("{:.2}", 0.75));

        assert_eq!(
            document.to_text(),
            "fullscreen=true\nscale=5\nvolume=0.75\n"
        );
    }

    #[test]
    fn storage_document_load_and_save_use_backend_key() {
        let storage = MemoryStorage::new();
        let mut document = StorageDocument::default();
        document.set("fullscreen", true);
        document.set("scale", 3);
        document.save(&storage, "settings/game.cfg").unwrap();

        let loaded = StorageDocument::load(&storage, "settings/game.cfg")
            .unwrap()
            .unwrap();

        assert!(loaded.parse_value("fullscreen", false));
        assert_eq!(loaded.parse_value("scale", 1), 3);
    }

    #[derive(Clone, Debug, Default)]
    struct FakeApiClient {
        requests: Arc<Mutex<Vec<LanternApiRequest>>>,
    }

    impl LanternApiClient for FakeApiClient {
        fn send(&self, request: LanternApiRequest) -> Result<LanternApiResponse, String> {
            let status = match request.method {
                LanternApiMethod::Put | LanternApiMethod::Delete => 204,
                LanternApiMethod::Get => 200,
            };
            let body = if request.url.contains("?prefix=") {
                b"saves/quick.sav\nsettings/video.txt\n".to_vec()
            } else {
                b"payload".to_vec()
            };
            self.requests.lock().unwrap().push(request);
            Ok(LanternApiResponse { status, body })
        }
    }

    #[test]
    fn lantern_api_storage_builds_transport_requests() {
        let client = FakeApiClient::default();
        let storage =
            LanternApiStorage::new("https://api.example.test/", "Lantern.Test", client.clone())
                .with_bearer_token("secret");

        storage.write_string("saves/quick.sav", "payload").unwrap();
        assert_eq!(
            storage.read_string("saves/quick.sav").unwrap().as_deref(),
            Some("payload")
        );
        assert_eq!(
            storage.list_keys("saves").unwrap(),
            vec![
                "saves/quick.sav".to_string(),
                "settings/video.txt".to_string()
            ]
        );
        assert!(storage.delete("saves/quick.sav").unwrap());

        let requests = client.requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].method, LanternApiMethod::Put);
        assert_eq!(
            requests[0].url,
            "https://api.example.test/storage/Lantern.Test/saves%2Fquick.sav"
        );
        assert_eq!(requests[0].bearer_token.as_deref(), Some("secret"));
        assert_eq!(
            requests[2].url,
            "https://api.example.test/storage/Lantern.Test?prefix=saves"
        );
    }

    #[test]
    fn local_storage_backend_reports_platform_on_native() {
        let storage = LocalStorageBackend::for_app("LanternTest").unwrap();

        assert!(
            storage
                .write_string("saves/slot.sav", "x")
                .unwrap_err()
                .contains("wasm32")
        );
    }

    #[test]
    fn storage_provider_uses_file_storage_on_native() {
        let storage = StorageProvider::for_app("LanternProviderTest", StorageScope::UserData)
            .expect("provider should resolve");

        match storage {
            StorageProvider::File(file) => {
                assert!(file.root().ends_with("LanternProviderTest"));
            }
            _ => panic!("native default provider should use file storage"),
        }
    }

    #[test]
    fn blocking_http_lantern_api_client_sends_requests() {
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0_u8; 512];
            loop {
                let read = stream.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
                let Some(header_end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request).to_string();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            request
        });

        let client = BlockingHttpLanternApiClient::with_timeout(Duration::from_secs(2));
        let response = client
            .send(LanternApiRequest {
                method: LanternApiMethod::Put,
                url: format!("http://{addr}/storage/MrWane/saves%2Fquick.sav"),
                bearer_token: Some("token".to_string()),
                body: b"save".to_vec(),
            })
            .unwrap();
        let request = server.join().unwrap();

        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"ok");
        assert!(request.starts_with("PUT /storage/MrWane/saves%2Fquick.sav HTTP/1.1"));
        assert!(request.contains("Authorization: Bearer token"));
        assert!(request.ends_with("save"));
    }

    #[test]
    fn blocking_http_lantern_api_client_rejects_https_without_tls() {
        let client = BlockingHttpLanternApiClient::new();
        let err = client
            .send(LanternApiRequest {
                method: LanternApiMethod::Get,
                url: "https://api.example.test/storage/app/key".to_string(),
                bearer_token: None,
                body: Vec::new(),
            })
            .unwrap_err();

        assert!(err.contains("plain http"));
    }
}
