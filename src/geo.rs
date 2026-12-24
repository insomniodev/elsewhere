//! The sun's position, the night side and the nautical zones' clocks on a flat
//! map. Degrees in and out, kept gpui-free so it can be tested.

use jiff::Zoned;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// Degrees east and north, negative west and south.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

/// The map's crop: a whole equirectangular earth is mostly ice at both ends,
/// and cutting it buys height for everywhere else.
pub const NORTH: f64 = 84.0;
pub const SOUTH: f64 = -56.0;

/// Degrees of longitude to a nautical zone, and to an hour of the sun's way.
pub const ZONE_STEP: f64 = 15.0;

pub fn aspect() -> f64 {
    360.0 / (NORTH - SOUTH)
}

/// `(x, y)` as fractions of the cropped map, y down. Latitudes outside the
/// crop clamp to its edge.
pub fn project(p: LonLat) -> (f64, f64) {
    let x = (p.lon + 180.0) / 360.0;
    let y = (NORTH - p.lat) / (NORTH - SOUTH);
    (x, y.clamp(0.0, 1.0))
}

/// Where the sun is directly overhead.
///
/// Meeus, *Astronomical Algorithms* ch. 25 (low-precision solar position) and
/// eq. 28.3 (the equation of time): about an arcminute, far below a pixel.
pub fn subsolar(at: &Zoned) -> LonLat {
    let timestamp = at.timestamp();
    let unix = timestamp.as_second() as f64 + f64::from(timestamp.subsec_nanosecond()) / 1e9;
    let julian_day = unix / 86_400.0 + 2_440_587.5;
    let t = (julian_day - 2_451_545.0) / 36_525.0;

    let mean_longitude = 280.46646 + t * (36000.76983 + t * 0.0003032);
    let mean_anomaly = (357.52911 + t * (35999.05029 - t * 0.0001537)).to_radians();
    let eccentricity = 0.016708634 - t * (0.000042037 + t * 1.267e-7);
    let centre = (1.914602 - t * (0.004817 + t * 0.000014)) * mean_anomaly.sin()
        + (0.019993 - t * 0.000101) * (2.0 * mean_anomaly).sin()
        + 0.000289 * (3.0 * mean_anomaly).sin();

    // The moon's ascending node, the largest term of the nutation correction.
    let node = (125.04 - 1934.136 * t).to_radians();
    let apparent_longitude =
        (mean_longitude + centre - 0.00569 - 0.00478 * node.sin()).to_radians();
    let obliquity = (23.439291 - t * (0.0130042 + t * (1.64e-7 - t * 5.04e-7))
        + 0.00256 * node.cos())
    .to_radians();

    let declination = (obliquity.sin() * apparent_longitude.sin())
        .asin()
        .to_degrees();

    let y = (obliquity / 2.0).tan().powi(2);
    let l = mean_longitude.to_radians();
    let equation_of_time = y * (2.0 * l).sin() - 2.0 * eccentricity * mean_anomaly.sin()
        + 4.0 * eccentricity * y * mean_anomaly.sin() * (2.0 * l).cos()
        - 0.5 * y * y * (4.0 * l).sin()
        - 1.25 * eccentricity * eccentricity * (2.0 * mean_anomaly).sin();
    let minutes = equation_of_time.to_degrees() * 4.0;

    // Julian days start at noon; the +0.5 moves that to midnight.
    let ut_hours = (julian_day + 0.5).rem_euclid(1.0) * 24.0;
    let lon = -(15.0 * (ut_hours - 12.0) + minutes / 4.0);

    LonLat {
        lon: (lon + 180.0).rem_euclid(360.0) - 180.0,
        lat: declination,
    }
}

