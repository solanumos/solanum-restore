use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use solanum_common::fs as files;
use solanum_common::words::t;

use crate::layout;

const MENU: &str = "/boot/grub/grub.cfg";
const DEFAULT: &str = "set default=\"";
const ID: &str = "$menuentry_id_option '";
const KERNEL: &str = "vmlinuz-";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    kernel: String,
    ours: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    text: String,
    entries: Vec<Entry>,
}

fn id(line: &str) -> Option<&str> {
    line.split_once(ID)?.1.split('\'').next()
}

fn entry(line: &str, id: &str) -> Option<Entry> {
    let mut words = line.split_whitespace();
    let image = words.nth(1)?.trim_matches('"');
    let kernel = image.rsplit('/').next()?.strip_prefix(KERNEL)?;
    Some(Entry {
        id: id.to_string(),
        kernel: kernel.to_string(),
        ours: layout::subvolume(line).is_some_and(|name| layout::ours(&name)),
    })
}

fn entries(text: &str) -> Vec<Entry> {
    let (mut submenu, mut now) = (String::new(), String::new());
    let mut entries = Vec::new();
    for line in text.lines() {
        let words = line.trim_start();
        if line.starts_with('}') {
            submenu.clear();
        } else if words.starts_with("submenu ") {
            submenu = format!("{}>", id(words).unwrap_or_default());
        } else if words.starts_with("menuentry ") {
            now = format!("{submenu}{}", id(words).unwrap_or_default());
        } else if words.starts_with("linux") {
            entries.extend(entry(words, &now));
        }
    }
    entries
}

impl Menu {
    pub fn parse(text: &str) -> Menu {
        Menu {
            text: text.to_string(),
            entries: entries(text),
        }
    }

    pub fn read() -> Result<Menu, String> {
        fs::read_to_string(MENU)
            .map(|text| Menu::parse(&text))
            .map_err(|error| t("Can't read %s: %s", &[&MENU, &error]))
    }

    pub fn starts_ours(&self) -> bool {
        self.entries.first().is_some_and(|entry| entry.ours)
    }

    fn default(&self) -> Option<&str> {
        self.text
            .lines()
            .filter_map(|line| line.trim().strip_prefix(DEFAULT)?.strip_suffix('"'))
            .find(|value| !value.contains('$'))
    }

    pub fn kernel(&self) -> Option<&str> {
        let default = self.default()?;
        let entry = match default {
            "0" => self.entries.first(),
            _ => self.entries.iter().find(|entry| entry.id == default),
        };
        entry.map(|entry| entry.kernel.as_str())
    }

    pub fn starting(&self, kernel: &str) -> Option<String> {
        self.kernel()?;
        let start = format!("gnulinux-{kernel}-advanced-");
        let named = |id: &str| {
            id.rsplit('>')
                .next()
                .is_some_and(|id| id.starts_with(&start))
        };
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| entry.ours && named(&entry.id))?;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._+>-".contains(&byte);
        let before = format!("{DEFAULT}{}\"", self.default()?);
        let after = format!("{DEFAULT}{}\"", entry.id);
        let fits = entry.id.bytes().all(plain);
        fits.then(|| self.text.replacen(&before, &after, 1))
    }
}

pub fn start(kernel: &str) -> Result<(), String> {
    let failed = |why: &str| {
        t(
            "GRUB's menu couldn't be told to start Linux %s: %s",
            &[&kernel, &why],
        )
    };
    let menu = Menu::read().map_err(|why| failed(&why))?;
    if menu.kernel() == Some(kernel) {
        return Ok(());
    }
    let text = menu
        .starting(kernel)
        .ok_or_else(|| failed(&t("it has no entry for it", &[])))?;
    let path = Path::new(MENU);
    let mode = fs::metadata(path).map_or(0o600, |info| info.mode() & 0o777);
    files::install(path, text.as_bytes(), mode).map_err(|error| failed(&error.to_string()))
}
