use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
use std::path::{Path, PathBuf};

use restore_points::layout::Layout;
use restore_points::list::{self, HOME};
use restore_points::top;

const SETTINGS: [&str; 11] = [
    "set-config",
    "ALLOW_GROUPS=sudo",
    "SYNC_ACL=yes",
    "TIMELINE_CREATE=yes",
    "TIMELINE_CLEANUP=yes",
    "TIMELINE_LIMIT_HOURLY=24",
    "TIMELINE_LIMIT_DAILY=7",
    "TIMELINE_LIMIT_WEEKLY=0",
    "TIMELINE_LIMIT_MONTHLY=0",
    "TIMELINE_LIMIT_YEARLY=0",
    "NUMBER_CLEANUP=yes",
];
const LEFT_OUT: [&str; 3] = [
    ".cache",
    ".local/share/Steam",
    ".var/app/com.valvesoftware.Steam",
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
        if !theirs(at, person.uid) {
            return;
        }
        if at == person.home {
            break;
        }
        folder = at.parent();
    }
    match fs::symlink_metadata(&path) {
        Ok(info) if top::subvolume(&path) || !info.is_dir() || info.uid() != person.uid => return,
        Ok(_) if fs::remove_dir(&path).is_err() => return,
        _ => {}
    }
    if top::btrfs(&["subvolume", "create", &path.to_string_lossy()]).is_ok() {
        let _ = chown(&path, Some(person.uid), Some(person.gid));
        let _ = fs::set_permissions(&path, Permissions::from_mode(0o700));
    }
}

pub fn config(layout: &Layout) -> Result<(), String> {
    if !layout.home_apart {
        return Ok(());
    }
    if !list::configured(HOME) {
        list::local(HOME, &["create-config", "--fstype", "btrfs", "/home"])?;
        if let Err(why) = list::local(HOME, &SETTINGS) {
            let _ = list::local(HOME, &["delete-config"]);
            return Err(why);
        }
    }
    for person in people() {
        for name in LEFT_OUT {
            leave_out(&person, name);
        }
    }
    Ok(())
}
