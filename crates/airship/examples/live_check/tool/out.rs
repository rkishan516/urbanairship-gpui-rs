//! The only place where the tool writes. Every byte passes the cleaner on its way out.

use std::{
    fs::{self, File},
    io::{BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;

use super::secret::Secret;

/// What this tool writes into its output directory. Other names there are left alone.
pub const OWN_FILES: [&str; 3] = ["requests.jsonl", "result.json", "automations.json"];
pub const OWN_DIRS: [&str; 2] = ["remote-data", "scenes"];

pub struct Output {
    dir: PathBuf,
    secret: Secret,
}

impl Output {
    /// Creates the directory and removes what an earlier run of this tool left in it, so that
    /// no file there tells of another run.
    pub fn prepare(dir: &Path, secret: Secret) -> Result<Self, String> {
        let failed = |error: std::io::Error| format!("cannot prepare {}: {error}", dir.display());
        fs::create_dir_all(dir).map_err(failed)?;
        let own_files = OWN_FILES.iter().map(|name| fs::remove_file(dir.join(name)));
        let own_dirs = OWN_DIRS
            .iter()
            .map(|name| fs::remove_dir_all(dir.join(name)));
        for removed in own_files.chain(own_dirs).collect::<Vec<_>>() {
            match removed {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(failed(error)),
                _ => {}
            }
        }
        Ok(Self {
            dir: dir.to_owned(),
            secret,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn secret(&self) -> Secret {
        self.secret.clone()
    }

    pub fn write_json(&self, name: &str, value: &Value) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(value)
            .map_err(|error| format!("cannot write {name}: {error}"))?;
        text.push('\n');
        self.write_raw(name, text.as_bytes())
    }

    /// `name` may hold a directory, which is created.
    pub fn write_raw(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.dir.join(name);
        let written = match path.parent() {
            Some(parent) => fs::create_dir_all(parent),
            None => Ok(()),
        }
        .and_then(|()| fs::write(&path, self.secret.clean_bytes(bytes)));
        written.map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    /// A file of one JSON value per line.
    pub fn lines(&self, name: &str) -> Result<Lines, String> {
        let path = self.dir.join(name);
        let file = File::create(&path)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        Ok(Lines {
            file: BufWriter::new(file),
            secret: self.secret.clone(),
        })
    }
}

pub struct Lines {
    file: BufWriter<File>,
    secret: Secret,
}

impl Lines {
    /// Written through at once: a run that is killed leaves the lines it had.
    pub fn push(&mut self, line: &impl Serialize) -> Result<(), String> {
        let text = serde_json::to_string(line).map_err(|error| error.to_string())?;
        writeln!(self.file, "{}", self.secret.clean(&text))
            .and_then(|()| self.file.flush())
            .map_err(|error| error.to_string())
    }
}

/// Where the tool prints. A write that fails, such as into a closed pipe, is not an error of
/// the run.
pub struct Console<'a> {
    out: &'a mut dyn Write,
    secret: Secret,
}

impl<'a> Console<'a> {
    pub fn new(out: &'a mut dyn Write) -> Self {
        Self {
            out,
            secret: Secret::default(),
        }
    }

    /// From now on, what is printed is cleaned of this.
    pub fn guard(&mut self, secret: Secret) {
        self.secret = secret;
    }

    pub fn line(&mut self, text: impl AsRef<str>) {
        let _ = writeln!(self.out, "{}", self.secret.clean(text.as_ref()));
    }
}
