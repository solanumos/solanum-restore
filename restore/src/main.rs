mod show;

use std::env;
use std::process::ExitCode;

use solanum_common::events::{self, Event, Kind};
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
            "usage: solanum-restore [list | compare N] [--json] [--events]",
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
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] | ["list"] => show::list(json),
        ["compare", number] => show::compare(number, json, events),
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
