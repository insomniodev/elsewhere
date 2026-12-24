//! Reading a moment out of what is typed in the search bar: a clock time,
//! alone or with a place, a weekday or both, in any order. "5pm", "17:30
//! tokyo", "lisbon 5pm fri". Kept gpui-free so it can be tested.
//!
//! The bar finds places first of all, and many are named like times ("Sun
//! City", "Paris 15 Vaugirard"), so a text that finds a place as it stands is
//! that place, and a word is only a place's if the index finds it.

use std::ops::Range;

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Zoned};

use crate::cities::City;
use crate::clock;
use crate::search::SearchIndex;

const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

/// The fewest letters of a weekday's name that stand for it.
const DAY_LETTERS: usize = 3;

/// A moment as it was typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// The city whose clock it is in, by geonameid. `None` is here's.
    pub place: Option<u32>,
    /// In that clock.
    pub said: Zoned,
}

/// What a text typed in the search bar asks for.
#[derive(Debug, Default)]
pub struct Answer {
    pub moment: Option<Moment>,
    /// The cities it finds, best first, by geonameid. The first is the
    /// moment's place, if it names one, but while its last word may yet be a
    /// day: the moment is read without that word, and these with it.
    pub places: Vec<u32>,
}

/// Reads `query` at `now`, which is in here's clock. At most `limit` places.
///
/// Whatever finds a place as it stands is left at that, but for a time with
/// nothing beside it, which is both: "17" is five in the afternoon and still
/// finds Paris 17.
pub fn answer(query: &str, index: &SearchIndex, now: &Zoned, limit: usize) -> Answer {
    let whole = index.search(query, limit);
    let named =
        named(query, index, limit).filter(|named| named.place.is_none() || whole.is_empty());
    let (moment, places) = match named {
        Some(named) if whole.is_empty() => (named.moment(now), named.places),
        Some(named) => (named.moment(now), whole),
        // A place with a day but no time yet, or half of one, "lisbon fri" or
        // "lisbon 17:", is on its way to a moment: the place is found already.
        None if whole.is_empty() => (None, index.search(&untimed(query), limit)),
        None => (None, whole),
    };
    Answer {
        moment,
        places: places.iter().map(|city| city.geonameid).collect(),
    }
}

/// What a text that names a time is made of.
struct Named<'a> {
    /// The hour and the minute.
    time: (i8, i8),
    day: Option<Weekday>,
    place: Option<&'a City>,
    /// What the words beside the time and the day find, best first.
    places: Vec<&'a City>,
}

impl Named<'_> {
    /// `None` when this machine does not know the place's zone, whose clock
    /// then says nothing.
    fn moment(&self, now: &Zoned) -> Option<Moment> {
        let zone = match self.place {
            Some(city) => TimeZone::get(&city.timezone).ok()?,
            None => now.time_zone().clone(),
        };
        Some(Moment {
            place: self.place.map(|city| city.geonameid),
            said: resolve(self.time, self.day, &zone, now)?,
        })
    }
}

/// When `zone`'s clock next reads `time` on a `day`: today over there, if it
/// is that day and the time is not past, else within the week. With no day,
/// it is today's over there even if past, as a time typed into a row is.
fn resolve(
    (hour, minute): (i8, i8),
    day: Option<Weekday>,
    zone: &TimeZone,
    now: &Zoned,
) -> Option<Zoned> {
    // A time a change of clocks skips or repeats resolves to jiff's
    // compatible choice rather than failing, as in `clock::pin`.
    let on = |date: Date| date.at(hour, minute, 0, 0).to_zoned(zone.clone()).ok();
    let today = now.with_time_zone(zone.clone()).date();
    let Some(day) = day else {
        return on(today);
    };
    let date = today
        .checked_add(Span::new().days(today.weekday().until(day)))
        .ok()?;
    let said = on(date)?;
    // The minute being read out now is not past yet.
    let past = said.timestamp() + SignedDuration::from_mins(1) <= now.timestamp();
    if past {
        on(date.checked_add(Span::new().days(7)).ok()?)
    } else {
        Some(said)
    }
}

/// A word and where it stands in the text.
type Word<'a> = (usize, &'a str);

