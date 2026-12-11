mod act;
mod home;
mod page;
mod show;
mod tell;

use std::env;
use std::process::ExitCode;

use solanum_common::events::{self, Event, Kind};
use solanum_common::tui;
use solanum_common::words::{self, t};

fn flag(args: &mut Vec<String>, name: &str) -> bool {
    let before = args.len();
    args.retain(|arg| arg != name);
    args.len() != before
}

fn usage() -> ExitCode {
    eprintln!(
        "{}",
        t(
            "usage: solanum-restore [list | compare N | take [WORDS] | back N [--anyway] | delete N… | delete @-OLD | keep daily N weekly N monthly N | on | off | setup | home list | home files N [PATH] | home put-back N PATH [--copy] | bar] [--json] [--events]",
            &[]
        )
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    words::start("solanum-restore");
    let mut args: Vec<String> = env::args().skip(1).collect();
    let json = flag(&mut args, "--json");
    let events = flag(&mut args, "--events");
    let anyway = flag(&mut args, "--anyway");
    let copy = flag(&mut args, "--copy");
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] if !json && !events && tui::usable() => page::run(),
        [] | ["list"] => show::list(json),
        ["compare", number] => show::compare(number, json, events),
        ["take", words @ ..] => act::take(words, events),
        ["back", number] => act::back(number, anyway, events),
        ["delete", name] if name.starts_with("@-") => act::helper("delete-old", &[name], events),
        ["delete", numbers @ ..] if !numbers.is_empty() => act::helper("delete", numbers, events),
        ["keep", "daily", daily, "weekly", weekly, "monthly", monthly] => {
            let args = ["daily", daily, "weekly", weekly, "monthly", monthly];
            act::helper("keep", &args, events)
        }
        [on @ ("on" | "off")] => act::helper("switch", &[on], events),
        ["setup"] => act::helper("setup", &[], events),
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
