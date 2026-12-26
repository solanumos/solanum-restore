use std::fs;
use std::io;

use solanum_common::words::t;

use crate::menu::Menu;

pub const NAME: &str = "@";
pub const FLAG: &str = "/run/solanum/restore-point";
const POINTS: &str = "@snapshots/";

#[derive(Clone, Debug)]
pub struct Mount {
    pub root: String,
    pub target: String,
    pub kind: String,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub source: String,
    pub running: String,
    pub boot_apart: bool,
    pub logs_apart: bool,
    pub home_apart: bool,
    pub snapshots_apart: bool,
    pub fixed: bool,
}

fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let octal = (bytes[at] == b'\\' && at + 3 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[at + 1..at + 4]).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                at += 4;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse(line: &str) -> Option<Mount> {
    let (left, right) = line.split_once(" - ")?;
    let fields: Vec<&str> = left.split(' ').collect();
    let mut rest = right.split(' ');
    Some(Mount {
        root: unescape(fields.get(3)?),
        target: unescape(fields.get(4)?),
        kind: rest.next()?.to_string(),
        source: unescape(rest.next()?),
    })
}

pub fn mounts() -> io::Result<Vec<Mount>> {
    let text = fs::read_to_string("/proc/self/mountinfo")?;
    Ok(text.lines().filter_map(parse).collect())
}

pub fn at<'a>(mounts: &'a [Mount], target: &str) -> Option<&'a Mount> {
    mounts.iter().rev().find(|mount| mount.target == target)
}

fn fixed() -> bool {
    let root = c"/";
    let written = unsafe { libc::access(root.as_ptr(), libc::W_OK) } == 0;
    !written && io::Error::last_os_error().raw_os_error() == Some(libc::EROFS)
}

impl Layout {
    pub fn read() -> Result<Layout, String> {
        let mounts = mounts().map_err(|error| t("Can't read the mounts: %s", &[&error]))?;
        let Some(root) = at(&mounts, "/") else {
            return Err(t("/ isn't mounted", &[]));
        };
        if root.kind != "btrfs" {
            return Err(t("Restore points need btrfs, and / is %s", &[&root.kind]));
        }
        let btrfs = |target: &str| at(&mounts, target).is_some_and(|mount| mount.kind == "btrfs");
        Ok(Layout {
            source: root.source.clone(),
            running: root.root.trim_start_matches('/').to_string(),
            boot_apart: at(&mounts, "/boot").is_some(),
            logs_apart: at(&mounts, "/var/log").is_some(),
            home_apart: btrfs("/home"),
            snapshots_apart: btrfs("/.snapshots"),
            fixed: fixed(),
        })
    }

    pub fn pending(&self) -> bool {
        self.running.starts_with("@-")
    }

    pub fn started(&self) -> Option<u32> {
        let number = self.running.strip_prefix(POINTS)?.strip_suffix("/snapshot");
        crate::number(number?).filter(|_| self.fixed)
    }
}

fn fstab_roots() -> Vec<(String, String)> {
    let text = fs::read_to_string("/etc/fstab").unwrap_or_default();
    text.lines()
        .map(str::split_whitespace)
        .filter_map(|mut fields| Some((fields.next()?, fields.next()?, fields.nth(1)?)))
        .filter(|(spec, file, _)| !spec.starts_with('#') && *file == "/")
        .map(|(spec, _, options)| (spec.to_string(), options.to_string()))
        .collect()
}

pub fn fstab_root() -> Option<(String, String)> {
    fstab_roots().into_iter().next()
}

pub fn ours(option: &str) -> bool {
    option == "subvol=@" || option == "subvol=/@"
}

fn root_flags(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace()
        .filter_map(|word| word.trim_matches('"').strip_prefix("rootflags="))
        .flat_map(|flags| flags.trim_matches('"').split(','))
}

pub fn subvolume(line: &str) -> Option<String> {
    let flags = root_flags(line).map(|flag| flag.trim_matches('"'));
    flags
        .filter(|flag| flag.starts_with("subvol="))
        .last()
        .map(str::to_string)
}

pub fn starts(layout: &Layout) -> Result<(), String> {
    let roots = fstab_roots();
    if roots.is_empty() {
        return Err(t("/etc/fstab has no line for /", &[]));
    }
    for (_, options) in &roots {
        if options
            .split(',')
            .any(|option| option.starts_with("subvolid="))
        {
            return Err(t(
                "/etc/fstab starts / by subvolid=, so restoring a point wouldn't change what starts. It needs subvol=@ instead.",
                &[],
            ));
        }
        if !options.split(',').any(ours) {
            return Err(t("/etc/fstab doesn't start / from subvol=@", &[]));
        }
    }
    if layout.started().is_some() {
        return match Menu::read()?.starts_ours() {
            true => Ok(()),
            false => Err(t(
                "GRUB's menu doesn't start / from subvol=@, so restoring a point wouldn't change what starts",
                &[],
            )),
        };
    }
    let line = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    for flag in root_flags(&line) {
        if flag.starts_with("subvolid=") {
            return Err(t(
                "The kernel's command line starts / by subvolid=, so restoring a point wouldn't change what starts",
                &[],
            ));
        }
        if flag.starts_with("subvol=") && !ours(flag) {
            return Err(t(
                "The kernel's command line doesn't start / from subvol=@",
                &[],
            ));
        }
    }
    Ok(())
}

pub fn went_back() -> Option<u32> {
    crate::number(fs::read_to_string(FLAG).ok()?.lines().next()?.trim())
}

pub fn kernel_note() -> Option<String> {
    let text = fs::read_to_string(FLAG).ok()?;
    let note = text.lines().nth(1)?.trim();
    (!note.is_empty()).then(|| note.to_string())
}

pub fn restart_first() -> Option<Option<u32>> {
    match went_back() {
        Some(number) => Some(Some(number)),
        None if Layout::read().is_ok_and(|layout| layout.pending()) => Some(None),
        None => None,
    }
}
