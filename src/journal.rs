//! What each batch did, one JSON record per line and one file per batch, so it
//! can be undone even if kwad stops halfway. Holds paths, never file contents.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::model::FileStamp;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Record {
    Batch {
        root: PathBuf,
        started_ms: i64,
    },
    DirCreated {
        path: PathBuf,
    },
    /// Written before touching the item. `to` is `None` when trashing.
    Intent {
        seq: usize,
        from: PathBuf,
        stamp: FileStamp,
        to: Option<PathBuf>,
    },
    /// Written before renaming a folder to `parked` and deleting it from there.
    DeleteIntent {
        seq: usize,
        from: PathBuf,
        stamp: FileStamp,
        parked: PathBuf,
    },
    Deleted {
        seq: usize,
    },
    Done {
        seq: usize,
        to: PathBuf,
    },
    Skipped {
        seq: usize,
        why: String,
    },
    Failed {
        seq: usize,
        why: String,
    },
    Undone {
        seq: usize,
    },
    BatchUndone,
}

pub struct Journal {
    file: File,
}

impl Journal {
    /// Starts a new batch in `dir`. File names sort by time.
    pub fn create(dir: &Path) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let started = now_ms();
        for n in 0.. {
            let path = dir.join(format!("{started:013}-{n:03}.jsonl"));
            let mut options = OpenOptions::new();
            match options.append(true).create_new(true).mode(0o600).open(path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                file => return Ok(Journal { file: file? }),
            }
        }
        unreachable!("ran out of journal names")
    }

    pub fn append_to(file: &Path) -> io::Result<Self> {
        let mut file = OpenOptions::new().read(true).append(true).open(file)?;
        // A crash can leave half a line; start the next record on a fresh one.
        if file.seek(SeekFrom::End(0))? > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
            }
        }
        Ok(Journal { file })
    }

    /// Returns once the record is safely on disk.
    pub fn write(&mut self, record: &Record) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()
    }
}

pub fn now_ms() -> i64 {
    let since_epoch = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since_epoch.map_or(0, |d| d.as_millis() as i64)
}

/// A folder that is still there although kwad set out to delete it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Parked {
    pub from: PathBuf,
    pub path: PathBuf,
}

/// Every batch file in `dir`, oldest first.
pub fn batches(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let listing = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        listing => listing?,
    };
    let mut files = listing
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.retain(|f| f.extension().is_some_and(|e| e == "jsonl"));
    files.sort();
    Ok(files)
}

pub fn parked(dir: &Path) -> io::Result<Vec<Parked>> {
    let mut found = Vec::new();
    for file in batches(dir)? {
        for record in read(&file)? {
            if let Record::DeleteIntent {
                from,
                stamp,
                parked: path,
                ..
            } = record
                && FileStamp::of(&path).is_ok_and(|s| (s.dev, s.ino) == (stamp.dev, stamp.ino))
            {
                found.push(Parked { from, path });
            }
        }
    }
    Ok(found)
}

/// Skips lines cut short by a crash.
pub fn read(file: &Path) -> io::Result<Vec<Record>> {
    let content = fs::read(file)?;
    let lines = content.split(|b| *b == b'\n');
    Ok(lines
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}
