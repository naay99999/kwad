use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

use clap::{Args, Parser, Subcommand};
use kwad::apps;
use kwad::detect::{self, Ctx, Env, leftovers};
use kwad::exec::{self, Outcome};
use kwad::fsops::{self, MacTrash};
use kwad::model::{Proposal, Risk};
use kwad::scan::{Scan, ScanOptions, scan};
use kwad::tui::{self, App};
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
            review(&home, Target { path, options }, Mode::Tidy)
        }
        Some(Cmd::Undo) => {
            require_terminal()?;
            undo_latest(&home)
        }
        None => {
            require_terminal()?;
            review(&home, cli.target, Mode::FreeSpace)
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

fn inspect(
    home: &Path,
    target: Target,
    mode: Mode,
) -> Result<(Scan, Vec<Proposal>, Titles), String> {
    let root = target.path.unwrap_or_else(|| home.to_path_buf());
    let options = ScanOptions {
        home: home.to_path_buf(),
        excludes: target.options.exclude,
        generated: mode == Mode::FreeSpace,
    };
    let shows_progress = io::stderr().is_terminal();
    let status = |line: &str| {
        if shows_progress {
            eprint!("\r\x1b[K{line}");
        }
    };
    let progress = |found: usize| {
        if found.is_multiple_of(500) {
            status(&text::scanning(found));
        }
    };
    let scan = scan(&root, &options, &progress);
    status(text::INSPECTING);
    let result = scan
        .map_err(|e| text::scan_error(&e, &root))
        .and_then(|scan| {
            let env = Env {
                app_dirs: vec!["/Applications".into(), home.join("Applications")],
                home: home.to_path_buf(),
                now: SystemTime::now(),
                running: apps::running(),
            };
            let ctx = Ctx {
                scan: &scan,
                env: &env,
            };
            let (proposals, titles) = match mode {
                Mode::FreeSpace => {
                    let mut rows = detect::free_space(&ctx);
                    leftovers::add(&mut rows, &scan, &journal_dir(home), home)
                        .map_err(|e| e.to_string())?;
                    let title = |risk: Risk| (risk.id(), text::risk_title(risk));
                    (rows, Risk::ALL.map(title).to_vec())
                }
                Mode::Tidy => {
                    let detectors = detect::tidy();
                    let titles = detectors.iter().map(|d| (d.id(), d.title())).collect();
                    (detect::run(&detectors, &ctx), titles)
                }
            };
            Ok((scan, proposals, titles))
        });
    status("");
    result
}

fn print_scan(home: &Path, target: Target, mode: Mode) -> Result<(), String> {
    let (scan, proposals, titles) = inspect(home, target, mode)?;
    print(&report::render(&scan, home, &proposals, &titles))
}

fn print(out: &str) -> Result<(), String> {
    match io::stdout().write_all(out.as_bytes()) {
        // `kwad scan | head` closes the pipe early.
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn review(home: &Path, target: Target, mode: Mode) -> Result<(), String> {
    let (scan, proposals, titles) = inspect(home, target, mode)?;
    let free_space = fsops::free_space(&scan.root).filter(|_| mode == Mode::FreeSpace);
    let mut app = App::new(scan.root, home.to_path_buf(), proposals, titles);
    if let Some(bytes) = free_space {
        app = app.with_free_space(bytes);
    }
    let journal = journal_dir(home);
    tui::run(app, |plan| exec::execute(plan, &MacTrash, &journal)).map_err(|e| e.to_string())?;
    if scan.unreadable > 0 {
        eprintln!("{}", text::unreadable(scan.unreadable));
    }
    Ok(())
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
