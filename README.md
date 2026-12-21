# kwad

`kwad` (from the Thai กวาด, "to sweep") frees up disk space on macOS. It sorts what it finds by
how much it would hurt to lose, says what it checked, and you decide.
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
kwad                    # free space in your home folder and known caches
kwad ~/workspace        # free space in one folder
kwad tidy ~/Downloads   # organise a folder: duplicates, installers, misplaced files
kwad scan [PATH]        # only print the suggestions as text (--tidy for those of kwad tidy)
kwad undo               # put back what the latest batch trashed or moved (asks first)
```

Before 0.2, `kwad <PATH>` organised a folder. That is now `kwad tidy <PATH>`.

`--exclude <PATH>` leaves out a folder or file, and can be repeated.

The screen opens at once and fills up while kwad looks around. It has one list, grouped by risk and
then by project. Details of the current line are at the bottom.

| Key | What it does |
|---|---|
| `↑` `↓` | Move |
| `space` | Select or clear a line, or on a title everything below it |
| `→` `←` | Open or close a group or project |
| `a` | Switch between deleting permanently and the Trash |
| `enter` | Review what you selected, once the scan is done |
| `y` | Confirm (only on the review screen) |
| `?` | Help |
| `esc` / `q` | Back / quit |

`kwad tidy` has groups on the left and files on the right. There, `tab` switches sides, `g` selects a
whole group, and `a` changes the action, destination or new name of a file.

The letter keys also work when your keyboard is set to Thai.

## Freeing space

| Group | What is in it | What happens |
|---|---|---|
| **Free to rebuild** | `node_modules` with a lockfile, cargo build output, `.next`, Python environments with a lockfile | **Deleted permanently** |
| **Costs something** | The same without a lockfile or git, and caches of Spotify, Dia, Playwright, JetBrains and Whisper | Trash |
| **You decide** | Folders named `build`, `dist`, `out` or `target`, unknown caches, and media files, from 100 MB | Trash |

- A folder's name is never enough for "Free to rebuild". Git must confirm that it tracks nothing
  inside, and everything is checked again right before deleting.
- **`kwad undo` cannot bring back what was deleted permanently.** Press `a` to use the Trash instead.
- Changes you made by hand inside `node_modules` and the like go too. kwad does not look for them.
- Folders with files that git tracks, or with a repository of their own, are left out.
- A cache cannot be selected while its app is running.
- Sizes are an upper limit, because macOS lets files share space. The results show what was
  really freed.

## Organising a folder

`kwad tidy <PATH>` never deletes anything permanently. It looks for:

- **Duplicates:** identical files; it suggests trashing the copies. If only the names are alike, it
  suggests a new name. Text and code files in subfolders belong to a set, so it leaves them alone.
- **Installers & zips:** the app is already installed (matched by name), or everything in the zip is
  already extracted.
- **Misplaced files:** top-level files whose type has a folder of its own.
- **Sensitive:** recovery codes, private keys, `prod.env` and so on. It suggests moving them to
  `_Sensitive`, and you cannot trash them through `kwad`. Hidden files (starting with a dot),
  including `.env`, are not checked.
- **Needs a look:** files from the groups above that have no suggested action, such as a secret
  inside a backup folder.

It leaves projects (folders with `.git`, `package.json` and so on) alone.

## Good to know

- "Trash" moves items to the Trash. **You get the space back after you empty it yourself**, and
  `kwad undo` cannot restore files after that.
- The history is in `~/Library/Application Support/kwad/`. It holds file paths, not contents.
- If undo says it has no permission, give your terminal Full Disk Access in
  System Settings > Privacy & Security.

## Develop

```sh
./check.sh    # fmt, clippy and tests
```

To add a detector, write a module in `src/detect/` that implements `Detector` and add one line to
`detect::tidy()` or `detect::space::find`. Detectors only read; all changes to files happen in `exec.rs` and `undo.rs`. User-facing
text is in `src/text.rs`.

### Release

1. Change `version` in `Cargo.toml`, run `./check.sh` (it also updates `Cargo.lock`), and commit.
2. Push a matching tag, such as `v0.1.0`. GitHub Actions tests, builds and publishes it.
3. Copy `kwad.rb` from the new release to `Formula/kwad.rb` in the `homebrew-tap` repository.

`./packaging/package.sh <owner/repo>` does the same build locally, into `target/dist/`. It needs both
targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.
