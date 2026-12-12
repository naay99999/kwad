# kwad

`kwad` (from the Thai กวาด, "to sweep") helps you clear out files on macOS that have served
their purpose. It suggests what to do with each file and why, and you decide.
**Nothing changes until you confirm**, and no flag skips that step.

## Install

With [Homebrew](https://brew.sh), on macOS 11 or later (Apple silicon or Intel):

```sh
brew install naay99999/tap/kwad
```

`brew upgrade kwad` updates it and `brew uninstall kwad` removes it. The undo history stays in
`~/Library/Application Support/kwad/` until you delete that folder.

To build it yourself, get [Rust](https://rustup.rs) 1.89 or later and run `cargo install --path .`.
Add `~/.cargo/bin` to your `PATH` if `kwad` is not found.

## Use

```sh
kwad                  # check ~/Downloads and choose what to do
kwad ~/workspace      # check another folder
kwad scan [PATH]      # only print the suggestions as text
kwad undo             # reverse the latest batch (asks first); repeat to go further back
```

`--exclude <PATH>` leaves out a folder or file, and can be repeated.

The screen has groups on the left and the files of the current group on the right. The reasons
for a suggestion appear below them when you move to a file.

| Key | What it does |
|---|---|
| `↑` `↓` | Move |
| `←` `→` or `tab` | Switch between groups and files |
| `space` | Select or clear a file, or a whole group when you are on the left |
| `g` | Select or clear the whole group |
| `a` | Change the action, destination or new name of a file |
| `enter` | Review what you selected |
| `y` | Confirm (only on the review screen) |
| `esc` / `q` | Back / quit |

The letter keys also work when your keyboard is set to Thai.

## What it looks for

- **Duplicates:** identical files; it suggests trashing the copies. If only the names are alike, it
  suggests a new name. Text and code files in subfolders belong to a set, so it leaves them alone.
- **Installers & zips:** the app is already installed (matched by name), or everything in the zip is
  already extracted.
- **node_modules:** has a lockfile, so you can install it again.
- **Misplaced files:** top-level files whose type has a folder of its own.
- **Large media:** 100 MB or more, with no suggested action.
- **Sensitive:** recovery codes, private keys, `prod.env` and so on. It suggests moving them to
  `_Sensitive`, and you cannot trash them through `kwad`. Hidden files (starting with a dot),
  including `.env`, are not checked.
- **Needs a look:** files from the groups above that have no suggested action, such as a secret
  inside a backup folder.

Inside a project (a folder with `.git`, `package.json` and so on) it only looks for `node_modules`
and large media, and can only trash them.

## Good to know

- "Trash" moves files to the Trash. **You get the space back after you empty it yourself**, and
  `kwad undo` cannot restore files after that.
- The history is in `~/Library/Application Support/kwad/`. It holds file paths, not contents.
- If undo says it has no permission, give your terminal Full Disk Access in
  System Settings > Privacy & Security.

## Develop

```sh
./check.sh    # fmt, clippy and tests
```

To add a detector, write a module in `src/detect/` that implements `Detector` and add one line to
`detect::all()`. Detectors only read; all changes to files happen in `exec.rs` and `undo.rs`. User-facing
text is in `src/text.rs`.

### Release

1. Change `version` in `Cargo.toml`, run `./check.sh` (it also updates `Cargo.lock`), and commit.
2. Push a matching tag, such as `v0.1.0`. GitHub Actions tests, builds and publishes it.
3. Copy `kwad.rb` from the new release to `Formula/kwad.rb` in the `homebrew-tap` repository.

`./packaging/package.sh <owner/repo>` does the same build locally, into `target/dist/`. It needs both
targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.
