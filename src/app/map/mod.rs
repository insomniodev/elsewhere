//! The world is painted in one canvas; the saved cities are divs laid over it.
mod date_line;
mod labels;
mod pins;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Axis, Bounds, Context, CursorStyle, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Path, PathBuilder, Pixels, Point, ScrollEvent, ScrollHandle, Size, TextAlign,
    TextRun, Window, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use jiff::Zoned;

use super::corners::corners;
use super::footer::FOOTER_HEIGHT;
use super::here::hint_over;
use super::scrollbar::scrollbar;
use super::{Elsewhere, GAP, PAD_BOTTOM, View, time_bar};
use crate::cities::City;
use crate::clock;
use crate::geo::{self, LonLat};
use crate::theme;

/// Degrees of longitude. The terminator is gentle enough that this is well
/// under a pixel of error at any window size.
const NIGHT_STEP: f64 = 2.0;

const ZONE_LINE_WIDTH: Pixels = px(1.);
const HOUR_SIZE: Pixels = px(10.);
const HOUR_LINE: Pixels = px(12.);
const HOUR_GAP: Pixels = px(2.);
/// The least clear space between two of the zones' hours.
const HOUR_ROOM: Pixels = px(3.);
const TICK: Pixels = px(3.);

/// The sun has rays so it never reads as one of the cities' plain dots.
const SUN_RADIUS: Pixels = px(2.5);
const SUN_RAYS: usize = 8;
const RAY_FROM: f32 = 4.0;
const RAY_TO: f32 = 6.5;
const RAY_WIDTH: Pixels = px(1.);

/// What a place brought into view keeps from the viewport's edges: enough for
/// its label to hang under it.
const REVEAL_ROOM: Pixels = px(pins::CHIP_WIDTH / 2.);

/// Where the map looks, kept between fits so that neither a resize nor a
/// notice reframes it. The height sets the scale, so a fit only turns the
/// map to its cities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    /// The x to put mid-viewport, as a share of the world's width.
    middle: f32,
}

/// A drag on the map's body: the pointer and the scroll offset at the press.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pan {
    from: Point<Pixels>,
    offset: Point<Pixels>,
}

/// `rect` is relative to the scrolled content, and wider than `viewport` when
/// the map scrolls sideways.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub viewport: Size<Pixels>,
    pub rect: Bounds<Pixels>,
}

impl Layout {
    fn overflows(&self) -> bool {
        self.rect.size.width > self.viewport.width
    }

    /// The part of the viewport the map fills, however it is panned: short of
    /// the map's own foot under a notice, and of the viewport's sides in a
    /// window wider than the world.
    fn filled(&self) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), self.viewport).intersect(&self.rect)
    }

    /// Whether `x`, a share of the world's width, is in the viewport while
    /// the content is scrolled to `offset`.
    fn shows(&self, x: f32, offset: Pixels) -> bool {
        let at = self.rect.origin.x + self.rect.size.width * x + offset;
        (px(0.)..=self.viewport.width).contains(&at)
    }

    /// `frame`, moved no further than it takes to have `x` in view. A fit by
    /// itself may not: cities further apart than the viewport is wide leave
    /// it showing what lies between them.
    fn reaching(&self, frame: Frame, x: f32) -> Frame {
        let reach = ((self.viewport.width / 2. - REVEAL_ROOM) / self.rect.size.width).max(0.);
        Frame {
            middle: frame.middle.clamp(x - reach, x + reach),
        }
    }
}

