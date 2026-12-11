use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown};
use std::path::Path;

use restore_points::layout::{self, Layout};
use restore_points::list::{self, ROOT};
use restore_points::swap;
use restore_points::top;
use solanum_common::events::Kind;
use solanum_common::fs as files;
use solanum_common::privilege::Call;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::work::{self, Done, say};

const SNAPSHOTS: &str = "@snapshots";
const FSTAB: &str = "/etc/fstab";
const DEFAULTS: &str = "/etc/default/snapper";
const TEMPLATE: &str = "/usr/share/snapper/config-templates/default";
const TIMERS: [&str; 3] = [
    "snapper-timeline.timer",
    "snapper-boot.timer",
    "snapper-cleanup.timer",
];
const ROOT_SETTINGS: [&str; 14] = [
    "set-config",
    "ALLOW_GROUPS=",
    "SYNC_ACL=no",
    "TIMELINE_CREATE=yes",
    "TIMELINE_CLEANUP=yes",
    "TIMELINE_LIMIT_HOURLY=0",
    "TIMELINE_LIMIT_DAILY=7",
    "TIMELINE_LIMIT_WEEKLY=4",
    "TIMELINE_LIMIT_MONTHLY=3",
    "TIMELINE_LIMIT_YEARLY=0",
    "NUMBER_CLEANUP=yes",
    "NUMBER_LIMIT=10",
    "NUMBER_LIMIT_IMPORTANT=5",
    "EMPTY_PRE_POST_CLEANUP=yes",
];

fn failed(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |error| t("Can't change %s: %s", &[&what, &error])
}

fn group(name: &str) -> Option<u32> {
    let text = fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next()? == name).then_some(())?;
        fields.nth(1)?.parse().ok()
    })
}

pub fn share(folder: &Path) -> Result<(), String> {
    let gid = group("sudo");
    let mode = if gid.is_some() { 0o2750 } else { 0o750 };
    let shown = folder.display().to_string();
    chown(folder, Some(0), Some(gid.unwrap_or(0)))
        .and_then(|()| fs::set_permissions(folder, fs::Permissions::from_mode(mode)))
        .map_err(failed(&shown))?;
    let Some(gid) = gid else {
        return Ok(());
    };
    let entries = fs::read_dir(folder).map_err(failed(&shown))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let numbered = entry.file_name().to_str().and_then(restore_points::number);
        let Ok(info) = fs::symlink_metadata(&path) else {
            continue;
        };
        if numbered.is_none() || !info.is_dir() || info.uid() != 0 {
            continue;
        }
        let _ = chown(&path, Some(0), Some(gid)).and_then(|()| {
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(info.mode() & 0o777 | 0o2000),
            )
        });
        let _ = chown(path.join("info.xml"), Some(0), Some(gid));
    }
    Ok(())
}

pub fn defaults(key: &str, value: impl Fn(&str) -> String) -> Result<(), String> {
    let old = fs::read_to_string(DEFAULTS).unwrap_or_default();
    let prefix = format!("{key}=");
    let mut found = false;
    let mut lines = Vec::new();
    for line in old.lines() {
        match line.strip_prefix(&prefix) {
            Some(was) if !found => {
                found = true;
                lines.push(format!("{prefix}\"{}\"", value(was.trim_matches('"'))));
            }
            _ => lines.push(line.to_string()),
        }
    }
    if !found {
        lines.push(format!("{prefix}\"{}\"", value("")));
    }
    let new = lines.join("\n") + "\n";
    if new == old {
        return Ok(());
    }
    files::write(Path::new(DEFAULTS), new.as_bytes()).map_err(failed(DEFAULTS))
}

