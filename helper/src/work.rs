use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use restore_points::around;
use restore_points::compare;
use restore_points::label;
use restore_points::layout::{self, Layout};
use restore_points::list::{self, HOME, Point, ROOT, Row};
use restore_points::old;
use restore_points::swap;
use restore_points::top;
use solanum_common::events::{self, Event, Kind};
use solanum_common::lock::{self, Busy, Held};
use solanum_common::privilege::Call;
use solanum_common::words::t;

const PACKAGES: &str = "/var/lib/dpkg/lock-frontend";

pub type Done = Result<(), Box<dyn Error>>;

pub fn changing() -> Result<Held, String> {
    lock::changing("solanum-restore").map_err(busy)
}

fn waits() -> String {
    t(
        "An update or another change is running. Try again once it has finished",
        &[],
    )
}

pub fn busy(busy: Busy) -> String {
    match busy {
        Busy::Held(_) => waits(),
        other => other.to_string(),
    }
}

pub fn packages() -> Result<Option<File>, String> {
    let opened = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(PACKAGES);
    let Ok(file) = opened else {
        return Ok(None);
    };
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as libc::c_short;
    lock.l_whence = libc::SEEK_SET as libc::c_short;
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &mut lock) } == 0 {
        return Ok(Some(file));
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EAGAIN | libc::EACCES) => Err(waits()),
        _ => Ok(None),
    }
}

pub fn say(kind: Kind, text: &str) {
    events::send(&Event::new(kind, text));
}

pub fn configured() -> Result<(), String> {
    match list::configured(ROOT) {
        true => Ok(()),
        false => Err(t(
            "Restore points aren't set up. solanum-restore setup sets them up, or says why it can't.",
            &[],
        )),
    }
}

pub fn running() -> Result<u64, String> {
    top::id(Path::new("/")).map_err(|error| t("Can't tell which subvolume / is: %s", &[&error]))
}

pub fn recover() -> Result<(), String> {
    let layout = Layout::read()?;
    let running = running()?;
    top::within(&layout.source, |top| swap::recover(top, running).map(drop))
}

pub fn restart_first(number: Option<u32>) -> String {
    match number {
        Some(number) => t(
            "You restored point %d. Restart first to finish it.",
            &[&number],
        ),
        None => t(
            "You restored an earlier point. Restart first to finish it.",
            &[],
        ),
    }
}

pub fn ready() -> Result<(), String> {
    configured()?;
    match layout::restart_first() {
        Some(number) => Err(restart_first(number)),
        None => Ok(()),
    }
}

pub fn own(layout: &Layout) -> Result<(), String> {
    match layout.started() {
        None => Ok(()),
        Some(number) => Err(t(
            "You started from restore point %d, and it can't be changed. solanum-restore back makes it your system first.",
            &[&number],
        )),
    }
}

fn room() -> Result<Held, String> {
    let held = changing()?;
    recover()?;
    ready()?;
    own(&Layout::read()?)?;
    trim();
    Ok(held)
}

pub fn before(call: &Call) -> Done {
    let _held = room()?;
    let number = around::update(&call.args[0])?;
    say(Kind::Ok, &t("Took restore point %s", &[&number]));
    Ok(())
}

pub fn take(call: &Call) -> Done {
    let _held = room()?;
    let words = match call.args.first() {
        Some(words) => words.clone(),
        None => t("Taken by hand", &[]),
    };
    let number = list::snapper(ROOT, &["create", "--description", &words, "--print-number"])?;
    say(Kind::Ok, &t("Took restore point %s", &[&number.trim()]));
    Ok(())
}

pub fn compare(call: &Call) -> Done {
    let number = restore_points::number(&call.args[0])
        .ok_or_else(|| t("That isn't a restore point's number", &[]))?;
    let seen = compare::comparison(number)?;
    say(Kind::Text, &seen.json().to_string());
    Ok(())
}

fn erase(config: &str, numbers: &[u32]) -> Result<(), String> {
    let deleting = t("Deleting. A big one can take a few minutes", &[]);
    say(Kind::Busy, &deleting);
    let numbers: Vec<String> = numbers.iter().map(u32::to_string).collect();
    let mut args = vec!["delete", "--sync"];
    args.extend(numbers.iter().map(String::as_str));
    list::snapper(config, &args).map(drop)
}

pub fn delete(call: &Call) -> Done {
    let _held = changing()?;
    recover()?;
    configured()?;
    let asked: Vec<u32> = call
        .args
        .iter()
        .filter_map(|arg| restore_points::number(arg))
        .collect();
    let points = list::points(ROOT)?;
    let numbers = list::pairs(&points, &asked);
    if let Some(number) = Layout::read()?.started().filter(|at| numbers.contains(at)) {
        return Err(t(
            "The computer runs from restore point %d now, so it stays",
            &[&number],
        )
        .into());
    }
    let gone: Vec<Row> = list::rows(&points)
        .into_iter()
        .filter(|row| numbers.contains(&row.number))
        .collect();
    erase(ROOT, &numbers)?;
    for row in &gone {
        let (name, date) = (row.label(), label::short(&row.date));
        let words = "Deleted restore point %d: %s, %s";
        say(Kind::Ok, &t(words, &[&row.number, &name, &date]));
    }
    Ok(())
}

