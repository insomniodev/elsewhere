//! The shown moment as plain text, to paste into a message: what the list
//! shows, for someone who has no list. Kept gpui-free so it can be tested.

use jiff::Zoned;
use jiff::tz::TimeZone;

use crate::clock::{self, Format};

/// A place as the list names it, and its clock. `None` for a zone this machine
/// does not know.
pub type Place<'a> = (String, Option<&'a TimeZone>);

/// "Fri 11 Dec · 17:30 in Berlin", then "Tokyo, Japan — Sat 01:30" for each of
/// `places`, in their order. The day is told where it is not the first line's,
/// as the list tags it.
///
/// `said` is the moment in the clock it was said in, and `held_in` whose clock
/// that is. `None` is live time, which is dated and no more: it is no longer
/// now by the time it is read.
pub fn message(
    said: &Zoned,
    held_in: Option<&str>,
    places: &[Place<'_>],
    format: Format,
) -> String {
    let title = match held_in {
        Some(place) => {
            let (when, whose) = clock::moment(said, Some(place), format);
            format!("{when} {whose}")
        }
        None => clock::dated(said.date()),
    };
    let lines = places.iter().map(|(name, zone)| match zone {
        Some(zone) => {
            let reading = clock::reading(said, zone, format);
            let day = reading
                .day
                .map_or_else(String::new, |day| format!("{day} "));
            format!("{name} — {day}{}", reading.time)
        }
        None => format!("{name} — {}", clock::UNKNOWN),
    });
    std::iter::once(title)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

/// "copied 7 times · Fri 11 Dec": what a `message` of so many places holds.
pub fn copied(places: usize, said: &Zoned) -> String {
    let times = if places == 1 { "time" } else { "times" };
    format!("copied {places} {times} · {}", clock::dated(said.date()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect("a zone this machine knows")
    }

    fn at(zoned: &str) -> Zoned {
        zoned.parse().expect("a valid zoned datetime")
    }

    fn text(
        said: &Zoned,
        held_in: Option<&str>,
        places: &[(&str, &str)],
        format: Format,
    ) -> String {
        let zones: Vec<_> = places.iter().map(|(_, name)| zone(name)).collect();
        let places: Vec<Place> = places
            .iter()
            .zip(&zones)
            .map(|((name, _), zone)| (name.to_string(), Some(zone)))
            .collect();
        message(said, held_in, &places, format)
    }

    const PLACES: [(&str, &str); 7] = [
        ("Guayaquil", "America/Guayaquil"),
        ("New York City, United States", "America/New_York"),
        ("São Paulo, Brazil", "America/Sao_Paulo"),
        ("Berlin, Germany", "Europe/Berlin"),
        ("New Delhi, India", "Asia/Kolkata"),
        ("Tokyo, Japan", "Asia/Tokyo"),
        ("Sydney, Australia", "Australia/Sydney"),
    ];

    #[test]
    fn a_held_moment_is_said_first_then_each_place_in_order() {
        let said = at("2026-12-11T17:30:00[Europe/Berlin]");
        assert_eq!(
            text(&said, Some("Berlin"), &PLACES, Format::TwentyFour),
            "Fri 11 Dec · 17:30 in Berlin\n\
             Guayaquil — 11:30\n\
             New York City, United States — 11:30\n\
             São Paulo, Brazil — 13:30\n\
             Berlin, Germany — 17:30\n\
             New Delhi, India — 22:00\n\
             Tokyo, Japan — Sat 01:30\n\
             Sydney, Australia — Sat 03:30"
        );
    }

    #[test]
    fn the_places_keep_the_order_they_come_in() {
        let said = at("2026-12-11T17:30:00[Europe/Berlin]");
        let places = [PLACES[6], PLACES[0], PLACES[3]];
        assert_eq!(
            text(&said, Some("Berlin"), &places, Format::TwentyFour),
            "Fri 11 Dec · 17:30 in Berlin\n\
             Sydney, Australia — Sat 03:30\n\
             Guayaquil — 11:30\n\
             Berlin, Germany — 17:30"
        );
    }

    #[test]
    fn live_time_is_dated_and_not_called_now() {
        let said = at("2026-12-08T11:34:20[America/Guayaquil]");
        assert_eq!(
            text(&said, None, &[PLACES[0], PLACES[6]], Format::TwentyFour),
            "Tue 8 Dec\n\
             Guayaquil — 11:34\n\
             Sydney, Australia — Wed 03:34"
        );
    }

    #[test]
    fn days_are_told_against_the_clock_the_moment_was_said_in() {
        // Said in Tokyo's Saturday, so it is the places still on Friday that
        // are tagged.
        let said = at("2026-12-12T01:30:00[Asia/Tokyo]");
        assert_eq!(
            text(&said, Some("Tokyo"), &PLACES[4..], Format::TwentyFour),
            "Sat 12 Dec · 01:30 in Tokyo\n\
             New Delhi, India — Fri 22:00\n\
             Tokyo, Japan — 01:30\n\
             Sydney, Australia — 03:30"
        );
    }

    #[test]
    fn a_twelve_hour_clock_is_used_throughout() {
        let said = at("2026-12-11T17:30:00[Europe/Berlin]");
        assert_eq!(
            text(&said, Some("Berlin"), &PLACES[3..6], Format::Twelve),
            "Fri 11 Dec · 5:30 pm in Berlin\n\
             Berlin, Germany — 5:30 pm\n\
             New Delhi, India — 10:00 pm\n\
             Tokyo, Japan — Sat 1:30 am"
        );
    }

    #[test]
    fn a_place_whose_zone_is_unknown_keeps_its_line() {
        let said = at("2026-12-11T17:30:00[Europe/Berlin]");
        let places = [("Nowhere, Atlantis".to_string(), None)];
        assert_eq!(
            message(&said, Some("Berlin"), &places, Format::TwentyFour),
            "Fri 11 Dec · 17:30 in Berlin\nNowhere, Atlantis — –:–"
        );
    }

    #[test]
    fn each_place_reads_its_own_side_of_a_change_of_clocks() {
        // New York's clocks have gone forward by then and Berlin's have not.
        let said = at("2026-03-10T09:00:00[America/New_York]");
        assert_eq!(
            text(
                &said,
                Some("New York City"),
                &[PLACES[3]],
                Format::TwentyFour
            ),
            "Tue 10 Mar · 09:00 in New York City\nBerlin, Germany — 14:00"
        );
    }

    #[test]
    fn the_notice_counts_the_places_and_names_the_date() {
        let said = at("2026-12-11T17:30:00[Europe/Berlin]");
        assert_eq!(copied(7, &said), "copied 7 times · Fri 11 Dec");
        assert_eq!(copied(1, &said), "copied 1 time · Fri 11 Dec");
    }
}
