use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::Config;

pub const MAX_BACKUPS: usize = 5;

#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Invalid(String),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::Io(e) => write!(f, "io error: {e}"),
            StorageError::Json(e) => write!(f, "json error: {e}"),
            StorageError::Invalid(m) => write!(f, "invalid config: {m}"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        StorageError::Io(e)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(e: serde_json::Error) -> Self {
        StorageError::Json(e)
    }
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("RX_DATA_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "windows")
        && let Ok(appdata) = std::env::var("APPDATA")
    {
        return PathBuf::from(appdata).join("RouterX-Zero");
    }
    if cfg!(target_os = "macos")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join("Library/Application Support/RouterX-Zero");
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("routerx-zero");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share/routerx-zero");
    }
    PathBuf::from(".routerx-zero")
}

pub fn generate_key(prefix: &str) -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    let mut bytes = [0u8; 16];
    rng.fill_bytes(&mut bytes);
    let mut s = String::with_capacity(prefix.len() + 32);
    s.push_str(prefix);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn new_secret(prefix: &str) -> String {
    generate_key(prefix)
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    pub fn ledger_dir(&self) -> PathBuf {
        self.dir.clone()
    }

    pub fn caps_dir(&self) -> PathBuf {
        self.dir.join("caps")
    }

    pub fn checkin_dir(&self) -> PathBuf {
        self.dir.join("checkin")
    }

    pub fn ensure_dirs(&self) -> Result<(), StorageError> {
        fs::create_dir_all(&self.dir)?;
        fs::create_dir_all(self.caps_dir())?;
        fs::create_dir_all(self.checkin_dir())?;
        Ok(())
    }

    pub fn load_or_init(&self) -> Result<Config, StorageError> {
        self.ensure_dirs()?;
        let path = self.config_path();
        if path.exists() {
            let text = fs::read_to_string(&path)?;
            let cfg: Config = serde_json::from_str(&text)?;
            cfg.validate().map_err(StorageError::Invalid)?;
            Ok(cfg)
        } else {
            let mut cfg = Config::default();
            cfg.server.auth_key = new_secret("rx-");
            cfg.server.management_key = new_secret("rxm-");
            cfg.setup.done_at = chrono::Utc::now().timestamp_millis();
            cfg.setup.done = true;
            cfg.setup.version = 1;
            self.save(&cfg)?;
            Ok(cfg)
        }
    }

    pub fn save(&self, cfg: &Config) -> Result<(), StorageError> {
        self.ensure_dirs()?;
        let path = self.config_path();
        if path.exists() {
            let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S%3f");
            let backup = self.dir.join(format!("config.json.bak-{ts}"));
            let _ = fs::copy(&path, &backup);
            prune_backups(&self.dir, MAX_BACKUPS);
        }
        let text = serde_json::to_string_pretty(cfg)?;
        atomic_write(&path, text.as_bytes())?;
        restrict_permissions(&path);
        Ok(())
    }
}

fn prune_backups(dir: &Path, keep: usize) {
    let mut names: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("config.json.bak-"))
                    .unwrap_or(false)
            })
            .collect(),
        Err(_) => return,
    };
    names.sort();
    while names.len() > keep {
        let old = names.remove(0);
        let _ = fs::remove_file(old);
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rx-core-test-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn first_run_creates_config_with_secrets() {
        let dir = tempdir("init");
        let store = Store::new(&dir);
        let cfg = store.load_or_init().unwrap();
        assert!(cfg.server.auth_key.starts_with("rx-"));
        assert!(cfg.server.management_key.starts_with("rxm-"));
        assert!(store.config_path().exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_keeps_backups_and_roundtrips() {
        let dir = tempdir("save");
        let store = Store::new(&dir);
        let mut cfg = store.load_or_init().unwrap();
        cfg.server.port = 4000;
        store.save(&cfg).unwrap();
        let again = store.load_or_init().unwrap();
        assert_eq!(again.server.port, 4000);
        let backups = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config.json.bak-")
            })
            .count();
        assert_eq!(backups, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backups_are_pruned_to_limit() {
        let dir = tempdir("prune");
        let store = Store::new(&dir);
        let cfg = store.load_or_init().unwrap();
        for _ in 0..8 {
            store.save(&cfg).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let backups = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config.json.bak-")
            })
            .count();
        assert!(backups <= MAX_BACKUPS, "got {backups}");
        let _ = fs::remove_dir_all(&dir);
    }
}