/// The time, the day and the place `query` names, or `None` if some of it is
/// none of them, or there is no time.
fn named<'a>(query: &str, index: &'a SearchIndex, limit: usize) -> Option<Named<'a>> {
    let words: Vec<Word> = query.split_whitespace().enumerate().collect();
    times(&words).find_map(|(time, span)| {
        let rest: Vec<Word> = words
            .iter()
            .filter(|(at, _)| !span.contains(at))
            .copied()
            .collect();
        let find = |words: &[Word]| find(words, index, limit);
        beside(time, &rest, words.len() - 1, find)
    })
}

/// Every stretch of `words` that reads as a time, "5 pm" before its "5".
fn times<'a>(words: &'a [Word<'a>]) -> impl Iterator<Item = ((i8, i8), Range<usize>)> + 'a {
    (0..words.len()).flat_map(move |from| {
        [2, 1].into_iter().filter_map(move |len| {
            let span = from..from + len;
            let text: Vec<&str> = words.get(span.clone())?.iter().map(|(_, w)| *w).collect();
            Some((clock::wall(unstopped(&text.join(" ")))?, span))
        })
    })
}

/// `time` with what the words left around it name: a day, a place, both or
/// neither. `last` is where the text's last word stands, and `find` finds a
/// place's name.
fn beside<'a>(
    time: (i8, i8),
    rest: &[Word],
    last: usize,
    find: impl Fn(&[Word]) -> Option<Vec<&'a City>>,
) -> Option<Named<'a>> {
    let without = |skip: usize| {
        let kept: Vec<Word> = rest.iter().filter(|(at, _)| *at != skip).copied().collect();
        find(&kept)
    };
    let reads = |day, places: Vec<&'a City>| Named {
        time,
        day,
        place: places.first().copied(),
        places,
    };
    // A day still being typed, the "f" on the way to "5pm fri". It finds
    // places too, but reading the moment in the first of them would take every
    // view to Foshan's clock and back within a word.
    let begun = rest
        .last()
        .filter(|(at, word)| *at == last && begins_day(word))
        .map(|(at, _)| *at);

    // All of it a place. A day may be a word of its name, "sun city", but only
    // if the place found does have it, and never by itself. One only begun is
    // no day beside a whole one: "satu m" is on the way to Satu Mare.
    let whole = find(rest);
    let dayless = rest.iter().all(|(_, word)| weekday(word).is_none());
    let mut days = rest
        .iter()
        .filter(|(at, word)| weekday(word).is_some() || (dayless && begun == Some(*at)));
    let is_place = whole.as_ref().is_some_and(|places| {
        let its = |word| places.first().is_some_and(|city| has_word(city, word));
        days.all(|(_, word)| rest.len() > 1 && its(word))
    });
    if is_place {
        return whole.map(|places| reads(None, places));
    }
    for (at, word) in rest {
        if let Some(day) = weekday(word)
            && let Some(places) = without(*at)
        {
            return Some(reads(Some(day), places));
        }
    }
    // The moment is what it was before the day was begun, over the places the
    // word finds, should it turn out to be one of theirs.
    let before = reads(None, without(begun?)?);
    Some(match whole {
        Some(places) => Named { places, ..before },
        None => before,
    })
}

/// The places `words` name, best first: none for no words, and `None` for
/// words that name nothing. A place is named in one piece, and not by numbers
/// alone, which do find the likes of "Paris 09 Opéra" but were meant as a
/// time: "9 5pm" is neither.
fn find<'a>(words: &[Word], index: &'a SearchIndex, limit: usize) -> Option<Vec<&'a City>> {
    if words.is_empty() {
        return Some(Vec::new());
    }
    let apart = words.windows(2).any(|pair| pair[0].0 + 1 != pair[1].0);
    let numbers = words
        .iter()
        .all(|(_, word)| clock::wall(unstopped(word)).is_some());
    if apart || numbers {
        return None;
    }
    let words: Vec<&str> = words.iter().map(|(_, word)| *word).collect();
    let places = index.search(&words.join(" "), limit);
    (!places.is_empty()).then_some(places)
}

fn has_word(city: &City, word: &str) -> bool {
    city.asciiname
        .split(|c: char| !c.is_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case(unstopped(word)))
}

/// `query` less the words that name a day or begin a time or, at its end, a
/// day.
fn untimed(query: &str) -> String {
    let mut words: Vec<&str> = query.split_whitespace().collect();
    if words.len() > 1 && words.last().is_some_and(|word| begins_day(word)) {
        words.pop();
    }
    words.retain(|word| weekday(word).is_none() && !word.starts_with(|c: char| c.is_ascii_digit()));
    words.join(" ")
}

