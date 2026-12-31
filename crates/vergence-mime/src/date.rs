//! A message's date: "Tue, 1 Dec 2026 14:05:09 -0600" and its older forms.

use crate::head;

/// When a message says it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    /// Seconds since 1970, UTC.
    pub secs: i64,
    /// The writer's own clock against UTC, in minutes (-360 for -0600).
    pub offset: i32,
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Days from 1970-01-01 to a date of the calendar in use now.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn zone(word: &str) -> Option<i32> {
    let w = word.to_ascii_uppercase();
    if let Some(digits) = w.strip_prefix('+').or_else(|| w.strip_prefix('-')) {
        if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: i32 = digits.parse().ok()?;
        let minutes = n / 100 * 60 + n % 100;
        if n % 100 > 59 || minutes > 24 * 60 {
            return None;
        }
        return Some(if w.starts_with('-') { -minutes } else { minutes });
    }
    Some(match w.as_str() {
        "UT" | "GMT" | "UTC" | "Z" => 0,
        "EDT" => -4 * 60,
        "EST" | "CDT" => -5 * 60,
        "CST" | "MDT" => -6 * 60,
        "MST" | "PDT" => -7 * 60,
        "PST" => -8 * 60,
        _ => return None,
    })
}

/// None when the field is not a date this can read.
pub(crate) fn parse(value: &[u8]) -> Option<Date> {
    let v = head::unfolded(value);
    let s = String::from_utf8_lossy(&v);
    // Comments out ("(CST)"), and the day's name, which says nothing more.
    let mut plain = String::new();
    let mut depth = 0u32;
    for c in s.chars().take(200) {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let plain = plain.rsplit_once(',').map_or(plain.as_str(), |(_, rest)| rest);
    let mut words = plain.split_whitespace();
    let day: i64 = words.next()?.parse().ok()?;
    let name = words.next()?.to_ascii_lowercase();
    let month = MONTHS.iter().position(|m| name.starts_with(m))?;
    let year: i64 = words.next()?.parse().ok()?;
    // Two digits are the years 1950 to 2049; three count from 1900.
    let year = match year {
        0..=49 => year + 2000,
        50..=999 => year + 1900,
        _ => year,
    };
    let mut clock = words.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next().map_or(Some(0), |s| s.parse().ok())?;
    // A zone that cannot be read is taken as UTC, as the standard says.
    let offset = words.next().and_then(zone).unwrap_or(0);
    let month = month as i64 + 1;
    let in_month = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    // 60: a leap second, counted as the second after.
    if !(1900..=9999).contains(&year) || !(1..=in_month).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    if hour < 0 || minute < 0 || second < 0 {
        return None;
    }
    let secs = days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset as i64 * 60;
    Some(Date { secs, offset })
}
