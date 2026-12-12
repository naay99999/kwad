//! Plain-text output for `kwad scan`.

use std::fmt::Write;
use std::path::Path;

use crate::model::Proposal;
use crate::scan::Scan;
use crate::text;

/// `titles` maps detector ids to headings, in display order.
pub fn render(
    scan: &Scan,
    home: &Path,
    proposals: &[Proposal],
    titles: &[(&'static str, &'static str)],
) -> String {
    let mut out = String::new();
    for (id, title) in titles {
        let mut rows = proposals.iter().filter(|p| p.detector == *id).peekable();
        if rows.peek().is_none() {
            continue;
        }
        let _ = writeln!(out, "{title}");
        for p in rows {
            let action = text::action_label(p.suggested.as_ref(), &scan.root, home);
            let path = text::short_path(&p.path, &scan.root, home);
            let size = text::human_size(p.size);
            let _ = writeln!(out, "  {path}  ({size})\n      {action}");
            for reason in &p.reasons {
                let _ = writeln!(out, "      {}", text::safe(reason));
            }
            for warning in &p.warnings {
                let _ = writeln!(out, "      {}", text::warning(warning));
            }
        }
        out.push('\n');
    }
    if proposals.is_empty() {
        let _ = writeln!(out, "{}", text::NOTHING_TO_CLEAR);
    } else {
        let _ = writeln!(out, "{}", text::SCAN_HINT);
    }
    if scan.unreadable > 0 {
        let _ = writeln!(out, "{}", text::unreadable(scan.unreadable));
    }
    out
}
