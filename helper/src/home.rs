use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use restore_points::layout::Layout;
use restore_points::list::{self, HOME};
use restore_points::top;
use solanum_common::events::Kind;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::setup;
use crate::work::say;

const SETTINGS: [(&str, &str); 12] = [
    ("SUBVOLUME", "/home"),
    ("FSTYPE", "btrfs"),
    ("ALLOW_GROUPS", ""),
    ("SYNC_ACL", "no"),
    ("TIMELINE_CREATE", "yes"),
    ("TIMELINE_CLEANUP", "yes"),
    ("TIMELINE_LIMIT_HOURLY", "24"),
    ("TIMELINE_LIMIT_DAILY", "7"),
    ("TIMELINE_LIMIT_WEEKLY", "0"),
    ("TIMELINE_LIMIT_MONTHLY", "0"),
    ("TIMELINE_LIMIT_YEARLY", "0"),
    ("NUMBER_CLEANUP", "yes"),
];
const LEFT_OUT: [(&str, &[&str]); 3] = [
    (".cache", &[]),
    (
        ".local/share/Steam",
        &["/usr/games/steam", "/usr/bin/steam"],
    ),
    (
        ".var/app/com.valvesoftware.Steam",
        &[
            "/var/lib/flatpak/app/com.valvesoftware.Steam",
            ".local/share/flatpak/app/com.valvesoftware.Steam",
        ],
    ),
];

struct Person {
    uid: u32,
    gid: u32,
    home: PathBuf,
}

fn people() -> Vec<Person> {
    let text = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let person = |line: &str| {
        let fields: Vec<&str> = line.split(':').collect();
        let uid = fields.get(2)?.parse().ok()?;
        let gid = fields.get(3)?.parse().ok()?;
        let home = PathBuf::from(fields.get(5)?);
        let ours =
            (1000..60000).contains(&uid) && home.starts_with("/home") && home != Path::new("/home");
        ours.then_some(Person { uid, gid, home })
    };
    text.lines().filter_map(person).collect()
}

fn theirs(path: &Path, uid: u32) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_dir() && info.uid() == uid)
}

fn leave_out(person: &Person, name: &str) {
    let path = person.home.join(name);
    let mut folder = path.parent();
    while let Some(at) = folder {
        let missing = at != person.home && fs::symlink_metadata(at).is_err();
        if !missing && !theirs(at, person.uid) {
            return;
        }
        if at == person.home {
            break;
        }
        folder = at.parent();
    }
    let mode = match fs::symlink_metadata(&path) {
        Ok(info) if top::subvolume(&path) || !info.is_dir() || info.uid() != person.uid => return,
        Ok(_) if fs::read_dir(&path).map_or(true, |mut entries| entries.next().is_some()) => {
            let words = "%s already holds files, so /home's snapshots keep it";
            say(Kind::Note, &t(words, &[&path.display()]));
            return;
        }
        Ok(info) => info.mode() & 0o7777,
        Err(_) => 0o700,
    };
    let (uid, gid, path, mode) = (
        person.uid.to_string(),
        person.gid.to_string(),
        path.to_string_lossy(),
        format!("{mode:o}"),
    );
    let script = "umask 077 && mkdir -p \"${1%/*}\" && { [ ! -d \"$1\" ] || rmdir \"$1\"; } \
        && btrfs subvolume create \"$1\" && chmod \"$2\" \"$1\"";
    let args = [
        "--reuid",
        &uid,
        "--regid",
        &gid,
        "--clear-groups",
        "--",
        "sh",
        "-c",
        script,
        "sh",
        &path,
        &mode,
    ];
    let _ = Limit::secs(60).capture("setpriv", &args);
}

fn used(person: &Person, name: &str, programs: &[&str]) -> bool {
    programs.is_empty()
        || fs::symlink_metadata(person.home.join(name)).is_ok()
        || programs
            .iter()
            .any(|program| person.home.join(program).exists())
}

pub fn config(layout: &Layout) -> Result<bool, String> {
    if !layout.home_apart {
        return Ok(false);
    }
    match list::configured(HOME) {
        true => setup::register(HOME)?,
        false => {
            let snapshots = list::folder(HOME);
            if !top::subvolume(&snapshots) {
                top::btrfs(&["subvolume", "create", &snapshots.to_string_lossy()])?;
            }
            setup::write(HOME, &SETTINGS)?;
        }
    }
    for person in people() {
        for (name, programs) in LEFT_OUT {
            if used(&person, name, programs) {
                leave_out(&person, name);
            }
        }
    }
    Ok(true)
}
