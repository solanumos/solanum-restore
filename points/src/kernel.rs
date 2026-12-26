use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::menu::Menu;

const RUNNING: &str = "/proc/sys/kernel/osrelease";
const TODAY: &str = "/usr/lib/modules";
const COPYING: u64 = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kernels {
    Fine,
    Other(String),
    Older(String),
    Lent(String),
    Missing,
}

fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

fn chunks(text: &str) -> Vec<(bool, &str)> {
    let mut chunks = Vec::new();
    let mut start = 0;
    for (at, letter) in text.char_indices().skip(1) {
        let before = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_digit());
        if before != letter.is_ascii_digit() {
            chunks.push((before, &text[start..at]));
            start = at;
        }
    }
    if !text.is_empty() {
        let digits = text[start..].starts_with(|c: char| c.is_ascii_digit());
        chunks.push((digits, &text[start..]));
    }
    chunks
}

pub fn version(a: &str, b: &str) -> Ordering {
    for (left, right) in chunks(a).into_iter().zip(chunks(b)) {
        let order = match (left, right) {
            ((true, x), (true, y)) => {
                let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                x.len().cmp(&y.len()).then_with(|| x.cmp(y))
            }
            ((_, x), (_, y)) => x.cmp(y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    chunks(a).len().cmp(&chunks(b).len())
}

fn running() -> Option<String> {
    let text = fs::read_to_string(RUNNING).ok()?;
    Some(text.trim().to_string())
}

fn module(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join("modules.dep")).ok()?;
    let mut names = text.lines().filter_map(|line| line.split(':').next());
    names
        .find(|name| name.starts_with("kernel/"))
        .map(str::to_string)
}

fn another(point: &Path, kernel: &str) -> bool {
    let (theirs, ours) = (
        point.join("usr/lib/modules").join(kernel),
        Path::new(TODAY).join(kernel),
    );
    let Some(name) = module(&theirs).filter(|_| ours.exists()) else {
        return false;
    };
    let read = |folder: &Path| fs::read(folder.join(&name)).ok();
    read(&theirs) != read(&ours)
}

pub fn check(boot: &Path, point: &Path, started: bool) -> Kernels {
    let mut kernels: Vec<String> = names(boot)
        .iter()
        .filter_map(|name| name.strip_prefix("vmlinuz-"))
        .filter(|kernel| boot.join(format!("initrd.img-{kernel}")).exists())
        .map(str::to_string)
        .collect();
    kernels.sort_by(|a, b| version(b, a));
    let mut modules = names(&point.join("usr/lib/modules"));
    if !point.join("lib").is_symlink() {
        modules.extend(names(&point.join("lib/modules")));
    }
    let newest = kernels.first().cloned();
    let menu = Menu::read().ok();
    let starts = menu.as_ref().and_then(Menu::kernel).map(str::to_string);
    let starts = starts.or(newest);
    let lent = starts
        .clone()
        .filter(|kernel| kernels.contains(kernel) && !modules.contains(kernel))
        .filter(|kernel| Path::new(TODAY).join(kernel).join("modules.dep").exists());
    kernels.retain(|kernel| modules.contains(kernel) && !another(point, kernel));
    let Some(first) = kernels.first() else {
        return lent.map_or(Kernels::Missing, Kernels::Lent);
    };
    let starts = starts.filter(|kernel| kernels.contains(kernel));
    let now = running().filter(|kernel| started && kernels.contains(kernel));
    let wanted = now.or(starts.clone()).unwrap_or_else(|| first.clone());
    match menu.and_then(|menu| menu.starting(&wanted)) {
        _ if starts.as_ref() == Some(&wanted) => Kernels::Fine,
        Some(_) => Kernels::Other(wanted),
        None if starts.is_some() => Kernels::Fine,
        None => Kernels::Older(wanted),
    }
}

pub fn lend(kernel: &str, point: &Path) -> Result<(), String> {
    let (from, to) = (
        Path::new(TODAY).join(kernel),
        point.join("usr/lib/modules").join(kernel),
    );
    if let Some(folder) = to.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let args = [
        OsStr::new("-aT"),
        OsStr::new("--reflink=auto"),
        from.as_os_str(),
        to.as_os_str(),
    ];
    let copied = Limit::secs(COPYING).english().capture("cp", &args);
    let why = match copied {
        Ok(output) if output.ok() => return Ok(()),
        Ok(output) => output.errors().trim().to_string(),
        Err(error) => error.to_string(),
    };
    Err(t(
        "Can't put Linux %s into the restore point: %s",
        &[&kernel, &why],
    ))
}

impl Kernels {
    pub fn words(&self, number: u32) -> Option<String> {
        match self {
            Kernels::Fine | Kernels::Other(_) | Kernels::Lent(_) => None,
            Kernels::Older(kernel) => Some(t(
                "Restore point %d lacks the newest kernel's modules. At every start until the next update, choose Linux %s in the boot menu's advanced options.",
                &[&number, kernel],
            )),
            Kernels::Missing => Some(t(
                "No kernel in /boot has its modules in restore point %d, so it may not start.",
                &[&number],
            )),
        }
    }

    pub fn note(&self, number: u32) -> Option<String> {
        match self {
            Kernels::Other(kernel) => Some(t(
                "Restore point %d runs with Linux %s, so the computer starts with that one until the next update.",
                &[&number, kernel],
            )),
            Kernels::Lent(kernel) => Some(t(
                "None of the kernels in restore point %d are in /boot any more, so it runs with Linux %s until the next update.",
                &[&number, kernel],
            )),
            _ => None,
        }
    }
}
