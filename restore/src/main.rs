mod act;
mod home;
mod page;
mod show;
mod tell;

use std::env;
use std::io;
use std::process::ExitCode;

use solanum_common::events::{self, Event, Kind};
use solanum_common::words::{self, t};
use solanum_common::{log, print, run, tui};

const OPTIONS: [&str; 7] = [
    "--json", "--events", "--anyway", "--copy", "--tui", "--help", "-h",
];
const PROGRAM: &str = "solanum-restore";
const HELP: &str = "\
solanum-restore: the system as it was, to look at and to restore

Usage: solanum-restore [COMMAND]

  (no command)            open the restore points in Settings, or list them
  --tui                   open them in this terminal

Restore points
  list                    every one, newest first
  compare N               what restoring number N would change
  take [WORDS]            take one now, with a few words to know it by
  back N                  restore the system to number N; it asks first
  back                    the same, for the one the computer started from
  started                 the one the computer started from, if any
  delete N...             delete them
  delete @-DATE           delete a system that restoring left behind

Taken by themselves
  on, off                 one a day, and one around each change of packages
  keep                    how many of each are kept
  keep daily 7 weekly 4 monthly 1
                          keep that many
  setup                   set restore points up

After restoring
  waiting                 whether the computer has to restart first
  restart                 restart it

Your files in /home
  home list               when they were kept
  home files N [PATH]     the files kept at N
  home put-back N PATH    put one back as it was then
    --copy                put it beside the one that's there now
  home delete N...        delete them, to free the room of deleted files

For other programs
  --json                  list, compare, keep and waiting as JSON
  --events                what a change does as it goes, a line of JSON each";

fn split(all: Vec<String>) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut words, mut options, mut ended) = (Vec::new(), Vec::new(), false);
    for arg in all {
        if ended {
            words.push(arg);
        } else if arg == "--" {
            ended = true;
        } else if arg.starts_with('-') && arg.len() > 1 {
            if !OPTIONS.contains(&arg.as_str()) {
                return Err(arg);
            }
            options.push(arg);
        } else {
            words.push(arg);
        }
    }
    Ok((words, options))
}

fn misused(words: &[&str]) -> ExitCode {
    print::misused(PROGRAM, &t(HELP, &[]), words);
    ExitCode::from(2)
}

fn none() -> show::Done {
    if env::var_os("WAYLAND_DISPLAY").is_some() {
        match run::detach("solanum-settings", &["open", "restore"]) {
            Ok(()) => return Ok(ExitCode::SUCCESS),
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(t("Can't open Settings: %s", &[&error]));
            }
            Err(_) => {}
        }
    }
    match tui::usable() {
        true => page::run(),
        false => show::list(false),
    }
}

fn main() -> ExitCode {
    log::start(PROGRAM);
    words::start(PROGRAM);
    let (args, options) = match split(env::args().skip(1).collect()) {
        Ok(split) => split,
        Err(option) => return misused(&[&option]),
    };
    let has = |name: &str| options.iter().any(|option| option == name);
    if has("--help") || has("-h") {
        print::help(&t(HELP, &[]));
        return ExitCode::SUCCESS;
    }
    let (json, events) = (has("--json"), has("--events"));
    let (anyway, copy) = (has("--anyway"), has("--copy"));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let tui = has("--tui");
    let putting = words.get(..2) == Some(&["home", "put-back"][..]);
    let alone = words.is_empty() && options.len() == 1;
    if (anyway && words.first() != Some(&"back")) || (copy && !putting) || (tui && !alone) {
        return misused(&words);
    }
    let done = match words.as_slice() {
        [] if tui => page::run(),
        [] if !json && !events => none(),
        [] | ["list"] => show::list(json),
        ["compare", number] => show::compare(number, json, events),
        ["take", words @ ..] => act::take(words, events),
        ["back"] => match show::started() {
            Some(number) => act::back(&number.to_string(), anyway, events),
            None => return misused(&words),
        },
        ["back", number] => act::back(number, anyway, events),
        ["delete", name] if name.starts_with("@-") => act::helper("delete-old", &[name], events),
        ["delete", numbers @ ..] if !numbers.is_empty() => act::helper("delete", numbers, events),
        ["keep"] => show::kept(json),
        ["keep", counts @ ..] => match act::counts(counts) {
            Some(asked) => act::keep(asked, events),
            None => return misused(&words),
        },
        [on @ ("on" | "off")] => act::helper("switch", &[on], events),
        ["setup"] => act::helper("setup", &[], events),
        ["waiting"] => show::waiting(json),
        ["started"] => show::here(json),
        ["restart"] => act::restart(),
        ["home", "list"] => home::list(json),
        ["home", "files", number] => home::files(number, "", json),
        ["home", "files", number, path] => home::files(number, path, json),
        ["home", "put-back", number, path] => home::put_back(number, path, copy),
        ["home", "delete", numbers @ ..] if !numbers.is_empty() => {
            act::helper("home-delete", numbers, events)
        }
        ["packages", when @ ("before" | "after"), hook] => act::packages(when, hook),
        ["bar"] => tell::bar(),
        ["notice"] => tell::notice(),
        _ => return misused(&words),
    };
    match done {
        Ok(code) => code,
        Err(why) if events => {
            events::send(&Event::new(Kind::Fail, &why));
            ExitCode::FAILURE
        }
        Err(why) => {
            eprintln!("solanum-restore: {why}");
            ExitCode::FAILURE
        }
    }
}
