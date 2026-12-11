use std::collections::HashMap;

use solanum_common::words::t;

use crate::list::{ROOT, snapper};

const FOLDERS: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    pub folders: Vec<(String, u64)>,
}

fn folder(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let keep = if parts.len() > 2 { 2 } else { 1 };
    let name: String = parts[..keep.min(parts.len())]
        .join("/")
        .chars()
        .filter(|letter| !letter.is_control())
        .collect();
    format!("/{name}")
}

pub fn tally(text: &str) -> Tally {
    let mut tally = Tally::default();
    let mut folders: HashMap<String, u64> = HashMap::new();
    for line in text.lines() {
        let Some((flags, path)) = line.split_once(' ') else {
            continue;
        };
        if flags.len() < 2 || !path.starts_with('/') {
            continue;
        }
        match flags.as_bytes()[0] {
            b'+' => tally.added += 1,
            b'-' => tally.removed += 1,
            _ => tally.changed += 1,
        }
        *folders.entry(folder(path)).or_default() += 1;
    }
    let mut folders: Vec<(String, u64)> = folders.into_iter().collect();
    folders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    folders.truncate(FOLDERS);
    tally.folders = folders;
    tally
}

pub fn compare(number: u32) -> Result<Tally, String> {
    let range = format!("{number}..0");
    Ok(tally(&snapper(ROOT, &["status", &range])?))
}

impl Tally {
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![t(
            "Since then: %d added, %d removed, %d changed",
            &[&self.added, &self.removed, &self.changed],
        )];
        if !self.folders.is_empty() {
            lines.push(t("Most of it is in:", &[]));
            for (folder, count) in &self.folders {
                lines.push(format!("  {folder}  {count}"));
            }
        }
        lines
    }
}
