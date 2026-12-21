use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::SystemTime;

use clap::{Args, Parser, Subcommand};
use kwad::apps;
use kwad::detect::{self, Ctx, Env, space};
use kwad::exec::{self, Outcome};
use kwad::fsops::{self, MacTrash};
use kwad::model::{Proposal, Risk};
use kwad::scan::{Scan, ScanError, ScanOptions, scan};
use kwad::tui::{self, App, FreeApp, Update};
use kwad::{report, text, undo};

/// Free up disk space on your Mac. Always asks before changing anything.
#[derive(Parser)]
#[command(version, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
    #[command(flatten)]
    target: Target,
}

#[derive(Subcommand)]
enum Cmd {
    /// Organise a folder: duplicates, installers, misplaced and sensitive files
    Tidy {
        /// Folder to organise
        path: PathBuf,
        #[command(flatten)]
        options: Options,
    },
    /// Print the suggestions as text, without changing anything
    Scan {
        /// Show what `kwad tidy` would suggest for PATH
        #[arg(long, requires = "path")]
        tidy: bool,
        #[command(flatten)]
        target: Target,
    },
    /// Reverse the latest batch (asks first)
    Undo,
}

#[derive(Args)]
struct Target {
    /// Folder to free space in [default: your home folder and known caches]
    path: Option<PathBuf>,
    #[command(flatten)]
    options: Options,
}

#[derive(Args)]
struct Options {
    /// Folder or file to leave out; can be repeated
    #[arg(long, value_name = "PATH")]
    exclude: Vec<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    FreeSpace,
    Tidy,
}

type Titles = Vec<(&'static str, &'static str)>;

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("kwad: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
    let home = PathBuf::from(home.ok_or(text::NO_HOME)?);
    let home = home.canonicalize().unwrap_or(home);
    match cli.command {
        Some(Cmd::Scan { tidy, target }) => {
            let mode = if tidy { Mode::Tidy } else { Mode::FreeSpace };
            print_scan(&home, target, mode)
        }
        Some(Cmd::Tidy { path, options }) => {
            require_terminal()?;
            let path = Some(path);
            organise(&home, Target { path, options })
        }
        Some(Cmd::Undo) => {
            require_terminal()?;
            undo_latest(&home)
        }
        None => {
            require_terminal()?;
            free_space(&home, cli.target)
        }
    }
}

fn require_terminal() -> Result<(), String> {
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    interactive
        .then_some(())
        .ok_or_else(|| text::NEEDS_TERMINAL.into())
}

fn journal_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/kwad")
}

fn environment(home: &Path) -> Env {
    Env {
        app_dirs: vec!["/Applications".into(), home.join("Applications")],
        home: home.to_path_buf(),
        now: SystemTime::now(),
        running: apps::running(),
    }
}

/// Shows a line of progress that the next one replaces.
fn status(line: &str) {
    if io::stderr().is_terminal() {
        eprint!("\r\x1b[K{line}");
    }
}

fn show_progress(found: usize) {
    if found.is_multiple_of(500) {
        status(&text::scanning(found));
    }
}

fn options(home: &Path, excludes: Vec<PathBuf>, mode: Mode) -> ScanOptions {
    ScanOptions {
        home: home.to_path_buf(),
        excludes,
        generated: mode == Mode::FreeSpace,
    }
}

fn inspect_folder(home: &Path, target: Target) -> Result<(Scan, Vec<Proposal>, Titles), String> {
    let root = target.path.unwrap_or_else(|| home.to_path_buf());
    let options = options(home, target.options.exclude, Mode::Tidy);
    let scan = scan(&root, &options, &show_progress);
    status(text::INSPECTING);
    let result = scan.map(|scan| {
        let env = environment(home);
        let detectors = detect::tidy();
        let ctx = Ctx {
            scan: &scan,
            env: &env,
        };
        let proposals = detect::run(&detectors, &ctx);
        let titles = detectors.iter().map(|d| (d.id(), d.title())).collect();
        (scan, proposals, titles)
    });
    status("");
    result.map_err(|e| text::scan_error(&e, &root))
}

