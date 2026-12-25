use std::process::ExitCode;

use restore_points::compare::{self, Comparison};
use restore_points::label;
use restore_points::layout::{self, Layout};
use restore_points::list::{self, ROOT, Row};
use restore_points::old::{self, Old};
use serde_json::json;
use solanum_common::events::{self, Event, Kind};
use solanum_common::print;
use solanum_common::privilege::{self, DISMISSED, NOT_ALLOWED};
use solanum_common::status::Status;
use solanum_common::words::t;

pub type Done = Result<ExitCode, String>;

pub fn number(text: &str) -> Result<u32, String> {
    restore_points::number(text).ok_or_else(|| t("%s isn't a restore point's number", &[&text]))
}

fn unset() -> String {
    t(
        "Restore points aren't set up. solanum-restore setup sets them up, or says why it can't.",
        &[],
    )
}

pub fn rows() -> Result<Vec<Row>, String> {
    Layout::read()?;
    if !list::configured(ROOT) {
        return Err(unset());
    }
    let mut rows = list::rows(&list::points(ROOT)?);
    rows.reverse();
    Ok(rows)
}

pub fn kept(json: bool) -> Done {
    if !list::configured(ROOT) {
        return Err(unset());
    }
    let kept = list::kept()?;
    let [daily, weekly, monthly] = kept.counts;
    if json {
        println!(
            "{}",
            json!({"on": kept.on, "daily": daily, "weekly": weekly, "monthly": monthly})
        );
        return Ok(ExitCode::SUCCESS);
    }
    let on = match kept.on {
        true => t("Restore points are on", &[]),
        false => t("Restore points are off", &[]),
    };
    println!("{on}");
    let shown =
        |count: Option<u32>| count.map_or_else(|| t("unknown", &[]), |count| count.to_string());
    println!(
        "{}",
        t(
            "Automatic ones kept: %s daily, %s weekly and %s monthly",
            &[&shown(daily), &shown(weekly), &shown(monthly)]
        )
    );
    Ok(ExitCode::SUCCESS)
}

pub fn waiting(json: bool) -> Done {
    let unset = Layout::read().is_ok() && !list::configured(ROOT);
    let found = match restart() {
        Some(words) => Some(("restart", words)),
        None if unset => Some(("setup", t("Restore points aren't set up yet", &[]))),
        None => None,
    };
    if json {
        let all: Vec<_> = found
            .iter()
            .map(|(id, label)| json!({"id": id, "label": label}))
            .collect();
        println!("{}", json!(all));
    } else if let Some((_, words)) = found {
        println!("{words}");
    }
    Ok(ExitCode::SUCCESS)
}

pub fn restart() -> Option<String> {
    Some(match layout::restart_first()? {
        Some(number) => {
            let words = t("Restart to finish restoring point %d", &[&number]);
            match layout::kernel_note() {
                Some(note) => format!("{words}. {note}"),
                None => words,
            }
        }
        None => t("Restart to finish restoring an earlier point", &[]),
    })
}

pub fn started() -> Option<u32> {
    let number = Layout::read().ok()?.started()?;
    layout::restart_first().is_none().then_some(number)
}

pub fn started_row() -> Option<(u32, Option<Row>)> {
    let number = started()?;
    let mut points = list::points(ROOT).unwrap_or_default();
    points.retain(|point| point.number == number);
    Some((number, list::rows(&points).pop()))
}

pub fn started_words() -> Option<String> {
    let (number, row) = started_row()?;
    Some(match row {
        Some(row) => t(
            "You started from restore point %d, of %s",
            &[&number, &label::short(&row.date)],
        ),
        None => t("You started from restore point %d", &[&number]),
    })
}

fn started_line() -> Option<String> {
    let back = t(
        "It can't be changed. solanum-restore back makes it your system for good",
        &[],
    );
    started_words().map(|words| format!("{words}. {back}"))
}

pub fn here(json: bool) -> Done {
    if !json {
        started_line().iter().for_each(|line| println!("{line}"));
        return Ok(ExitCode::SUCCESS);
    }
    let all: Vec<_> = started_row()
        .iter()
        .map(|(number, row)| {
            let words = row.as_ref().map(Row::label);
            let when = row.as_ref().map(|row| label::short(&row.date));
            let words = words.unwrap_or_else(|| t("Restore point %d", &[number]));
            json!({"id": number, "label": words, "when": when})
        })
        .collect();
    println!("{}", json!(all));
    Ok(ExitCode::SUCCESS)
}

