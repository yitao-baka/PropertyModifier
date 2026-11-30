use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};

pub fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let precision = if value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    format!("{value:.precision$} {}", UNITS[unit])
}

pub fn format_full_datetime(time: SystemTime) -> String {
    let local: DateTime<Local> = time.into();
    local.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn format_short_datetime(time: SystemTime) -> String {
    let local: DateTime<Local> = time.into();
    local.format("%Y-%m-%d %H:%M").to_string()
}

pub fn parse_datetime_display(value: &str) -> Option<NaiveDateTime> {
    let value = value.trim();
    for format in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(value, format) {
            return Some(parsed);
        }
    }
    None
}

pub fn local_datetime_to_rfc3339(value: &str) -> Option<String> {
    let naive = parse_datetime_display(value)?;
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(
        local
            .with_timezone(&Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )
}

pub fn local_datetime_to_utc_display(value: &str) -> Option<String> {
    let naive = parse_datetime_display(value)?;
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(
        local
            .with_timezone(&Utc)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
    )
}

pub fn rfc3339_to_display(value: &str) -> String {
    let trimmed = value.trim();
    if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        let local: DateTime<Local> = parsed.with_timezone(&Local);
        return local.format("%Y-%m-%d %H:%M").to_string();
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%SZ") {
        return naive.format("%Y-%m-%d %H:%M").to_string();
    }
    trimmed.to_string()
}

pub fn system_time_to_filetime(time: SystemTime) -> u64 {
    const WINDOWS_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            (duration.as_secs() + WINDOWS_EPOCH_OFFSET_SECS) * 10_000_000
                + u64::from(duration.subsec_nanos() / 100)
        }
        Err(error) => {
            let seconds = error.duration().as_secs();
            if seconds >= WINDOWS_EPOCH_OFFSET_SECS {
                (WINDOWS_EPOCH_OFFSET_SECS - seconds) * 10_000_000
            } else {
                0
            }
        }
    }
}

pub fn filetime_to_system_time(filetime: u64) -> Option<SystemTime> {
    const WINDOWS_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
    let secs = filetime / 10_000_000;
    let nanos = ((filetime % 10_000_000) * 100) as u32;
    if secs >= WINDOWS_EPOCH_OFFSET_SECS {
        UNIX_EPOCH.checked_add(Duration::new(secs - WINDOWS_EPOCH_OFFSET_SECS, nanos))
    } else {
        UNIX_EPOCH.checked_sub(Duration::new(
            WINDOWS_EPOCH_OFFSET_SECS - secs,
            1_000_000_000 - nanos,
        ))
    }
}

pub fn xml_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

pub fn trim_exif_string(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

pub fn unique_backup_path(target: &Path) -> std::path::PathBuf {
    let file_name = target
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let first = target.with_file_name(format!("{file_name}.bak"));
    if !first.exists() {
        return first;
    }
    let timestamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    for suffix in 0u32.. {
        let candidate = if suffix == 0 {
            target.with_file_name(format!("{file_name}.{timestamp}.bak"))
        } else {
            target.with_file_name(format!("{file_name}.{timestamp}-{suffix}.bak"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

pub fn display_to_system_time(value: &str) -> Option<SystemTime> {
    let naive = parse_datetime_display(value)?;
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(local.into())
}
