use std::time::{SystemTime, UNIX_EPOCH};

pub fn base64_to_image(
    base64_data: &str,
) -> Result<image::DynamicImage, Box<dyn std::error::Error>> {
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, base64_data)?;
    let image = image::load_from_memory(&bytes)?;
    Ok(image)
}

/// `YYYY-MM-DDTHH:MM:SS+00:00`. The server compares timestamps as strings
/// against `chrono::to_rfc3339`, so this must match that shape exactly.
/// Times before the epoch clamp to the epoch.
// Day counts are bounded by `u64` seconds / 86400, so none of this can overflow.
#[allow(clippy::arithmetic_side_effects)]
pub fn iso_utc(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil-from-days (Howard Hinnant), shifted so years start in March.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// The server answers `/history` oldest first, with or without `until`. This puts
/// a response newest first: stable by time, and events sharing a time keep the
/// reverse of the server's order, so the last one logged comes first.
/// Timestamps are `to_rfc3339` strings, which sort the same as the times.
pub fn newest_first(
    mut events: Vec<kw_types::event::StoredEvent>,
) -> Vec<kw_types::event::StoredEvent> {
    events.reverse();
    events.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    events
}

#[cfg(test)]
#[path = "utils_tests.rs"]
mod tests;
