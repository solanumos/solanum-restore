use std::error::Error;

use restore_points::layout;
use restore_points::list::{self, ROOT};
use solanum_common::events::{self, Event, Kind};
use solanum_common::lock::{self, Held};
use solanum_common::privilege::Call;
use solanum_common::words::t;

pub type Done = Result<(), Box<dyn Error>>;

pub fn changing() -> Result<Held, String> {
    lock::changing("solanum-restore").map_err(|busy| busy.to_string())
}

pub fn say(kind: Kind, text: &str) {
    events::send(&Event::new(kind, text));
}

pub fn configured() -> Result<(), String> {
    match list::configured(ROOT) {
        true => Ok(()),
        false => Err(t("Restore points aren't set up", &[])),
    }
}

pub fn ready() -> Result<(), String> {
    configured()?;
    match layout::went_back() {
        Some(number) => Err(t(
            "You went back to restore point %d. Restart first to use it.",
            &[&number],
        )),
        None => Ok(()),
    }
}

pub fn take(call: &Call) -> Done {
    let _held = changing()?;
    ready()?;
    let words = match call.args.first() {
        Some(words) => words.clone(),
        None => t("Taken by hand", &[]),
    };
    let number = list::snapper(ROOT, &["create", "--description", &words, "--print-number"])?;
    say(Kind::Ok, &t("Took restore point %s", &[&number.trim()]));
    Ok(())
}

pub fn delete(call: &Call) -> Done {
    let _held = changing()?;
    configured()?;
    let mut args = vec!["delete", "--sync"];
    args.extend(call.args.iter().map(String::as_str));
    list::snapper(ROOT, &args)?;
    say(
        Kind::Ok,
        &t("Deleted restore point %s", &[&call.args.join(", ")]),
    );
    Ok(())
}

pub fn keep(call: &Call) -> Done {
    let _held = changing()?;
    configured()?;
    let [_, daily, _, weekly, _, monthly] = call.args.as_slice() else {
        return Err(t("keep takes daily N weekly N monthly N", &[]).into());
    };
    let set = [("DAILY", daily), ("WEEKLY", weekly), ("MONTHLY", monthly)]
        .map(|(name, count)| format!("TIMELINE_LIMIT_{name}={count}"));
    list::snapper(ROOT, &["set-config", &set[0], &set[1], &set[2]])?;
    say(
        Kind::Ok,
        &t(
            "Keeping %s daily, %s weekly and %s monthly automatic restore points",
            &[daily, weekly, monthly],
        ),
    );
    Ok(())
}