/// Without the comma a list has after a word: "lisbon, 5pm, fri".
fn unstopped(word: &str) -> &str {
    word.trim_end_matches(',')
}

/// "fri", "Friday" or anything between.
fn weekday(word: &str) -> Option<Weekday> {
    let word = unstopped(word);
    (word.len() >= DAY_LETTERS)
        .then(|| starting(word))
        .flatten()
}

fn begins_day(word: &str) -> bool {
    starting(word).is_some()
}

/// The first weekday whose name starts with `word`.
fn starting(word: &str) -> Option<Weekday> {
    let word = word.to_ascii_lowercase();
    DAYS.iter()
        .find(|(name, _)| !word.is_empty() && name.starts_with(&word))
        .map(|(_, day)| *day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cities;

    const LISBON: u32 = 1;
    const LISBON_MAINE: u32 = 2;
    const NEW_YORK: u32 = 3;
    const SUN_CITY: u32 = 4;
    const FRIDAY_HARBOR: u32 = 5;
    const MON: u32 = 6;
    const NICE: u32 = 7;
    const MAY_PEN: u32 = 8;
    const PARIS: u32 = 9;
    const PARIS_15: u32 = 10;
    const MARS: u32 = 11;
    const FRANKFURT: u32 = 12;

    fn index() -> SearchIndex {
        let city =
            |geonameid, name: &str, admin1: &str, country: &str, population, zone: &str| City {
                geonameid,
                name: name.to_string(),
                asciiname: name.to_string(),
                country: country.to_string(),
                admin1: admin1.to_string(),
                population,
                timezone: zone.to_string(),
                latitude: 0.0,
                longitude: 0.0,
            };
        let us = "United States";
        SearchIndex::new(vec![
            city(
                LISBON,
                "Lisbon",
                "Lisbon",
                "Portugal",
                517_802,
                "Europe/Lisbon",
            ),
            city(
                LISBON_MAINE,
                "Lisbon",
                "Maine",
                us,
                9_392,
                "America/New_York",
            ),
            city(
                NEW_YORK,
                "New York City",
                "New York",
                us,
                8_804_190,
                "America/New_York",
            ),
            city(
                SUN_CITY,
                "Sun City",
                "Arizona",
                us,
                37_499,
                "America/Phoenix",
            ),
            city(
                FRIDAY_HARBOR,
                "Friday Harbor",
                "Washington",
                us,
                2_613,
                "America/Los_Angeles",
            ),
            city(MON, "Mon", "Nagaland", "India", 26_328, "Asia/Kolkata"),
            city(NICE, "Nice", "Provence", "France", 342_669, "Europe/Paris"),
            city(
                MAY_PEN,
                "May Pen",
                "Clarendon",
                "Jamaica",
                44_755,
                "America/Jamaica",
            ),
            city(
                PARIS,
                "Paris",
                "Île-de-France",
                "France",
                2_138_551,
                "Europe/Paris",
            ),
            city(
                PARIS_15,
                "Paris 15 Vaugirard",
                "Île-de-France",
                "France",
                229_713,
                "Europe/Paris",
            ),
            city(MARS, "Olympus", "Tharsis", "Mars", 1, "Mars/Olympus_Mons"),
            city(
                FRANKFURT,
                "Frankfurt am Main",
                "Hesse",
                "Germany",
                650_000,
                "Europe/Berlin",
            ),
        ])
    }

    /// Tuesday 8 December 2026, 12:04 here, in Guayaquil.
    fn now() -> Zoned {
        at("2026-12-08T12:04:30", "America/Guayaquil")
    }

    fn at(datetime: &str, zone: &str) -> Zoned {
        format!("{datetime}[{zone}]")
            .parse()
            .expect("a valid zoned datetime")
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect("a zone this machine knows")
    }

    /// The place and the clock's date and time that `query` names at `now`.
    fn read_at(query: &str, now: &Zoned) -> Option<(Option<u32>, String)> {
        let moment = answer(query, &index(), now, 8).moment?;
        let said = moment.said.strftime("%a %-d %b %H:%M").to_string();
        Some((moment.place, said))
    }

    fn read(query: &str) -> Option<(Option<u32>, String)> {
        read_at(query, &now())
    }

    fn places(query: &str) -> Vec<u32> {
        answer(query, &index(), &now(), 8).places
    }

    fn says(place: Option<u32>, said: &str) -> Option<(Option<u32>, String)> {
        Some((place, said.to_string()))
    }

    #[test]
    fn a_place_a_time_and_a_day_read_in_any_order_and_case() {
        for query in [
            "lisbon 5pm fri",
            "lisbon fri 5pm",
            "5pm lisbon fri",
            "5pm fri lisbon",
            "fri lisbon 5pm",
            "fri 5pm lisbon",
            "  LISBON   5PM  Friday ",
            "lisbon, 5pm, fri",
            "lisbon 5 pm fri",
            "Lisbon 17:00 frid",
            "lisbon 17 fri",
            "lisbon 1700 fri",
            "lisbon 5p fri",
        ] {
            assert_eq!(
                read(query),
                says(Some(LISBON), "Fri 11 Dec 17:00"),
                "{query:?}"
            );
        }
    }

    #[test]
    fn a_time_alone_is_todays_here() {
        for (query, said) in [
            ("5pm", "Tue 8 Dec 17:00"),
            ("5:30 pm", "Tue 8 Dec 17:30"),
            ("17", "Tue 8 Dec 17:00"),
            // Past, and still today's.
            ("9", "Tue 8 Dec 09:00"),
            ("0:05", "Tue 8 Dec 00:05"),
        ] {
            assert_eq!(read(query), says(None, said), "{query:?}");
        }
        assert_eq!(read("5pm fri"), says(None, "Fri 11 Dec 17:00"));
    }

    #[test]
    fn with_no_day_it_is_today_by_the_places_own_calendar() {
        // 21:00 on Tuesday here is already Wednesday in Lisbon.
        let evening = at("2026-12-08T21:00:00", "America/Guayaquil");
        assert_eq!(
            read_at("lisbon 9am", &evening),
            says(Some(LISBON), "Wed 9 Dec 09:00")
        );
        assert_eq!(read_at("9am", &evening), says(None, "Tue 8 Dec 09:00"));
    }

    #[test]
    fn a_weekday_is_the_next_one_its_time_is_still_to_come() {
        for (query, said) in [
            ("wed 5pm", "Wed 9 Dec 17:00"),
            ("mon 5pm", "Mon 14 Dec 17:00"),
            // Today is Tuesday, 12:04.
            ("tue 5pm", "Tue 8 Dec 17:00"),
            ("tue 12:04", "Tue 8 Dec 12:04"),
            ("tue 12:03", "Tue 15 Dec 12:03"),
            ("tue 9am", "Tue 15 Dec 09:00"),
        ] {
            assert_eq!(read(query), says(None, said), "{query:?}");
        }
        // Told by the place's calendar, where it is Wednesday at 02:00.
        let evening = at("2026-12-08T21:00:00", "America/Guayaquil");
        assert_eq!(
            read_at("lisbon wed 1am", &evening),
            says(Some(LISBON), "Wed 16 Dec 01:00")
        );
        assert_eq!(
            read_at("lisbon wed 3am", &evening),
            says(Some(LISBON), "Wed 9 Dec 03:00")
        );
    }

    #[test]
    fn a_weekday_a_week_on_keeps_its_time_across_a_change_of_clocks() {
        // New York's clocks go back on Sunday 1 November 2026.
        let friday = at("2026-10-30T18:00:00", "America/New_York");
        let moment = resolve(
            (17, 0),
            Some(Weekday::Friday),
            &zone("America/New_York"),
            &friday,
        );
        assert_eq!(
            moment.expect("a moment").to_string(),
            "2026-11-06T17:00:00-05:00[America/New_York]"
        );
    }

    #[test]
    fn a_time_the_clocks_skip_or_repeat_still_reads() {
        let new_york = zone("America/New_York");
        // 02:30 does not happen on 8 March 2026: it reads past the gap.
        let eve = at("2026-03-07T12:00:00", "America/New_York");
        let skipped = resolve((2, 30), Some(Weekday::Sunday), &new_york, &eve);
        assert_eq!(
            skipped.expect("a moment").to_string(),
            "2026-03-08T03:30:00-04:00[America/New_York]"
        );
        // 01:30 happens twice on 1 November: it is the first.
        let eve = at("2026-10-31T12:00:00", "America/New_York");
        let repeated = resolve((1, 30), Some(Weekday::Sunday), &new_york, &eve);
        assert_eq!(
            repeated.expect("a moment").to_string(),
            "2026-11-01T01:30:00-04:00[America/New_York]"
        );
    }

    #[test]
    fn a_place_is_named_as_the_search_finds_it() {
        for (query, place) in [
            ("new york 5pm", NEW_YORK),
            ("5pm fri new york", NEW_YORK),
            ("lisbon, maine 5pm", LISBON_MAINE),
            ("fri 5pm lisbon, mai", LISBON_MAINE),
            ("york 5pm", NEW_YORK),
            // "am" is a word of its name, not of the time.
            ("frankfurt am main 5", FRANKFURT),
            ("5 am frankfurt am main", FRANKFURT),
        ] {
            let found = read(query).unwrap_or_else(|| panic!("{query:?} is a moment"));
            assert_eq!(found.0, Some(place), "{query:?}");
        }
    }

    #[test]
    fn a_text_with_a_word_that_is_neither_is_no_moment() {
        for query in [
            "",
            "atlantis 5pm",
            "lisbon 5pm soon",
            // A place in two pieces, and two times.
            "new 5pm york",
            "5pm 6pm",
            "9 5pm",
            // Not whole times.
            "lisbon 17:",
            "lisbon 17:3",
            "lisbon 25:00",
            "lisbon 13pm",
            // A day names no time.
            "fri",
            "lisbon fri",
            // Nor do these.
            "noon",
            "midnight lisbon",
        ] {
            assert_eq!(read(query), None, "{query:?}");
        }
    }

    #[test]
    fn places_named_like_days_and_times_are_still_places() {
        for (query, place) in [
            ("friday harbor", FRIDAY_HARBOR),
            ("friday", FRIDAY_HARBOR),
            ("sun city", SUN_CITY),
            ("sun", SUN_CITY),
            ("mon", MON),
            ("nice", NICE),
            ("may", MAY_PEN),
            ("paris 15", PARIS_15),
            ("15 vaugirard", PARIS_15),
        ] {
            assert_eq!(read(query), None, "{query:?}");
            assert_eq!(places(query).first(), Some(&place), "{query:?}");
        }
        // A time by itself is one, and finds the places it did.
        assert_eq!(read("15"), says(None, "Tue 8 Dec 15:00"));
        assert_eq!(places("15"), [PARIS_15]);
    }

    #[test]
    fn a_weekday_belongs_to_the_place_that_has_it_in_its_name() {
        for (query, place, said) in [
            ("sun city 5pm", Some(SUN_CITY), "Tue 8 Dec 17:00"),
            ("5pm fri sun city", Some(SUN_CITY), "Fri 11 Dec 17:00"),
            ("sun city sun 5pm", Some(SUN_CITY), "Sun 13 Dec 17:00"),
            ("friday harbor 9am", Some(FRIDAY_HARBOR), "Tue 8 Dec 09:00"),
            ("sun 5pm", None, "Sun 13 Dec 17:00"),
            ("sun lisbon 5pm", Some(LISBON), "Sun 13 Dec 17:00"),
            // By itself it is the day, though there is a Mon.
            ("mon 5pm", None, "Mon 14 Dec 17:00"),
            ("mon mon 5pm", Some(MON), "Mon 14 Dec 17:00"),
            ("paris 15 5pm", Some(PARIS_15), "Tue 8 Dec 17:00"),
            ("nice 5", Some(NICE), "Tue 8 Dec 05:00"),
        ] {
            assert_eq!(read(query), says(place, said), "{query:?}");
        }
    }

    #[test]
    fn a_day_being_typed_leaves_the_moment_standing() {
        for query in [
            "lisbon 5pm",
            "lisbon 5pm f",
            "lisbon 5pm fr",
            "5pm lisbon f",
        ] {
            assert_eq!(
                read(query),
                says(Some(LISBON), "Tue 8 Dec 17:00"),
                "{query:?}"
            );
        }
        // Only at the end, where the typing is.
        assert_eq!(read("fr 5pm lisbon"), None);
    }

    #[test]
    fn a_day_being_typed_takes_the_moment_to_no_place_it_finds() {
        for query in ["5pm f", "5pm fr", "5 pm f", "5pm s", "5pm mo", "17 m"] {
            assert_eq!(read(query), says(None, "Tue 8 Dec 17:00"), "{query:?}");
        }
        assert_eq!(read("5pm fri"), says(None, "Fri 11 Dec 17:00"));
        // Nor from the place it has to another: Maine starts with an "m" too.
        assert_eq!(read("5pm lisbon, m"), says(Some(LISBON), "Tue 8 Dec 17:00"));
        // They are there to pick meanwhile.
        assert_eq!(places("5pm f"), [FRANKFURT, FRIDAY_HARBOR]);
        assert_eq!(places("5pm mo"), [MON]);
        assert_eq!(places("5pm lisbon, m"), [LISBON_MAINE]);
    }

    #[test]
    fn a_word_that_can_be_no_day_is_a_places_from_its_first_letter() {
        for (query, place, said) in [
            // A letter that begins none, or rules them all out.
            ("5pm l", LISBON, "Tue 8 Dec 17:00"),
            ("5pm fra", FRANKFURT, "Tue 8 Dec 17:00"),
            ("5pm frankfurt", FRANKFURT, "Tue 8 Dec 17:00"),
            // Not the last word, so not being typed.
            ("f 5pm", FRANKFURT, "Tue 8 Dec 17:00"),
            ("fr 5pm", FRANKFURT, "Tue 8 Dec 17:00"),
            // There is a day already.
            ("5pm fri f", FRANKFURT, "Fri 11 Dec 17:00"),
            ("fri 5pm f", FRANKFURT, "Fri 11 Dec 17:00"),
        ] {
            assert_eq!(read(query), says(Some(place), said), "{query:?}");
        }
    }

    #[test]
    fn a_place_is_found_beside_a_time_that_is_not_whole() {
        for query in [
            "lisbon fri",
            "fri lisbon",
            "lisbon f",
            "lisbon 17:",
            "17:3 lisbon",
        ] {
            assert_eq!(places(query), [LISBON, LISBON_MAINE], "{query:?}");
        }
        assert!(places("atlantis 5pm").is_empty());
        assert!(places("17:3").is_empty());
    }

    #[test]
    fn a_moments_place_leads_the_places_found() {
        let found = answer("5pm lisbon", &index(), &now(), 8);
        assert_eq!(found.moment.and_then(|moment| moment.place), Some(LISBON));
        assert_eq!(found.places, [LISBON, LISBON_MAINE]);
        assert!(places("5pm").is_empty());
    }

    #[test]
    fn a_place_whose_zone_is_unknown_is_found_but_tells_no_time() {
        assert_eq!(read("olympus 5pm"), None);
        assert_eq!(places("olympus 5pm"), [MARS]);
    }

    #[test]
    fn real_places_read_among_all_of_them() {
        let index = SearchIndex::new(cities::load());
        let read = |query| {
            let found = answer(query, &index, &now(), 8);
            let moment = found.moment?;
            let place = moment.place.and_then(|id| index.city(id));
            let name = place.map_or("here", |city| city.name.as_str());
            Some(format!("{name} {}", moment.said.strftime("%a %H:%M")))
        };
        for (query, expected) in [
            ("lisbon 5pm fri", "Lisbon Fri 17:00"),
            ("17:30 tokyo", "Tokyo Wed 17:30"),
            ("fri 9am berlin", "Berlin Fri 09:00"),
            ("são paulo 8", "São Paulo Tue 08:00"),
            ("sun city 5pm", "Sun City Tue 17:00"),
            ("mon repos mon 5pm", "Mon Repos Mon 17:00"),
            ("mon 5pm", "here Mon 17:00"),
            ("sat 9", "here Sat 09:00"),
            // The way to a Friday and to Salta.
            ("5pm f", "here Tue 17:00"),
            ("5pm fr", "here Tue 17:00"),
            ("5pm fri", "here Fri 17:00"),
            ("5pm s", "here Tue 17:00"),
            ("5pm sa", "here Tue 17:00"),
            ("5pm salta", "Salta Tue 17:00"),
            ("sun city 5pm s", "Sun City Tue 17:00"),
            // Names with the beginning of a day in them.
            ("5pm dai mo", "Dại Mỗ Wed 17:00"),
            ("5pm satu m", "Satu Mare Tue 17:00"),
        ] {
            assert_eq!(read(query).as_deref(), Some(expected), "{query:?}");
        }
        for query in [
            "sun city",
            "mon",
            "noon",
            "nice",
            "may",
            "thu dau mot",
            "paris 15",
            "marseille 01",
            "project 6",
            "mile 9",
            "1 decembrie",
            "6th of october",
        ] {
            assert_eq!(read(query), None, "{query:?}");
            assert!(
                !index.search(query, 1).is_empty(),
                "{query:?} finds a place"
            );
        }
    }
}
