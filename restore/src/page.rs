use std::process::ExitCode;

use restore_points::old;
use solanum_common::privilege::{self, Root};
use solanum_common::tui::{self, Page, Row, Screen};
use solanum_common::words::t;

use crate::act;
use crate::show::{self, Done};

fn follow(screen: &mut Screen, root: Root, title: &str) {
    match root.run() {
        Ok(events) => {
            let _ = screen.follow(title, events);
        }
        Err(error) => screen.notice(&t("Can't start restore-helper: %s", &[&error])),
    }
}

fn take(screen: &mut Screen) {
    let Ok(Some(words)) = screen.input(&t("Words for the new restore point", &[]), "") else {
        return;
    };
    let words = words.trim();
    if let Err(why) = act::fits(words) {
        screen.notice(&why);
        return;
    }
    let args: &[&str] = if words.is_empty() { &[] } else { &[words] };
    let root = privilege::root("restore").verb("take", args);
    follow(screen, root, &t("Taking a restore point", &[]));
}

fn go(screen: &mut Screen, number: u32, risk: Option<&str>) {
    if let Some(risk) = risk {
        let title = t("Restore point %d", &[&number]);
        let crucial = t(
            "This is crucial: %s Going back anyway means you accept that risk.",
            &[&risk],
        );
        let yes = t("Go back to it anyway", &[]);
        if !screen.confirm(&title, &[&crucial], &yes).unwrap_or(false) {
            screen.notice(&t("Nothing changed", &[]));
            return;
        }
    }
    let ask = match risk {
        Some(_) => t(
            "To go back to restore point %d anyway, type %d",
            &[&number, &number],
        ),
        None => t(
            "To go back to restore point %d, type %d",
            &[&number, &number],
        ),
    };
    let typed = screen.input(&ask, "");
    if !matches!(typed, Ok(Some(text)) if text.trim() == number.to_string()) {
        screen.notice(&t("Nothing changed", &[]));
        return;
    }
    let verb = if risk.is_some() { "anyway" } else { "to" };
    let title = t("Going back to restore point %d", &[&number]);
    let root = privilege::root("restore").action("back");
    follow(screen, root.verb(verb, &[&number.to_string()]), &title);
}

fn open(screen: &mut Screen, number: u32) {
    let (lines, kernel) = match show::comparison(number) {
        Ok(seen) => (seen.lines(), seen.kernel),
        Err(why) => (vec![why], None),
    };
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (back, delete) = (t("Go back to it", &[]), t("Delete it", &[]));
    let title = t("Restore point %d", &[&number]);
    let Ok(Some(picked)) = screen.choose(&title, &lines, &[&back, &delete]) else {
        return;
    };
    if picked == back {
        go(screen, number, kernel.as_deref());
    } else if picked == delete && screen.confirm(&title, &lines, &delete).unwrap_or(false) {
        let title = t("Deleting restore point %d", &[&number]);
        let root = privilege::root("restore").verb("delete", &[&number.to_string()]);
        follow(screen, root, &title);
    }
}

fn forget(screen: &mut Screen, name: &str) {
    let title = t("The system before you went back", &[]);
    let line = t(
        "%s holds the system as it was before you went back. Deleting it frees its room, and can't be undone.",
        &[&name],
    );
    let delete = t("Delete it", &[]);
    if screen.confirm(&title, &[&line], &delete).unwrap_or(false) {
        let root = privilege::root("restore").verb("delete-old", &[name]);
        follow(screen, root, &t("Deleting %s", &[&name]));
    }
}

fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    let heading = t("Restore points", &[]);
    if let Some(words) = show::restart() {
        rows.push(Row::note(&t("Restart", &[]), &words));
    }
    match show::rows() {
        Err(why) => rows.push(Row::note(&heading, &why)),
        Ok(points) if points.is_empty() => rows.push(Row::note(
            &heading,
            &t("There are no restore points yet", &[]),
        )),
        Ok(points) => {
            for point in points {
                let number = point.number;
                let row = Row::button(&point.line(), &t("Open", &[]));
                rows.push(row.on_change(move |_, screen| open(screen, number)));
            }
        }
    }
    for old in old::read().into_iter().rev() {
        let row = Row::button(&show::old_line(&old), &t("Open", &[]));
        rows.push(row.on_change(move |_, screen| forget(screen, &old.name)));
    }
    rows
}

pub fn run() -> Done {
    let page = Page::new(&t("Restore points", &[])).fill(rows).key(
        't',
        &t("take a restore point", &[]),
        take,
    );
    tui::run(page).map_err(|error| t("The screen didn't work: %s", &[&error]))?;
    Ok(ExitCode::SUCCESS)
}
