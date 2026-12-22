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
use solanum_common::{run, tui};

const OPTIONS: [&str; 7] = [
    "--json", "--events", "--anyway", "--copy", "--tui", "--help", "-h",
];
const USAGE: &str = "usage: solanum-restore [COMMAND] [--json] [--events]
  (no command)                       open the restore points in Settings
  --tui                              open them in this terminal
  list                               every restore point, newest first
  compare N                          what restoring point N would change
  take [WORDS]                       take one now, with a few words to know it by
  back N [--anyway]                  restore the system to point N; it asks first
  delete N…                          delete restore points
  delete @-OLD                       delete a system kept by restoring
  keep [daily N] [weekly N] [monthly N]
                                     how many of each are kept
  on, off                            take them by themselves, or not
  setup                              set them up
  waiting, restart                   whether a restart is needed, and restart
  home list                          when files in /home were kept
  home files N [PATH]                the files kept at N
  home put-back N [--copy] [--] PATH put one back";

fn split(all: Vec<String>) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut words, mut options, mut ended) = (Vec::new(), Vec::new(), false);
    for arg in all {
        if ended {
            words.push(arg);
        } else if arg == "--" {
            ended = true;
        } else if arg.starts_with('-') && arg.len() > 1 {
            if !OPTIONS.contains(&arg.as_str()) {
                return Err(t("solanum-restore has no option %s", &[&arg]));
            }
            options.push(arg);
        } else {
            words.push(arg);
        }
    }
    Ok((words, options))
}

fn usage() -> ExitCode {
    eprintln!("{}", t(USAGE, &[]));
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
    words::start("solanum-restore");
    let (args, options) = match split(env::args().skip(1).collect()) {
        Ok(split) => split,
        Err(why) => {
            eprintln!("solanum-restore: {why}");
            return usage();
        }
    };
    let has = |name: &str| options.iter().any(|option| option == name);
    if has("--help") || has("-h") {
        println!("{}", t(USAGE, &[]));
        return ExitCode::SUCCESS;
    }
    let (json, events) = (has("--json"), has("--events"));
    let (anyway, copy) = (has("--anyway"), has("--copy"));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let tui = has("--tui");
    let putting = words.get(..2) == Some(&["home", "put-back"][..]);
    let alone = words.is_empty() && options.len() == 1;
    if (anyway && words.first() != Some(&"back")) || (copy && !putting) || (tui && !alone) {
        return usage();
    }
    let done = match words.as_slice() {
        [] if tui => page::run(),
        [] if !json && !events => none(),
        [] | ["list"] => show::list(json),
        ["compare", number] => show::compare(number, json, events),
        ["take", words @ ..] => act::take(words, events),
        ["back", number] => act::back(number, anyway, events),
        ["delete", name] if name.starts_with("@-") => act::helper("delete-old", &[name], events),
        ["delete", numbers @ ..] if !numbers.is_empty() => act::helper("delete", numbers, events),
        ["keep"] => show::kept(json),
        ["keep", counts @ ..] => match act::counts(counts) {
            Some(asked) => act::keep(asked, events),
            None => return usage(),
        },
        [on @ ("on" | "off")] => act::helper("switch", &[on], events),
        ["setup"] => act::helper("setup", &[], events),
        ["waiting"] => show::waiting(json),
        ["restart"] => act::restart(),
        ["home", "list"] => home::list(json),
        ["home", "files", number] => home::files(number, "", json),
        ["home", "files", number, path] => home::files(number, path, json),
        ["home", "put-back", number, path] => home::put_back(number, path, copy),
        ["bar"] => tell::bar(),
        ["notice"] => tell::notice(),
        _ => return usage(),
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
