use std::{
    collections::HashMap,
    fs::{self, File, TryLockError},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::error::{Error, Result};

/// Durable JSON documents addressed by key.
///
/// Keys use `[a-z0-9_.-]`. Each key belongs to exactly one feature crate.
pub trait Storage: Send + Sync + 'static {
    /// A document that exists but is damaged reads as null.
    fn get(&self, key: &str) -> Result<Option<Value>>;
    fn set(&self, key: &str, value: Value) -> Result<()>;
    fn remove(&self, key: &str) -> Result<()>;
    fn clear(&self) -> Result<()>;
}

pub trait StorageExt {
    /// A document that no longer matches `T` reads as absent, so a schema change cannot wedge
    /// the SDK.
    fn read<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>>;
    fn write<T: Serialize>(&self, key: &str, value: &T) -> Result<()>;
}

impl<S: Storage + ?Sized> StorageExt for S {
    fn read<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let Some(value) = self.get(key)? else {
            return Ok(None);
        };
        match serde_json::from_value(value) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                tracing::warn!(key, %error, "ignoring unreadable stored document");
                Ok(None)
            }
        }
    }

    fn write<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let value = serde_json::to_value(value).map_err(|e| Error::Storage(e.to_string()))?;
        self.set(key, value)
    }
}

#[derive(Clone, Default)]
pub struct MemoryStorage(Arc<Mutex<HashMap<String, Value>>>);

#[cfg(any(test, feature = "testing"))]
impl MemoryStorage {
    pub fn documents(&self) -> HashMap<String, Value> {
        self.0.lock().clone()
    }
}

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        Ok(self.0.lock().get(key).cloned())
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        self.0.lock().insert(key.to_owned(), value);
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.0.lock().remove(key);
        Ok(())
    }

    fn clear(&self) -> Result<()> {
        self.0.lock().clear();
        Ok(())
    }
}

const LOCK_PATIENCE: Duration = Duration::from_millis(500);

/// One file per key, replaced atomically. One process at a time may use a directory.
pub struct FileStorage {
    dir: PathBuf,
    _lock: File,
    cache: Mutex<HashMap<String, Option<Value>>>,
}

impl FileStorage {
    /// Fails while another storage has the same directory open, because each keeps the documents
    /// in memory and would overwrite the other's changes.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_owned();
        fs::create_dir_all(&dir).map_err(storage_error)?;
        let lock = File::create(dir.join("lock")).map_err(storage_error)?;
        wait_for_lock(&lock).map_err(|error| match error {
            TryLockError::WouldBlock => {
                Error::Storage(format!("{} is in use by another process", dir.display()))
            }
            TryLockError::Error(error) => storage_error(error),
        })?;
        Ok(Self {
            dir,
            _lock: lock,
            cache: Mutex::default(),
        })
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        let valid = !key.is_empty()
            && !key.starts_with('.')
            && key
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'));
        if !valid {
            return Err(Error::Storage(format!("invalid key {key:?}")));
        }
        Ok(self.dir.join(format!("{key}.json")))
    }
}

impl Storage for FileStorage {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        let path = self.path(key)?;
        let mut cache = self.cache.lock();
        if let Some(value) = cache.get(key) {
            return Ok(value.clone());
        }
        let value = match fs::read(&path) {
            Ok(bytes) => Some(
                serde_json::from_slice(&bytes)
                    .inspect_err(|error| tracing::warn!(key, %error, "damaged document"))
                    .unwrap_or_default(),
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(storage_error(error)),
        };
        cache.insert(key.to_owned(), value.clone());
        Ok(value)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        let path = self.path(key)?;
        let bytes = serde_json::to_vec(&value).map_err(|e| Error::Storage(e.to_string()))?;
        let mut cache = self.cache.lock();
        let staged = path.with_extension("tmp");
        write_durably(&staged, &bytes)
            .and_then(|()| fs::rename(&staged, &path))
            .map_err(storage_error)?;
        cache.insert(key.to_owned(), Some(value));
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<()> {
        let path = self.path(key)?;
        let mut cache = self.cache.lock();
        match fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(storage_error(error));
            }
            _ => {}
        }
        cache.insert(key.to_owned(), None);
        Ok(())
    }

    fn clear(&self) -> Result<()> {
        let mut cache = self.cache.lock();
        // First, because a failure below leaves some documents deleted.
        cache.clear();
        for entry in fs::read_dir(&self.dir).map_err(storage_error)? {
            let path = entry.map_err(storage_error)?.path();
            if path.extension().is_some_and(|e| e == "json" || e == "tmp") {
                fs::remove_file(path).map_err(storage_error)?;
            }
        }
        Ok(())
    }
}

/// An app that restarts can overlap for a moment with the instance it replaces.
fn wait_for_lock(lock: &File) -> std::result::Result<(), TryLockError> {
    let deadline = Instant::now() + LOCK_PATIENCE;
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            outcome => return outcome,
        }
    }
}

/// Without the sync, a power loss after the rename could leave an empty document.
fn write_durably(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn storage_error(error: std::io::Error) -> Error {
    Error::Storage(error.to_string())
}
