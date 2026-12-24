//! When the people of a place are awake, over the day around the shown
//! moment. Kept gpui-free so it can be tested.

use std::ops::Range;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp};

/// The waking day by the local clock, half-open: 22:00 is already asleep.
const WAKES: i8 = 8;
const SLEEPS: i8 = 22;

/// The window's length, and how much of it lies before the moment: mostly
/// ahead, as that is where a time to meet would be.
const HOURS: i64 = 24;
const BEFORE: i64 = 6;

/// Where the moment sits in the window, as a fraction of its width. Always
/// there: the day slides under it.
pub const MOMENT: f32 = BEFORE as f32 / HOURS as f32;

pub fn is_awake(zone: &TimeZone, at: Timestamp) -> bool {
    (WAKES..SLEEPS).contains(&zone.to_datetime(at).hour())
}

/// The 24 hours around the shown moment. The same instants for every place,
/// so their strips line up and one under another reads as the same time.
pub struct Window {
    start: Timestamp,
}

impl Window {
    pub fn around(moment: Timestamp) -> Window {
        Window {
            start: moment
                .checked_sub(SignedDuration::from_hours(BEFORE))
                .unwrap_or(Timestamp::MIN),
        }
    }

    /// When `zone` is awake, earliest first, as fractions of the window's
    /// width and cut at its edges. Each end is looked up on its own date, so
    /// a night the clocks change is as long as it really was.
    pub fn awake(&self, zone: &TimeZone) -> Vec<Range<f32>> {
        zone.to_datetime(self.start)
            .date()
            .series(Span::new().days(1))
            // A third date's morning is always past the window's end.
            .take(2)
            .filter_map(|date| {
                let at = |hour| zone.to_timestamp(date.at(hour, 0, 0, 0)).ok();
                let from = self.fraction(at(WAKES)?).max(0.);
                let to = self.fraction(at(SLEEPS)?).min(1.);
                (from < to).then_some(from..to)
            })
            .collect()
    }

    /// Outside 0 to 1 for an instant outside the window.
    fn fraction(&self, at: Timestamp) -> f32 {
        let elapsed = at.duration_since(self.start).as_secs_f64();
        (elapsed / SignedDuration::from_hours(HOURS).as_secs_f64()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(instant: &str) -> Timestamp {
        instant.parse().expect("a valid timestamp")
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect("a zone this machine knows")
    }

    /// The awake spans as minutes into the window, of its 1440.
    fn awake(moment: &str, name: &str) -> Vec<(i32, i32)> {
        let minutes = |fraction: f32| (fraction * 1440.).round() as i32;
        Window::around(at(moment))
            .awake(&zone(name))
            .into_iter()
            .map(|span| (minutes(span.start), minutes(span.end)))
            .collect()
    }

    #[test]
    fn a_place_is_awake_from_eight_until_ten_at_night() {
        // Tokyo is +9, year round.
        let tokyo = zone("Asia/Tokyo");
        for (instant, expected) in [
            ("2026-12-07T22:59:59Z", false),
            ("2026-12-07T23:00:00Z", true),
            ("2026-12-08T12:59:59Z", true),
            ("2026-12-08T13:00:00Z", false),
        ] {
            assert_eq!(is_awake(&tokyo, at(instant)), expected, "{instant}");
        }
    }

    #[test]
    fn the_moment_sits_a_quarter_in() {
        // 08:00 in Tokyo: the waking day starts at the moment itself.
        assert_eq!(
            awake("2026-12-07T23:00:00Z", "Asia/Tokyo"),
            [(360, 360 + 14 * 60)]
        );
        assert_eq!(MOMENT * 1440., 360.);
    }

    #[test]
    fn a_waking_day_the_window_holds_whole_is_one_span() {
        // 09:41 in New York: from 03:41 there, so 8 am is 4:19 in.
        assert_eq!(
            awake("2026-12-08T14:41:00Z", "America/New_York"),
            [(259, 259 + 14 * 60)]
        );
    }

    #[test]
    fn a_waking_day_is_cut_at_the_edges() {
        // 15:41 in Berlin: the window runs from 09:41 to 09:41, so today's
        // span has already begun and tomorrow's has only started.
        assert_eq!(
            awake("2026-12-08T14:41:00Z", "Europe/Berlin"),
            [(0, 739), (1339, 1440)]
        );
    }

    #[test]
    fn a_half_hour_zone_wakes_on_its_own_clock() {
        // 20:11 in New Delhi, half an hour off everyone else's hours.
        assert_eq!(
            awake("2026-12-08T14:41:00Z", "Asia/Kolkata"),
            [(0, 469), (1069, 1440)]
        );
    }

    #[test]
    fn a_night_the_clocks_go_forward_is_an_hour_short() {
        // Midnight in New York on 2026-03-08, two hours before the change:
        // 10 pm to 8 am is nine hours.
        assert_eq!(
            awake("2026-03-08T05:00:00Z", "America/New_York"),
            [(0, 240), (240 + 9 * 60, 1440)]
        );
    }

    #[test]
    fn a_night_the_clocks_go_back_is_an_hour_long() {
        // Midnight in New York on 2026-11-01: eleven hours this time.
        assert_eq!(
            awake("2026-11-01T04:00:00Z", "America/New_York"),
            [(0, 240), (240 + 11 * 60, 1440)]
        );
    }

    #[test]
    fn a_date_a_zone_skipped_is_not_a_second_day() {
        // Samoa crossed the date line at the end of 2011-12-29 and had no
        // 30th. From 9 pm on the 29th: an hour awake, ten asleep, then the
        // 31st.
        assert_eq!(
            awake("2011-12-30T13:00:00Z", "Pacific/Apia"),
            [(0, 60), (60 + 10 * 60, 1440)]
        );
    }

    #[test]
    fn a_strip_agrees_with_whether_its_place_is_awake() {
        // Every quarter hour of the days either side of a change of clocks.
        let quarter = SignedDuration::from_mins(15);
        for (from, name) in [
            ("2026-03-07T00:00:00Z", "America/New_York"),
            ("2026-10-24T00:00:00Z", "Europe/Berlin"),
            ("2026-10-03T00:00:00Z", "Australia/Lord_Howe"),
            ("2026-12-08T00:00:00Z", "Asia/Kathmandu"),
        ] {
            let zone = zone(name);
            for i in 0..3 * 24 * 4 {
                let moment = at(from) + quarter * i;
                let lit = Window::around(moment)
                    .awake(&zone)
                    .iter()
                    .any(|span| span.contains(&MOMENT));
                assert_eq!(lit, is_awake(&zone, moment), "{name} at {moment}");
            }
        }
    }
}
