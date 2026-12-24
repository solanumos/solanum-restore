use std::process::ExitCode;

use serde_json::json;
use solanum_common::bus::Bus;
use solanum_common::bus::dunst::{Dunst, Notice};
use solanum_common::words::t;

use crate::show::{self, Done};

pub fn bar() -> Done {
    if let Some(tooltip) = show::restart() {
        let word = t("RESTART", &[]);
        let text = format!("■ {word}");
        let alt = format!("■\n{word}");
        println!(
            "{}",
            json!({"text": text, "alt": alt, "class": "restart", "tooltip": tooltip})
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn told() -> Option<Notice> {
    let app = t("Restore points", &[]);
    if let Some(words) = show::restart() {
        return Some(Notice::new(&app, &words, ""));
    }
    let body = t(
        "It's the system as it was then, and can't be changed. Settings › Restore points makes it your system for good.",
        &[],
    );
    show::started_words().map(|words| Notice::new(&app, &words, &body).seconds(0))
}

pub fn notice() -> Done {
    let Some(notice) = told() else {
        return Ok(ExitCode::SUCCESS);
    };
    let bus = Bus::session().map_err(|error| t("Can't reach the session bus: %s", &[&error]))?;
    Dunst::new(&bus)
        .notify(&notice)
        .map_err(|error| t("Can't show the notice: %s", &[&error]))?;
    Ok(ExitCode::SUCCESS)
}
