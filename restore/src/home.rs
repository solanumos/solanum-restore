use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use restore_points::label;
use restore_points::list::{self, HOME, Point};
use serde_json::json;
use solanum_common::paths;
use solanum_common::words::t;

use crate::show::{self, Done};

fn points() -> Result<Vec<Point>, String> {
    if !list::configured(HOME) {
        return Err(t("/home has no snapshots", &[]));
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
    let path = Path::new(text);
    let relative = match path.strip_prefix(home) {
        Ok(relative) => relative,
        Err(_) if path.is_relative() => path,
        Err(_) => return Err(t("%s isn't in your home", &[&text])),
    };
    match relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        true => Ok(relative.to_path_buf()),
        false => Err(t("%s isn't in your home", &[&text])),
    }
}

fn snapshot(number: u32, under: &Path) -> PathBuf {
    Path::new("/home/.snapshots")
        .join(number.to_string())
        .join("snapshot")
        .join(under)
}

pub fn files(number: &str, path: &str, json: bool) -> Done {
    let number = show::number(number)?;
    let (home, under) = mine()?;
    let folder = snapshot(number, &under).join(inside(&home, path)?);
    let entries = fs::read_dir(&folder).map_err(|error| {
        t(
            "Can't read %s in snapshot %d: %s",
            &[&path, &number, &error],
        )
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
        match json {
            true => println!(
                "{}",
                json!({"name": name, "kind": kind, "size": size, "time": time})
            ),
            false => println!("{kind:<4} {size:>12} {time}  {name}"),
        }
    }
    Ok(ExitCode::SUCCESS)
}
