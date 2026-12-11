use std::path::Path;

use restore_points::kernel::{self, Kernels};
use restore_points::layout::{self, Layout};
use restore_points::swap::{self, Recovered};
use restore_points::top;
use solanum_common::bus::Bus;
use solanum_common::bus::logind::{Hold, Inhibitor, Logind};
use solanum_common::events::Kind;
use solanum_common::privilege::Call;
use solanum_common::words::t;

use crate::work::{self, Done, say};

fn awake() -> Option<Inhibitor> {
    let bus = Bus::system().ok()?;
    let why = t("Going back to a restore point", &[]);
    let holds = [Hold::Sleep, Hold::Shutdown];
    Logind::new(&bus)
        .inhibit(&holds, "solanum-restore", &why)
        .ok()
}

fn restart_first(number: Option<u32>) -> String {
    match number {
        Some(number) => t(
            "You went back to restore point %d. Restart first to use it.",
            &[&number],
        ),
        None => t(
            "The system isn't running from @, so nothing was changed",
            &[],
        ),
    }
}

pub fn back(call: &Call, anyway: bool) -> Done {
    let number = restore_points::number(&call.args[0])
        .ok_or_else(|| t("That isn't a restore point's number", &[]))?;
    let _held = work::changing()?;
    work::configured()?;
    let layout = Layout::read()?;
    layout::starts()?;
    let point = swap::point(number);
    if !top::subvolume(&point) {
        return Err(t("There's no restore point %d", &[&number]).into());
    }
    if layout.boot_apart {
        let kernels = kernel::check(Path::new("/boot"), &point);
        if let Some(words) = kernels.words(number) {
            if kernels == Kernels::Missing && !anyway {
                return Err(format!("{words} {}", t("Nothing was changed.", &[])).into());
            }
            say(Kind::Warn, &words);
        }
    }
    let running = top::id(Path::new("/"))
        .map_err(|error| t("Can't tell which subvolume / is: %s", &[&error]))?;
    let _awake = awake();
    top::within(&layout.source, |top| {
        if let Recovered::Finished(done) = swap::recover(top, running)? {
            return match done == number {
                true => Ok(()),
                false => Err(restart_first(Some(done))),
            };
        }
        let root = top.join(layout::NAME);
        if !top::subvolume(&root) || top::id(&root).ok() != Some(running) {
            return Err(restart_first(layout::went_back()));
        }
        let nested = top::nested(top, layout::NAME);
        if !nested.is_empty() {
            let names = nested.join(", ");
            say(
                Kind::Warn,
                &t("These stay with the old system: %s", &[&names]),
            );
        }
        swap::go(top, number, running)
    })?;
    say(
        Kind::Ok,
        &t("Restart now to use restore point %d", &[&number]),
    );
    Ok(())
}
