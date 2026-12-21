#![allow(dead_code)] // each test binary uses a different part of this module

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use kwad::detect::generated::Generated;
use kwad::detect::space;
use kwad::detect::{self, Ctx, Detector, Env};
use kwad::fsops::{Trash, rename_excl};
use kwad::model::{Action, Proposal};
use kwad::plan::{ConfirmedPlan, DraftPlan, UserConfirmation, draft};
use kwad::scan::{Scan, ScanOptions, scan};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A throwaway home folder. Nothing here touches the real one.
pub struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // /var is a symlink to /private/var on macOS.
        let home = dir.path().canonicalize().unwrap().join("home");
        fs::create_dir_all(home.join("Downloads")).unwrap();
        Fixture { _dir: dir, home }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn root(&self) -> PathBuf {
        self.home.join("Downloads")
    }

    /// Writes a file at a path relative to home, creating its folders.
    pub fn file(&self, rel: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.home.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    pub fn dir(&self, rel: &str) -> PathBuf {
        let path = self.home.join(rel);
        fs::create_dir_all(&path).unwrap();
        path
    }

    pub fn journal(&self) -> PathBuf {
        self.home.join("journal")
    }

    pub fn trash(&self) -> FakeTrash {
        FakeTrash {
            dir: self.dir(".Trash"),
            fail_on: None,
        }
    }

    /// One proposal per file in path order, with every action allowed.
    pub fn all_files(&self) -> Vec<Proposal> {
        let entries = self.scan().entries;
        let new = |e| Proposal::new(e, "test", String::new());
        entries.iter().map(new).collect()
    }

    /// Plans and confirms actions on files given by name.
    pub fn plan(&self, proposals: &[Proposal], choices: &[(&str, Action)]) -> ConfirmedPlan {
        let index = |name: &str| {
            let mut paths = proposals.iter().map(|p| &p.path);
            paths.position(|p| p.ends_with(name)).expect("file exists")
        };
        let choices: Vec<_> = choices
            .iter()
            .map(|(name, action)| (index(name), action.clone()))
            .collect();
        confirm(draft(&self.root(), proposals, &choices))
    }

    pub fn options(&self) -> ScanOptions {
        ScanOptions {
            home: self.home.clone(),
            excludes: vec![],
            generated: false,
        }
    }

    pub fn scan(&self) -> Scan {
        self.scan_at(&self.root())
    }

    pub fn scan_at(&self, root: &Path) -> Scan {
        scan(root, &self.options(), &|_| {}).unwrap()
    }

    /// Scans the whole home folder, the way freeing space does.
    pub fn scan_generated(&self) -> Scan {
        let options = ScanOptions {
            generated: true,
            ..self.options()
        };
        scan(&self.home, &options, &|_| {}).unwrap()
    }

    pub fn free_rows(&self, detector: impl Detector + 'static, env: &Env) -> Vec<Proposal> {
        let scan = self.scan_generated();
        detect::run(&[Box::new(detector)], &Ctx { scan: &scan, env })
    }

    /// Everything that `kwad` itself would find.
    pub fn space(&self) -> Vec<Proposal> {
        let options = ScanOptions {
            generated: true,
            ..self.options()
        };
        let rows = Mutex::new(vec![]);
        let emit = |p| rows.lock().unwrap().push(p);
        let (env, journal) = (self.env(), self.journal());
        space::find(&self.home, &options, &env, &journal, &|_| {}, &emit).unwrap();
        let mut rows = rows.into_inner().unwrap();
        space::sort(&mut rows);
        rows
    }

    /// Generated folders of any size.
    pub fn generated(&self) -> Vec<Proposal> {
        self.free_rows(Generated { min_bytes: 1 }, &self.env())
    }

    /// Makes `dir` a repository that ignores generated folders.
    pub fn repo(&self, dir: &str) {
        let ignored = "node_modules\ntarget\n.next\n.venv\nbuild\ndist\nout\n";
        self.file(&format!("{dir}/.gitignore"), ignored);
        git(&self.home.join(dir), &["init", "-q"]);
    }

    pub fn env(&self) -> Env {
        Env {
            home: self.home.clone(),
            app_dirs: vec![self.home.join("Applications")],
            now: SystemTime::now(),
            running: Default::default(),
        }
    }

    pub fn detect(&self, d: impl Detector + 'static) -> Vec<Proposal> {
        self.detect_at(&self.root(), vec![Box::new(d)])
    }

    pub fn detect_at(&self, root: &Path, detectors: Vec<Box<dyn Detector>>) -> Vec<Proposal> {
        let scan = self.scan_at(root);
        let env = self.env();
        detect::run(
            &detectors,
            &Ctx {
                scan: &scan,
                env: &env,
            },
        )
    }
}

pub fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

pub fn set_mtime(path: &Path, time: SystemTime) {
    fs::File::open(path).unwrap().set_modified(time).unwrap();
}

pub fn days_ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * 86_400)
}

/// The proposal for the file with this name; panics when there is none.
pub fn find<'a>(proposals: &'a [Proposal], name: &str) -> &'a Proposal {
    proposals
        .iter()
        .find(|p| p.path.file_name().unwrap() == name)
        .unwrap_or_else(|| panic!("no proposal for {name}"))
}

pub fn file_names(proposals: &[Proposal]) -> Vec<String> {
    let name = |p: &Proposal| p.path.file_name().unwrap().to_str().unwrap().to_string();
    let mut names: Vec<_> = proposals.iter().map(name).collect();
    names.sort();
    names
}

pub fn yes() -> UserConfirmation {
    let y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE);
    UserConfirmation::from_key(&y).unwrap()
}

pub fn confirm(draft: DraftPlan) -> ConfirmedPlan {
    draft.confirm(yes()).expect("plan has no issues")
}

pub fn rename(name: &str) -> Action {
    let new_name = name.into();
    Action::Rename { new_name }
}

pub fn move_to(dir: impl Into<PathBuf>) -> Action {
    Action::Move { to_dir: dir.into() }
}

/// A trash folder inside the fixture.
pub struct FakeTrash {
    pub dir: PathBuf,
    pub fail_on: Option<PathBuf>,
}

impl Trash for FakeTrash {
    fn trash(&self, path: &Path) -> io::Result<PathBuf> {
        if self.fail_on.as_deref() == Some(path) {
            return Err(io::Error::other("trash refused"));
        }
        let name = path.file_name().unwrap().to_string_lossy();
        let mut to = self.dir.join(&*name);
        let mut n = 1;
        while to.exists() {
            n += 1;
            to = self.dir.join(format!("{name} {n}"));
        }
        rename_excl(path, &to)?;
        Ok(to)
    }
}

/// Every path under `dir` with its modification time and content.
pub fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    let mut all = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for e in fs::read_dir(dir).unwrap() {
            let (path, meta) = e.map(|e| (e.path(), e.metadata().unwrap())).unwrap();
            let content = fs::read(&path).unwrap_or_default();
            if meta.is_dir() {
                pending.push(path.clone());
            }
            all.insert(path, (meta.modified().unwrap(), content));
        }
    }
    all
}