pub fn digits(rows: &[Row]) -> usize {
    let numbers = rows.iter().map(|row| row.number.to_string().len());
    numbers.max().unwrap_or(1)
}

pub fn old_line(old: &Old, digits: usize) -> String {
    let before = t("The system before you restored", &[]);
    let date = label::short(&old.date);
    format!("{:>digits$}  {date}  {before}: {}", "", old.name)
}

pub fn list(json: bool) -> Done {
    let rows = rows()?;
    let went_back = layout::went_back();
    let restart = restart();
    let olds = old::read();
    let before = t("The system before you restored", &[]);
    if json {
        let points: Vec<_> = rows
            .iter()
            .map(|row| {
                json!({"number": row.number, "name": t("Point %d", &[&row.number]), "after": row.after, "date": row.date,
                    "when": label::short(&row.date), "kind": row.why.word(),
                    "label": row.label(), "packages": row.packages})
            })
            .collect();
        let olds: Vec<_> = olds
            .iter()
            .map(|old| {
                json!({"name": old.name, "date": old.date,
                    "when": label::short(&old.date), "label": before})
            })
            .collect();
        let restarts = restart.is_some();
        println!(
            "{}",
            json!({"went_back": went_back, "restart": restarts, "points": points, "old_systems": olds})
        );
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(words) = restart {
        match print::lit() {
            true => print::marked(Status::Warn, &words),
            false => println!("{words}"),
        }
    }
    if let Some(line) = started_line() {
        println!("{line}");
    }
    if rows.is_empty() {
        println!("{}", t("There are no restore points yet", &[]));
    }
    let digits = digits(&rows);
    for row in &rows {
        println!("{}", row.line(digits));
    }
    for old in olds.iter().rev() {
        println!("{}", old_line(old, digits));
    }
    Ok(ExitCode::SUCCESS)
}

pub fn understood(
    said: impl Iterator<Item = Event>,
    code: Option<i32>,
    errors: &str,
) -> Result<Comparison, String> {
    let (mut seen, mut failed) = (None, None);
    for event in said {
        match event.kind {
            Kind::Text => {
                let value = serde_json::from_str(&event.text).ok();
                seen = value.as_ref().and_then(Comparison::parse);
            }
            Kind::Fail => failed = Some(event.text),
            _ => {}
        }
    }
    if let Some(seen) = seen {
        return Ok(seen);
    }
    Err(match (failed, code) {
        (Some(why), _) => why,
        (None, Some(DISMISSED | NOT_ALLOWED)) => {
            t("Comparing with today needs an administrator", &[])
        }
        (None, _) => t("restore-helper didn't compare: %s", &[&errors.trim()]),
    })
}

fn helped(number: u32) -> Result<Comparison, String> {
    let mut events = privilege::root("restore")
        .action("back")
        .verb("compare", &[&number.to_string()])
        .run()
        .map_err(|error| t("Can't start restore-helper: %s", &[&error]))?;
    let said: Vec<Event> = events.by_ref().collect();
    let ending = events.end();
    understood(said.into_iter(), ending.code, &ending.errors)
}

pub fn compared(
    number: u32,
    helped: impl FnOnce(u32) -> Result<Comparison, String>,
) -> Result<Comparison, String> {
    if restore_points::root() {
        return compare::comparison(number);
    }
    compare::exists(number)?;
    helped(number).or_else(|why| compare::with(number, Err(why)))
}

pub fn comparison(number: u32) -> Result<Comparison, String> {
    compared(number, helped)
}

pub fn compare(text: &str, json: bool, events: bool) -> Done {
    let number = number(text)?;
    if events {
        let busy = t("Comparing restore point %d with today", &[&number]);
        events::send(&Event::new(Kind::Busy, &busy));
    }
    let seen = comparison(number)?;
    let code = match seen.tally.is_ok() {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    };
    if json {
        println!("{}", seen.json());
    } else if events {
        for line in seen.window() {
            events::send(&Event::new(Kind::Text, &line));
        }
        events::send(&Event::new(Kind::Done, &t("Compared", &[])));
    } else {
        seen.lines().iter().for_each(|line| print::line(0, line));
    }
    Ok(code)
}
