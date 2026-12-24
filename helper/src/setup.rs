use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown};
use std::path::Path;

use restore_points::around::{DEFAULTS, STEPS_BACK, SWITCH};
use restore_points::layout::{self, Layout};
use restore_points::list::{self, HOME, ROOT, value};
use restore_points::swap;
use restore_points::top;
use solanum_common::events::Kind;
use solanum_common::fs as files;
use solanum_common::lock::{self, Busy};
use solanum_common::privilege::Call;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::work::{self, Done, say};

const SNAPSHOTS: &str = "@snapshots";
const FSTAB: &str = "/etc/fstab";
const TEMPLATE: &str = "/usr/share/snapper/config-templates/default";
const TIMERS: [&str; 3] = [
    "snapper-timeline.timer",
    "snapper-boot.timer",
    "snapper-cleanup.timer",
];
const ROOT_SETTINGS: [(&str, &str); 13] = [
    ("ALLOW_GROUPS", ""),
    ("SYNC_ACL", "no"),
    ("TIMELINE_CREATE", "yes"),
    ("TIMELINE_CLEANUP", "yes"),
    ("TIMELINE_LIMIT_HOURLY", "0"),
    ("TIMELINE_LIMIT_DAILY", "7"),
    ("TIMELINE_LIMIT_WEEKLY", "4"),
    ("TIMELINE_LIMIT_MONTHLY", "3"),
    ("TIMELINE_LIMIT_YEARLY", "0"),
    ("NUMBER_CLEANUP", "yes"),
    ("NUMBER_LIMIT", "10"),
    ("NUMBER_LIMIT_IMPORTANT", "5"),
    ("EMPTY_PRE_POST_CLEANUP", "yes"),
];
const SHOWN: u32 = 0o644;
const CHANGEABLE: [&str; 4] = [
    "TIMELINE_CREATE",
    "TIMELINE_LIMIT_DAILY",
    "TIMELINE_LIMIT_WEEKLY",
    "TIMELINE_LIMIT_MONTHLY",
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

fn apt(switch: impl Fn(&str) -> String) -> Result<(), String> {
    defaults(SWITCH, switch)?;
    let old = fs::read_to_string(DEFAULTS).map_err(failed(DEFAULTS))?;
    let kept: Vec<&str> = old.lines().filter(|line| *line != STEPS_BACK).collect();
    let new = format!("{}\n{STEPS_BACK}\n", kept.join("\n"));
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

fn settled(template: &str, settings: &[(&str, &str)]) -> String {
    let mut text = String::new();
    let mut done = Vec::new();
    for line in template.lines() {
        let key = line.split_once('=').map(|(key, _)| key.trim());
        match settings.iter().find(|(name, _)| Some(*name) == key) {
            Some((name, value)) if !done.contains(name) => {
                text.push_str(&format!("{name}=\"{value}\"\n"));
                done.push(*name);
            }
            Some(_) => {}
            None => text.push_str(&format!("{line}\n")),
        }
    }
    for (name, value) in settings.iter().filter(|(name, _)| !done.contains(name)) {
        text.push_str(&format!("{name}=\"{value}\"\n"));
    }
    text
}

pub fn register(config: &str) -> Result<(), String> {
    defaults("SNAPPER_CONFIGS", |was| {
        let mut names: Vec<&str> = was.split_whitespace().collect();
        if !names.contains(&config) {
            names.push(config);
        }
        names.join(" ")
    })
}

pub fn write(config: &str, settings: &[(&str, &str)]) -> Result<(), String> {
    let template = fs::read_to_string(TEMPLATE)
        .map_err(|error| t("Can't read %s: %s", &[&TEMPLATE, &error]))?;
    let path = Path::new("/etc/snapper/configs").join(config);
    fs::create_dir_all("/etc/snapper/configs")
        .and_then(|()| files::install(&path, settled(&template, settings).as_bytes(), SHOWN))
        .map_err(failed("/etc/snapper/configs"))?;
    register(config)
}

fn root_config() -> Result<Option<String>, String> {
    let path = Path::new("/etc/snapper/configs").join(ROOT);
    if let Ok(text) = fs::read_to_string(&path) {
        register(ROOT)?;
        let ours = ROOT_SETTINGS
            .iter()
            .filter(|(name, _)| !CHANGEABLE.contains(name))
            .all(|(name, wanted)| value(&text, name) == Some(wanted));
        if ours {
            fs::set_permissions(&path, fs::Permissions::from_mode(SHOWN))
                .map_err(failed(&path.display().to_string()))?;
        }
        return Ok(ours.then(|| value(&text, "TIMELINE_CREATE").unwrap_or("yes").to_string()));
    }
    write(ROOT, &ROOT_SETTINGS)?;
    Ok(Some(String::from("yes")))
}

fn off() -> bool {
    let path = Path::new("/etc/snapper/configs").join(ROOT);
    fs::read_to_string(path).is_ok_and(|text| value(&text, "TIMELINE_CREATE") == Some("no"))
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let output = Limit::secs(120)
        .english()
        .capture("systemctl", args)
        .map_err(|error| t("Can't run systemctl: %s", &[&error]))?;
    match output.ok() {
        true => Ok(()),
        false => Err(t(
            "systemctl %s didn't work: %s",
            &[&args.join(" "), &output.errors().trim()],
        )),
    }
}

fn timers(boot: bool) -> Result<(), String> {
    let now = Path::new("/run/systemd/system").exists();
    let (mut on, mut off) = (vec!["enable"], vec!["disable"]);
    if now {
        on.push("--now");
        off.push("--now");
    }
    on.extend([TIMERS[0], TIMERS[2]]);
    match boot {
        true => on.push(TIMERS[1]),
        false => off.push(TIMERS[1]),
    }
    systemctl(&on)?;
    if !boot {
        systemctl(&off)?;
    }
    Ok(())
}

pub fn switch(call: &Call) -> Done {
    let _held = work::changing()?;
    work::recover()?;
    work::ready()?;
    work::own(&Layout::read()?)?;
    let on = call.args[0] == "on";
    let (create, off) = match on {
        true => ("TIMELINE_CREATE=yes", "no"),
        false => ("TIMELINE_CREATE=no", "yes"),
    };
    list::snapper(ROOT, &["set-config", create])?;
    apt(|_| off.to_string())?;
    timers(on)?;
    say(
        Kind::Ok,
        &match (on, list::configured(HOME)) {
            (true, _) => t("Restore points are on", &[]),
            (false, true) => t(
                "Restore points are off. /home keeps its hourly snapshots.",
                &[],
            ),
            (false, false) => t("Restore points are off", &[]),
        },
    );
    Ok(())
}

fn ancestor(pid: u32) -> bool {
    let mut at = std::process::id();
    for _ in 0..64 {
        if at == pid {
            return true;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{at}/stat")) else {
            return false;
        };
        let parent = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(1)?.parse().ok());
        match parent {
            Some(parent) if parent > 1 => at = parent,
            _ => return false,
        }
    }
    false
}

pub fn setup(call: &Call) -> Done {
    let _held = match lock::changing("solanum-restore") {
        Ok(held) => Some(held),
        Err(Busy::Held(holder)) if ancestor(holder.pid) => None,
        Err(busy) => return Err(busy.to_string().into()),
    };
    let layout = Layout::read()?;
    work::own(&layout)?;
    layout::starts(&layout)?;
    if let Some(number) = layout::restart_first() {
        return Err(work::restart_first(number).into());
    }
    let full = fs::read_dir("/.snapshots").is_ok_and(|mut entries| entries.next().is_some());
    if !layout.snapshots_apart && full {
        return Err(t(
            "/.snapshots already holds something, so nothing was changed",
            &[],
        )
        .into());
    }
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
    let made = !list::configured(ROOT) || (layout.home_apart && !list::configured(HOME));
    let ours = root_config()?;
    apt(|was| if was == "yes" { was } else { "no" }.to_string())?;
    match &ours {
        Some(create) => timers(create != "no")?,
        None => say(
            Kind::Warn,
            &t(
                "The snapper config for / wasn't made by solanum-restore, so its settings and timers stay as they are",
                &[],
            ),
        ),
    }
    if crate::home::config(&layout)? {
        share(Path::new("/home/.snapshots"))?;
    }
    if list::points(ROOT)?.is_empty() && !off() {
        let words = match call.args.first() {
            Some(words) => words.clone(),
            None => t("First restore point", &[]),
        };
        list::local(ROOT, &["create", "--description", &words])?;
    }
    if made && Path::new("/run/systemd/system").exists() {
        let _ = systemctl(&["try-restart", "snapperd.service"]);
    }
    say(
        Kind::Ok,
        &match ours {
            Some(_) => t("Restore points are set up", &[]),
            None => t("Restore points use the snapper config that was there", &[]),
        },
    );
    Ok(())
}
