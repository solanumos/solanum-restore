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
    let why = t("Restoring an earlier point", &[]);
    let holds = [Hold::Sleep, Hold::Shutdown];
    Logind::new(&bus)
        .inhibit(&holds, "solanum-restore", &why)
        .ok()
}

pub fn back(call: &Call, anyway: bool) -> Done {
    let number = restore_points::number(&call.args[0])
        .ok_or_else(|| t("That isn't a restore point's number", &[]))?;
    let _held = work::changing()?;
    let _packages = work::packages()?;
    work::configured()?;
    let layout = Layout::read()?;
    let started = layout.started().is_some();
    layout::starts(&layout)?;
    let point = swap::point(number);
    if !top::subvolume(&point) {
        return Err(t("There's no restore point %d", &[&number]).into());
    }
    let kernels = swap::kernels(&layout, number);
    if let Some(words) = kernels.words(number) {
        if !anyway {
            let refused = t(
                "solanum-restore back %d --anyway restores it all the same. Nothing was changed.",
                &[&number],
            );
            return Err(format!("{words} {refused}").into());
        }
        say(Kind::Warn, &words);
    }
    let running = work::running()?;
    let _awake = awake();
    let gone = top::within(&layout.source, |top| {
        if let Recovered::Finished(done) = swap::recover(top, running)? {
            return match done == number {
                true => Ok(None),
                false => Err(work::restart_first(Some(done))),
            };
        }
        let root = top.join(layout::NAME);
        let old = top::subvolume(&root).then(|| top::id(&root).ok()).flatten();
        let waits = layout::restart_first();
        let ours = |old: &u64| *old == running || started && waits.is_none();
        let Some(old) = old.filter(ours) else {
            return Err(match waits {
                Some(number) => work::restart_first(number),
                None => t(
                    "The system isn't running from @, so nothing was changed",
                    &[],
                ),
            });
        };
        let nested = top::nested(top, layout::NAME);
        if !nested.is_empty() {
            let names = nested.join(", ");
            say(
                Kind::Warn,
                &t("These stay with the old system: %s", &[&names]),
            );
        }
        swap::go(top, number, old, running).map(Some)
    })?;
    let mut words = t("Restart now to finish restoring point %d.", &[&number]);
    if started {
        let nothing = t("Choose nothing in the boot menu this time.", &[]);
        words = format!("{words} {nothing}");
    }
    if let Some(note) = layout::kernel_note().or_else(|| kernels.note(number)) {
        words = format!("{words} {note}");
    }
    if let Some(gone) = gone {
        if gone.paused {
            let paused = "Automatic updates are paused for a week, so the same update doesn't come back by itself. solanum-updates pause off ends that.";
            words = format!("{words} {}", t(paused, &[]));
        }
        let stays = t(
            "The old system stays as %s until you delete it.",
            &[&gone.kept],
        );
        words = format!("{words} {stays}");
    }
    say(Kind::Ok, &words);
    Ok(())
}
