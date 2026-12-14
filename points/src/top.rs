use std::ffi::CString;
use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::ptr;
use std::thread;

use solanum_common::run::Limit;
use solanum_common::words::t;

const MOUNTED: &str = "/run/solanum/restore-top";
const LOOKUP: libc::c_ulong = 0xd000_9412;
const FIRST: u64 = 256;

#[repr(C)]
struct Lookup {
    tree: u64,
    object: u64,
    name: [u8; 4080],
}

fn c(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn checked(code: libc::c_int) -> io::Result<()> {
    match code {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

pub fn mount(source: &str, target: &Path, options: &str) -> io::Result<()> {
    let (source, target, options) = (CString::new(source)?, c(target)?, CString::new(options)?);
    let kind = c"btrfs";
    checked(unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            kind.as_ptr(),
            0,
            options.as_ptr().cast(),
        )
    })
}

fn private() -> io::Result<()> {
    checked(unsafe { libc::unshare(libc::CLONE_NEWNS) })?;
    let root = c"/";
    let flags = libc::MS_REC | libc::MS_PRIVATE;
    checked(unsafe { libc::mount(ptr::null(), root.as_ptr(), ptr::null(), flags, ptr::null()) })
}

pub fn within<T: Send>(
    source: &str,
    work: impl FnOnce(&Path) -> Result<T, String> + Send,
) -> Result<T, String> {
    let top = Path::new(MOUNTED);
    thread::scope(|scope| {
        let worker = scope.spawn(move || {
            private().map_err(|error| t("Can't keep the disk's top private: %s", &[&error]))?;
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(top)
                .map_err(|error| t("Can't make %s: %s", &[&top.display(), &error]))?;
            mount(source, top, "subvolid=5")
                .map_err(|error| t("Can't mount the top of %s: %s", &[&source, &error]))?;
            work(top)
        });
        worker
            .join()
            .unwrap_or_else(|_| Err(t("The work on the disk's top stopped", &[])))
    })
}

pub fn subvolume(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_dir() && info.ino() == FIRST)
}

pub fn id(path: &Path) -> io::Result<u64> {
    let folder = File::open(path)?;
    let mut lookup = Lookup {
        tree: 0,
        object: FIRST,
        name: [0; 4080],
    };
    if unsafe { libc::ioctl(folder.as_raw_fd(), LOOKUP, &mut lookup) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(lookup.tree)
}

fn renamed(from: &Path, to: &Path, flags: libc::c_uint) -> io::Result<()> {
    let (from, to) = (c(from)?, c(to)?);
    let (here, there) = (from.as_ptr(), to.as_ptr());
    checked(unsafe { libc::renameat2(libc::AT_FDCWD, here, libc::AT_FDCWD, there, flags) })
}

pub fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    renamed(one, other, libc::RENAME_EXCHANGE)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    renamed(from, to, libc::RENAME_NOREPLACE)
}

pub fn btrfs(args: &[&str]) -> Result<String, String> {
    let output = Limit::secs(1800)
        .english()
        .capture("btrfs", args)
        .map_err(|error| t("Can't run btrfs: %s", &[&error]))?;
    match output.ok() {
        true => Ok(output.text()),
        false => Err(t(
            "btrfs %s didn't work: %s",
            &[&args.join(" "), &output.errors().trim()],
        )),
    }
}

pub fn sync(top: &Path) -> Result<(), String> {
    btrfs(&["filesystem", "sync", &top.to_string_lossy()]).map(drop)
}

pub fn default_id(top: &Path) -> Result<u64, String> {
    let text = btrfs(&["subvolume", "get-default", &top.to_string_lossy()])?;
    let id = text
        .split_whitespace()
        .nth(1)
        .and_then(|id| id.parse().ok());
    id.ok_or_else(|| t("btrfs didn't say which subvolume starts by default", &[]))
}

pub fn nested(top: &Path, name: &str) -> Vec<String> {
    let below = top.join(name);
    let Ok(text) = btrfs(&["subvolume", "list", "-o", &below.to_string_lossy()]) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| line.split_once(" path ").map(|(_, path)| path))
        .filter_map(|path| path.strip_prefix(name))
        .map(str::to_string)
        .collect()
}

pub fn stamp() -> String {
    let now = unsafe { libc::time(ptr::null_mut()) };
    let mut at: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut at) }.is_null() {
        return String::from("1970-01-01T00.00");
    }
    let (year, month, day) = (at.tm_year + 1900, at.tm_mon + 1, at.tm_mday);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}.{:02}",
        at.tm_hour, at.tm_min
    )
}
