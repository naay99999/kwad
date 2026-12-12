mod common;

use common::{Fixture, file_names};
use kwad::detect::misplaced::Misplaced;
use kwad::model::Action;

fn to(dir: std::path::PathBuf) -> Option<Action> {
    Some(Action::Move { to_dir: dir })
}

#[test]
fn downloads_images_go_to_pictures() {
    let f = Fixture::new();
    f.dir("Pictures");
    f.dir("Downloads/Images");
    f.file("Downloads/a.PNG", "1");
    let p = f.detect(Misplaced);
    assert_eq!(p[0].suggested, to(f.home().join("Pictures")));
    assert_eq!(p[0].reasons, ["An image outside its usual folder"]);
}

#[test]
fn other_root_uses_its_own_folder() {
    let f = Fixture::new();
    f.dir("Pictures");
    let images = f.dir("stuff/images");
    f.file("stuff/a.png", "1");
    let p = f.detect_at(&f.home().join("stuff"), vec![Box::new(Misplaced)]);
    assert_eq!(p[0].suggested, to(images));
}

#[test]
fn uses_existing_folder_only() {
    let f = Fixture::new();
    let documents = f.dir("Downloads/Documents");
    f.file("Downloads/a.pdf", "1");
    f.file("Downloads/b.ttf", "1");
    f.file("Downloads/Fonts", "a file, not a folder");
    let p = f.detect(Misplaced);
    assert_eq!(file_names(&p), ["a.pdf"]);
    assert_eq!(p[0].suggested, to(documents));
}

#[test]
fn only_first_level() {
    let f = Fixture::new();
    f.dir("Downloads/Documents");
    f.file("Downloads/x/a.pdf", "1");
    assert!(f.detect(Misplaced).is_empty());
}

#[test]
fn not_inside_projects() {
    let f = Fixture::new();
    f.dir("p/.git");
    f.dir("p/Documents");
    f.file("p/a.pdf", "1");
    let p = f.detect_at(&f.home().join("p"), vec![Box::new(Misplaced)]);
    assert!(p.is_empty());
}

#[test]
fn unknown_type() {
    let f = Fixture::new();
    f.dir("Downloads/Documents");
    f.file("Downloads/a.torrent", "1");
    f.file("Downloads/README.md", "1");
    assert!(f.detect(Misplaced).is_empty());
}
