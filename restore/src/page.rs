use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::thread::{self, JoinHandle};

use restore_points::compare::Comparison;
use restore_points::{label, old};
use solanum_common::events::Event;
use solanum_common::privilege::{self, PKEXEC, Root};
use solanum_common::status::Status;
use solanum_common::tui::{self, Page, Row, Screen};
use solanum_common::words::t;

use crate::act;
use crate::show::{self, Done};

fn follow(screen: &mut Screen, root: Root, title: &str) {
    if let Err(error) = screen.follow_root(title, root) {
        screen.told(
            Status::Fail,
            &t("Can't start restore-helper: %s", &[&error]),
        );
    }
}

fn caught(mut stream: UnixStream) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut said = Vec::new();
        let _ = stream.read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    })
}

fn asked(screen: &mut Screen, number: u32) -> Result<Comparison, String> {
    let failed = |error: io::Error| t("Can't start restore-helper: %s", &[&error]);
    let (said, out) = UnixStream::pair().map_err(failed)?;
    let (errors, err) = UnixStream::pair().map_err(failed)?;
    let terminal = File::from(io::stdout().as_fd().try_clone_to_owned().map_err(failed)?);
    let busy = format!(
        "\n{}\n\n",
        t("Comparing restore point %d with today", &[&number])
    );
    let mut command = Command::new(PKEXEC);
    command
        .arg(privilege::root("restore").path())
        .args(["back", "compare", &number.to_string()])
        .stdin(Stdio::null())
        .stdout(OwnedFd::from(out))
        .stderr(OwnedFd::from(err));
    unsafe {
        command.pre_exec(move || {
            let _ = (&terminal).write_all(busy.as_bytes());
            Ok(())
        });
    }
    let (said, errors) = (caught(said), caught(errors));
    let ran = screen.hand(&mut command);
    drop(command);
    let said = said.join().unwrap_or_default();
    let errors = errors.join().unwrap_or_default();
    let code = ran.map_err(failed)?.code();
    show::understood(said.lines().filter_map(Event::parse), code, &errors)
}

fn take(screen: &mut Screen) {
    let title = t("Words for the new restore point", &[]);
    let empty = t("They say what it was before. They can stay empty.", &[]);
    let Ok(Some(words)) = screen.input_as(&title, &[&empty], "", &t("take it", &[])) else {
        return;
    };
    let words = words.trim();
    if let Err(why) = act::fits(words) {
        screen.told(Status::Fail, &why);
        return;
    }
    let args: &[&str] = if words.is_empty() { &[] } else { &[words] };
    let root = privilege::root("restore").verb("take", args);
    follow(screen, root, &t("Taking a restore point", &[]));
}

fn named(number: u32, what: &str) -> String {
    match show::started_row() {
        Some((at, Some(row))) if at == number => {
            format!("{}  {}", label::short(&row.date), row.label())
        }
        _ => what.to_string(),
    }
}

fn go(screen: &mut Screen, number: u32, what: &str, seen: Option<&Comparison>) {
    let later = t("Not now", &[]);
    let risk = seen.and_then(|seen| seen.kernel.as_deref());
    if let Some(risk) = risk {
        let title = t("Restore point %d", &[&number]);
        let crucial = t(
            "This is crucial: %s Restoring it anyway means you accept that risk.",
            &[&risk],
        );
        let yes = t("Restore it anyway", &[]);
        let sure = screen.confirm_or(&title, &[&crucial], &yes, &later);
        if !sure.unwrap_or(false) {
            screen.notice(&t("Nothing changed", &[]));
            return;
        }
    }
    let ask = match risk {
        Some(_) => t("Restore the system to point %d anyway?", &[&number]),
        None => t("Restore the system to point %d?", &[&number]),
    };
    let kept = seen.map_or_else(
        || t("Nobody could compare it with today.", &[]),
        |seen| seen.kept.clone(),
    );
    let (point, then) = (named(number, what), t("Type %d to restore it.", &[&number]));
    let mut lines = vec![point.as_str(), ""];
    let accounts = seen.into_iter().flat_map(|seen| &seen.accounts);
    lines.extend(accounts.map(String::as_str));
    lines.extend([kept.as_str(), then.as_str()]);
    let typed = screen.input_or(&ask, &lines, "", [&t("restore it", &[]), &later]);
    if !matches!(typed, Ok(Some(text)) if text.trim() == number.to_string()) {
        screen.notice(&t("Nothing changed", &[]));
        return;
    }
    let title = t("Restoring the system to point %d", &[&number]);
    follow(screen, act::going(number, risk.is_some()), &title);
}

