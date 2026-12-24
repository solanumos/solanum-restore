use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use solanum_common::events::{self, Event, Kind};
use solanum_common::fs as files;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::kernel::{self, Kernels};
use crate::later;
use crate::layout::{FLAG, Layout, NAME};
use crate::menu;
use crate::top;

pub const STAGING: &str = "@-going-back";
const JOURNAL: &str = ".solanum-restore";
const QUIET: [libc::c_int; 8] = [
    libc::SIGINT,
    libc::SIGTERM,
    libc::SIGHUP,
    libc::SIGQUIT,
    libc::SIGPIPE,
    libc::SIGTSTP,
    libc::SIGTTIN,
    libc::SIGTTOU,
];

struct Journal {
    number: u32,
    old: u64,
    kept: String,
}

pub struct Gone {
    pub kept: String,
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovered {
    Nothing,
    Undone,
    Finished(u32),
    Settled(u32),
}

fn say(kind: Kind, text: &str) {
    events::send(&Event::new(kind, text));
}

fn kept_name(name: &str) -> bool {
    let letters = |byte: u8| byte.is_ascii_alphanumeric() || b"-.@".contains(&byte);
    name.starts_with("@-") && name != STAGING && name.len() <= 64 && name.bytes().all(letters)
}

fn read(top: &Path) -> Result<Option<Journal>, String> {
    let text = match fs::read_to_string(top.join(JOURNAL)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(t("Can't read the journal of going back: %s", &[&error])),
    };
    let field = |key: &str| {
        let value = text
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '));
        value.map(str::to_string)
    };
    let journal = (|| {
        Some(Journal {
            number: crate::number(&field("number")?)?,
            old: field("old")?.parse().ok()?,
            kept: field("kept").filter(|name| kept_name(name))?,
        })
    })();
    match journal {
        Some(journal) => Ok(Some(journal)),
        None => Err(t(
            "The journal of going back, .solanum-restore on the disk's top, is damaged, so nothing was changed. Mount the top with subvolid=5, make sure @ is the system you want, then remove the journal.",
            &[],
        )),
    }
}

fn forget(top: &Path) -> Result<(), String> {
    match fs::remove_file(top.join(JOURNAL)) {
        Ok(()) => top::sync(top),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(t("Can't remove the journal of going back: %s", &[&error])),
    }
}

fn pause() {
    if !Path::new("/run/systemd/system").exists() {
        return;
    }
    let args = ["stop", "snapper-timeline.timer", "snapper-boot.timer"];
    let stopped = Limit::secs(60).english().capture("systemctl", &args);
    if !stopped.is_ok_and(|output| output.ok()) {
        say(
            Kind::Warn,
            &t("Can't hold snapper's timers until the restart", &[]),
        );
    }
}

pub fn kernels(layout: &Layout, number: u32) -> Kernels {
    let started = layout.started().is_some();
    match layout.boot_apart {
        true => kernel::check(Path::new("/boot"), &point(number), started),
        false => Kernels::Fine,
    }
}

fn kernel_words(number: u32) -> Option<String> {
    let kernels = kernels(&Layout::read().ok()?, number);
    let Kernels::Other(kernel) = &kernels else {
        return kernels.words(number);
    };
    let why = menu::start(kernel).err()?;
    say(Kind::Warn, &why);
    Kernels::Older(kernel.clone()).words(number)
}

fn waits(top: &Path, running: u64) -> bool {
    !top::id(&top.join(NAME)).is_ok_and(|id| id == running)
}

fn finish(top: &Path, journal: &Journal, running: u64) -> Result<(), String> {
    if top::default_id(top)? == journal.old {
        top::btrfs(&[
            "subvolume",
            "set-default",
            &top.join(NAME).to_string_lossy(),
        ])?;
    }
    let kernel = kernel_words(journal.number);
    if waits(top, running) {
        let mut text = format!("{}\n", journal.number);
        if let Some(words) = kernel {
            text.push_str(&format!("{words}\n"));
        }
        let flag = Path::new(FLAG);
        let written = fs::create_dir_all("/run/solanum")
            .and_then(|()| files::install(flag, text.as_bytes(), 0o644));
        written.map_err(|error| t("Can't write %s: %s", &[&FLAG, &error]))?;
        pause();
    }
    let _ = crate::old::write(top);
    forget(top)
}

pub fn recover(top: &Path, running: u64) -> Result<Recovered, String> {
    let Some(journal) = read(top)? else {
        return Ok(Recovered::Nothing);
    };
    let identity = |name: &str| {
        let path = top.join(name);
        top::subvolume(&path).then(|| top::id(&path).ok()).flatten()
    };
    let number = journal.number;
    if identity(NAME) == Some(journal.old) {
        if top::subvolume(&top.join(STAGING)) {
            top::btrfs(&["subvolume", "delete", &top.join(STAGING).to_string_lossy()])?;
        }
        forget(top)?;
        say(
            Kind::Note,
            &t(
                "Going back to restore point %d stopped before it changed anything, so it was undone",
                &[&number],
            ),
        );
        return Ok(Recovered::Undone);
    }
    if identity(STAGING) == Some(journal.old) {
        top::rename(&top.join(STAGING), &top.join(&journal.kept)).map_err(|error| {
            t(
                "Can't keep the old system as %s: %s",
                &[&journal.kept, &error],
            )
        })?;
        top::sync(top)?;
    } else if identity(&journal.kept) != Some(journal.old) {
        return Err(t(
            "Going back to restore point %d stopped, and the old system isn't where the journal says. Nothing was changed.",
            &[&number],
        ));
    }
    finish(top, &journal, running)?;
    say(
        Kind::Note,
        &t(
            "Going back to restore point %d stopped after the swap, so it was finished",
            &[&number],
        ),
    );
    match waits(top, running) {
        true => Ok(Recovered::Finished(number)),
        false => Ok(Recovered::Settled(number)),
    }
}

pub fn point(number: u32) -> PathBuf {
    Path::new("/.snapshots")
        .join(number.to_string())
        .join("snapshot")
}

fn free(top: &Path, base: &str) -> String {
    let mut name = base.to_string();
    let mut count = 1;
    while fs::symlink_metadata(top.join(&name)).is_ok() {
        count += 1;
        name = format!("{base}-{count}");
    }
    name
}

pub fn go(top: &Path, number: u32, old: u64, running: u64) -> Result<Gone, String> {
    let (root, staging) = (top.join(NAME), top.join(STAGING));
    if fs::symlink_metadata(&staging).is_ok() {
        return Err(t(
            "%s is in the way on the disk's top, so nothing was changed",
            &[&STAGING],
        ));
    }
    let _hold = events::hold();
    for signal in QUIET {
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
    let kept = free(top, &format!("{NAME}-{}", top::stamp()));
    let text = format!("number {number}\nold {old}\nkept {kept}\n");
    files::install(&top.join(JOURNAL), text.as_bytes(), 0o600)
        .map_err(|error| t("Can't write the journal of going back: %s", &[&error]))?;
    let journal = Journal { number, old, kept };
    let (from, to) = (point(number), staging.to_string_lossy().into_owned());
    let mut paused = false;
    let swapped = (|| {
        say(Kind::Busy, &t("Copying restore point %d", &[&number]));
        top::btrfs(&["subvolume", "snapshot", &from.to_string_lossy(), &to])?;
        if let Kernels::Lent(kernel) = kernels(&Layout::read()?, number) {
            kernel::lend(&kernel, &staging)?;
        }
        paused = later::updates(&staging, &root);
        top::sync(top)?;
        say(Kind::Busy, &t("Putting it in place of the system", &[]));
        top::exchange(&staging, &root)
            .map_err(|error| t("Can't swap in restore point %d: %s", &[&number, &error]))?;
        top::sync(top)?;
        say(
            Kind::Busy,
            &t("Keeping the old system as %s", &[&journal.kept]),
        );
        top::rename(&staging, &top.join(&journal.kept)).map_err(|error| {
            t(
                "Can't keep the old system as %s: %s",
                &[&journal.kept, &error],
            )
        })?;
        top::sync(top)?;
        finish(top, &journal, running)
    })();
    let kept = journal.kept;
    let Err(why) = swapped else {
        return Ok(Gone { kept, paused });
    };
    match recover(top, running) {
        Ok(Recovered::Undone) => Err(format!("{why} {}", t("Nothing was changed.", &[]))),
        Ok(_) => {
            say(Kind::Warn, &why);
            Ok(Gone { kept, paused })
        }
        Err(again) if top::id(&root).is_ok_and(|id| id != old) => {
            say(Kind::Warn, &why);
            say(Kind::Warn, &again);
            Ok(Gone { kept, paused })
        }
        Err(_) => Err(why),
    }
}
