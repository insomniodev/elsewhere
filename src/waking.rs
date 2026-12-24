//! When the people of a place are awake, and how many places are at once, over
//! the day around the shown moment. Kept gpui-free so it can be tested.

use std::borrow::Borrow;
use std::ops::Range;

use jiff::civil::Date;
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

/// The shown time moves by quarter hours, however it is moved.
pub const STEP_MINUTES: i64 = 15;

/// How many places are named before the rest are only counted.
const NAMED: usize = 3;

pub fn is_awake(zone: &TimeZone, at: Timestamp) -> bool {
    (WAKES..SLEEPS).contains(&zone.to_datetime(at).hour())
}

/// How many of `places` are awake. One whose zone is unknown (`None`) never is:
/// nobody can say so, and a count that guessed would promise a time to meet.
/// It is still one of the places, so the count falls short of them all.
pub fn count(places: &[Option<&TimeZone>], at: Timestamp) -> usize {
    places
        .iter()
        .flatten()
        .filter(|zone| is_awake(zone, at))
        .count()
}

/// "Tokyo, Sydney", or "Tokyo, Sydney, Perth and 4 more". Never "and 1 more",
/// whose room the one name could have had.
pub fn named(places: &[impl Borrow<str>]) -> String {
    match places.split_at_checked(NAMED) {
        Some((first, rest)) if rest.len() > 1 => {
            format!("{} and {} more", first.join(", "), rest.len())
        }
        _ => places.join(", "),
    }
}

/// How many steps carry the day `across`, a share of the window's width.
pub fn steps(across: f32) -> i64 {
    (across * (HOURS * 60 / STEP_MINUTES) as f32).round() as i64
}

/// The time that passes `across` a share of the window's width.
pub fn passing(across: f32) -> SignedDuration {
    let day = SignedDuration::from_hours(HOURS).as_millis() as f64;
    SignedDuration::from_millis((f64::from(across) * day) as i64)
}

/// The quarter hour by `zone`'s clock nearest `at`.
///
/// Told from the clock but moved in seconds that pass, as rounding the clock's
/// own reading would jump the hour that repeats when it goes back.
pub fn nearest_quarter(at: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let quarter = STEP_MINUTES * 60;
    let at = at.as_second();
    let offset = zone.to_offset(Timestamp::from_second(at).ok()?).seconds();
    let past = (at + i64::from(offset)).rem_euclid(quarter);
    let before = at - past;
    let nearest = if past * 2 < quarter {
        before
    } else {
        before + quarter
    };
    Timestamp::from_second(nearest).ok()
}

/// A stretch of the window through which as many places are awake.
#[derive(Debug, PartialEq)]
pub struct Stretch {
    /// As fractions of the window's width.
    pub span: Range<f32>,
    pub awake: usize,
    /// Whether no other stretch has more: the best the window offers.
    pub most: bool,
}

/// What the window's axis says at a point.
#[derive(Debug, PartialEq)]
pub enum Mark {
    /// The clock reads this hour, on the dot.
    Hour(i8),
    /// The date becomes this one.
    Day(Date),
}

