use std::fs;

use solanum_common::words::t;

use crate::layout;

const MENU: &str = "/boot/grub/grub.cfg";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    text: String,
}

impl Menu {
    pub fn read() -> Result<Menu, String> {
        fs::read_to_string(MENU)
            .map(|text| Menu { text })
            .map_err(|error| t("Can't read %s: %s", &[&MENU, &error]))
    }

    pub fn starts_ours(&self) -> bool {
        let mut lines = self.text.lines().map(str::trim_start);
        lines
            .find(|line| line.starts_with("linux"))
            .and_then(layout::subvolume)
            .is_some_and(|name| layout::ours(&name))
    }
}
