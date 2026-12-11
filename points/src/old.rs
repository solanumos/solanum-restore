use std::fs;
use std::path::Path;

use solanum_common::fs as files;
use solanum_common::words::t;

use crate::top;

pub const INDEX: &str = "/.snapshots/old-systems";

#[derive(Clone, Debug)]
pub struct Old {
    pub name: String,
    pub date: String,
}

fn digits(text: &str, count: usize) -> bool {
    text.len() == count && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn date(name: &str) -> Option<String> {
    let (day, rest) = name.strip_prefix("@-")?.split_once('T')?;
    let (time, count) = match rest.split_once('-') {
        Some((time, count)) => (time, Some(count)),
        None => (rest, None),
    };
    let (hour, minute) = time.split_once('.')?;
    let parts: Vec<&str> = day.split('-').collect();
    let fine = matches!(parts.as_slice(), [year, month, of] if digits(year, 4) && digits(month, 2) && digits(of, 2))
        && digits(hour, 2)
        && digits(minute, 2)
        && count.is_none_or(|count| (1..=3).any(|width| digits(count, width)));
    fine.then(|| format!("{day} {hour}:{minute}"))
}

pub fn read() -> Vec<Old> {
    let text = fs::read_to_string(INDEX).unwrap_or_default();
    text.lines()
        .filter_map(|name| {
            Some(Old {
                name: name.to_string(),
                date: date(name)?,
            })
        })
        .collect()
}

pub fn write(top: &Path) -> Result<(), String> {
    let entries =
        fs::read_dir(top).map_err(|error| t("Can't read the disk's top: %s", &[&error]))?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| date(name).is_some() && top::subvolume(&top.join(name)))
        .collect();
    names.sort();
    let mut text = names.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    files::install(Path::new(INDEX), text.as_bytes(), 0o640)
        .map_err(|error| t("Can't write %s: %s", &[&INDEX, &error]))
}