/// Hours between the axis' marks.
const EVERY: usize = 3;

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

    /// The window cut wherever the count of `places` awake changes, end to
    /// end. Counted as `count` does. One place turning in as another wakes
    /// changes nothing.
    pub fn stretches(&self, places: &[Option<&TimeZone>]) -> Vec<Stretch> {
        let mut turns: Vec<(f32, isize)> = places
            .iter()
            .flatten()
            .flat_map(|zone| self.awake(zone))
            .flat_map(|span| [(span.start, 1), (span.end, -1)])
            // Closes the last stretch.
            .chain([(1., 0)])
            .collect();
        turns.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut stretches: Vec<Stretch> = Vec::new();
        let (mut from, mut awake) = (0., 0_usize);
        for (at, turn) in turns {
            if at > from {
                match stretches.last_mut() {
                    Some(last) if last.awake == awake => last.span.end = at,
                    _ => stretches.push(Stretch {
                        span: from..at,
                        awake,
                        most: false,
                    }),
                }
                from = at;
            }
            // Never below none: a place only turns in after it woke.
            awake = awake.saturating_add_signed(turn);
        }
        let most = stretches.iter().map(|stretch| stretch.awake).max();
        for stretch in &mut stretches {
            stretch.most = Some(stretch.awake) == most;
        }
        stretches
    }

    /// The marks of an axis in `zone`'s clock, as fractions of the window's
    /// width, earliest first: every third hour, and each date as it begins. A
    /// date stands in for its own first two hours, 00 and 03, whose room its
    /// name takes.
    ///
    /// Looked up on the clock, so they fall where it reads the hour whatever
    /// its offset. An hour the clocks skip has no mark, and one they repeat
    /// has it the first time round.
    pub fn axis(&self, zone: &TimeZone) -> Vec<(f32, Mark)> {
        let inside = |at: Timestamp| Some(self.fraction(at)).filter(|x| (0. ..1.).contains(x));
        zone.to_datetime(self.start)
            .date()
            .series(Span::new().days(1))
            // A date an hour short can begin and end inside the window.
            .take(3)
            .flat_map(|date| {
                // Not always midnight, which some zones' clocks skip; the
                // date is then the first instant after. A date skipped whole
                // resolves into the next.
                let begins = zone
                    .to_timestamp(date.at(0, 0, 0, 0))
                    .ok()
                    .filter(|at| zone.to_datetime(*at).date() == date)
                    .and_then(inside);
                let first = if begins.is_some() { 6 } else { 0 };
                let hours = (first..24).step_by(EVERY).filter_map(move |hour| {
                    let wall = date.at(hour, 0, 0, 0);
                    let at = zone.to_timestamp(wall).ok()?;
                    let reads = zone.to_datetime(at) == wall;
                    Some((inside(at).filter(|_| reads)?, Mark::Hour(hour)))
                });
                begins
                    .map(|x| (x, Mark::Day(date)))
                    .into_iter()
                    .chain(hours)
            })
            .collect()
    }

    /// The quarter hour by `zone`'s clock nearest `x`, a fraction of the
    /// window's width. Never one outside the window, where nothing could mark
    /// it.
    pub fn quarter(&self, x: f32, zone: &TimeZone) -> Option<Timestamp> {
        let nearest = nearest_quarter(self.start.checked_add(passing(x)).ok()?, zone)?;
        let inward = match self.fraction(nearest) {
            x if x < 0. => 1,
            x if x >= 1. => -1,
            _ => 0,
        };
        nearest
            .checked_add(SignedDuration::from_mins(inward * STEP_MINUTES))
            .ok()
    }

    /// Where `at` falls, as a fraction of the window's width: outside 0 to 1
    /// for an instant outside the window.
    pub fn fraction(&self, at: Timestamp) -> f32 {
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

    /// A fraction of the window as minutes into it, of its 1440.
    fn minutes(fraction: f32) -> i32 {
        (fraction * 1440.).round() as i32
    }

    /// The awake spans as minutes into the window.
    fn awake(moment: &str, name: &str) -> Vec<(i32, i32)> {
        Window::around(at(moment))
            .awake(&zone(name))
            .into_iter()
            .map(|span| (minutes(span.start), minutes(span.end)))
            .collect()
    }

    /// Each stretch as the minutes it runs between, how many are awake, and
    /// whether it is the best there is.
    fn stretches(moment: &str, places: &[Option<&TimeZone>]) -> Vec<(i32, i32, usize, bool)> {
        Window::around(at(moment))
            .stretches(places)
            .into_iter()
            .map(|Stretch { span, awake, most }| {
                (minutes(span.start), minutes(span.end), awake, most)
            })
            .collect()
    }

    /// The axis as "minutes in: label".
    fn axis(moment: &str, name: &str) -> Vec<String> {
        Window::around(at(moment))
            .axis(&zone(name))
            .into_iter()
            .map(|(x, mark)| match mark {
                Mark::Hour(hour) => format!("{}: {hour:02}", minutes(x)),
                Mark::Day(date) => format!("{}: {date}", minutes(x)),
            })
            .collect()
    }

    /// Here in Guayaquil, New York, São Paulo, Berlin, New Delhi, Tokyo and
    /// Sydney, all in December.
    fn seven() -> [TimeZone; 7] {
        [
            "America/Guayaquil",
            "America/New_York",
            "America/Sao_Paulo",
            "Europe/Berlin",
            "Asia/Kolkata",
            "Asia/Tokyo",
            "Australia/Sydney",
        ]
        .map(zone)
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

    #[test]
    fn the_stretches_split_the_window_where_the_count_changes() {
        // 09:41 in New York: from 03:41 there and 09:41 in Berlin.
        let zones = seven();
        assert_eq!(
            stretches("2026-12-08T14:41:00Z", &zones.each_ref().map(Some)),
            [
                // Berlin, New Delhi, Tokyo and Sydney. 139 minutes in, Sydney
                // turns in as São Paulo wakes, and four stay four.
                (0, 259, 4, false),
                // Guayaquil and New York wake, and Tokyo has turned in.
                (259, 469, 5, true),
                (469, 859, 4, false),
                (859, 979, 5, true),
                (979, 1069, 4, false),
                (1069, 1099, 5, true),
                (1099, 1339, 3, false),
                (1339, 1440, 4, false),
            ]
        );
        assert_eq!(
            count(&zones.each_ref().map(Some), at("2026-12-08T14:41:00Z")),
            5
        );
    }

    #[test]
    fn a_night_with_nobody_up_is_a_stretch_of_none() {
        let tokyo = zone("Asia/Tokyo");
        assert_eq!(
            stretches("2026-12-07T23:00:00Z", &[Some(&tokyo)]),
            [
                (0, 360, 0, false),
                (360, 360 + 14 * 60, 1, true),
                (360 + 14 * 60, 1440, 0, false)
            ]
        );
    }

    #[test]
    fn a_place_whose_zone_is_unknown_is_never_counted_awake() {
        let tokyo = zone("Asia/Tokyo");
        let places = [Some(&tokyo), None];
        let noon = "2026-12-08T03:00:00Z";
        assert_eq!(count(&places, at(noon)), 1);
        // The other place's best is still the best there is.
        assert_eq!(
            stretches(noon, &places),
            [
                (0, 120, 0, false),
                (120, 960, 1, true),
                (960, 1440, 0, false)
            ]
        );
        assert_eq!(count(&[None], at(noon)), 0);
        assert_eq!(stretches(noon, &[None]), [(0, 1440, 0, true)]);
    }

    #[test]
    fn the_stretch_at_the_moment_agrees_with_the_count() {
        // Every quarter hour around a change of clocks in two of the zones.
        let quarter = SignedDuration::from_mins(15);
        let zones = seven();
        let places = zones.each_ref().map(Some);
        for from in ["2026-03-07T00:00:00Z", "2026-10-31T00:00:00Z"] {
            for i in 0..3 * 24 * 4 {
                let moment = at(from) + quarter * i;
                let stretches = Window::around(moment).stretches(&places);
                let here = stretches
                    .iter()
                    .find(|stretch| stretch.span.contains(&MOMENT))
                    .expect("a stretch at the moment");
                assert_eq!(here.awake, count(&places, moment), "{moment}");
            }
        }
    }

    /// What `name`'s clock reads at the quarter hour nearest `minutes` into
    /// the window.
    fn quarter(moment: &str, name: &str, minutes: f32) -> String {
        let zone = zone(name);
        let at = Window::around(at(moment))
            .quarter(minutes / 1440., &zone)
            .expect("a quarter hour in the window");
        at.to_zoned(zone).strftime("%a %H:%M:%S").to_string()
    }

    #[test]
    fn a_point_on_the_track_is_the_quarter_hour_nearest_it() {
        // From 09:41 in Berlin, 15:41 there being the moment.
        let moment = "2026-12-08T14:41:00Z";
        for (minutes, expected) in [
            (360., "Tue 15:45:00"),
            (311., "Tue 14:45:00"),
            (312., "Tue 15:00:00"),
            (326., "Tue 15:00:00"),
            (327., "Tue 15:15:00"),
            (859., "Wed 00:00:00"),
        ] {
            assert_eq!(quarter(moment, "Europe/Berlin", minutes), expected);
        }
        // On its own clock, a quarter of an hour off the others' halves.
        assert_eq!(quarter(moment, "Asia/Kathmandu", 360.), "Tue 20:30:00");
    }

    #[test]
    fn the_quarter_hour_at_either_end_is_one_the_window_holds() {
        // From 09:36 to 09:36, whose nearest quarter hour is just before it;
        // and from 09:41, whose nearest is just after.
        let berlin = "Europe/Berlin";
        assert_eq!(quarter("2026-12-08T14:36:00Z", berlin, 0.), "Tue 09:45:00");
        assert_eq!(
            quarter("2026-12-08T14:41:00Z", berlin, 1440.),
            "Wed 09:30:00"
        );
        // On the quarter, the window opens on one and closes before one.
        assert_eq!(quarter("2026-12-08T14:45:00Z", berlin, 0.), "Tue 09:45:00");
        assert_eq!(
            quarter("2026-12-08T14:45:00Z", berlin, 1440.),
            "Wed 09:30:00"
        );
    }

    #[test]
    fn a_change_of_clocks_leaves_every_point_its_nearest_quarter_hour() {
        for (moment, name) in [
            // Both windows open six hours before the clocks change.
            ("2026-03-08T07:00:00Z", "America/New_York"),
            ("2026-11-01T06:00:00Z", "America/New_York"),
            // Half an hour, back.
            ("2026-04-04T15:00:00Z", "Australia/Lord_Howe"),
        ] {
            let zone = zone(name);
            let window = Window::around(at(moment));
            for minute in 8..1432_i16 {
                let found = window
                    .quarter(f32::from(minute) / 1440., &zone)
                    .expect("a quarter hour in the window");
                let away = (f32::from(minute) - window.fraction(found) * 1440.).abs();
                assert!(away <= 7.6, "{name}: {found} is {away} from {minute}");
                assert_eq!(zone.to_datetime(found).minute() % 15, 0, "{name}: {found}");
            }
        }
    }

    #[test]
    fn a_whole_track_is_a_day_of_steps() {
        assert_eq!(steps(1.), 96);
        assert_eq!(steps(-0.25), -24);
        // Nearest, so the day keeps up with the hand.
        assert_eq!(steps(0.4 / 96.), 0);
        assert_eq!(steps(0.6 / 96.), 1);
        assert_eq!(steps(-2.6 / 96.), -3);
        // No end to it.
        assert_eq!(steps(10.5), 1008);
    }

    #[test]
    fn a_long_list_of_places_is_cut_to_a_count() {
        let places = ["Tokyo", "Sydney", "Perth", "Auckland", "Suva"];
        assert_eq!(named(&places[..0]), "");
        assert_eq!(named(&places[..2]), "Tokyo, Sydney");
        assert_eq!(named(&places[..4]), "Tokyo, Sydney, Perth, Auckland");
        assert_eq!(named(&places), "Tokyo, Sydney, Perth and 2 more");
    }

    #[test]
    fn the_axis_marks_every_third_hour_and_the_date() {
        // 09:41 in Guayaquil. The date stands in for 00 and 03.
        assert_eq!(
            axis("2026-12-08T14:41:00Z", "America/Guayaquil"),
            [
                "139: 06",
                "319: 09",
                "499: 12",
                "679: 15",
                "859: 18",
                "1039: 21",
                "1219: 2026-12-09",
            ]
        );
    }

    #[test]
    fn a_half_hour_zones_marks_fall_on_its_own_hours() {
        // 20:11 in New Delhi: from 14:11, where the other clocks' marks would
        // be half an hour out.
        assert_eq!(
            axis("2026-12-08T14:41:00Z", "Asia/Kolkata"),
            [
                "49: 15",
                "229: 18",
                "409: 21",
                "589: 2026-12-09",
                "949: 06",
                "1129: 09",
                "1309: 12",
            ]
        );
    }

    #[test]
    fn three_am_is_marked_when_its_midnight_is_out_of_the_window() {
        // From 00:30 in Tokyo.
        assert_eq!(
            axis("2026-12-07T21:30:00Z", "Asia/Tokyo"),
            [
                "150: 03",
                "330: 06",
                "510: 09",
                "690: 12",
                "870: 15",
                "1050: 18",
                "1230: 21",
                "1410: 2026-12-09",
            ]
        );
    }

    #[test]
    fn the_window_opening_on_a_mark_has_it_and_closing_on_one_does_not() {
        // From midnight in Tokyo to midnight.
        let marks = axis("2026-12-07T21:00:00Z", "Asia/Tokyo");
        assert_eq!(marks[0], "0: 2026-12-08");
        assert_eq!(marks.last().map(String::as_str), Some("1260: 21"));
    }

    #[test]
    fn a_short_day_brings_the_marks_after_it_forward() {
        // From 23:30 in New York on the eve of 2026-03-08, a day of 23 hours:
        // midnight to six is five of them, and the next date begins too.
        assert_eq!(
            axis("2026-03-08T10:30:00Z", "America/New_York"),
            [
                "30: 2026-03-08",
                "330: 06",
                "510: 09",
                "690: 12",
                "870: 15",
                "1050: 18",
                "1230: 21",
                "1410: 2026-03-09",
            ]
        );
    }

    #[test]
    fn an_hour_the_clocks_skip_has_no_mark() {
        // Kyiv's clocks go from 03:00 to 04:00 on 2026-03-29. From 01:00.
        assert_eq!(
            axis("2026-03-29T05:00:00Z", "Europe/Kyiv")[..2],
            ["240: 06", "420: 09"]
        );
    }

    #[test]
    fn an_hour_the_clocks_repeat_is_marked_once() {
        // And back from 04:00 to 03:00 on 2026-10-25. From 02:00.
        assert_eq!(
            axis("2026-10-25T05:00:00Z", "Europe/Kyiv")[..3],
            ["60: 03", "300: 06", "480: 09"]
        );
    }

    #[test]
    fn a_date_whose_midnight_is_skipped_begins_when_the_clocks_do() {
        // Beirut's go from 00:00 to 01:00 on 2026-03-29. From 22:00.
        assert_eq!(
            axis("2026-03-29T02:00:00Z", "Asia/Beirut")[..2],
            ["120: 2026-03-29", "420: 06"]
        );
    }

    #[test]
    fn a_date_a_zone_skipped_has_no_line() {
        // Samoa again, from 9 pm on the 29th.
        assert_eq!(
            axis("2011-12-30T13:00:00Z", "Pacific/Apia")[..3],
            ["0: 21", "180: 2011-12-31", "540: 06"]
        );
    }
}
