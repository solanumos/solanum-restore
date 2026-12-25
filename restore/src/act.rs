use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use restore_points::around;
use restore_points::compare;
use restore_points::list::{self, COUNTS};
use solanum_common::events::{self, Answer, Ending, Event, Kind};
use solanum_common::print::{self, Told};
use solanum_common::privilege::{self, DISMISSED, NOT_ALLOWED, Root};
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::show::{self, Done};

fn code(ending: &Ending) -> ExitCode {
    match ending.code {
        Some(0) if ending.ok() => ExitCode::SUCCESS,
        Some(code @ 1..=255) => ExitCode::from(code as u8),
        _ => ExitCode::FAILURE,
    }
}

fn print(event: &Event) {
    match event.kind {
        Kind::Fail | Kind::Warn => eprintln!("{}", event.text),
        Kind::Progress | Kind::Log => {}
        _ => println!("{}", event.text),
    }
}

pub fn helper(verb: &str, args: &[&str], events: bool) -> Done {
    run(privilege::root("restore").verb(verb, args), events)
}

pub fn packages(when: &str, hook: &str) -> Done {
    let hook = hook.parse().unwrap_or(0);
    match when {
        "before" => around::before(hook)?,
        _ => around::after(hook)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn run(root: Root, events: bool) -> Done {
    let started = root
        .run()
        .map_err(|error| t("Can't start restore-helper: %s", &[&error]))?;
    if events {
        return Ok(match events::relay(started) {
            Ok(()) => ExitCode::SUCCESS,
            Err(ending) => code(&ending),
        });
    }
    let mut started = started;
    let mut told = Told::new();
    for event in started.by_ref() {
        if !told.heard(&event) {
            print(&event);
        }
    }
    let ending = started.end();
    told.end(ending.ok());
    if !ending.ok() {
        match ending.code {
            Some(DISMISSED | NOT_ALLOWED) => {
                eprintln!("{}", t("No password was given, so nothing changed", &[]))
            }
            _ if !ending.errors.trim().is_empty() => eprintln!("{}", ending.errors.trim()),
            _ => {}
        }
    }
    Ok(code(&ending))
}

pub fn restart() -> Done {
    if show::restart().is_none() {
        return Err(t("Nothing waits for a restart", &[]));
    }
    let output = Limit::secs(60)
        .english()
        .capture("systemctl", &["reboot"])
        .map_err(|error| t("Can't run systemctl: %s", &[&error]))?;
    match output.ok() {
        true => Ok(ExitCode::SUCCESS),
        false => Err(t(
            "The computer didn't restart: %s",
            &[&output.errors().trim()],
        )),
    }
}

pub fn fits(words: &str) -> Result<(), String> {
    let marks = |letter: char| matches!(letter, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    if words.chars().count() > 80 {
        return Err(t("Words for a restore point take at most 80 letters", &[]));
    }
    if words.starts_with('-') {
        return Err(t("Words for a restore point can't start with -", &[]));
    }
    if words
        .chars()
        .any(|letter| letter.is_control() || marks(letter))
    {
        return Err(t(
            "Words for a restore point can't hold control characters or direction marks",
            &[],
        ));
    }
    Ok(())
}

pub fn take(words: &[&str], events: bool) -> Done {
    let words = words.join(" ");
    let words = words.trim();
    if words.is_empty() {
        return helper("take", &[], events);
    }
    fits(words)?;
    helper("take", &[words], events)
}

pub fn counts(words: &[&str]) -> Option<[Option<String>; 3]> {
    let mut asked = [None, None, None];
    for pair in words.chunks(2) {
        let [name, count] = pair else {
            return None;
        };
        let at = COUNTS.iter().position(|each| each == name)?;
        let digits = (1..=3).contains(&count.len()) && count.bytes().all(|b| b.is_ascii_digit());
        if !digits || asked[at].replace(count.to_string()).is_some() {
            return None;
        }
    }
    Some(asked)
}

fn none(events: bool) -> bool {
    let ask = t(
        "Keep no automatic restore points? The daily, weekly and monthly ones there are get deleted, and that can't be undone. The ones around updates stay.",
        &[],
    );
    if events {
        let yes = t("Keep none", &[]);
        let asked = Event::new(Kind::Choose, &ask).with(&[&yes]);
        return events::ask(&asked.or(&t("Keep them", &[]))) == Answer::Given(yes);
    }
    let how = t(
        "To keep none, type 0 and press Enter. Anything else leaves it as it is.",
        &[],
    );
    typed(&[ask], &how, events).trim() == "0"
}

pub fn keep(asked: [Option<String>; 3], events: bool) -> Done {
    let now = match (list::kept(), asked.iter().all(Option::is_some)) {
        (Ok(kept), _) => kept.counts,
        (Err(_), true) => [None; 3],
        (Err(why), false) => return Err(why),
    };
    let mut args = Vec::new();
    for ((name, asked), now) in COUNTS.into_iter().zip(asked).zip(now) {
        let count = asked
            .or_else(|| now.map(|now| now.to_string()))
            .ok_or_else(|| {
                t(
                    "Can't read how many %s restore points are kept, so nothing changed",
                    &[&name],
                )
            })?;
        args.push(name.to_string());
        args.push(count);
    }
    let ends = args
        .iter()
        .skip(1)
        .step_by(2)
        .all(|count| count.parse() == Ok(0));
    if ends && now != [Some(0); 3] && !none(events) {
        return Ok(unchanged(events));
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    helper("keep", &args, events)
}

fn tell(lines: &[String], events: bool) {
    for line in lines {
        match events {
            true => events::send(&Event::new(Kind::Text, line)),
            false => print::line(0, line),
        }
    }
}

fn typed(lines: &[String], ask: &str, events: bool) -> String {
    tell(lines, events);
    if events {
        let asked = Event::new(Kind::Input, ask).or(&t("Not now", &[]));
        return match events::ask(&asked) {
            Answer::Given(text) => text,
            Answer::Stopped => String::new(),
        };
    }
    print!("{ask} ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().lock().read_line(&mut line);
    line
}

fn accepted(number: u32, risk: &str) -> bool {
    let ask = t(
        "Restore point %d anyway? This is crucial: %s Restoring it means you accept that risk.",
        &[&number, &risk],
    );
    let yes = t("Restore it anyway", &[]);
    let asked = Event::new(Kind::Choose, &ask).with(&[&yes]);
    events::ask(&asked.or(&t("Not now", &[]))) == Answer::Given(yes)
}

fn unchanged(events: bool) -> ExitCode {
    let kept = t("Nothing changed", &[]);
    match events {
        true => events::send(&Event::new(Kind::Skip, &kept)),
        false => println!("{kept}"),
    }
    ExitCode::FAILURE
}

pub fn going(number: u32, anyway: bool) -> Root {
    let (root, number) = (privilege::root("restore"), number.to_string());
    match anyway {
        true => root.verb("anyway", &[&number]),
        false => root.action("back").verb("to", &[&number]),
    }
}

pub fn back(text: &str, anyway: bool, events: bool) -> Done {
    let number = show::number(text)?;
    compare::exists(number)?;
    if events {
        let words = t("Comparing restore point %d with today", &[&number]);
        events::send(&Event::new(Kind::Busy, &words));
    }
    let seen = show::comparison(number);
    let mut lines = match &seen {
        Ok(seen) if events => seen.window(),
        Ok(seen) => seen.lines(),
        Err(why) => vec![why.clone()],
    };
    let risk = seen.as_ref().ok().and_then(|seen| seen.kernel.as_deref());
    if let Some(risk) = risk.filter(|_| !anyway) {
        tell(&lines, events);
        if !events {
            return Err(t(
                "Restore point %d may not start as it is, so restoring it needs solanum-restore back %d --anyway. Nothing changed.",
                &[&number, &number],
            ));
        }
        if !accepted(number, risk) {
            return Ok(unchanged(events));
        }
        lines.clear();
    } else if anyway {
        lines.push(match risk {
            Some(risk) => t(
                "This is crucial: %s Restoring it anyway means you accept that risk.",
                &[&risk],
            ),
            None => t(
                "This is crucial. Restoring it anyway means you accept the risks.",
                &[],
            ),
        });
    }
    let unknown = t("Nobody could compare it with today.", &[]);
    let kept = seen.as_ref().map_or(&unknown, |seen| &seen.kept);
    let ask = match events {
        true => t(
            "Restore the system to point %d? %s Type %d to restore it.",
            &[&number, kept, &number],
        ),
        false => t(
            "To restore the system to point %d, type %d and press Enter. Anything else leaves it as it is.",
            &[&number, &number],
        ),
    };
    if typed(&lines, &ask, events).trim() != number.to_string() {
        return Ok(unchanged(events));
    }
    run(going(number, anyway || risk.is_some()), events)
}
