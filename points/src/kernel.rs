use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use solanum_common::words::t;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kernels {
    Fine,
    Older(String),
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

pub fn check(boot: &Path, point: &Path) -> Kernels {
    let mut kernels: Vec<String> = names(boot)
        .iter()
        .filter_map(|name| name.strip_prefix("vmlinuz-"))
        .filter(|kernel| boot.join(format!("initrd.img-{kernel}")).exists())
        .map(str::to_string)
        .collect();
    kernels.sort_by(|a, b| version(a, b));
    let mut modules = names(&point.join("usr/lib/modules"));
    if !point.join("lib").is_symlink() {
        modules.extend(names(&point.join("lib/modules")));
    }
    let has = |kernel: &String| modules.contains(kernel);
    match kernels.last() {
        Some(newest) if has(newest) => Kernels::Fine,
        _ => match kernels.iter().rev().find(|kernel| has(kernel)) {
            Some(kernel) => Kernels::Older(kernel.clone()),
            None => Kernels::Missing,
        },
    }
}

impl Kernels {
    pub fn words(&self, number: u32) -> Option<String> {
        match self {
            Kernels::Fine => None,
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
}
