use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use solanum_common::fs as files;

const STATUS: &str = "var/lib/dpkg/status";
const PAUSE: &str = "etc/solanum/updates-paused";
const UPDATES: &str = "solanum-updates ";
const WEEK: i64 = 7 * 24 * 60 * 60;
const LONGEST: i64 = 5 * WEEK;

fn versions(root: &Path) -> HashMap<String, String> {
    let text = fs::read(root.join(STATUS)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let version = |entry: &str| {
        let field = |name: &str| entry.lines().find_map(|line| line.strip_prefix(name));
        let name = format!("{} {}", field("Package: ")?, field("Architecture: ")?);
        Some((name, field("Version: ")?.to_string()))
    };
    text.split("\n\n").filter_map(version).collect()
}

fn updated(point: &Path, today: &Path) -> bool {
    let now = versions(today);
    let then = versions(point);
    then.keys().any(|name| name.starts_with(UPDATES))
        && then
            .iter()
            .any(|(name, version)| now.get(name).is_some_and(|now| now != version))
}

fn until(root: &Path) -> Option<(i64, String)> {
    let text = fs::read_to_string(root.join(PAUSE)).ok()?;
    let until = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((until, text))
}

pub fn updates(point: &Path, today: &Path) -> bool {
    if !updated(point, today) {
        return false;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs() as i64);
    let week = (now + WEEK, format!("1 {}\n", now + WEEK));
    let longer = [until(point), until(today)].into_iter().flatten();
    let (_, text) = longer
        .filter(|(until, _)| (now + WEEK..=now + LONGEST).contains(until))
        .fold(week, |one, other| if other.0 > one.0 { other } else { one });
    let path = point.join(PAUSE);
    let folder = path.parent().map_or(Ok(()), fs::create_dir_all);
    folder
        .and_then(|()| files::install(&path, text.as_bytes(), 0o644))
        .is_ok()
}
