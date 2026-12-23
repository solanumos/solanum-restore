use solanum_common::words::t;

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
    time: String,
}

fn when(date: &str) -> Option<When> {
    let (day, time) = date.split_once(' ')?;
    let mut parts = day.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    let time = time.get(..5)?.to_string();
    (1..=12).contains(&month).then_some(When {
        year,
        month,
        day,
        time,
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

pub fn short(date: &str) -> String {
    let Some(when) = when(date) else {
        return date.to_string();
    };
    let month = t(&MONTHS[when.month - 1][..3], &[]);
    let day = t(DAYS[weekday(&when)], &[]);
    format!("{day} {} {month} {} {}", when.day, when.year, when.time)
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
            Why::Update => match self.packages {
                Some(count) => t("Before the update of %s, %d packages", &[&day, &count]),
                None => t("Before the update of %s", &[&day]),
            },
            Why::Updated => match self.packages {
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
