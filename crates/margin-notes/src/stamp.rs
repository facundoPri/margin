//! `YYYYMMDD-HHMMSS` note ids in local time.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, PartialEq, Eq)]
struct Fields {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

/// `t` as a local-time `YYYYMMDD-HHMMSS` (UTC if the local zone is unavailable).
pub(crate) fn local_timestamp(t: SystemTime) -> String {
    let secs = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs_f64().ceil() as i64),
    };
    let f = local_fields(secs).unwrap_or_else(|| utc_fields(secs));
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        f.year, f.month, f.day, f.hour, f.minute, f.second
    )
}

/// The local time encoded in an id `YYYYMMDD-HHMMSS[-n]`; `None` for other names.
pub(crate) fn parse_timestamp(stem: &str) -> Option<SystemTime> {
    let b = stem.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    if !(digits(0..8) && b.get(8) == Some(&b'-') && digits(9..15)) {
        return None;
    }
    if let Some(suffix) = stem[15..].strip_prefix('-') {
        if suffix.is_empty() || !suffix.bytes().all(|d| d.is_ascii_digit()) {
            return None;
        }
    } else if stem.len() > 15 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| stem[r].parse::<i64>().ok();
    let f = Fields {
        year: num(0..4)?,
        month: num(4..6)?,
        day: num(6..8)?,
        hour: num(9..11)?,
        minute: num(11..13)?,
        second: num(13..15)?,
    };
    let valid = (1..=12).contains(&f.month)
        && (1..=31).contains(&f.day)
        && f.hour < 24
        && f.minute < 60
        && f.second < 61;
    if !valid {
        return None;
    }
    let secs = local_to_epoch(&f)?;
    Some(if secs >= 0 {
        UNIX_EPOCH + Duration::from_secs(secs as u64)
    } else {
        UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs())
    })
}

#[cfg(unix)]
fn local_fields(secs: i64) -> Option<Fields> {
    let t = secs as libc::time_t;
    // SAFETY: `tm` is plain data (a null `tm_zone` is valid); `localtime_r` only writes into it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call; `localtime_r` is thread-safe.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some(Fields {
        year: i64::from(tm.tm_year) + 1900,
        month: i64::from(tm.tm_mon) + 1,
        day: i64::from(tm.tm_mday),
        hour: i64::from(tm.tm_hour),
        minute: i64::from(tm.tm_min),
        second: i64::from(tm.tm_sec),
    })
}

#[cfg(not(unix))]
fn local_fields(_secs: i64) -> Option<Fields> {
    None
}

#[cfg(unix)]
fn local_to_epoch(f: &Fields) -> Option<i64> {
    // SAFETY: plain data, see `local_fields`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = (f.year - 1900) as libc::c_int;
    tm.tm_mon = (f.month - 1) as libc::c_int;
    tm.tm_mday = f.day as libc::c_int;
    tm.tm_hour = f.hour as libc::c_int;
    tm.tm_min = f.minute as libc::c_int;
    tm.tm_sec = f.second as libc::c_int;
    tm.tm_isdst = -1;
    // SAFETY: `tm` is a valid, initialized struct.
    let t = unsafe { libc::mktime(&mut tm) };
    (t != -1).then_some(t as i64)
}

#[cfg(not(unix))]
fn local_to_epoch(_f: &Fields) -> Option<i64> {
    None
}

/// Civil UTC fields for Unix seconds (Howard Hinnant's `civil_from_days`).
fn utc_fields(secs: i64) -> Fields {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    Fields {
        year: yoe + era * 400 + i64::from(month <= 2),
        month,
        day,
        hour: rem / 3600,
        minute: rem % 3600 / 60,
        second: rem % 60,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_fields_known_dates() {
        let f = |year, month, day, hour, minute, second| Fields {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        assert_eq!(utc_fields(0), f(1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_fields(951_782_400), f(2000, 2, 29, 0, 0, 0));
        assert_eq!(utc_fields(1_700_000_000), f(2023, 11, 14, 22, 13, 20));
        assert_eq!(utc_fields(-1), f(1969, 12, 31, 23, 59, 59));
    }

    #[test]
    fn timestamp_shape() {
        let s = local_timestamp(SystemTime::now());
        assert_eq!(s.len(), 15);
        assert_eq!(&s[8..9], "-");
        assert!(
            s.bytes()
                .enumerate()
                .all(|(i, b)| i == 8 || b.is_ascii_digit())
        );
    }

    #[test]
    fn timestamp_round_trips_through_parse() {
        let t = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let stamp = local_timestamp(t);
        assert_eq!(parse_timestamp(&stamp), Some(t));
        assert_eq!(parse_timestamp(&format!("{stamp}-3")), Some(t));
    }

    #[test]
    fn parse_rejects_other_names() {
        for name in [
            "notes",
            "20231114-2213",
            "20231114_221320",
            "20231114-221320-",
            "20231114-221320x",
            "20231314-221320",
        ] {
            assert_eq!(parse_timestamp(name), None, "{name}");
        }
    }
}