impl Elsewhere {
    pub(super) fn render_map(
        &self,
        saved: &[u32],
        now: &Zoned,
        empty: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let layout = self.map_layout.get();
        let panning = self.map_pan.get().is_some();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("map")
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.map_scroll)
                    // Otherwise gpui turns a plain wheel sideways here, and
                    // reaching to scrub without ctrl would pan; shift+wheel
                    // and a sideways wheel already scroll.
                    .map(|mut scroller| {
                        scroller.style().restrict_scroll_to_axis = Some(true);
                        scroller
                    })
                    .cursor(if panning {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    // Dots, times and the scrollbar stop the press first, so
                    // only the body pans.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                            this.map_pan.set(Some(Pan {
                                from: event.position,
                                offset: this.map_scroll.offset(),
                            }));
                            cx.notify();
                        }),
                    )
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                        this.wheel(event, window, cx)
                    }))
                    .child(
                        div()
                            .relative()
                            .h_full()
                            .min_w_full()
                            .when_some(layout, |content, layout| content.w(layout.rect.size.width))
                            .child(self.render_world(self.read_at(now)))
                            .children(self.render_pins(saved, now, cx)),
                    ),
            )
            .child(pan(self.map_pan.clone(), self.map_scroll.clone()))
            // Along the map's own bottom edge rather than the region's, which
            // a notice raises: the bar holds still with the map.
            .when_some(layout.filter(Layout::overflows), |map, layout| {
                map.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(layout.rect.origin.y)
                        .h(layout.rect.size.height)
                        .child(scrollbar(
                            "map-bar",
                            &self.map_scroll,
                            Axis::Horizontal,
                            px(2.),
                        )),
                )
            })
            // Outside the scroller, so they hold still as the map pans, and
            // after all it holds, so the dots and labels end there too. Not
            // clipped: a world narrower than the view may end part way into a
            // pixel, which the frame then covers.
            .when_some(layout, |map, layout| {
                let filled = layout.filled();
                map.child(
                    div()
                        .absolute()
                        .left(filled.left())
                        .top(filled.top())
                        .w(filled.size.width)
                        .h(filled.size.height)
                        .child(corners()),
                )
            })
            .when(empty, |map| map.child(hint_over(div().inset_0())))
    }

    /// What a fit frames, as shares of the world's width: the saved cities, a
    /// guest and here's marker. Nothing with no other place than here, which
    /// frames the world.
    fn framed(&self) -> Vec<f32> {
        let guest = self.guest();
        if self.saved.is_empty() && guest.is_none() {
            return Vec::new();
        }
        self.here
            .place()
            .into_iter()
            .chain(self.saved.iter().copied())
            .filter_map(|geonameid| self.index.city(geonameid))
            .chain(guest)
            .map(across)
            .collect()
    }

    /// Has the map bring the city into view on its next frame, unless it is
    /// there already. Nothing while another view is up: the map opens centred
    /// on the cities, wherever it was left.
    pub(super) fn reveal_pin(&self, geonameid: u32) {
        if self.view == View::Map
            && let Some(city) = self.index.city(geonameid)
        {
            self.map_sought.set(Some(across(city)));
        }
    }

    /// Reveals a guest new to the map, whether just named, back after another
    /// or there as the map opens. Once, so the map can be panned off it.
    pub(super) fn reveal_guest(&mut self) {
        let guest = self
            .guest()
            .filter(|_| self.view == View::Map)
            .map(|city| city.geonameid);
        if guest != self.map_guest {
            self.map_guest = guest;
            if let Some(geonameid) = guest {
                self.reveal_pin(geonameid);
            }
        }
    }

    /// Ctrl scrubs. A plain wheel is too easy to turn by accident, reaching
    /// for a pan, so it does nothing; the scroller takes shift and sideways
    /// wheels as pans. A notch down is later, the way the night moves.
    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers.control {
            self.scrub(time_bar::notches(event.delta).y, window, cx);
        }
    }

    fn render_world(&self, now: &Zoned) -> impl IntoElement + use<> {
        let land = self.land.clone();
        let zones = self.zone_borders.clone();
        let remembered = self.map_layout.clone();
        let scroll = self.map_scroll.clone();
        let framed = self.framed();
        let frame = self.map_frame.clone();
        let sought = self.map_sought.clone();
        let sun = geo::subsolar(now);
        let hours = geo::zone_hours(now);
        let format = self.format;

        canvas(
            move |bounds, window, _cx| {
                // Fit to the region, not the canvas, which may already be
                // wider. The scroller has measured it by now.
                let region = scroll.bounds();
                let viewport = region.size;
                // The room under the search and over the time bar. Taken from
                // the window, so a notice leaves the map alone.
                let bottom = window.viewport_size().height - (FOOTER_HEIGHT + GAP + PAD_BOTTOM);
                let tallest = bottom - region.top() - (time_bar::height() + GAP);
                let level = tallest / 2.;
                let rect = fit(viewport, tallest, level);
                let layout = Layout { viewport, rect };
                // A place already in view leaves the map as it was panned.
                let unseen = sought
                    .take()
                    .filter(|x| frame.get().is_none() || !layout.shows(*x, scroll.offset().x));
                let refit = (frame.get().is_none() || unseen.is_some()) && viewport.width > px(0.);
                let framing = match frame.get().filter(|_| !refit) {
                    Some(framing) => framing,
                    None => {
                        let fitted = frame_on(&framed);
                        unseen.map_or(fitted, |x| layout.reaching(fitted, x))
                    }
                };
                if refit {
                    frame.set(Some(framing));
                }
                let before = remembered.get();
                if refit || before != Some(layout) {
                    remembered.set(Some(layout));
                    if layout.overflows() {
                        let middle = match before.filter(|before| !refit && before.overflows()) {
                            // Keep the middle longitude through the resize.
                            Some(before) => {
                                (before.viewport.width / 2. - scroll.offset().x)
                                    / before.rect.size.width
                            }
                            None => framing.middle,
                        };
                        let most = rect.size.width - viewport.width;
                        let left =
                            (rect.size.width * middle - viewport.width / 2.).clamp(px(0.), most);
                        scroll.set_offset(point(-left, px(0.)));
                    }
                    // The overlay was placed from the old rect, so this frame
                    // is stale. A plain refresh is ignored mid-draw; this one
                    // lands.
                    window.request_animation_frame();
                }
                let rect = Bounds {
                    origin: bounds.origin + rect.origin,
                    size: rect.size,
                };
                // Where the map ends in view, short of its own end under a
                // notice.
                let foot = rect.bottom().min(region.bottom());
                (rect, foot)
            },
            move |_bounds, (rect, foot): (Bounds<Pixels>, Pixels), window, cx| {
                let at = |place: LonLat| {
                    let (x, y) = geo::project(place);
                    point(
                        rect.origin.x + rect.size.width * x as f32,
                        rect.origin.y + rect.size.height * y as f32,
                    )
                };

                for ring in land.iter() {
                    if let Some(path) = polygon(ring.iter().copied().map(at)) {
                        window.paint_path(path, rgb(theme::palette().surface));
                    }
                }

                for border in zones.iter() {
                    if let Some(path) = polyline(border.iter().copied().map(at)) {
                        window.paint_path(path, rgb(theme::palette().zone_line));
                    }
                }

                if let Some(path) = polygon(geo::night(sun, NIGHT_STEP).into_iter().map(at)) {
                    window.paint_path(path, rgba(theme::palette().night));
                }

                // The ticks and the hours stand at the foot of what shows, so
                // a notice raises them for as long as it covers the map's own.
                let mut lon = -180.0;
                while lon < 180.0 {
                    let x = at(LonLat { lon, lat: 0.0 }).x;
                    window.paint_quad(fill(
                        Bounds::new(point(x - px(0.5), foot - TICK), size(px(1.), TICK)),
                        rgb(theme::palette().surface_strong),
                    ));
                    lon += geo::ZONE_STEP;
                }

                // The bottom edge runs through open ocean, where the zones are
                // the plain nautical ones, as they mostly still are where a
                // notice raises it.
                let font = window.text_style().font();
                let lines: Vec<_> = hours
                    .map(|zone| {
                        let palette = theme::palette();
                        let text = clock::hour_mark(zone.hour, format);
                        let run = TextRun {
                            len: text.len(),
                            font: font.clone(),
                            // The day begins there.
                            color: rgb(if zone.hour == 0 {
                                palette.text_muted
                            } else {
                                palette.zone_hour
                            })
                            .into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line =
                            window
                                .text_system()
                                .shape_line(text.into(), HOUR_SIZE, &[run], None);
                        (zone, line)
                    })
                    .collect();
                let widest = lines
                    .iter()
                    .map(|(_, line)| line.width)
                    .max()
                    .unwrap_or_default();
                let fits =
                    |degrees: f64| rect.size.width * (degrees / 360.) as f32 >= widest + HOUR_ROOM;
                // A short map is narrow too, with too little room for every
                // hour, so it marks every other one rather than run them
                // together: the even ones, midnight always among them.
                let every = if fits(geo::ZONE_STEP) { 1 } else { 2 };
                let shown = window.content_mask().bounds;
                for (zone, line) in lines {
                    // The halves at the map's ends have half the room, too
                    // little for a twelve-hour clock's.
                    let cramped = zone.width < geo::ZONE_STEP && !fits(zone.width);
                    if cramped || zone.hour % every != 0 {
                        continue;
                    }
                    let middle = at(LonLat {
                        lon: zone.lon,
                        lat: 0.0,
                    });
                    let left = middle.x - line.width / 2.;
                    // One the view cuts is left out, as half of a "12" reads
                    // as another hour.
                    if left < shown.left() || left + line.width > shown.right() {
                        continue;
                    }
                    let origin = point(left, foot - TICK - HOUR_GAP - HOUR_LINE);
                    // A label that fails to paint is only a label missing.
                    line.paint(origin, HOUR_LINE, TextAlign::Left, None, window, cx)
                        .ok();
                }

                // The crop is an editable constant, and clamping would park
                // the sun on an edge it never reaches.
                if (geo::SOUTH..=geo::NORTH).contains(&sun.lat) {
                    let centre = at(sun);
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(centre.x - SUN_RADIUS, centre.y - SUN_RADIUS),
                                size(SUN_RADIUS * 2., SUN_RADIUS * 2.),
                            ),
                            rgb(theme::palette().sun),
                        )
                        .corner_radii(SUN_RADIUS),
                    );
                    if let Some(path) = rays(centre) {
                        window.paint_path(path, rgb(theme::palette().sun));
                    }
                }
            },
        )
        .size_full()
    }
}

