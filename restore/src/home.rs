use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use restore_points::label;
use restore_points::list::{self, HOME, Point};
use serde_json::json;
use solanum_common::events::clean;
use solanum_common::run::Limit;
use solanum_common::words::t;
use solanum_common::{paths, print};

use crate::show::{self, Done};

const NAMES: usize = 10;

fn shut() -> bool {
    fs::read_dir("/home/.snapshots")
        .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

fn locked() -> String {
    let words =
        "Only administrators can read /home's snapshots. One of them can put a file back for you";
    t(words, &[])
}

fn points() -> Result<Vec<Point>, String> {
    if !list::configured(HOME) {
        return Err(t("/home has no snapshots", &[]));
    }
    if shut() {
        return Err(locked());
    }
    let mut points = list::points(HOME)?;
    points.reverse();
    Ok(points)
}

pub fn list(json: bool) -> Done {
    let points = points()?;
    let all: Vec<_> = points
        .iter()
        .map(|point| (point.number, label::short(&point.date)))
        .collect();
    match json {
        true => println!(
            "{}",
            json!(
                all.iter()
                    .map(|(number, date)| json!({"number": number, "date": date}))
                    .collect::<Vec<_>>()
            )
        ),
        false => all
            .iter()
            .for_each(|(number, date)| println!("{number:>5}  {date}")),
    }
    Ok(ExitCode::SUCCESS)
}

fn mine() -> Result<(PathBuf, PathBuf), String> {
    let home = paths::home();
    let under = home.strip_prefix("/home").map(Path::to_path_buf);
    let under = under.map_err(|_| t("Your home isn't in /home, so it has no snapshots", &[]))?;
    Ok((home, under))
}

fn inside(home: &Path, text: &str) -> Result<PathBuf, String> {
    if text.is_empty() {
        return Ok(PathBuf::new());
    }
    let mut path = PathBuf::from(text);
    if let Ok(rest) = path.strip_prefix("~") {
        path = home.join(rest);
    } else if path.is_relative() {
        let here = env::current_dir()
            .map_err(|error| t("Can't tell which folder you are in: %s", &[&error]))?;
        path = here.join(path);
    }
    let Ok(relative) = path.strip_prefix(home) else {
        return Err(t("%s isn't in your home", &[&text]));
    };
    match relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        true => Ok(relative.to_path_buf()),
        false => Err(t("%s isn't in your home", &[&text])),
    }
}

fn taken(number: u32) -> PathBuf {
    Path::new("/home/.snapshots")
        .join(number.to_string())
        .join("snapshot")
}

fn snapshot(number: u32, under: &Path) -> PathBuf {
    taken(number).join(under)
}

fn linked(base: &Path, path: &Path, last: bool) -> bool {
    let parts: Vec<Component> = path.components().collect();
    let mut at = base.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        at.push(part);
        if index + 1 == parts.len() && !last {
            break;
        }
        if at
            .symlink_metadata()
            .is_ok_and(|info| info.file_type().is_symlink())
        {
            return true;
        }
    }
    false
}

