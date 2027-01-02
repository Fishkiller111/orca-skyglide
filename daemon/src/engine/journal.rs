//! Local task log. A single short file lock protects compare-and-swap and atomic
//! replacement. Long-running readers own a separate lease released by the OS
//! on crash. No AX text, raw goals, session capabilities or images on disk.
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

pub(crate) fn digest(s: &str) -> String {
    blake3::hash(s.as_bytes()).to_hex().to_string()
}
#[cfg(unix)]
static SERVICE_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub(crate) fn managed() -> bool {
    #[cfg(unix)]
    return SERVICE_DIR.get().is_some();
    #[cfg(not(unix))]
    false
}
#[cfg(unix)]
pub(super) fn use_service_dir(dir: PathBuf) -> io::Result<()> {
    SERVICE_DIR
        .set(dir)
        .map_err(|_| io::ErrorKind::AlreadyExists.into())
}
pub(crate) fn root() -> io::Result<PathBuf> {
    #[cfg(unix)]
    if let Some(dir) = SERVICE_DIR.get() {
        private_dir(dir)?;
        return Ok(dir.clone());
    }
    let path = if let Some(p) = std::env::var_os("SKYGLIDE_TASK_DIR") {
        PathBuf::from(p)
    } else {
        PathBuf::from(std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?)
            .join("Library/Application Support/SkyGlide/tasks-v1")
    };
    private_dir(&path)?;
    Ok(path)
}
fn private_dir(path: &std::path::Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.recursive(true).create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}
pub(crate) fn private_file(path: &std::path::Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}
fn durable(path: PathBuf, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut f = private_file(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, &path)?;
    File::open(path.parent().unwrap())?.sync_all()
}
pub(crate) fn window_lease(pid: i32, wid: u32) -> io::Result<File> {
    let file = private_file(&root()?.join(format!("window-{pid}-{wid}.lock")))?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}
pub(crate) fn release_unsent(key: &str) -> io::Result<()> {
    let dir = root()?;
    let guard = private_file(&dir.join("send.lock"))?;
    guard.lock()?;
    fs::remove_file(dir.join(format!("send-{}", digest(key))))
}
pub(crate) fn reserve_send(key: &str) -> io::Result<bool> {
    let dir = root()?;
    let guard = private_file(&dir.join("send.lock"))?;
    guard.lock()?;
    let path = dir.join(format!("send-{}", digest(key)));
    if path.try_exists()? {
        return Ok(false);
    }
    durable(path, b"intent: check outcome manually before retry")?;
    Ok(true)
}
#[derive(Clone)]
pub(crate) struct Journal {
    dir: PathBuf,
}
impl Journal {
    pub fn open(owner: &str) -> io::Result<Self> {
        let dir = root()?.join(digest(owner));
        private_dir(&dir)?;
        Ok(Self { dir })
    }
    pub fn issue() -> io::Result<String> {
        let owner = uuid::Uuid::new_v4().to_string();
        let journal = Self::open(&owner)?;
        durable(journal.dir.join("issued"), b"v1")?;
        Ok(owner)
    }
    pub fn authorize(owner: &str) -> io::Result<Self> {
        if uuid::Uuid::parse_str(owner).is_err() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let dir = root()?.join(digest(owner));
        if !dir.join("issued").is_file() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self { dir })
    }
    pub fn lease(&self, id: &str) -> io::Result<Option<File>> {
        let f = private_file(&self.dir.join(format!("{}.lease", digest(id))))?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }
    pub fn transaction<T>(
        &self,
        id: &str,
        op: impl FnOnce(&mut Value) -> Result<T, String>,
    ) -> Result<T, String> {
        let guard = private_file(&self.dir.join("state.lock")).map_err(ioerr)?;
        guard.lock().map_err(ioerr)?;
        let path = self.dir.join(format!("{}.json", digest(id)));
        let mut record = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "journal_corrupt")?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Null,
            Err(e) => return Err(ioerr(e)),
        };
        let before = record.clone();
        let result = op(&mut record)?;
        if before != record {
            durable(path, record.to_string().as_bytes()).map_err(ioerr)?;
        }
        Ok(result)
    }
    pub fn read(&self, id: &str) -> Result<Value, String> {
        self.transaction(id, |r| {
            if r.is_null() {
                return Err("task_not_found".into());
            }
            if active(r) && self.lease(id).map_err(ioerr)?.is_some() {
                // Process died. Query is read-only and may never trigger retry.
                let mut view = r.clone();
                view["status"] = json!("unknown");
                view["reason"] = json!("worker_interrupted");
                return Ok(view);
            }
            Ok(r.clone())
        })
    }
    pub fn update(
        &self,
        id: &str,
        version: u64,
        op: impl FnOnce(&mut Value),
    ) -> Result<Value, String> {
        self.transaction(id, |r| {
            if r["version"].as_u64() != Some(version) || !active(r) {
                return Err("stale_version".into());
            }
            op(r);
            r["version"] = json!(version + 1);
            Ok(r.clone())
        })
    }
}
pub(crate) fn active(r: &Value) -> bool {
    matches!(
        r["status"].as_str(),
        Some("accepted" | "running" | "verifying")
    )
}
pub(crate) fn ioerr(e: io::Error) -> String {
    format!("journal_unavailable: {}", e.kind())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interruption_and_stale_completion() {
        let j = Journal {
            dir: std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()),
        };
        private_dir(&j.dir).unwrap();
        let lease = j.lease("id").unwrap().unwrap();
        j.transaction("id", |r| {
            *r = json!({"version":1,"status":"verifying"});
            Ok(())
        })
        .unwrap();
        assert_eq!(j.read("id").unwrap()["status"], "verifying");
        assert!(j.lease("id").unwrap().is_none());
        drop(lease);
        assert_eq!(j.read("id").unwrap()["status"], "unknown");
        j.update("id", 1, |r| r["status"] = json!("cancelled"))
            .unwrap();
        assert!(
            j.update("id", 1, |r| r["status"] = json!("verified"))
                .is_err()
        );
        assert_eq!(j.read("id").unwrap()["status"], "cancelled");
        fs::remove_dir_all(j.dir).unwrap();
    }
}
