use std::env;
use std::fs;
use std::path::Path;

use solanum_common::fs as files;
use solanum_common::words::t;

use crate::list::{self, Kind, ROOT, snapper, value};

pub const GIVEN: &str = "SOLANUM_POINT";
pub const DEFAULTS: &str = "/etc/default/snapper";
pub const SWITCH: &str = "DISABLE_APT_SNAPSHOT";
pub const STEPS_BACK: &str = r#"if [ -x /usr/bin/solanum-restore ] && { [ -n "${SOLANUM_POINT:-}" ] || apt-config dump 2>/dev/null | grep -q 'solanum-restore packages before'; }; then DISABLE_APT_SNAPSHOT=yes; fi"#;
const STEPPED_BACK: &str = "[ ! -x /usr/bin/solanum-restore ] || DISABLE_APT_SNAPSHOT=yes";
pub const PROGRAMS: &str = "apt";
const UPDATE: &str = "update";
const TAKEN: &str = "/run/solanum/packages-point";
const AUTOMATIC: &[u8] = b"/unattended-upgrade";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    pid: u32,
    since: u64,
}

struct Program {
    automatic: bool,
    parent: u32,
    since: u64,
}

struct Taken {
    owner: Owner,
    pre: u32,
    post: Option<u32>,
    open: bool,
}

fn program(pid: u32) -> Option<Program> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = text.rsplit_once(')')?.1.split_whitespace().collect();
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut words = line.split(|byte| *byte == 0);
    Some(Program {
        automatic: words.any(|word| word.strip_suffix(b"s").unwrap_or(word).ends_with(AUTOMATIC)),
        parent: fields.get(1)?.parse().ok()?,
        since: fields.get(19)?.parse().ok()?,
    })
}

fn owner(hook: u32) -> Option<(Owner, bool)> {
    let mut pid = program(hook)?.parent;
    let mut at = program(pid)?;
    let automatic = at.automatic;
    let above = |at: &Program| program(at.parent).filter(|above| above.automatic);
    while let Some(next) = above(&at).filter(|_| automatic) {
        (pid, at) = (at.parent, next);
    }
    let since = at.since;
    Some((Owner { pid, since }, automatic))
}

fn read() -> Option<Taken> {
    let text = fs::read_to_string(TAKEN).ok()?;
    let mut words = text.split_whitespace();
    let mut next = || words.next();
    Some(Taken {
        owner: Owner {
            pid: next()?.parse().ok()?,
            since: next()?.parse().ok()?,
        },
        pre: next()?.parse().ok()?,
        post: next()?.parse().ok().filter(|post| *post != 0),
        open: next()? == "open",
    })
}

fn write(taken: &Taken) -> Result<(), String> {
    let (owner, post) = (taken.owner, taken.post.unwrap_or(0));
    let state = if taken.open { "open" } else { "closed" };
    let text = format!(
        "{} {} {} {post} {state}\n",
        owner.pid, owner.since, taken.pre
    );
    fs::create_dir_all("/run/solanum")
        .and_then(|()| files::install(Path::new(TAKEN), text.as_bytes(), 0o644))
        .map_err(|error| t("Can't write %s: %s", &[&TAKEN, &error]))
}

pub fn steps_back(line: &str) -> bool {
    line == STEPS_BACK || line == STEPPED_BACK
}

fn ours() -> bool {
    let text = fs::read_to_string(DEFAULTS).unwrap_or_default();
    text.lines().any(steps_back) && value(&text, SWITCH) != Some("yes") && list::configured(ROOT)
}

fn words(automatic: bool) -> &'static str {
    match automatic {
        true => UPDATE,
        false => PROGRAMS,
    }
}

fn create(args: &[&str]) -> Result<u32, String> {
    let mut all = vec!["create", "--print-number", "--cleanup-algorithm", "number"];
    all.extend(args);
    let said = snapper(ROOT, &all)?;
    crate::number(said.trim())
        .ok_or_else(|| t("snapper didn't say which restore point it took", &[]))
}

fn close(pre: u32, description: &str) -> Result<u32, String> {
    let _ = snapper(ROOT, &["cleanup", "number"]);
    let pre = pre.to_string();
    let kind = ["--type", "post", "--pre-number", &pre];
    create(&[&kind[..], &["--description", description]].concat())
}

pub fn update(packages: &str) -> Result<u32, String> {
    let notes = format!("important=yes,packages={packages}");
    let words = ["--type", "pre", "--description", UPDATE];
    create(&[&words[..], &["--userdata", &notes]].concat())
}

pub fn before(hook: u32) -> Result<(), String> {
    if env::var_os(GIVEN).is_some() || !ours() {
        return Ok(());
    }
    let Some((owner, automatic)) = owner(hook) else {
        return Ok(());
    };
    if let Some(taken) = read().filter(|taken| taken.owner == owner) {
        return write(&Taken {
            open: true,
            ..taken
        });
    }
    let pre = create(&["--type", "pre", "--description", words(automatic)])?;
    write(&Taken {
        owner,
        pre,
        post: None,
        open: true,
    })
}

fn finish(number: &str) -> Result<(), String> {
    let points = list::points(ROOT)?;
    let pre = crate::number(number)
        .filter(|pre| {
            points
                .iter()
                .any(|at| at.number == *pre && at.kind == Kind::Pre)
        })
        .filter(|pre| points.iter().all(|at| at.pre != Some(*pre)));
    match pre {
        Some(pre) => close(pre, UPDATE).map(drop),
        None => Ok(()),
    }
}

pub fn after(hook: u32) -> Result<(), String> {
    if !ours() {
        return Ok(());
    }
    if let Ok(given) = env::var(GIVEN) {
        return finish(&given);
    }
    let Some((owner, automatic)) = owner(hook) else {
        return Ok(());
    };
    let Some(taken) = read().filter(|taken| taken.owner == owner && taken.open) else {
        return Ok(());
    };
    if let Some(old) = taken.post {
        let _ = snapper(ROOT, &["delete", &old.to_string()]);
    }
    let post = close(taken.pre, words(automatic))?;
    write(&Taken {
        post: Some(post),
        open: false,
        ..taken
    })
}
