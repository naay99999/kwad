mod common;

use common::Fixture;
use kwad::detect::duplicates::Duplicates;
use kwad::detect::sensitive::Sensitive;
use kwad::detect::{self, Ctx, Detector};
use kwad::report::render;
use kwad::text::{human_size, safe};

fn report(f: &Fixture) -> String {
    let detectors: Vec<Box<dyn Detector>> = vec![Box::new(Sensitive), Box::new(Duplicates)];
    let (scan, env) = (f.scan(), f.env());
    let ctx = Ctx {
        scan: &scan,
        env: &env,
    };
    let titles: Vec<_> = detectors.iter().map(|d| (d.id(), d.title())).collect();
    render(&scan, f.home(), &detect::run(&detectors, &ctx), &titles)
}

#[test]
fn escapes_control_characters() {
    let f = Fixture::new();
    f.file("Downloads/a\x1b[2Jb\nc.txt", "same");
    f.file("Downloads/z.txt", "same");
    let out = report(&f);
    assert!(!out.contains('\x1b'), "{out:?}");
    let line = out.lines().find(|l| l.contains("[2Jb")).unwrap();
    assert!(line.contains("c.txt"), "{line:?}");
    assert!(!safe("gpj\u{202e}.exe").contains('\u{202e}'));
    assert_eq!(safe("รูปป้าดุง ที่.png"), "รูปป้าดุง ที่.png");
}

#[test]
fn groups_by_detector_with_reasons() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    f.file("Downloads/recovery-codes.txt", "1234");
    let out = report(&f);
    let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("{s} not in {out}"));
    assert!(at("Sensitive") < at("recovery-codes.txt"));
    assert!(at("recovery-codes.txt") < at("Duplicates"));
    assert!(at("Duplicates") < at("a (1).txt"));
    assert!(out.contains("Identical to a.txt"));
    assert!(out.contains("Move → _Sensitive/"));
    assert!(!out.contains("1234"));
    assert!(
        out.contains("run kwad without \"scan\""),
        "says what to do next"
    );
}

#[test]
fn empty_says_nothing_to_clear() {
    assert!(report(&Fixture::new()).contains("Nothing to clean up"));
}

#[test]
fn reports_unreadable_count() {
    let f = Fixture::new();
    let mut scan = f.scan();
    scan.unreadable = 2;
    assert!(render(&scan, f.home(), &[], &[]).contains("2 items could not be read"));
}

#[test]
fn sizes_are_decimal_like_finder() {
    assert_eq!(human_size(999), "999 B");
    assert_eq!(human_size(59_890), "60 KB");
    assert_eq!(human_size(266_272_273), "266 MB");
    assert_eq!(human_size(999_999), "1 MB");
    assert_eq!(human_size(1_500_000_000), "1.5 GB");
}
