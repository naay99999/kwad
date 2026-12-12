//! Manual check: trash this example's own test items, then restore them from a
//! second process, the way `kwad undo` does.
//! Run with `cargo run --example trash_spike`.

use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::{env, fs};

use kwad::fsops::{MacTrash, Trash, rename_excl};

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let [from, to] = args.as_slice() {
        println!(
            "child stat: {:?}",
            fs::symlink_metadata(from).map(|m| m.len())
        );
        rename_excl(Path::new(from), Path::new(to)).expect("restore from a second process");
        return;
    }

    let home = PathBuf::from(env::var_os("HOME").expect("HOME"));
    let trash = home.join(".Trash");
    println!("list trash: {:?}", fs::read_dir(&trash).map(|_| ()));

    let name = format!("kwad-spike-{}", process::id());
    let file = home.join(format!("{name}.txt"));
    let dir = home.join(&name);
    fs::write(&file, "spike file").unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("inner.txt"), "spike inner").unwrap();

    for item in [&file, &dir] {
        let trashed = MacTrash.trash(item).expect("trash");
        println!("{} -> {}", item.display(), trashed.display());
        assert!(!item.exists());
        let status = Command::new(env::current_exe().unwrap())
            .args([&trashed, item])
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert_eq!(fs::read(&file).unwrap(), b"spike file");
    assert_eq!(fs::read(dir.join("inner.txt")).unwrap(), b"spike inner");

    fs::remove_file(&file).unwrap();
    fs::remove_file(dir.join("inner.txt")).unwrap();
    fs::remove_dir(&dir).unwrap();
    println!("restore ok");
}
