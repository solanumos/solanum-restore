use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::label;

pub const ROOT: &str = "root";
pub const HOME: &str = "home";
pub const COUNTS: [&str; 3] = ["daily", "weekly", "monthly"];
const SOCKET: &str = "/run/dbus/system_bus_socket";
const COMPARING: &str = "Config is in use";
const WAITS: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Single,
    Pre,
    Post,
}

#[derive(Clone, Debug)]
pub struct Point {
    pub number: u32,
    pub kind: Kind,
    pub pre: Option<u32>,
    pub date: String,
    pub description: String,
    pub cleanup: String,
    pub packages: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Automatic,
    Update,
    Updated,
    Start,
    Yours,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub number: u32,
    pub after: Option<u32>,
    pub date: String,
    pub why: Why,
    pub words: String,
    pub packages: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub on: bool,
    pub counts: [Option<u32>; 3],
}

fn run(local: bool, config: &str, args: &[&str]) -> Result<String, String> {
    let mut all = Vec::new();
    if local || (crate::root() && !Path::new(SOCKET).exists()) {
        all.push("--no-dbus");
    }
    all.extend(["-c", config]);
    all.extend_from_slice(args);
    let ask = || {
        let limit = Limit::secs(1800).most(256 << 20).english();
        let output = limit.capture("snapper", &all);
        output.map_err(|error| t("Can't run snapper: %s", &[&error]))
    };
    let mut output = ask()?;
    for _ in 0..WAITS {
        if output.ok() || !output.errors().contains(COMPARING) {
            break;
        }
        thread::sleep(Duration::from_secs(1));
        output = ask()?;
    }
    if !output.ok() {
        let why = output.errors();
        return Err(t("snapper didn't %s: %s", &[&args.join(" "), &why.trim()]));
    }
    Ok(output.text())
}

pub fn snapper(config: &str, args: &[&str]) -> Result<String, String> {
    run(false, config, args)
}

pub fn local(config: &str, args: &[&str]) -> Result<String, String> {
    run(true, config, args)
}

pub fn configured(config: &str) -> bool {
    Path::new("/etc/snapper/configs").join(config).exists()
}

pub fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
        .last()
        .map(|value| value.trim().trim_matches('"'))
}

pub fn kept() -> Result<Kept, String> {
    let path = Path::new("/etc/snapper/configs").join(ROOT);
    let text = fs::read_to_string(&path)
        .map_err(|error| t("Can't read %s: %s", &[&path.display(), &error]))?;
    let count = |name: &str| {
        let limit = value(&text, &format!("TIMELINE_LIMIT_{}", name.to_uppercase()))?;
        limit.rsplit('-').next()?.parse().ok()
    };
    Ok(Kept {
        on: value(&text, "TIMELINE_CREATE") == Some("yes"),
        counts: COUNTS.map(count),
    })
}

pub fn folder(config: &str) -> PathBuf {
    match config {
        HOME => PathBuf::from("/home/.snapshots"),
        _ => PathBuf::from("/.snapshots"),
    }
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&close)?;
    Some(&text[start..end])
}

fn letter(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "amp" => Some('&'),
        _ => {
            let code = name.strip_prefix('#')?;
            let code = match code.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => code.parse(),
            };
            char::from_u32(code.ok()?).filter(|letter| !letter.is_control())
        }
    }
}

fn unescape(text: &str) -> String {
    let mut parts = text.split('&');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let found = part
            .split_once(';')
            .and_then(|(name, rest)| Some((letter(name)?, rest)));
        match found {
            Some((letter, rest)) => {
                out.push(letter);
                out.push_str(rest);
            }
            None => {
                out.push('&');
                out.push_str(part);
            }
        }
    }
    out
}

fn userdata(text: &str, key: &str) -> Option<String> {
    text.split("<userdata>")
        .skip(1)
        .find(|block| tag(block, "key").is_some_and(|name| unescape(name) == key))
        .and_then(|block| tag(block, "value"))
        .map(unescape)
}

fn seconds(utc: &str) -> Option<i64> {
    let (day, time) = utc.trim().split_once(' ')?;
    let mut parts = day.split('-').chain(time.split(':'));
    let mut next = || parts.next()?.parse::<i32>().ok();
    let mut when: libc::tm = unsafe { std::mem::zeroed() };
    when.tm_year = next()? - 1900;
    when.tm_mon = next()? - 1;
    when.tm_mday = next()?;
    when.tm_hour = next()?;
    when.tm_min = next()?;
    when.tm_sec = next()?;
    let seconds = unsafe { libc::timegm(&mut when) };
    (seconds != -1).then_some(seconds)
}

fn info(path: &Path) -> Option<Point> {
    let text = fs::read_to_string(path).ok()?;
    let kind = match tag(&text, "type")?.trim() {
        "pre" => Kind::Pre,
        "post" => Kind::Post,
        _ => Kind::Single,
    };
    let count = |name: &str| tag(&text, name).and_then(|number| number.trim().parse().ok());
    let words = |name: &str| tag(&text, name).map(unescape).unwrap_or_default();
    Some(Point {
        number: count("num")?,
        kind,
        pre: count("pre_num"),
        date: tag(&text, "date")
            .and_then(seconds)
            .map(label::at)
            .unwrap_or_default(),
        description: words("description"),
        cleanup: words("cleanup"),
        packages: userdata(&text, "packages").and_then(|count| count.parse().ok()),
    })
}

pub fn points(config: &str) -> Result<Vec<Point>, String> {
    let folder = folder(config);
    let entries = fs::read_dir(&folder).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => {
            t("Only administrators can read %s", &[&folder.display()])
        }
        _ => t("Can't read %s: %s", &[&folder.display(), &error]),
    })?;
    let mut points: Vec<Point> = entries
        .flatten()
        .filter_map(|entry| crate::number(entry.file_name().to_str()?))
        .filter_map(|number| info(&folder.join(number.to_string()).join("info.xml")))
        .collect();
    points.sort_by_key(|point| point.number);
    Ok(points)
}

pub fn rows(points: &[Point]) -> Vec<Row> {
    let paired = |pre: Option<u32>| {
        pre.is_some_and(|pre| {
            points
                .iter()
                .any(|point| point.number == pre && point.kind == Kind::Pre)
        })
    };
    let mut rows = Vec::new();
    for point in points {
        if point.kind == Kind::Post && paired(point.pre) {
            continue;
        }
        let after = points.iter().find(|post| {
            point.kind == Kind::Pre && post.kind == Kind::Post && post.pre == Some(point.number)
        });
        let why = match point.kind {
            Kind::Pre => Why::Update,
            Kind::Post => Why::Updated,
            Kind::Single if point.cleanup == "timeline" => Why::Automatic,
            Kind::Single if point.description == "boot" => Why::Start,
            Kind::Single => Why::Yours,
        };
        rows.push(Row {
            number: point.number,
            after: after.map(|post| post.number),
            date: point.date.clone(),
            why,
            words: point.description.clone(),
            packages: point.packages.or(after.and_then(|post| post.packages)),
        });
    }
    rows
}

pub fn pairs(points: &[Point], numbers: &[u32]) -> Vec<u32> {
    let mut all = numbers.to_vec();
    for post in points.iter().filter(|point| point.kind == Kind::Post) {
        let Some(pre) = post.pre else {
            continue;
        };
        let whole = points
            .iter()
            .any(|point| point.number == pre && point.kind == Kind::Pre);
        if whole && (numbers.contains(&pre) || numbers.contains(&post.number)) {
            all.extend([pre, post.number]);
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}
