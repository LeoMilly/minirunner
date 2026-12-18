//! Calendar helpers that stay dependency-free so tests don't need a timezone database.

pub fn now_unix() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Civil date from a Unix timestamp (UTC). Howard Hinnant's `civil_from_days`.
pub fn unix_to_ymd(unix: u64) -> (i32, u32, u32) {
    let z = (unix / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year as i32, month as u32, day as u32)
}

pub fn ymd_hms_to_unix(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<u64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 || hour > 23 || minute > 59 || second > 60
    {
        return None;
    }
    let year = year as i64;
    let month = month as i64;
    let day = day as i64;
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as u64;
    let days = (era * 146_097 + doe as i64 - 719_468) as i64;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + hour as u64 * 3_600 + minute as u64 * 60 + second as u64)
}

pub fn format_ymd(ymd: (i32, u32, u32)) -> String {
    format!("{:04}-{:02}-{:02}", ymd.0, ymd.1, ymd.2)
}

pub fn parse_iso8601_unix(value: &str) -> Option<u64> {
    if value.len() < 19 {
        return None;
    }
    let year: i32 = value.get(0..4)?.parse().ok()?;
    let month: u32 = value.get(5..7)?.parse().ok()?;
    let day: u32 = value.get(8..10)?.parse().ok()?;
    let hour: u32 = value.get(11..13)?.parse().ok()?;
    let minute: u32 = value.get(14..16)?.parse().ok()?;
    let second: u32 = value.get(17..19)?.parse().ok()?;
    ymd_hms_to_unix(year, month, day, hour, minute, second)
}

pub fn year_month(unix: u64) -> (i32, u32) {
    let (year, month, _) = unix_to_ymd(unix);
    (year, month)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_epoch_round_trip_for_known_dates() {
        let unix = 1_704_067_200;
        assert_eq!(unix_to_ymd(unix), (2024, 1, 1));
        assert_eq!(ymd_hms_to_unix(2024, 1, 1, 0, 0, 0), Some(unix));
        assert_eq!(parse_iso8601_unix("2024-01-01T00:00:00Z"), Some(unix));
        assert_eq!(format_ymd((2024, 1, 1)), "2024-01-01");
        assert_eq!(year_month(unix), (2024, 1));
    }

    #[test]
    fn rejects_impossible_dates() {
        assert_eq!(ymd_hms_to_unix(2024, 13, 1, 0, 0, 0), None);
        assert_eq!(parse_iso8601_unix("nope"), None);
    }
}
