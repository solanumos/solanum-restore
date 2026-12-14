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

pub fn notice() -> Done {
    let Some(words) = show::restart() else {
        return Ok(ExitCode::SUCCESS);
    };
    let bus = Bus::session().map_err(|error| t("Can't reach the session bus: %s", &[&error]))?;
    let notice = Notice::new(&t("Restore points", &[]), &words, "");
    Dunst::new(&bus)
        .notify(&notice)
        .map_err(|error| t("Can't show the notice: %s", &[&error]))?;
    Ok(ExitCode::SUCCESS)
}