fn find_space(home: &Path, target: Target) -> Result<(Scan, Vec<Proposal>, Titles), String> {
    let root = target.path.unwrap_or_else(|| home.to_path_buf());
    let options = options(home, target.options.exclude, Mode::FreeSpace);
    let rows = Mutex::new(Vec::new());
    let scan = space::find(
        &root,
        &options,
        &environment(home),
        &journal_dir(home),
        &show_progress,
        &|p| rows.lock().unwrap().push(p),
    );
    status("");
    let scan = scan.map_err(|e| text::scan_error(&e, &root))?;
    let mut rows = rows.into_inner().unwrap();
    space::sort(&mut rows);
    let title = |risk: Risk| (risk.id(), text::risk_title(risk));
    Ok((scan, rows, Risk::ALL.map(title).to_vec()))
}

fn print_scan(home: &Path, target: Target, mode: Mode) -> Result<(), String> {
    let (scan, proposals, titles) = match mode {
        Mode::FreeSpace => find_space(home, target)?,
        Mode::Tidy => inspect_folder(home, target)?,
    };
    print(&report::render(&scan, home, &proposals, &titles))
}

fn print(out: &str) -> Result<(), String> {
    match io::stdout().write_all(out.as_bytes()) {
        // `kwad scan | head` closes the pipe early.
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn organise(home: &Path, target: Target) -> Result<(), String> {
    let (scan, proposals, titles) = inspect_folder(home, target)?;
    let app = App::new(scan.root, home.to_path_buf(), proposals, titles);
    let journal = journal_dir(home);
    tui::run(app, |plan| exec::execute(plan, &MacTrash, &journal)).map_err(|e| e.to_string())?;
    say_unreadable(scan.unreadable);
    Ok(())
}

fn free_space(home: &Path, target: Target) -> Result<(), String> {
    let root = target.path.unwrap_or_else(|| home.to_path_buf());
    let root = root
        .canonicalize()
        .map_err(|e| text::scan_error(&ScanError::Io(e), &root))?;
    let options = options(home, target.options.exclude, Mode::FreeSpace);
    let app = FreeApp::new(
        root.clone(),
        home.to_path_buf(),
        fsops::free_space(&root).unwrap_or(0),
    );
    let journal = journal_dir(home);
    let (send, updates) = mpsc::channel();
    let (scan_home, scan_journal) = (home.to_path_buf(), journal.clone());
    // Not joined: when the user quits early, nobody needs the rest of the scan.
    thread::spawn(move || {
        let report = |update| {
            let _ = send.send(update);
        };
        let found = space::find(
            &root,
            &options,
            &environment(&scan_home),
            &scan_journal,
            &|files| report(Update::Scanned(files)),
            &|p| report(Update::Found(Box::new(p))),
        );
        report(match found {
            Ok(scan) => Update::Done(scan.unreadable),
            Err(e) => Update::Failed(text::scan_error(&e, &root)),
        });
    });
    let execute = |plan| exec::execute(plan, &MacTrash, &journal);
    let unreadable = tui::run_free(app, &updates, execute).map_err(|e| e.to_string())??;
    say_unreadable(unreadable);
    Ok(())
}

fn say_unreadable(count: usize) {
    if count > 0 {
        eprintln!("{}", text::unreadable(count));
    }
}

fn undo_latest(home: &Path) -> Result<(), String> {
    let plan = undo::latest(&journal_dir(home), &home.join(".Trash"));
    let Some(plan) = plan.map_err(|e| e.to_string())? else {
        return print(&format!("{}\n", text::NOTHING_TO_UNDO));
    };
    let confirmation = tui::confirm_undo(&plan, home).map_err(|e| e.to_string())?;
    let Some(confirmation) = confirmation else {
        return Ok(());
    };
    let results = undo::run(plan, confirmation).map_err(|e| e.to_string())?;
    let mut failed = false;
    for r in &results {
        failed |= matches!(r.outcome, Outcome::Failed(_));
        let (label, why) = text::outcome(&r.outcome);
        let why = why.map(|w| format!(": {w}")).unwrap_or_default();
        let path = text::home_path(&r.path, home);
        print(&format!("{label}  {path}{}\n", text::safe(&why)))?;
    }
    if failed {
        return Err(text::UNDO_INCOMPLETE.into());
    }
    Ok(())
}
