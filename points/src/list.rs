use std::path::Path;

use serde_json::Value;
use solanum_common::run::Limit;
use solanum_common::words::t;

pub const ROOT: &str = "root";
pub const HOME: &str = "home";
const SOCKET: &str = "/run/dbus/system_bus_socket";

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

fn run(local: bool, config: &str, args: &[&str]) -> Result<String, String> {
    let mut all = Vec::new();
    if local || (crate::root() && !Path::new(SOCKET).exists()) {
        all.push("--no-dbus");
    }
    all.extend(["-c", config]);
    all.extend_from_slice(args);
    let output = Limit::secs(1800)
        .most(256 << 20)
        .english()
        .capture("snapper", &all)
        .map_err(|error| t("Can't run snapper: %s", &[&error]))?;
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

fn point(value: &Value) -> Option<Point> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let count = |value: Option<&Value>| {
        value
            .and_then(Value::as_u64)
            .and_then(|n| n.try_into().ok())
    };
    let kind = match text("type").as_str() {
        "pre" => Kind::Pre,
        "post" => Kind::Post,
        _ => Kind::Single,
    };
    let packages = value
        .get("userdata")
        .and_then(|data| data.get("packages"))
        .and_then(Value::as_str)
        .and_then(|count| count.parse().ok());
    Some(Point {
        number: count(value.get("number"))?,
        kind,
        pre: count(value.get("pre-number")),
        date: text("date"),
        description: text("description"),
        cleanup: text("cleanup"),
        packages,
    })
}

pub fn points(config: &str) -> Result<Vec<Point>, String> {
    let text = snapper(config, &["--jsonout", "list"])?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| t("snapper's list isn't JSON: %s", &[&error]))?;
    let all = value.get(config).and_then(Value::as_array);
    Ok(all
        .into_iter()
        .flatten()
        .filter_map(point)
        .filter(|point| point.number > 0)
        .collect())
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
            Kind::Pre | Kind::Post => Why::Update,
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