/// Where `city` stands across the world, as a share of its width.
fn across(city: &City) -> f32 {
    let place = LonLat {
        lon: city.longitude,
        lat: 0.0,
    };
    geo::project(place).0 as f32
}

/// Centres on `xs`, shares of the world's width: midway between the
/// outermost. Nothing to frame centres the world. The map is one unwrapped
/// world, so cities either side of the date line centre the arc between them
/// the long way round, as the map draws it.
fn frame_on(xs: &[f32]) -> Frame {
    let west = xs.iter().copied().reduce(f32::min);
    let east = xs.iter().copied().reduce(f32::max);
    let middle = match (west, east) {
        (Some(west), Some(east)) => (west + east) / 2.0,
        _ => 0.5,
    };
    Frame { middle }
}

/// The map is always `tallest`, the most height it may have, and as wide as
/// that makes it, so no window leaves it a strip; a narrow one scrolls it
/// sideways instead. `tallest` is the same with a notice up, so none rescales
/// it. Vertically it centres on `level`, kept inside the viewport; across, it
/// is centred when narrower than the viewport and flush left for the scroller
/// when wider.
pub(super) fn fit(viewport: Size<Pixels>, tallest: Pixels, level: Pixels) -> Bounds<Pixels> {
    let height = tallest.max(px(1.));
    let width = height * geo::aspect() as f32;
    let top = (level - height / 2.).clamp(px(0.), (viewport.height - height).max(px(0.)));
    Bounds::new(
        point(((viewport.width - width) / 2.).max(px(0.)), top),
        size(width, height),
    )
}

