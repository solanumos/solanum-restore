use std::fs;
use std::path::Path;

use solanum_common::words::t;

fn people(root: &Path) -> Vec<String> {
    let text = fs::read_to_string(root.join("etc/passwd")).unwrap_or_default();
    let person = |line: &str| {
        let mut fields = line.split(':');
        let name = fields.next()?.to_string();
        let uid: u32 = fields.nth(1)?.parse().ok()?;
        (1000..60000).contains(&uid).then_some(name)
    };
    text.lines().filter_map(person).collect()
}

fn password<'a>(shadow: &'a str, name: &str) -> Option<&'a str> {
    shadow.lines().find_map(|line| {
        line.strip_prefix(name)?
            .strip_prefix(':')?
            .split(':')
            .next()
    })
}

pub fn changed(point: &Path) -> Vec<String> {
    let today = Path::new("/");
    let (then, now) = (people(point), people(today));
    let shadow = |root: &Path| fs::read_to_string(root.join("etc/shadow")).unwrap_or_default();
    let (old, new) = (shadow(point), shadow(today));
    if then.is_empty() || old.is_empty() || new.is_empty() {
        return Vec::new();
    }
    let line = |name: &String| match then.contains(name) {
        false => Some(t(
            "The account %s isn't in it, though its files in /home stay.",
            &[name],
        )),
        true => (password(&old, name) != password(&new, name)).then(|| {
            t(
                "The login password of %s changes back to the one from then.",
                &[name],
            )
        }),
    };
    now.iter().filter_map(line).collect()
}
