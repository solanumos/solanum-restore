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

const OPTIONS: [&str; 4] = ["--json", "--events", "--anyway", "--copy"];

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
    eprintln!(
        "{}",
        t(
            "usage: solanum-restore [list | compare N | take [WORDS] | back N [--anyway] | delete N… | delete @-OLD | keep [daily N] [weekly N] [monthly N] | on | off | setup | waiting | home list | home files N [PATH] | home put-back N [--copy] [--] PATH | bar] [--json] [--events]",
            &[]
        )
    );
    ExitCode::from(2)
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
    let (json, events) = (has("--json"), has("--events"));
    let (anyway, copy) = (has("--anyway"), has("--copy"));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let putting = words.get(..2) == Some(&["home", "put-back"][..]);
    if (anyway && words.first() != Some(&"back")) || (copy && !putting) {
        return usage();
    }
    let done = match words.as_slice() {
        [] if !json && !events && tui::usable() => page::run(),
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