/// Follows a pan anywhere in the window, so the map keeps up when the pointer
/// leaves it. Listens only while one is in progress.
fn pan(grab: Rc<Cell<Option<Pan>>>, scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        |_bounds, _window, _cx| {},
        move |_bounds, (), window, _cx| {
            if grab.get().is_none() {
                return;
            }
            window.set_window_cursor_style(CursorStyle::ClosedHand);
            window.on_mouse_event({
                let grab = grab.clone();
                move |event: &MouseMoveEvent, phase, window, _cx| {
                    let Some(pan) = grab.get() else {
                        return;
                    };
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    // The release happened where no listener saw it.
                    if event.pressed_button != Some(MouseButton::Left) {
                        grab.set(None);
                        window.refresh();
                        return;
                    }
                    let most = scroll.max_offset().x;
                    let x = (pan.offset.x + event.position.x - pan.from.x).clamp(-most, px(0.));
                    scroll.set_offset(point(x, pan.offset.y));
                    window.refresh();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, _phase, window, _cx| {
                if event.button == MouseButton::Left && grab.take().is_some() {
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// `None` for too few points or a path lyon cannot tessellate.
fn polygon(points: impl Iterator<Item = Point<Pixels>>) -> Option<Path> {
    let points: Vec<_> = points.collect();
    if points.len() < 3 {
        return None;
    }
    let mut builder = PathBuilder::fill();
    builder.add_polygon(&points, true);
    builder.build().ok()
}

/// `None` for too few points or a path lyon cannot tessellate.
fn polyline(points: impl Iterator<Item = Point<Pixels>>) -> Option<Path> {
    let points: Vec<_> = points.collect();
    if points.len() < 2 {
        return None;
    }
    let mut builder = PathBuilder::stroke(ZONE_LINE_WIDTH);
    builder.add_polygon(&points, false);
    builder.build().ok()
}

fn rays(centre: Point<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::stroke(RAY_WIDTH);
    for ray in 0..SUN_RAYS {
        let angle = std::f32::consts::TAU * ray as f32 / SUN_RAYS as f32;
        let (sin, cos) = angle.sin_cos();
        builder.move_to(centre + point(px(cos * RAY_FROM), px(sin * RAY_FROM)));
        builder.line_to(centre + point(px(cos * RAY_TO), px(sin * RAY_TO)));
    }
    builder.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: Pixels, want: f32) -> bool {
        (f32::from(got) - want).abs() < 0.01
    }

    #[test]
    fn centres_midway_between_the_outermost_cities() {
        assert!((frame_on(&[0.25, 0.4, 0.75]).middle - 0.5).abs() < 1e-6);
        assert!((frame_on(&[0.4]).middle - 0.4).abs() < 1e-6);
    }

    #[test]
    fn centres_the_world_with_no_cities() {
        assert_eq!(frame_on(&[]).middle, 0.5);
    }

    /// A world 1000 wide in a viewport of 400.
    fn narrow() -> Layout {
        Layout {
            viewport: size(px(400.), px(350.)),
            rect: Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(350.))),
        }
    }

    #[test]
    fn the_map_fills_the_viewport_up_to_its_own_edges() {
        let filled = |viewport, x, width| {
            let rect = Bounds::new(point(px(x), px(0.)), size(px(width), px(350.)));
            Layout { viewport, rect }.filled()
        };
        let all = |width, height| Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        assert_eq!(filled(size(px(400.), px(350.)), 0., 1000.), all(400., 350.));
        // A notice takes some of the viewport's height but none of the map's.
        assert_eq!(filled(size(px(400.), px(310.)), 0., 1000.), all(400., 310.));
        // A window wider than the world shows all of it.
        assert_eq!(
            filled(size(px(1200.), px(350.)), 100., 1000.),
            Bounds::new(point(px(100.), px(0.)), size(px(1000.), px(350.)))
        );
    }

    /// Whether `x` is in view once `frame` is mid-viewport.
    fn seen(layout: Layout, frame: Frame, x: f32) -> bool {
        let offset = layout.viewport.width / 2. - layout.rect.size.width * frame.middle;
        layout.shows(x, offset)
    }

    #[test]
    fn shows_what_the_viewport_is_scrolled_to() {
        let offset = px(-300.);
        for (x, shown) in [(0.29, false), (0.31, true), (0.69, true), (0.71, false)] {
            assert_eq!(narrow().shows(x, offset), shown, "{x}");
        }
    }

    #[test]
    fn a_fit_that_shows_the_place_stays_as_it_is() {
        let fitted = frame_on(&[0.4, 0.6]);
        assert_eq!(narrow().reaching(fitted, 0.6), fitted);
    }

    #[test]
    fn a_fit_between_far_cities_moves_to_the_one_sought() {
        // Guayaquil and Tokyo, with neither in view midway.
        let (guayaquil, tokyo) = (0.28, 0.89);
        let fitted = frame_on(&[guayaquil, tokyo]);
        assert!(!seen(narrow(), fitted, guayaquil) && !seen(narrow(), fitted, tokyo));
        for (x, middle) in [(guayaquil, 0.28 + 0.155), (tokyo, 0.89 - 0.155)] {
            let frame = narrow().reaching(fitted, x);
            assert!(seen(narrow(), frame, x), "{frame:?}");
            // No further than its room from the edge.
            assert!((frame.middle - middle).abs() < 1e-6, "{frame:?}");
        }
    }

    #[test]
    fn a_viewport_too_narrow_for_the_room_centres_the_place() {
        let mut layout = narrow();
        layout.viewport.width = px(60.);
        assert_eq!(layout.reaching(frame_on(&[]), 0.8).middle, 0.8);
    }

    #[test]
    fn fills_the_height_in_a_narrow_window() {
        let rect = fit(size(px(400.), px(440.)), px(400.), px(200.));
        assert!(close(rect.size.height, 400.), "{rect:?}");
        assert!(close(rect.size.width, 400. * (360. / 140.)), "{rect:?}");
        // Flush left, for the scroller.
        assert_eq!(rect.origin, point(px(0.), px(0.)));
    }

    #[test]
    fn a_shorter_viewport_does_not_rescale_it() {
        let tall = fit(size(px(400.), px(600.)), px(500.), px(250.));
        let short = fit(size(px(400.), px(560.)), px(500.), px(250.));
        assert_eq!(tall, short);
    }

    #[test]
    fn centres_across_a_window_wider_than_the_tallest_map() {
        let rect = fit(size(px(800.), px(200.)), px(100.), px(100.));
        assert!(close(rect.size.height, 100.), "{rect:?}");
        assert!(
            close(rect.origin.x + rect.size.width / 2., 400.),
            "{rect:?} is not centred"
        );
        assert!(close(rect.origin.y, 50.), "{rect:?}");
    }

    #[test]
    fn stays_inside_the_viewport_when_its_level_is_off_centre() {
        let rect = fit(size(px(400.), px(300.)), px(200.), px(20.));
        assert_eq!(rect.origin.y, px(0.));
        let rect = fit(size(px(400.), px(300.)), px(200.), px(290.));
        assert_eq!(rect.origin.y, px(100.));
    }
}