fn snapshots(layout: &Layout) -> Result<(), String> {
    let folder = Path::new("/.snapshots");
    if layout.snapshots_apart {
        return Ok(());
    }
    if fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(t(
            "/.snapshots already holds something, so nothing was changed",
            &[],
        ));
    }
    let Some((spec, options)) = layout::fstab_root() else {
        return Err(t("/etc/fstab has no line for /", &[]));
    };
    let fstab = fs::read_to_string(FSTAB).map_err(failed(FSTAB))?;
    let listed = fstab.lines().any(|line| {
        !line.trim_start().starts_with('#') && line.split_whitespace().nth(1) == Some("/.snapshots")
    });
    if !listed {
        let options: Vec<String> = options
            .split(',')
            .map(|option| match option.starts_with("subvol=") {
                true => format!("subvol={SNAPSHOTS}"),
                false => option.to_string(),
            })
            .collect();
        let mut text = fstab.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "{spec} /.snapshots btrfs {} 0 0\n",
            options.join(",")
        ));
        files::write(Path::new(FSTAB), text.as_bytes()).map_err(failed(FSTAB))?;
    }
    match DirBuilder::new().mode(0o750).create(folder) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
            return Err(failed("/.snapshots")(error));
        }
        _ => {}
    }
    top::mount(&layout.source, folder, &format!("subvol={SNAPSHOTS}"))
        .map_err(failed("/.snapshots"))
}

fn root_config() -> Result<bool, String> {
    if list::configured(ROOT) {
        return Ok(false);
    }
    let template =
        fs::read(TEMPLATE).map_err(|error| t("Can't read %s: %s", &[&TEMPLATE, &error]))?;
    let path = Path::new("/etc/snapper/configs").join(ROOT);
    fs::create_dir_all("/etc/snapper/configs")
        .and_then(|()| files::install(&path, &template, 0o640))
        .map_err(failed("/etc/snapper/configs"))?;
    defaults("SNAPPER_CONFIGS", |was| {
        let mut names: Vec<&str> = was.split_whitespace().collect();
        if !names.contains(&ROOT) {
            names.push(ROOT);
        }
        names.join(" ")
    })?;
    if let Err(why) = list::local(ROOT, &ROOT_SETTINGS) {
        let _ = fs::remove_file(&path);
        let _ = defaults("SNAPPER_CONFIGS", |was| {
            let names: Vec<&str> = was
                .split_whitespace()
                .filter(|name| *name != ROOT)
                .collect();
            names.join(" ")
        });
        return Err(why);
    }
    Ok(true)
}

fn timers(on: bool) -> Result<(), String> {
    let mut args = vec![if on { "enable" } else { "disable" }];
    if Path::new("/run/systemd/system").exists() {
        args.push("--now");
    }
    args.extend(&TIMERS[..if on { 3 } else { 2 }]);
    let output = Limit::secs(120)
        .english()
        .capture("systemctl", &args)
        .map_err(|error| t("Can't run systemctl: %s", &[&error]))?;
    match output.ok() {
        true => Ok(()),
        false => Err(t(
            "systemctl %s didn't work: %s",
            &[&args.join(" "), &output.errors().trim()],
        )),
    }
}

pub fn switch(call: &Call) -> Done {
    let _held = work::changing()?;
    work::recover()?;
    work::configured()?;
    let on = call.args[0] == "on";
    let (create, apt) = match on {
        true => ("TIMELINE_CREATE=yes", "no"),
        false => ("TIMELINE_CREATE=no", "yes"),
    };
    list::snapper(ROOT, &["set-config", create])?;
    defaults("DISABLE_APT_SNAPSHOT", |_| apt.to_string())?;
    timers(on)?;
    say(
        Kind::Ok,
        &match on {
            true => t("Restore points are on", &[]),
            false => t("Restore points are off", &[]),
        },
    );
    Ok(())
}

pub fn setup(call: &Call) -> Done {
    let _held = work::changing()?;
    let layout = Layout::read()?;
    layout::starts()?;
    let running = work::running()?;
    top::within(&layout.source, |top| {
        swap::recover(top, running)?;
        let snapshots = top.join(SNAPSHOTS);
        if !top::subvolume(&snapshots) {
            top::btrfs(&["subvolume", "create", &snapshots.to_string_lossy()])?;
        }
        Ok(())
    })?;
    snapshots(&layout)?;
    share(Path::new("/.snapshots"))?;
    if root_config()? {
        timers(true)?;
    }
    if crate::home::config(&layout)? {
        share(Path::new("/home/.snapshots"))?;
    }
    if list::points(ROOT)?.is_empty() {
        let words = match call.args.first() {
            Some(words) => words.clone(),
            None => t("First restore point", &[]),
        };
        list::snapper(ROOT, &["create", "--description", &words])?;
    }
    say(Kind::Ok, &t("Restore points are set up", &[]));
    Ok(())
}
