//! The sign-ins of this computer. Each belongs to one address of the service
//! and is never sent to another one.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub name: String,
    pub expires_at: String,
    /// The workspace that commands use unless they name another one.
    pub workspace: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    sessions: BTreeMap<String, Session>,
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open() -> Result<Store> {
        let folder = match std::env::var_os("AWF_CONFIG_HOME") {
            Some(folder) => PathBuf::from(folder),
            None => match std::env::var_os("XDG_CONFIG_HOME").filter(|v| Path::new(v).is_absolute()) {
                Some(folder) => PathBuf::from(folder).join("awf808"),
                None => std::env::home_dir().context("Find the home folder of this user, or set AWF_CONFIG_HOME")?.join(".config/awf808"),
            },
        };
        Ok(Store { path: folder.join("sessions.json") })
    }

    fn read(&self) -> Result<Stored> {
        match fs::read(&self.path) {
            Ok(text) => {
                let mode = fs::metadata(&self.path)?.permissions().mode();
                ensure!(mode & 0o077 == 0, "Other users can read {}. Run `chmod 600` on it, then sign out and in again", self.path.display());
                serde_json::from_slice(&text).with_context(|| format!("Remove the damaged file {}", self.path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
            Err(e) => Err(e).with_context(|| format!("Read {}", self.path.display())),
        }
    }

    pub fn get(&self, server: &str) -> Result<Option<Session>> {
        Ok(self.read()?.sessions.remove(server))
    }

    /// Replaces the sign-in for one address, or forgets it.
    pub fn put(&self, server: &str, session: Option<Session>) -> Result<()> {
        let mut stored = self.read()?;
        match session {
            Some(session) => stored.sessions.insert(server.to_owned(), session),
            None => stored.sessions.remove(server),
        };
        let folder = self.path.parent().context("a folder")?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        // A temporary file is readable by its owner only.
        let mut draft = tempfile::NamedTempFile::new_in(folder)?;
        draft.write_all(&serde_json::to_vec_pretty(&stored)?)?;
        draft.as_file().sync_all()?;
        draft.persist(&self.path).with_context(|| format!("Write {}", self.path.display()))?;
        Ok(())
    }
}
