//! Turning an instant into what a saved city shows, and the grid's labels.

use std::collections::HashMap;
use std::time::Duration;

use jiff::civil::Date;
use jiff::tz::{Offset, TimeZone};
use jiff::{Unit, Zoned};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    TwentyFour,
    Twelve,
}

impl Format {
    /// The widest reading, so a column sized to it never reflows as the
    /// digits change.
    pub fn glyphs(self) -> usize {
        match self {
            Format::TwentyFour => 5,
            Format::Twelve => 8,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub time: String,
    /// The weekday there, set when the date is not the one it is read from.
    pub day: Option<String>,
}

/// For a city whose zone this machine's tzdb lacks; it still keeps its row.
pub const UNKNOWN: &str = "–:–";

/// So a timer firing a hair early still lands in the next minute rather than
/// waking again milliseconds later.
const PAD: Duration = Duration::from_millis(50);

/// `day` is told against the date in `at`'s own zone, which is the clock the
/// moment is named in.
pub fn reading(at: &Zoned, zone: &TimeZone, format: Format) -> Reading {
    reading_beside(at.date(), at, zone, format)
}

/// `reading` with `day` told against `said`, for a time read beside another's
/// date.
pub fn reading_beside(said: Date, at: &Zoned, zone: &TimeZone, format: Format) -> Reading {
    let there = at.with_time_zone(zone.clone());
    let (hour, minute) = (there.hour(), there.minute());
    let time = match format {
        Format::TwentyFour => format!("{hour:02}:{minute:02}"),
        Format::Twelve => {
            let (hour, half) = twelve(hour);
            format!("{hour}:{minute:02} {half}")
        }
    };
    Reading {
        time,
        day: weekday(said, there.date()),
    }
}

/// `(9, "pm")` for 21.
fn twelve(hour: i8) -> (i8, &'static str) {
    let half = if hour < 12 { "am" } else { "pm" };
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    (hour, half)
}

/// "9 am" or "09:00", as a calendar gutter writes it. 12-hour labels show
/// minutes only for zones off the hour ("5:30 am"), and use the same lower-case
/// half as `reading`.
pub fn hour_label(hour: i8, minute: i8, format: Format) -> String {
    match format {
        Format::TwentyFour => format!("{hour:02}:{minute:02}"),
        Format::Twelve => {
            let (hour, half) = twelve(hour);
            if minute == 0 {
                format!("{hour} {half}")
            } else {
                format!("{hour}:{minute:02} {half}")
            }
        }
    }
}

/// "09" or "9 am": an hour mark on the time bar's axis. Short, as the
/// marks stand close; a bare "9" in 12-hour time could be either half's.
pub fn hour_mark(hour: i8, format: Format) -> String {
    match format {
        Format::TwentyFour => format!("{hour:02}"),
        Format::Twelve => hour_label(hour, 0, format),
    }
}

/// "UTC", "+1", "−5", "+5:30" (U+2212 minus): the one notation for offsets
/// everywhere. From UTC only for the map's nautical marks and here's own zone;
/// everything else is from here, through `shift_label`.
pub fn offset_label(offset: Offset) -> String {
    signed(offset.seconds()).unwrap_or_else(|| "UTC".to_string())
}

/// "+14", "−1", "±0": how far `zone` runs ahead of here, which is `at`'s
/// zone, in `offset_label`'s notation.
pub fn shift_label(zone: &TimeZone, at: &Zoned) -> String {
    signed(shift(zone, at)).unwrap_or_else(|| "±0".to_string())
}

/// "14 hours ahead of here", "45 minutes behind here": `shift_label` spelled
/// out for a tooltip, which has room to name the reference.
pub fn shift_detail(zone: &TimeZone, at: &Zoned) -> String {
    let seconds = shift(zone, at);
    if seconds == 0 {
        return "same time as here".to_string();
    }
    let side = if seconds < 0 { "behind" } else { "ahead of" };
    let seconds = seconds.abs();
    let (hours, minutes) = (seconds / 3600, (seconds % 3600) / 60);
    let unit = |n: i32, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    let span = match (hours, minutes) {
        (0, minutes) => unit(minutes, "minute"),
        (hours, 0) => unit(hours, "hour"),
        (hours, minutes) => format!("{} {}", unit(hours, "hour"), unit(minutes, "minute")),
    };
    format!("{span} {side} here")
}

/// Whether `zone` is here, `at`'s zone. By name where both have one, since a
/// zone loaded from `TZ` and the same one looked up by name need not compare
/// equal.
pub fn is_here(zone: &TimeZone, at: &Zoned) -> bool {
    match (zone.iana_name(), at.time_zone().iana_name()) {
        (Some(zone), Some(here)) => zone == here,
        _ => zone == at.time_zone(),
    }
}

fn shift(zone: &TimeZone, at: &Zoned) -> i32 {
    zone.to_offset(at.timestamp()).seconds() - at.offset().seconds()
}

/// `None` for zero, which each caller names its own way.
fn signed(seconds: i32) -> Option<String> {
    if seconds == 0 {
        return None;
    }
    let sign = if seconds < 0 { '\u{2212}' } else { '+' };
    let seconds = seconds.abs();
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    Some(if minutes == 0 {
        format!("{sign}{hours}")
    } else {
        format!("{sign}{hours}:{minutes:02}")
    })
}

/// "America/New_York · EDT · 1 hour ahead of here · daylight time", where
/// here is `at`'s zone; the IANA name is left out for a zone without one.
/// Here's own zone has nothing to be ahead of, so it names its offset from
/// UTC instead, in `offset_label`'s notation. tzdb abbreviates many zones as a
/// bare "-05", which is dropped rather than shown beside it.
pub fn zone_detail(zone: &TimeZone, at: &Zoned) -> String {
    let info = zone.to_offset_info(at.timestamp());
    let kind = if info.dst().is_dst() {
        "daylight"
    } else {
        "standard"
    };
    let offset = match offset_label(info.offset()) {
        zero if zero == "UTC" => zero,
        label => format!("UTC{label}"),
    };
    let abbreviation = info.abbreviation();
    let numeric = abbreviation.starts_with(['+', '-']);
    let name = zone.iana_name();
    let mut parts = Vec::new();
    parts.extend(name);
    if !numeric && abbreviation != offset && Some(abbreviation) != name {
        parts.push(abbreviation);
    }
    let shift = shift_detail(zone, at);
    if !is_here(zone, at) {
        parts.push(&shift);
    } else if Some(offset.as_str()) != name {
        parts.push(&offset);
    }
    let tail = format!("{kind} time");
    parts.push(&tail);
    parts.join(" · ")
}

/// What every view says of a city on hover: its full label, then
/// `zone_detail`, so "Tokyo, Japan · Asia/Tokyo · JST · 14 hours ahead of
/// here · standard time" reads the same in the list, on the map and in the
/// grid. A city whose zone did not resolve has only its label to say.
pub fn city_detail(label: &str, zone: Option<&TimeZone>, at: &Zoned) -> String {
    match zone {
        Some(zone) => format!("{label} · {}", zone_detail(zone, at)),
        None => label.to_string(),
    }
}

/// "Wed": enough to tell which day is meant, as no two places are ever more
/// than two dates apart, nor a peek more than a day from the moment.
fn weekday(said: Date, there: Date) -> Option<String> {
    (there != said).then(|| there.strftime("%a").to_string())
}

/// "+1", "−1", "+2": a day tag for where a word will not fit, with the
/// offsets' minus sign.
pub fn day_shift(here: Date, there: Date) -> Option<String> {
    match there.since((Unit::Day, here)).ok()?.get_days() {
        0 => None,
        days if days < 0 => Some(format!("\u{2212}{}", -days)),
        days => Some(format!("+{days}")),
    }
}

/// "Mon 2", or "Mon 1 Dec" on a month's first so a boundary names the month it
/// enters. Short enough to sit in a grid cell.
pub fn day_label(date: Date) -> String {
    if date.day() == 1 {
        date.strftime("%a %-d %b").to_string()
    } else {
        date.strftime("%a %-d").to_string()
    }
}

/// "Tue 8 Dec". The year is left out; a what-if rarely strays that far.
pub fn dated(date: Date) -> String {
    date.strftime("%a %-d %b").to_string()
}

/// "today · Sun 1 Nov" for the day the grid lays out, or just "Mon 2 Nov" once
/// it has left today, where "tomorrow" would trade the date for a word.
pub fn grid_date(date: Date, today: Date) -> String {
    let dated = dated(date);
    if date == today {
        format!("today · {dated}")
    } else {
        dated
    }
}

/// "Fri 11 Dec · 17:30" and "in Berlin": a held moment, and whose clock it is
/// in, apart so that a narrow window can cut the place and never the time.
/// `said` is in the clock it was named in, `place` whose clock that is; `None`
/// is here's. Always dated, as the date there need not be today's here.
pub fn moment(said: &Zoned, place: Option<&str>, format: Format) -> (String, String) {
    let time = reading(said, said.time_zone(), format).time;
    let when = format!("{} · {time}", dated(said.date()));
    (when, whose(place))
}

/// "in Berlin", or "here" for `None`: whose clock a time is said in.
pub fn whose(place: Option<&str>) -> String {
    place.map_or_else(|| "here".to_string(), |place| format!("in {place}"))
}

/// When `zone`'s wall clock reads `text` on the day `reference` reads over
/// there, held in `reference`'s zone, home, as every shown instant is. The
/// reference is the pin being edited, else now, so typing a time keeps the
/// day being explored. Any form `wall` reads is accepted whatever the display
/// format, so typing need not match the row.
pub fn pin(text: &str, zone: &TimeZone, reference: &Zoned) -> Option<Zoned> {
    let (hour, minute) = wall(text)?;
    let date = reference.with_time_zone(zone.clone()).date();
    // A time a DST change skips or repeats resolves to jiff's compatible
    // choice rather than failing.
    let there = date.at(hour, minute, 0, 0).to_zoned(zone.clone()).ok()?;
    Some(there.with_time_zone(reference.time_zone().clone()))
}

/// The whole of `text` as a wall time, 24-hour unless it ends in "am", "pm",
/// "a" or "p" (any case, space optional): "9", "17", "9:30", "0930" and
/// "9pm" all read. Anything else is `None`, a prefix of a time included, so
/// "14:3" is not 14:03 and the editor cannot pin from half-typed text.
pub fn wall(text: &str) -> Option<(i8, i8)> {
    let text = text.trim().to_ascii_lowercase();
    let (clock, half) = if let Some(rest) = text.strip_suffix("am").or(text.strip_suffix('a')) {
        (rest, Some(false))
    } else if let Some(rest) = text.strip_suffix("pm").or(text.strip_suffix('p')) {
        (rest, Some(true))
    } else {
        (text.as_str(), None)
    };
    let clock = clock.trim_end();
    // ASCII only from here, so the byte slicing below is on char boundaries.
    if !clock.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }
    let (hour, minute) = match clock.split_once(':') {
        Some((hour, minute)) if (1..=2).contains(&hour.len()) && minute.len() == 2 => {
            (hour, minute)
        }
        Some(_) => return None,
        None => match clock.len() {
            1 | 2 => (clock, "00"),
            4 => clock.split_at(2),
            _ => return None,
        },
    };
    let hour: i8 = hour.parse().ok()?;
    let minute: i8 = minute.parse().ok()?;
    let hour = match half {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(pm) => hour % 12 + if pm { 12 } else { 0 },
    };
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    Some((hour, minute))
}

pub fn until_next_minute(now: &Zoned) -> Duration {
    // A leap second reads as :60, which is still inside the minute.
    let second = now.second().clamp(0, 59) as u64;
    let nanosecond = now.subsec_nanosecond().max(0) as u32;
    // The nanoseconds carry into a whole second when there are none to drop.
    Duration::new(59 - second, 1_000_000_000 - nanosecond) + PAD
}

/// A tzdb lookup cache. A zone this machine does not know is cached as `None`
/// rather than retried every minute.
#[derive(Default)]
pub struct Zones(HashMap<String, Option<TimeZone>>);

impl Zones {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn resolve(&mut self, timezone: &str) -> Option<&TimeZone> {
        if !self.0.contains_key(timezone) {
            self.0
                .insert(timezone.to_string(), TimeZone::get(timezone).ok());
        }
        self.get(timezone)
    }