fn open(screen: &mut Screen, number: u32, what: &str) {
    let seen = show::compared(number, |number| asked(screen, number));
    let compared = match &seen {
        Ok(seen) => seen.lines(),
        Err(why) => vec![why.clone()],
    };
    let mut lines = vec![what, ""];
    lines.extend(compared.iter().map(String::as_str));
    let (back, delete) = (t("Restore it", &[]), t("Delete it", &[]));
    let title = t("Restore point %d", &[&number]);
    let both = [back.as_str(), delete.as_str()];
    let choices = match show::started() == Some(number) {
        true => &both[..1],
        false => &both[..],
    };
    let Ok(Some(picked)) = screen.choose_or(&title, &lines, choices, &t("Not now", &[])) else {
        return;
    };
    if picked == back {
        go(screen, number, what, seen.as_ref().ok());
    } else if picked == delete {
        let ask = t("Delete restore point %d?", &[&number]);
        let gone = t("It can't be undone.", &[]);
        let sure = screen.confirm_or(&ask, &[what, "", &gone], &delete, &t("Keep it", &[]));
        if !sure.unwrap_or(false) {
            return;
        }
        let title = t("Deleting restore point %d", &[&number]);
        let root = privilege::root("restore").verb("delete", &[&number.to_string()]);
        follow(screen, root, &title);
    }
}

fn forget(screen: &mut Screen, name: &str) {
    let title = t("The system before you restored", &[]);
    let what = t(
        "%s holds the system as it was before you restored a point.",
        &[&name],
    );
    let frees = t("Deleting it frees its room, and can't be undone.", &[]);
    let delete = t("Delete it", &[]);
    let sure = screen.confirm_or(&title, &[&what, &frees], &delete, &t("Keep it", &[]));
    if sure.unwrap_or(false) {
        let root = privilege::root("restore").verb("delete-old", &[name]);
        follow(screen, root, &t("Deleting %s", &[&name]));
    }
}

fn restart(screen: &mut Screen) {
    let ask = t("Restart the computer now?", &[]);
    let save = t("Save your work first.", &[]);
    let yes = t("Restart now", &[]);
    if screen.confirm(&ask, &[&save], &yes).unwrap_or(false) {
        if let Err(why) = act::restart() {
            screen.told(Status::Fail, &why);
        }
    }
}

fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(words) = show::restart() {
        let row = Row::button(&words, &t("Restart", &[])).status(Some(Status::Warn));
        rows.push(row.on_change(|_, screen| restart(screen)));
        rows.push(Row::heading(""));
    }
    if let (Some(number), Some(words)) = (show::started(), show::started_words()) {
        let help = "It's the system as it was then, and can't be changed. Restore it, and it's your system from the next start on";
        let row = Row::button(&words, &t("Restore it", &[])).help(&t(help, &[]));
        rows.push(row.on_change(move |_, screen| open(screen, number, &words)));
        rows.push(Row::heading(""));
    }
    match show::rows() {
        Err(why) => rows.push(Row::note(&why, "").status(Some(Status::Warn))),
        Ok(points) if points.is_empty() => {
            rows.push(Row::note(&t("There are no restore points yet", &[]), ""))
        }
        Ok(points) => {
            let digits = show::digits(&points);
            for point in points {
                let (number, date) = (point.number, label::short(&point.date));
                let what = format!("{date}  {}", point.label());
                let row = Row::opens(&point.name(digits)).detail(&date);
                rows.push(row.on_change(move |_, screen| open(screen, number, &what)));
            }
        }
    }
    let olds = old::read();
    if !olds.is_empty() {
        rows.push(Row::heading(&t("Old systems", &[])));
    }
    for old in olds.into_iter().rev() {
        let row = Row::opens(&t("The system before you restored", &[]));
        let row = row.detail(&label::short(&old.date));
        rows.push(row.on_change(move |_, screen| forget(screen, &old.name)));
    }
    rows
}

pub fn run() -> Done {
    let about = "The system as it was before each update, once a day, and when you took one";
    let page = Page::new(&t("Restore points", &[]))
        .about(&t(about, &[]))
        .fill(rows)
        .key('t', &t("take a restore point", &[]), take);
    tui::run(page).map_err(|error| t("The screen didn't work: %s", &[&error]))?;
    Ok(ExitCode::SUCCESS)
}
