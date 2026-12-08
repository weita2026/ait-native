//! Explicit authored cards for lifecycle fixtures using the supported Task route.
use std::{fs, path::Path};

pub fn write(root: &Path, slot: &str, title: &str) -> String {
    let card = format!("docs/sprints/{slot}.md");
    fs::create_dir_all(root.join("docs/sprints")).unwrap();
    fs::write(
        root.join(&card),
        format!("# {title} [plan-ref: {slot}/root]\n\n- [ ] {title} [ref: {slot}/task]\n"),
    )
    .unwrap();
    format!("{card}#{slot}/task")
}
