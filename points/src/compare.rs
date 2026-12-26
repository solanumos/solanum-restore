use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Value, json};
use solanum_common::words::t;

use crate::accounts;
use crate::kernel::Kernels;
use crate::layout::{Layout, NAME};
use crate::list::{ROOT, snapper};
use crate::swap;
use crate::top;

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
            let folders = self.folders.iter();
            let long = folders.map(|(folder, _)| folder.chars().count()).max();
            let long = long.unwrap_or(0);
            for (folder, count) in &self.folders {
                lines.push(format!("  {folder:<long$}  {count:>6}"));
            }
        }
        lines
    }

    fn window(&self) -> Vec<String> {
        let head = self.lines().into_iter().take(2);
        let folders = self.folders.iter();
        head.chain(folders.map(|(folder, count)| format!("{folder}: {count}")))
            .collect()
    }
}

pub struct Comparison {
    pub number: u32,
    pub tally: Result<Tally, String>,
    pub here: Option<String>,
    pub kernel: Option<String>,
    pub note: Option<String>,
    pub accounts: Vec<String>,
    pub nested: Vec<String>,
    pub kept: String,
}

fn nested(layout: &Layout) -> Vec<String> {
    let (args, name): (&[&str], _) = match layout.started() {
        Some(_) => (&["subvolume", "list", "/"], NAME),
        None => (&["subvolume", "list", "-o", "/"], layout.running.as_str()),
    };
    let Ok(text) = top::btrfs(args) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| line.split_once(" path ").map(|(_, path)| path))
        .filter_map(|path| path.strip_prefix(name))
        .filter(|path| path.starts_with('/'))
        .map(str::to_string)
        .collect()
}

pub fn kept(layout: &Layout) -> String {
    let mut words = match layout.home_apart {
        true => t("Restoring it keeps your files in /home as they are.", &[]),
        false => t("Restoring it also takes /home back to that point.", &[]),
    };
    if layout.logs_apart {
        words = format!(
            "{words} {}",
            t("The logs in /var/log stay as they are.", &[])
        );
    }
    words
}

fn here(started: u32, number: u32) -> String {
    match started == number {
        true => t(
            "The computer runs from this restore point now, so what you see is what you get.",
            &[],
        ),
        false => t(
            "The computer runs from restore point %d now, so this one can't be compared with your system.",
            &[&started],
        ),
    }
}

pub fn comparison(number: u32) -> Result<Comparison, String> {
    let tally = match Layout::read()?.started() {
        Some(_) => Ok(Tally::default()),
        None => compare(number),
    };
    with(number, tally)
}

pub fn exists(number: u32) -> Result<(), String> {
    let gone = fs::symlink_metadata(swap::point(number))
        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    match gone && Path::new("/.snapshots").is_dir() {
        true => Err(t("There's no restore point %d", &[&number])),
        false => Ok(()),
    }
}

pub fn with(number: u32, tally: Result<Tally, String>) -> Result<Comparison, String> {
    let layout = Layout::read()?;
    exists(number)?;
    let kernels = match swap::point(number).exists() {
        true => swap::kernels(&layout, number),
        false => Kernels::Fine,
    };
    Ok(Comparison {
        number,
        tally,
        here: layout.started().map(|started| here(started, number)),
        kernel: kernels.words(number),
        note: kernels.note(number),
        accounts: match layout.home_apart && layout.started().is_none() {
            true => accounts::changed(&swap::point(number)),
            false => Vec::new(),
        },
        nested: nested(&layout),
        kept: kept(&layout),
    })
}

impl Comparison {
    pub fn json(&self) -> Value {
        let mut value = json!({"number": self.number, "here": self.here, "kernel": self.kernel,
            "note": self.note, "accounts": self.accounts, "nested": self.nested, "kept": self.kept});
        match &self.tally {
            Ok(tally) => {
                let folders: Vec<Value> = tally
                    .folders
                    .iter()
                    .map(|(folder, count)| json!({"folder": folder, "count": count}))
                    .collect();
                value["added"] = json!(tally.added);
                value["removed"] = json!(tally.removed);
                value["changed"] = json!(tally.changed);
                value["folders"] = json!(folders);
            }
            Err(why) => value["error"] = json!(why),
        }
        value
    }

    pub fn parse(value: &Value) -> Option<Comparison> {
        let text = |key: &str| value.get(key)?.as_str().map(str::to_string);
        let count = |key: &str| value.get(key)?.as_u64();
        let folder = |item: &Value| {
            Some((
                item.get("folder")?.as_str()?.to_string(),
                item.get("count")?.as_u64()?,
            ))
        };
        let tally = match text("error") {
            Some(why) => Err(why),
            None => Ok(Tally {
                added: count("added")?,
                removed: count("removed")?,
                changed: count("changed")?,
                folders: value
                    .get("folders")?
                    .as_array()?
                    .iter()
                    .filter_map(folder)
                    .collect(),
            }),
        };
        let names = |key: &str| {
            let names = value.get(key).and_then(Value::as_array);
            let names = names.into_iter().flatten().filter_map(Value::as_str);
            names.map(str::to_string).collect()
        };
        Some(Comparison {
            number: count("number")?.try_into().ok()?,
            tally,
            here: text("here"),
            kernel: text("kernel"),
            note: text("note"),
            accounts: names("accounts"),
            nested: names("nested"),
            kept: text("kept")?,
        })
    }

    pub fn lines(&self) -> Vec<String> {
        self.told(Tally::lines)
    }

    pub fn window(&self) -> Vec<String> {
        self.told(Tally::window)
    }

    fn told(&self, counted: fn(&Tally) -> Vec<String>) -> Vec<String> {
        let mut lines = match (&self.here, &self.tally) {
            (Some(here), _) => vec![here.clone()],
            (None, Ok(tally)) => counted(tally),
            (None, Err(why)) => vec![why.clone()],
        };
        lines.extend(self.kernel.clone().or_else(|| self.note.clone()));
        lines.extend(self.accounts.iter().cloned());
        if !self.nested.is_empty() {
            lines.push(t(
                "These folders are subvolumes, so they stay with the old system and are empty in the restored one: %s",
                &[&self.nested.join(", ")],
            ));
        }
        lines.push(self.kept.clone());
        lines
    }
}