    /// Only answers for zones already `resolve`d.
    pub fn get(&self, timezone: &str) -> Option<&TimeZone> {
        self.0.get(timezone).and_then(|zone| zone.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An instant, read from the given zone as home.
    fn at(instant: &str, home: &str) -> Zoned {
        instant
            .parse::<jiff::Timestamp>()
            .expect("a valid timestamp")
            .to_zoned(zone(home))
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect("a zone this machine knows")
    }

    #[test]
    fn reads_the_time_in_another_zone() {
        let now = at("2026-08-15T12:34:56Z", "UTC");
        assert_eq!(
            reading(&now, &zone("UTC"), Format::TwentyFour).time,
            "12:34"
        );
        // +09:00, year round.
        assert_eq!(
            reading(&now, &zone("Asia/Tokyo"), Format::TwentyFour).time,
            "21:34"
        );
        // -07:00 in August.
        assert_eq!(
            reading(&now, &zone("America/Los_Angeles"), Format::TwentyFour).time,
            "05:34"
        );
    }

    #[test]
    fn pads_the_hour_and_the_minute() {
        let now = at("2026-08-15T09:05:00Z", "UTC");
        assert_eq!(
            reading(&now, &zone("UTC"), Format::TwentyFour).time,
            "09:05"
        );
        assert_eq!(
            reading(&now, &zone("Europe/London"), Format::TwentyFour).time,
            "10:05"
        );
    }

    #[test]
    fn reads_a_twelve_hour_clock() {
        for (instant, expected) in [
            ("2026-08-15T00:05:00Z", "12:05 am"),
            ("2026-08-15T09:05:00Z", "9:05 am"),
            ("2026-08-15T11:59:00Z", "11:59 am"),
            ("2026-08-15T12:00:00Z", "12:00 pm"),
            ("2026-08-15T21:34:00Z", "9:34 pm"),
            ("2026-08-15T23:59:00Z", "11:59 pm"),
        ] {
            let now = at(instant, "UTC");
            assert_eq!(reading(&now, &zone("UTC"), Format::Twelve).time, expected);
        }
    }

    #[test]
    fn the_same_date_needs_no_hint() {
        let now = at("2026-08-15T12:00:00Z", "UTC");
        assert_eq!(
            reading(&now, &zone("Europe/Paris"), Format::TwentyFour).day,
            None
        );
    }

    #[test]
    fn a_zone_far_enough_east_names_the_next_day() {
        // 22:00 UTC on Saturday is already Sunday the 16th at +14:00.
        let now = at("2026-08-15T22:00:00Z", "UTC");
        let there = reading(&now, &zone("Pacific/Kiritimati"), Format::TwentyFour);
        assert_eq!(there.time, "12:00");
        assert_eq!(there.day.as_deref(), Some("Sun"));
    }

    #[test]
    fn a_zone_far_enough_west_names_the_day_before() {
        // Just past midnight UTC is still Friday the 14th in California.
        let now = at("2026-08-15T00:30:00Z", "UTC");
        let there = reading(&now, &zone("America/Los_Angeles"), Format::TwentyFour);
        assert_eq!(there.time, "17:30");
        assert_eq!(there.day.as_deref(), Some("Fri"));
    }

    #[test]
    fn the_day_is_told_against_the_clock_the_moment_is_named_in() {
        // Named in Tokyo's clock it is Sunday the 16th, so London, still on
        // Saturday, is the odd one out and Kiritimati is level.
        let now = at("2026-08-15T22:00:00Z", "Asia/Tokyo");
        assert_eq!(now.date().to_string(), "2026-08-16");
        assert_eq!(
            reading(&now, &zone("Europe/London"), Format::TwentyFour)
                .day
                .as_deref(),
            Some("Sat")
        );
        assert_eq!(
            reading(&now, &zone("Pacific/Kiritimati"), Format::TwentyFour).day,
            None
        );
    }

    #[test]
    fn a_time_read_beside_another_date_is_told_against_that_one() {
        // Said on Saturday the 15th, read where it is already Sunday: even
        // the clock it was said in is a day on.
        let at = at("2026-08-16T01:00:00Z", "UTC");
        let said = jiff::civil::date(2026, 8, 15);
        for (name, time, day) in [
            ("UTC", "01:00", Some("Sun")),
            ("Asia/Tokyo", "10:00", Some("Sun")),
            ("America/New_York", "21:00", None),
        ] {
            let there = reading_beside(said, &at, &zone(name), Format::TwentyFour);
            assert_eq!((there.time.as_str(), there.day.as_deref()), (time, day));
        }
    }

    #[test]
    fn a_fixed_offset_zone_reads_the_same_way() {
        let now = at("2026-08-15T23:15:00Z", "UTC");
        let there = reading(
            &now,
            &TimeZone::fixed(jiff::tz::offset(5)),
            Format::TwentyFour,
        );
        assert_eq!(there.time, "04:15");
        assert_eq!(there.day.as_deref(), Some("Sun"));
    }

    #[test]
    fn an_unknown_zone_does_not_resolve() {
        assert!(TimeZone::get("Mars/Olympus_Mons").is_err());
    }

    #[test]
    fn pins_a_time_in_another_zone() {
        // 12:00Z is 21:00 in Tokyo, so "today there" is still the 15th; 09:30
        // that morning in Tokyo was 00:30Z.
        let now = at("2026-08-15T12:00:00Z", "UTC");
        let pinned = pin("09:30", &zone("Asia/Tokyo"), &now).expect("a valid pin");
        assert_eq!(
            reading(&pinned, &zone("Asia/Tokyo"), Format::TwentyFour).time,
            "09:30"
        );
        assert_eq!(
            reading(&pinned, &zone("UTC"), Format::TwentyFour).time,
            "00:30"
        );
    }

    #[test]
    fn a_pin_keeps_home_as_the_day_reference() {
        // Kiritimati is already on the 16th; pinning 09:00 there lands at
        // 19:00Z on the 15th, so from home it reads as Sunday.
        let now = at("2026-08-15T12:00:00Z", "UTC");
        let pinned = pin("09:00", &zone("Pacific/Kiritimati"), &now).expect("a valid pin");
        let there = reading(&pinned, &zone("Pacific/Kiritimati"), Format::TwentyFour);
        assert_eq!(there.time, "09:00");
        assert_eq!(there.day.as_deref(), Some("Sun"));
    }

    #[test]
    fn a_time_skipped_by_dst_still_pins() {
        // New York's clocks jump from 02:00 to 03:00 on 2026-03-08; 02:30
        // resolves to the other side of the gap instead of failing.
        let now = at("2026-03-08T12:00:00Z", "UTC");
        let pinned = pin("02:30", &zone("America/New_York"), &now).expect("a valid pin");
        assert_eq!(
            reading(&pinned, &zone("America/New_York"), Format::TwentyFour).time,
            "03:30"
        );
    }

    #[test]
    fn pins_a_twelve_hour_time() {
        let now = at("2026-08-15T12:00:00Z", "UTC");
        for (text, expected) in [
            ("9:30 am", "09:30"),
            ("9:30 pm", "21:30"),
            ("12:00 am", "00:00"),
            ("12:00 pm", "12:00"),
            ("9:30PM", "21:30"),
            (" 9:30 Pm ", "21:30"),
        ] {
            let pinned = pin(text, &zone("UTC"), &now).expect(text);
            assert_eq!(
                reading(&pinned, &zone("UTC"), Format::TwentyFour).time,
                expected,
                "{text:?}"
            );
        }
    }

    #[test]
    fn text_that_is_not_a_time_does_not_pin() {
        let now = at("2026-08-15T12:00:00Z", "UTC");
        for text in [
            "", "noon", "25:00", "12:60", "-1:30", "1:2:3", "0:30 am", "13:00 pm", "9:30 xm",
        ] {
            assert_eq!(pin(text, &zone("UTC"), &now), None, "{text:?}");
        }
    }

    #[test]
    fn reads_hours_alone_and_without_a_colon() {
        for (text, expected) in [
            ("9", (9, 0)),
            ("09", (9, 0)),
            ("17", (17, 0)),
            ("0", (0, 0)),
            ("9pm", (21, 0)),
            ("9 P", (21, 0)),
            ("12a", (0, 0)),
            ("12 pm", (12, 0)),
            ("0930", (9, 30)),
            ("1430", (14, 30)),
            ("0930pm", (21, 30)),
            ("9:05a", (9, 5)),
            ("23:59", (23, 59)),
        ] {
            assert_eq!(wall(text), Some(expected), "{text:?}");
        }
    }

    #[test]
    fn a_prefix_of_a_time_is_not_one() {
        for text in [
            "14:3", "14:3x", "14:", ":30", "143", "14305", "1:300", "9 m", "9m", "9:30 a m", "pm",
            "+9", "9.30", "１４", "24", "0pm", "13p", "1460", "2400",
        ] {
            assert_eq!(wall(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_pin_keeps_the_reference_day() {
        // Pinned on tomorrow, 2026-11-02 at 06:45 here; 09:00 typed into
        // Quito stays on the 2nd rather than jumping back to the 1st.
        let reference = at("2026-11-02T11:45:00Z", "America/Guayaquil");
        let pinned = pin("09:00", &zone("America/Guayaquil"), &reference).expect("a valid pin");
        assert_eq!(
            pinned.to_string(),
            "2026-11-02T09:00:00-05:00[America/Guayaquil]"
        );
        // The day is the reference's over there: 23:00Z on the 1st is
        // already the 2nd in Tokyo, so 09:00 there is the 2nd's.
        let reference = at("2026-11-01T23:00:00Z", "America/Guayaquil");
        let pinned = pin("09:00", &zone("Asia/Tokyo"), &reference).expect("a valid pin");
        assert_eq!(pinned.timestamp().to_string(), "2026-11-02T00:00:00Z");
    }

    #[test]
    fn day_shift_is_the_short_day_tag() {
        let here = jiff::civil::date(2026, 11, 1);
        assert_eq!(day_shift(here, here), None);
        assert_eq!(
            day_shift(here, jiff::civil::date(2026, 11, 2)).as_deref(),
            Some("+1")
        );
        assert_eq!(
            day_shift(here, jiff::civil::date(2026, 10, 31)).as_deref(),
            Some("\u{2212}1")
        );
        assert_eq!(
            day_shift(here, jiff::civil::date(2026, 11, 4)).as_deref(),
            Some("+3")
        );
    }

    #[test]
    fn a_day_label_names_the_month_only_on_its_first() {
        assert_eq!(day_label(jiff::civil::date(2026, 11, 2)), "Mon 2");
        assert_eq!(day_label(jiff::civil::date(2026, 12, 1)), "Tue 1 Dec");
    }

    #[test]
    fn the_grid_date_says_today_only_for_today() {
        let today = jiff::civil::date(2026, 11, 1);
        assert_eq!(grid_date(today, today), "today · Sun 1 Nov");
        assert_eq!(
            grid_date(jiff::civil::date(2026, 11, 2), today),
            "Mon 2 Nov"
        );
        assert_eq!(
            grid_date(jiff::civil::date(2026, 10, 30), today),
            "Fri 30 Oct"
        );
    }

    #[test]
    fn a_held_moment_names_its_date_in_the_clock_it_was_said_in() {
        // 21:00 on the 8th in Guayaquil, already 11:00 on the 9th in Tokyo.
        let evening = at("2026-12-09T02:00:00Z", "America/Guayaquil");
        let there = evening.with_time_zone(zone("Asia/Tokyo"));
        let pair = |when: &str, whose: &str| (when.to_string(), whose.to_string());
        assert_eq!(
            moment(&there, Some("Tokyo"), Format::TwentyFour),
            pair("Wed 9 Dec · 11:00", "in Tokyo")
        );
        assert_eq!(
            moment(&evening, None, Format::TwentyFour),
            pair("Tue 8 Dec · 21:00", "here")
        );
        assert_eq!(
            moment(&evening, None, Format::Twelve),
            pair("Tue 8 Dec · 9:00 pm", "here")
        );
    }

    #[test]
    fn the_wait_runs_to_the_top_of_the_next_minute() {
        let now = at("2026-08-15T12:00:00Z", "UTC");
        assert_eq!(until_next_minute(&now), Duration::from_millis(60_050));

        let now = at("2026-08-15T12:00:59Z", "UTC");
        assert_eq!(until_next_minute(&now), Duration::from_millis(1_050));

        let now = at("2026-08-15T12:00:30.250Z", "UTC");
        assert_eq!(until_next_minute(&now), Duration::from_millis(29_800));
    }

    #[test]
    fn hour_labels_drop_round_minutes_only_in_twelve_hour_time() {
        for (hour, minute, expected) in [(0, 0, "00:00"), (9, 30, "09:30"), (23, 0, "23:00")] {
            assert_eq!(hour_label(hour, minute, Format::TwentyFour), expected);
        }
        for (hour, minute, expected) in [
            (0, 0, "12 am"),
            (9, 0, "9 am"),
            (5, 30, "5:30 am"),
            (12, 0, "12 pm"),
            (13, 45, "1:45 pm"),
            (23, 0, "11 pm"),
        ] {
            assert_eq!(hour_label(hour, minute, Format::Twelve), expected);
        }
    }

    #[test]
    fn an_hour_mark_says_which_half_only_in_twelve_hour_time() {
        for (hour, bare, half) in [(0, "00", "12 am"), (9, "09", "9 am"), (21, "21", "9 pm")] {
            assert_eq!(hour_mark(hour, Format::TwentyFour), bare);
            assert_eq!(hour_mark(hour, Format::Twelve), half);
        }
    }

    #[test]
    fn offsets_read_as_signed_hours_with_minutes_when_off_the_hour() {
        assert_eq!(
            offset_label(Offset::from_seconds(0).expect("a valid offset")),
            "UTC"
        );
        assert_eq!(
            offset_label(Offset::from_seconds(3600).expect("a valid offset")),
            "+1"
        );
        assert_eq!(
            offset_label(Offset::from_seconds(-5 * 3600).expect("a valid offset")),
            "\u{2212}5"
        );
        assert_eq!(
            offset_label(Offset::from_seconds(5 * 3600 + 1800).expect("a valid offset")),
            "+5:30"
        );
        assert_eq!(
            offset_label(Offset::from_seconds(-(3 * 3600 + 1800)).expect("a valid offset")),
            "\u{2212}3:30"
        );
    }

    #[test]
    fn zone_detail_names_the_abbreviation_and_daylight_status() {
        let july = at("2026-07-15T12:00:00Z", "America/New_York");
        assert_eq!(
            zone_detail(&zone("America/New_York"), &july),
            "America/New_York · EDT · UTC\u{2212}4 · daylight time"
        );
        let january = at("2026-01-15T12:00:00Z", "America/New_York");
        assert_eq!(
            zone_detail(&zone("America/New_York"), &january),
            "America/New_York · EST · UTC\u{2212}5 · standard time"
        );
    }

    #[test]
    fn zone_detail_drops_a_numeric_abbreviation_for_the_offset() {
        // tzdb calls Ecuador "-05"; the detail reads as the grid head does.
        let now = at("2026-07-15T12:00:00Z", "America/Guayaquil");
        let detail = zone_detail(&zone("America/Guayaquil"), &now);
        assert_eq!(detail, "America/Guayaquil · UTC\u{2212}5 · standard time");
        let now = at("2026-07-15T12:00:00Z", "Asia/Kathmandu");
        assert_eq!(
            zone_detail(&zone("Asia/Kathmandu"), &now),
            "Asia/Kathmandu · UTC+5:45 · standard time"
        );
    }

    #[test]
    fn zone_detail_does_not_repeat_utc() {
        let now = at("2026-07-15T12:00:00Z", "UTC");
        assert_eq!(zone_detail(&TimeZone::UTC, &now), "UTC · standard time");
    }

    #[test]
    fn city_detail_leads_with_the_label() {
        let now = at("2026-07-15T12:00:00Z", "America/Guayaquil");
        assert_eq!(
            city_detail("Tokyo, Japan", Some(&zone("Asia/Tokyo")), &now),
            "Tokyo, Japan · Asia/Tokyo · JST · 14 hours ahead of here · standard time"
        );
        assert_eq!(
            city_detail("Quito, Ecuador", Some(&zone("America/Guayaquil")), &now),
            "Quito, Ecuador · America/Guayaquil · UTC\u{2212}5 · standard time"
        );
        assert_eq!(city_detail("Nowhere", None, &now), "Nowhere");
    }

    #[test]
    fn other_zones_are_named_from_here() {
        let now = at("2026-07-15T12:00:00Z", "America/Guayaquil");
        assert_eq!(
            zone_detail(&zone("Asia/Kathmandu"), &now),
            "Asia/Kathmandu · 10 hours 45 minutes ahead of here · standard time"
        );
        assert_eq!(
            zone_detail(&zone("America/Los_Angeles"), &now),
            "America/Los_Angeles · PDT · 2 hours behind here · daylight time"
        );
        // Level with here in July, but a different zone, so not here.
        assert_eq!(
            zone_detail(&zone("America/Chicago"), &now),
            "America/Chicago · CDT · same time as here · daylight time"
        );
    }

    #[test]
    fn heads_read_hours_from_here() {
        let now = at("2026-07-15T12:00:00Z", "America/Guayaquil");
        assert_eq!(shift_label(&zone("Pacific/Kiritimati"), &now), "+19");
        assert_eq!(shift_label(&zone("Asia/Kathmandu"), &now), "+10:45");
        assert_eq!(shift_label(&zone("America/Los_Angeles"), &now), "\u{2212}2");
        assert_eq!(shift_label(&zone("America/Guayaquil"), &now), "±0");
        assert_eq!(
            shift_detail(&zone("America/St_Johns"), &now),
            "2 hours 30 minutes ahead of here"
        );
        assert_eq!(
            shift_detail(
                &zone("Asia/Tokyo"),
                &at("2026-07-15T12:00:00Z", "Asia/Seoul")
            ),
            "same time as here"
        );
    }

    #[test]
    fn a_zone_loaded_by_name_is_here_when_the_names_match() {
        let now = at("2026-07-15T12:00:00Z", "America/Guayaquil");
        assert!(is_here(&zone("America/Guayaquil"), &now));
        assert!(!is_here(&zone("America/Bogota"), &now));
    }

    #[test]
    fn twelve_hour_halves_are_lower_case_everywhere() {
        let now = at("2026-08-15T21:00:00Z", "UTC");
        let list = reading(&now, &zone("UTC"), Format::Twelve).time;
        assert_eq!(list, "9:00 pm");
        assert_eq!(hour_label(21, 0, Format::Twelve), "9 pm");
        assert_eq!(hour_label(21, 30, Format::Twelve), "9:30 pm");
    }
}
