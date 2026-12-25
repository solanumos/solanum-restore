use solanum_common::clock;
use solanum_common::words::t;

use crate::around::PROGRAMS;
use crate::list::{Row, Why};

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

struct When {
    year: i64,
    month: usize,
    day: i64,
    hour: i32,
    minute: i32,
}

fn when(date: &str) -> Option<When> {
    let (day, time) = date.split_once(' ')?;
    let mut parts = day.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    let mut time = time.split(':').map(|part| part.parse().ok());
    let (hour, minute) = (time.next()??, time.next()??);
    (1..=12).contains(&month).then_some(When {
        year,
        month,
        day,
        hour,
        minute,
    })
}

fn weekday(when: &When) -> usize {
    const SHIFT: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let year = if when.month < 3 {
        when.year - 1
    } else {
        when.year
    };
    let days = year + year / 4 - year / 100 + year / 400 + SHIFT[when.month - 1] + when.day;
    days.rem_euclid(7) as usize
}

fn told(date: &str, time: impl Fn(i32, i32) -> String) -> String {
    let Some(when) = when(date) else {
        return date.to_string();
    };
    let month = t(&MONTHS[when.month - 1][..3], &[]);
    let day = t(DAYS[weekday(&when)], &[]);
    let time = time(when.hour, when.minute);
    format!("{day} {} {month} {} {time}", when.day, when.year)
}

pub fn short(date: &str) -> String {
    told(date, clock::time)
}

pub fn named(date: &str) -> String {
    told(date, |hour, minute| format!("{hour:02}.{minute:02}"))
}

pub fn day(date: &str) -> String {
    match when(date) {
        Some(when) => format!("{} {}", when.day, t(MONTHS[when.month - 1], &[])),
        None => date.to_string(),
    }
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Why::Automatic => "automatic",
            Why::Update => "update",
            Why::Updated => "updated",
            Why::Start => "start",
            Why::Yours => "yours",
        }
    }
}

impl Row {
    pub fn label(&self) -> String {
        let day = day(&self.date);
        match self.why {
            Why::Automatic => t("Automatic", &[]),
            Why::Start => t("When the computer started", &[]),
            Why::Update if self.words == PROGRAMS => {
                t("Before a change of programs on %s", &[&day])
            }
            Why::Updated if self.words == PROGRAMS => {
                t("After a change of programs on %s", &[&day])
            }
            Why::Update => match self.packages {
                Some(1) => t("Before the update of %s, 1 package", &[&day]),
                Some(count) => t("Before the update of %s, %d packages", &[&day, &count]),
                None => t("Before the update of %s", &[&day]),
            },
            Why::Updated => match self.packages {
                Some(1) => t("After the update of %s, 1 package", &[&day]),
                Some(count) => t("After the update of %s, %d packages", &[&day, &count]),
                None => t("After the update of %s", &[&day]),
            },
            Why::Yours if self.words.trim().is_empty() => t("Taken by hand", &[]),
            Why::Yours => self.words.clone(),
        }
    }

    pub fn name(&self, digits: usize) -> String {
        format!("{:>digits$}  {}", self.number, self.label())
    }

    pub fn line(&self, digits: usize) -> String {
        let (number, date) = (self.number, short(&self.date));
        format!("{number:>digits$}  {date}  {}", self.label())
    }
}

pub fn at(seconds: i64) -> String {
    let mut when: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&seconds, &mut when) }.is_null() {
        return String::new();
    }
    let (year, month, day) = (when.tm_year + 1900, when.tm_mon + 1, when.tm_mday);
    let (hour, minute, second) = (when.tm_hour, when.tm_min, when.tm_sec);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}
