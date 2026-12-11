use std::path::Path;
use std::process::ExitCode;

use restore_points::compare::{self, Tally};
use restore_points::kernel;
use restore_points::layout::{self, Layout};
use restore_points::list::{self, ROOT, Row};
use restore_points::swap;
use serde_json::json;
use solanum_common::events::{self, Event, Kind};
use solanum_common::words::t;

pub type Done = Result<ExitCode, String>;

pub fn number(text: &str) -> Result<u32, String> {
    restore_points::number(text).ok_or_else(|| t("%s isn't a restore point's number", &[&text]))
}

pub fn rows() -> Result<Vec<Row>, String> {
    Layout::read()?;
    if !list::configured(ROOT) {
        return Err(t("Restore points aren't set up", &[]));
    }
    let mut rows = list::rows(&list::points(ROOT)?);
    rows.reverse();
    Ok(rows)
}

pub fn restart() -> Option<String> {
    Some(match layout::restart_first()? {
        Some(number) => t("Restart to use restore point %d", &[&number]),
        None => t("Restart to finish going back to a restore point", &[]),
    })
}

pub fn list(json: bool) -> Done {
    let rows = rows()?;
    let went_back = layout::went_back();
    let restart = restart();
    if json {
        let points: Vec<_> = rows
            .iter()
            .map(|row| {
                json!({"number": row.number, "after": row.after, "date": row.date,
                    "kind": row.why.word(), "label": row.label(), "packages": row.packages})
            })
            .collect();
        let restarts = restart.is_some();
        println!(
            "{}",
            json!({"went_back": went_back, "restart": restarts, "points": points})
        );
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(words) = restart {
        println!("{words}");
    }
    if rows.is_empty() {
        println!("{}", t("There are no restore points yet", &[]));
    }
    for row in &rows {
        println!("{}", row.line());
    }
    Ok(ExitCode::SUCCESS)
}

pub fn kept(layout: &Layout) -> String {
    let mut words = match layout.home_apart {
        true => t("Going back keeps your files in /home as they are.", &[]),
        false => t("Going back also takes /home back to that point.", &[]),
    };
    if layout.logs_apart {
        words = format!(
            "{words} {}",
            t("The logs in /var/log stay as they are.", &[])
        );
    }
    words
}

pub struct Comparison {
    pub tally: Tally,
    pub kernel: Option<String>,
    pub kept: String,
}

pub fn comparison(number: u32) -> Result<Comparison, String> {
    let layout = Layout::read()?;
    let tally = compare::compare(number)?;
    let kernel = match layout.boot_apart {
        true => kernel::check(Path::new("/boot"), &swap::point(number)).words(number),
        false => None,
    };
    let kept = kept(&layout);
    Ok(Comparison {
        tally,
        kernel,
        kept,
    })
}

impl Comparison {
    pub fn lines(&self) -> Vec<String> {
        let mut lines = self.tally.lines();
        lines.extend(self.kernel.clone());
        lines.push(self.kept.clone());
        lines
    }
}

pub fn compare(text: &str, json: bool, events: bool) -> Done {
    let number = number(text)?;
    if events {
        let busy = t("Comparing restore point %d with today", &[&number]);
        events::send(&Event::new(Kind::Busy, &busy));
    }
    let seen = comparison(number)?;
    if json {
        let tally = &seen.tally;
        let folders: Vec<_> = tally
            .folders
            .iter()
            .map(|(folder, count)| json!({"folder": folder, "count": count}))
            .collect();
        println!(
            "{}",
            json!({"number": number, "added": tally.added, "removed": tally.removed,
                "changed": tally.changed, "folders": folders, "kernel": seen.kernel, "kept": seen.kept})
        );
    } else if events {
        for line in seen.lines() {
            events::send(&Event::new(Kind::Text, &line));
        }
        events::send(&Event::new(Kind::Done, &t("Compared", &[])));
    } else {
        seen.lines().iter().for_each(|line| println!("{line}"));
    }
    Ok(ExitCode::SUCCESS)
}