/// The terminator sampled every `step_deg` from -180 to 180 inclusive, closed
/// through the dark pole. The last point does not repeat the first.
pub fn night(sun: LonLat, step_deg: f64) -> Vec<LonLat> {
    assert!(
        step_deg > 0.0,
        "night() needs a positive step, got {step_deg}"
    );

    let mut points = Vec::with_capacity((360.0 / step_deg) as usize + 3);
    let mut lon = -180.0;
    while lon < 180.0 {
        points.push(LonLat {
            lon,
            lat: terminator(lon, sun),
        });
        lon += step_deg;
    }
    points.push(LonLat {
        lon: 180.0,
        lat: terminator(180.0, sun),
    });

    // The unlit pole is the one the sun is tilted away from.
    let pole = if sun.lat > 0.0 { -90.0 } else { 90.0 };
    points.push(LonLat {
        lon: 180.0,
        lat: pole,
    });
    points.push(LonLat {
        lon: -180.0,
        lat: pole,
    });
    points
}

/// The latitude where the sun is on the horizon at `lon`: solves
/// sin φ sin δ + cos φ cos δ cos H = 0 for H = lon - sun.lon.
fn terminator(lon: f64, sun: LonLat) -> f64 {
    let hour_angle = (lon - sun.lon).to_radians();
    let declination = sun.lat.to_radians();
    let lat = (-hour_angle.cos() * declination.cos())
        .atan2(declination.sin())
        .to_degrees();
    // atan2 spans a full turn; of the two solutions half a turn apart, only
    // one is a latitude.
    if lat > 90.0 {
        lat - 180.0
    } else if lat < -90.0 {
        lat + 180.0
    } else {
        lat
    }
}

/// A nautical zone, as wide as the map shows of it, and what its clock says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneHour {
    /// The middle of what shows.
    pub lon: f64,
    pub width: f64,
    pub hour: i8,
}

/// Every nautical zone's hour at an instant. Each is whole hours from UTC, so
/// all of them share its minutes, and a zone keeps its hour until they run
/// out: at 17:30 it is still 17. The last two are the halves, at the map's
/// ends, of the zone that 180° splits, a day apart and so the same hour.
pub fn zone_hours(at: &Zoned) -> impl Iterator<Item = ZoneHour> + use<> {
    let utc = at.with_time_zone(TimeZone::UTC).hour();
    let half = ZONE_STEP / 2.0;
    (-11..=11)
        .map(|offset: i8| (offset, f64::from(offset) * ZONE_STEP, ZONE_STEP))
        .chain([
            (-12, -180.0 + half / 2.0, half),
            (12, 180.0 - half / 2.0, half),
        ])
        .map(move |(offset, lon, width)| ZoneHour {
            lon,
            width,
            hour: (utc + offset).rem_euclid(24),
        })
}

/// Where the date changes across the nautical zones at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DateLine {
    pub lon: f64,
    /// What it is just east of the line; west of it is still the day before.
    pub date: Date,
}