pub fn delete_home(call: &Call) -> Done {
    let _held = changing()?;
    if !list::configured(HOME) {
        return Err(t("/home has no snapshots", &[]).into());
    }
    let asked: Vec<u32> = call
        .args
        .iter()
        .filter_map(|arg| restore_points::number(arg))
        .collect();
    let points = list::points(HOME)?;
    let gone = |number: &&u32| points.iter().all(|point| point.number != **number);
    if let Some(number) = asked.iter().find(gone) {
        return Err(t("There's no snapshot %d of /home", &[number]).into());
    }
    erase(HOME, &asked)?;
    for point in points.iter().filter(|point| asked.contains(&point.number)) {
        let date = label::short(&point.date);
        say(
            Kind::Ok,
            &t("Deleted the snapshot of /home from %s", &[&date]),
        );
    }
    Ok(())
}

pub fn delete_old(call: &Call) -> Done {
    let name = call.args[0].clone();
    let _held = changing()?;
    recover()?;
    ready()?;
    let layout = Layout::read()?;
    let running = running()?;
    top::within(&layout.source, |top| {
        let path = top.join(&name);
        if old::date(&name).is_none() || !top::subvolume(&path) {
            let _ = old::write(top);
            return Err(t("There's no old system %s", &[&name]));
        }
        let id = top::id(&path)
            .map_err(|error| t("Can't tell which subvolume %s is: %s", &[&name, &error]))?;
        if id == running || top::default_id(top)? == id {
            return Err(t("%s is the system that starts, so it stays", &[&name]));
        }
        let nested = top::nested(top, &name);
        if !nested.is_empty() {
            let names = nested.join(", ");
            return Err(t(
                "%s holds other subvolumes, so it stays: %s",
                &[&name, &names],
            ));
        }
        top::btrfs(&["subvolume", "delete", &path.to_string_lossy()])?;
        old::write(top)
    })?;
    say(Kind::Ok, &t("Deleted %s", &[&name]));
    Ok(())
}

pub fn keep(call: &Call) -> Done {
    let _held = changing()?;
    recover()?;
    ready()?;
    own(&Layout::read()?)?;
    let [_, daily, _, weekly, _, monthly] = call.args.as_slice() else {
        return Err(t("keep takes daily N weekly N monthly N", &[]).into());
    };
    let set = [("DAILY", daily), ("WEEKLY", weekly), ("MONTHLY", monthly)]
        .map(|(name, count)| format!("TIMELINE_LIMIT_{name}={count}"));
    list::snapper(ROOT, &["set-config", &set[0], &set[1], &set[2]])?;
    say(
        Kind::Ok,
        &t(
            "Keeping %s daily, %s weekly and %s monthly automatic restore points",
            &[daily, weekly, monthly],
        ),
    );
    Ok(())
}

const FULL: f64 = 0.85;
const NEWEST: usize = 3;
const WORTH: u64 = 100_000_000;

struct Space {
    free: u64,
    whole: u64,
}

fn space() -> Option<Space> {
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let root = c"/";
    if unsafe { libc::statvfs(root.as_ptr(), &mut stat) } != 0 || stat.f_blocks == 0 {
        return None;
    }
    Some(Space {
        free: stat.f_bavail * stat.f_frsize,
        whole: stat.f_blocks * stat.f_frsize,
    })
}

pub fn trim() {
    let Ok(points) = list::points(ROOT) else {
        return;
    };
    let spare: Vec<&Point> = points
        .iter()
        .filter(|point| point.cleanup == "timeline" || point.cleanup == "number")
        .collect();
    let mut units: Vec<Vec<u32>> = Vec::new();
    for point in &spare {
        let unit = list::pairs(&points, &[point.number]);
        if !units.iter().any(|seen| seen.contains(&point.number)) {
            units.push(unit);
        }
    }
    units.truncate(units.len().saturating_sub(NEWEST));
    for unit in units {
        let Some(before) = space() else {
            return;
        };
        if 1.0 - (before.free as f64 / before.whole as f64) < FULL {
            return;
        }
        let numbers: Vec<String> = unit.iter().map(u32::to_string).collect();
        let mut args = vec!["delete", "--sync"];
        args.extend(numbers.iter().map(String::as_str));
        if list::snapper(ROOT, &args).is_err() {
            return;
        }
        say(
            Kind::Note,
            &t(
                "Deleted automatic restore point %s to free space",
                &[&numbers.join(", ")],
            ),
        );
        let worth = WORTH.min(before.whole / 100);
        if space().is_none_or(|after| after.free < before.free + worth) {
            let kept = "That freed no room, since other files fill the disk, so the other automatic restore points stay";
            say(Kind::Note, &t(kept, &[]));
            return;
        }
    }
}