pub fn files(number: &str, path: &str, json: bool) -> Done {
    let number = show::number(number)?;
    let (home, under) = mine()?;
    let relative = inside(&home, path)?;
    if linked(&taken(number), &under.join(&relative), true) {
        return Err(t(
            "%s goes through a link in snapshot %d, so it isn't shown",
            &[&path, &number],
        ));
    }
    let folder = snapshot(number, &under).join(&relative);
    let entries = fs::read_dir(&folder).map_err(|error| match (shut(), path.is_empty()) {
        (true, _) => locked(),
        (false, true) => t(
            "Can't read your home in snapshot %d: %s",
            &[&number, &error],
        ),
        (false, false) => t(
            "Can't read %s in snapshot %d: %s",
            &[&path, &number, &error],
        ),
    })?;
    let mut all: Vec<(String, &str, u64, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let info = entry.metadata().ok()?;
            let kind = match info.file_type() {
                kind if kind.is_dir() => "dir",
                kind if kind.is_symlink() => "link",
                _ => "file",
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((name, kind, info.len(), label::at(info.mtime())))
        })
        .collect();
    all.sort_by_key(|(name, kind, _, _)| (*kind != "dir", name.to_lowercase()));
    for (name, kind, size, time) in &all {
        match (json, print::lit()) {
            (true, _) => println!(
                "{}",
                json!({"name": name, "kind": kind, "size": size, "time": time})
            ),
            (false, false) => println!("{kind:<4} {size:>12} {time}  {name}"),
            (false, true) => {
                let (size, end) = match *kind {
                    "dir" => (String::new(), "/"),
                    _ => (print::size(*size), ""),
                };
                let (time, name) = (label::short(time), clean(name));
                println!("{size:>10}  {time}  {name}{end}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn free(path: &Path, words: &str) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let tail = path
        .extension()
        .map(|tail| format!(".{}", tail.to_string_lossy()))
        .unwrap_or_default();
    let mut count = 1;
    loop {
        let more = if count == 1 {
            String::new()
        } else {
            format!(" {count}")
        };
        let candidate = path.with_file_name(format!("{stem} ({words}{more}){tail}"));
        if candidate.symlink_metadata().is_err() {
            return candidate;
        }
        count += 1;
    }
}

fn remove(path: &Path) {
    let _ = match path.symlink_metadata() {
        Ok(info) if info.is_dir() => fs::remove_dir_all(path),
        _ => fs::remove_file(path),
    };
}

fn unquoted(path: &str) -> &str {
    let inner = |mark: char| path.strip_prefix(mark)?.strip_suffix(mark);
    inner('"').or_else(|| inner('\'')).unwrap_or(path)
}

fn missing(number: u32, base: &Path, path: &str, relative: &Path) -> String {
    if shut() {
        return locked();
    }
    let parents = relative.ancestors().skip(1);
    let Some((folder, entries)) = parents
        .filter(|folder| !linked(base, folder, true))
        .find_map(|folder| Some((folder, fs::read_dir(base.join(folder)).ok()?)))
    else {
        return t("%s isn't in snapshot %d", &[&path, &number]);
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| clean(&entry.file_name().to_string_lossy()).to_string())
        .filter(|name| !name.starts_with('.'))
        .collect();
    if names.is_empty() {
        return t("%s isn't in snapshot %d", &[&path, &number]);
    }
    names.sort_by_key(|name| name.to_lowercase());
    let more = names.len() > NAMES;
    names.truncate(NAMES);
    if more {
        names.push(t("and more", &[]));
    }
    let folder = Path::new("~").join(folder);
    let folder = folder.to_string_lossy();
    let folder = folder.trim_end_matches('/');
    t(
        "%s isn't in snapshot %d. In %s there were: %s",
        &[&path, &number, &folder, &names.join(", ")],
    )
}

fn swapped(fresh: &Path, target: &Path) -> Result<Option<PathBuf>, String> {
    let moved = free(target, &t("before the restore", &[]));
    let there = target.symlink_metadata().is_ok();
    if there {
        fs::rename(target, &moved).map_err(|error| error.to_string())?;
    }
    if let Err(error) = fs::rename(fresh, target) {
        let _ = fs::rename(&moved, target);
        return Err(error.to_string());
    }
    Ok(there.then_some(moved))
}

pub fn put_back(number: &str, path: &str, copy: bool) -> Done {
    let number = show::number(number)?;
    let (home, under) = mine()?;
    let path = unquoted(path);
    let relative = inside(&home, path)?;
    let base = snapshot(number, &under);
    let source = base.join(&relative);
    if relative.as_os_str().is_empty() || source.symlink_metadata().is_err() {
        return Err(missing(number, &base, path, &relative));
    }
    if linked(&taken(number), &under.join(&relative), false) {
        return Err(t(
            "%s goes through a link in snapshot %d, so it wasn't put back",
            &[&path, &number],
        ));
    }
    if linked(&home, &relative, false) {
        return Err(t(
            "%s goes through a link in your home, so it wasn't put back",
            &[&path],
        ));
    }
    let mut target = home.join(&relative);
    if copy {
        let when = points()?.into_iter().find(|point| point.number == number);
        let when = when.map(|point| label::named(&point.date));
        target = free(
            &target,
            &t("from %s", &[&when.unwrap_or_else(|| number.to_string())]),
        );
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| t("Can't make %s: %s", &[&parent.display(), &error]))?;
    }
    let fresh = free(&target, &t("unfinished", &[]));
    let args = [
        OsStr::new("-a"),
        OsStr::new("--reflink=auto"),
        OsStr::new("-T"),
        OsStr::new("--"),
        source.as_os_str(),
        fresh.as_os_str(),
    ];
    let copied = Limit::secs(6 * 3600).english().capture("cp", &args);
    let done = match copied {
        Ok(output) if output.ok() => swapped(&fresh, &target),
        Ok(output) => Err(output.errors().trim().to_string()),
        Err(error) => Err(error.to_string()),
    };
    let aside = done.map_err(|why| {
        remove(&fresh);
        t("Can't put back %s: %s", &[&path, &why])
    })?;
    if let Some(moved) = &aside {
        println!("{}", t("Your newer copy is now %s", &[&moved.display()]));
    }
    println!("{}", t("Put back %s", &[&target.display()]));
    Ok(ExitCode::SUCCESS)
}