/// The near edge of the zone whose day has just begun, which it is midnight's
/// hour in. A zone's day begins all at once, so the line holds still through
/// the hour and then goes one zone west, and from the last of them round to
/// the map's other end. The date also changes at 180°, but that is the map's
/// own edge.
pub fn date_line(at: &Zoned) -> DateLine {
    let utc = at.with_time_zone(TimeZone::UTC);
    // At noon both halves of the split zone begin a day. Only the eastern
    // one has another day beside it on the map.
    let offset = match utc.hour() {
        hour @ ..12 => -hour,
        hour => 24 - hour,
    };
    DateLine {
        lon: f64::from(offset) * ZONE_STEP - ZONE_STEP / 2.0,
        date: utc
            .with_time_zone(TimeZone::fixed(jiff::tz::offset(offset)))
            .date(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An instant, as read in `zone`.
    fn at(instant: &str, zone: &str) -> Zoned {
        instant
            .parse::<jiff::Timestamp>()
            .expect("a valid timestamp")
            .to_zoned(jiff::tz::TimeZone::get(zone).expect("a zone this machine knows"))
    }

    fn p(lon: f64, lat: f64) -> LonLat {
        LonLat { lon, lat }
    }

    fn close(got: f64, want: f64, within: f64) -> bool {
        (got - want).abs() <= within
    }

    #[test]
    fn projects_the_crop_onto_the_unit_square() {
        assert_eq!(project(p(-180.0, NORTH)), (0.0, 0.0));
        assert_eq!(project(p(180.0, NORTH)), (1.0, 0.0));
        assert_eq!(project(p(-180.0, SOUTH)), (0.0, 1.0));
        assert_eq!(project(p(180.0, SOUTH)), (1.0, 1.0));

        let (x, y) = project(p(0.0, 0.0));
        assert_eq!(x, 0.5);
        assert!(close(y, 0.6, 1e-12), "the equator sits at {y}");

        // Beyond the crop, clamped to the edge it left through.
        assert_eq!(project(p(0.0, 90.0)).1, 0.0);
        assert_eq!(project(p(0.0, -90.0)).1, 1.0);

        assert!(close(aspect(), 360.0 / 140.0, 1e-12));
    }

    #[test]
    fn tracks_the_suns_declination_through_the_year() {
        let equinox = subsolar(&at("2026-03-20T14:46:00Z", "UTC")).lat;
        assert!(close(equinox, 0.0, 0.5), "March equinox gave {equinox}");

        let june = subsolar(&at("2026-06-21T08:24:00Z", "UTC")).lat;
        assert!(close(june, 23.44, 0.2), "June solstice gave {june}");

        let december = subsolar(&at("2026-12-21T20:03:00Z", "UTC")).lat;
        assert!(
            close(december, -23.44, 0.2),
            "December solstice gave {december}"
        );
    }

    #[test]
    fn walks_the_subsolar_point_westward_with_the_clock() {
        let noon = subsolar(&at("2026-09-04T12:00:00Z", "UTC")).lon;
        assert!(close(noon, 0.0, 5.0), "UT noon gave {noon}");

        let evening = subsolar(&at("2026-09-04T18:00:00Z", "UTC")).lon;
        assert!(close(evening, -90.0, 5.0), "six hours later gave {evening}");
    }

    #[test]
    fn reads_the_instant_not_the_zone() {
        let utc = subsolar(&at("2026-09-04T12:00:00Z", "UTC"));
        let tokyo = subsolar(&at("2026-09-04T12:00:00Z", "Asia/Tokyo"));
        assert_eq!(utc, tokyo);
    }

    #[test]
    fn samples_the_terminator_where_the_sun_is_on_the_horizon() {
        for sun in [p(0.0, 23.4), p(-137.0, -18.2), p(92.5, 0.7)] {
            let polygon = night(sun, 3.0);
            let declination = sun.lat.to_radians();
            let (terminator, corners) = polygon.split_at(polygon.len() - 2);
            for point in terminator {
                assert!(
                    (-90.0..=90.0).contains(&point.lat),
                    "{point:?} is not a latitude"
                );
                let hour_angle = (point.lon - sun.lon).to_radians();
                let phi = point.lat.to_radians();
                let altitude = (phi.sin() * declination.sin()
                    + phi.cos() * declination.cos() * hour_angle.cos())
                .asin()
                .to_degrees();
                assert!(
                    altitude.abs() <= 0.01,
                    "{point:?} sees the sun at {altitude}"
                );
            }
            assert_eq!(terminator[0].lon, -180.0);
            assert_eq!(terminator[terminator.len() - 1].lon, 180.0);
            assert_eq!(corners.len(), 2);
        }
    }

    #[test]
    fn closes_through_the_pole_the_sun_is_tilted_away_from() {
        let northern_summer = night(p(0.0, 23.4), 15.0);
        assert_eq!(
            &northern_summer[northern_summer.len() - 2..],
            &[p(180.0, -90.0), p(-180.0, -90.0)]
        );

        let northern_winter = night(p(0.0, -23.4), 15.0);
        assert_eq!(
            &northern_winter[northern_winter.len() - 2..],
            &[p(180.0, 90.0), p(-180.0, 90.0)]
        );
    }

    /// The hour the zone `offset` hours from UTC shows, by where it is.
    fn hour_in(offset: i8, at: &Zoned) -> i8 {
        let lon = f64::from(offset) * ZONE_STEP;
        zone_hours(at)
            .find(|zone| (zone.lon - lon).abs() <= ZONE_STEP / 4.0)
            .expect("a zone there")
            .hour
    }

    #[test]
    fn the_zones_cover_the_map_end_to_end() {
        let mut zones: Vec<ZoneHour> = zone_hours(&at("2026-12-08T14:41:00Z", "UTC")).collect();
        zones.sort_by(|a, b| a.lon.total_cmp(&b.lon));
        let mut from = -180.0;
        for zone in &zones {
            assert_eq!(zone.lon - zone.width / 2.0, from, "{zone:?}");
            from = zone.lon + zone.width / 2.0;
        }
        assert_eq!(from, 180.0);
    }

    #[test]
    fn each_zone_shows_its_own_clocks_hour() {
        // 09:41 in Guayaquil, itself on the meridian of its zone.
        let now = at("2026-12-08T14:41:00Z", "America/Guayaquil");
        for (offset, hour) in [
            (-12, 2),
            (-7, 7),
            (-5, 9),
            (0, 14),
            (9, 23),
            (10, 0),
            (11, 1),
            (12, 2),
        ] {
            assert_eq!(hour_in(offset, &now), hour, "{offset}");
        }
    }

    #[test]
    fn a_zone_keeps_its_hour_until_the_next_begins() {
        // 17:00, 17:30 and 17:59 in Berlin, whose zone this is in winter.
        for (instant, hour) in [
            ("2026-12-11T16:00:00Z", 17),
            ("2026-12-11T16:30:00Z", 17),
            ("2026-12-11T16:59:59Z", 17),
            ("2026-12-11T17:00:00Z", 18),
        ] {
            assert_eq!(hour_in(1, &at(instant, "Europe/Berlin")), hour, "{instant}");
        }
        // On the hour in New Delhi, which is on the half everywhere here.
        let delhi = at("2026-12-11T17:00:00+05:30", "Asia/Kolkata");
        assert_eq!((hour_in(5, &delhi), hour_in(6, &delhi)), (16, 17));
    }

    #[test]
    fn the_date_line_runs_between_the_last_hour_and_the_first() {
        for hour in 0..24 {
            let now = at(&format!("2026-12-08T{hour:02}:20:00Z"), "UTC");
            let line = date_line(&now);
            let beside = |lon: f64| {
                zone_hours(&now)
                    .find(|zone| (zone.lon - lon).abs() < zone.width / 2.0)
                    .expect("a zone there")
                    .hour
            };
            let (west, east) = (beside(line.lon - 1.0), beside(line.lon + 1.0));
            assert_eq!((west, east), (23, 0), "{hour}: {line:?}");
        }
    }

    #[test]
    fn the_date_line_names_the_day_that_begins_east_of_it() {
        for (instant, lon, date) in [
            // It is midnight's hour at 150°, where the 9th has begun.
            ("2026-12-08T14:41:00Z", 142.5, "2026-12-09"),
            ("2026-12-11T16:30:00Z", 112.5, "2026-12-12"),
            // Into the new year.
            ("2026-12-31T23:59:59Z", 7.5, "2027-01-01"),
            ("2027-01-01T00:00:00Z", -7.5, "2027-01-01"),
        ] {
            let line = date_line(&at(instant, "UTC"));
            assert_eq!((line.lon, line.date.to_string().as_str()), (lon, date));
        }
    }

    #[test]
    fn an_hour_moves_the_date_line_a_zone_west_and_round_the_maps_ends() {
        let lon = |instant| date_line(&at(instant, "UTC")).lon;
        assert_eq!(lon("2026-12-08T10:59:59Z"), -157.5);
        assert_eq!(lon("2026-12-08T11:00:00Z"), -172.5);
        // Off the west end, and the next day comes in at the east one.
        let noon = date_line(&at("2026-12-08T12:00:00Z", "UTC"));
        assert_eq!(
            (noon.lon, noon.date.to_string().as_str()),
            (172.5, "2026-12-09")
        );
        assert_eq!(lon("2026-12-08T13:00:00Z"), 157.5);
    }

    #[test]
    fn the_date_line_reads_the_instant_not_the_zone() {
        // Early on the 9th in Tokyo, while Guayaquil is on the 8th.
        let tokyo = date_line(&at("2026-12-08T17:00:00Z", "Asia/Tokyo"));
        let guayaquil = date_line(&at("2026-12-08T17:00:00Z", "America/Guayaquil"));
        assert_eq!(tokyo, guayaquil);
    }
}
