mod back;
mod home;
mod setup;
mod work;

use std::process::ExitCode;

use solanum_common::privilege::Helper;
use solanum_common::words::{self, t};

const NUMBER: &str = "[1-9][0-9]{0,5}";
const WORDS: &str = "[^\\x00-\\x1f\\x7f-\\x9f\\x{061C}\\x{200E}\\x{200F}\\x{202A}-\\x{202E}\\x{2066}-\\x{2069}]{1,80}";
const SMALL: &str = "[0-9]{1,3}";
const OLD: &str = "@-[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}\\.[0-9]{2}(-[0-9]{1,3})?";

fn main() -> ExitCode {
    words::start("solanum-restore");
    Helper::new("restore")
        .verb("setup", WORDS, setup::setup)
        .takes(0..=1)
        .describe(
            &t("Set up restore points", &[]),
            &t("Setting up restore points needs an administrator", &[]),
        )
        .verb("take", WORDS, work::take)
        .takes(0..=1)
        .kept()
        .describe(
            &t("Take a restore point", &[]),
            &t("Taking a restore point needs an administrator", &[]),
        )
        .verb("back", NUMBER, |call| back::back(call, false))
        .describe(
            &t("Go back to a restore point", &[]),
            &t("Going back to a restore point needs an administrator", &[]),
        )
        .verb("back-anyway", NUMBER, |call| back::back(call, true))
        .describe(
            &t("Go back to a restore point anyway", &[]),
            &t(
                "Going back to a restore point that may not start needs an administrator",
                &[],
            ),
        )
        .verb("delete", NUMBER, work::delete)
        .takes(1..=20)
        .kept()
        .describe(
            &t("Delete restore points", &[]),
            &t("Deleting restore points needs an administrator", &[]),
        )
        .verb("delete-old", OLD, work::delete_old)
        .kept()
        .describe(
            &t("Delete an old system kept by going back", &[]),
            &t("Deleting an old system needs an administrator", &[]),
        )
        .verb("keep", "daily", work::keep)
        .then(SMALL)
        .then("weekly")
        .then(SMALL)
        .then("monthly")
        .then(SMALL)
        .kept()
        .describe(
            &t("Change how many automatic restore points are kept", &[]),
            &t(
                "Changing how many restore points are kept needs an administrator",
                &[],
            ),
        )
        .verb("compare", NUMBER, work::compare)
        .kept()
        .describe(
            &t("Compare a restore point with today", &[]),
            &t(
                "Comparing a restore point with today needs an administrator",
                &[],
            ),
        )
        .verb("switch", "on|off", setup::switch)
        .kept()
        .describe(
            &t("Turn restore points on or off", &[]),
            &t(
                "Turning restore points on or off needs an administrator",
                &[],
            ),
        )
        .serve()
}
