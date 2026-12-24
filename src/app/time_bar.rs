//! The time bar, over the footer in every view: the shown moment, said once,
//! and the day around it by how many places are awake. The day slides under
//! the pointer or the wheel, and pointing at a time in it peeks at that time.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, CursorStyle, DispatchPhase, Div, HitboxBehavior, HitboxId, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, StyledText, TextAlign, TextRun, Window, canvas, deferred, div, fill, point,
    prelude::*, px, relative, rgb, size,
};
use jiff::Zoned;
use jiff::tz::TimeZone;

use super::button::Button;
use super::tooltip::Tooltip;
use super::{Elsewhere, dragged};
use crate::clock::{self, Format};
use crate::theme;
use crate::waking::{self, Mark};

const HEADER: Pixels = px(16.);
const GAP: Pixels = px(6.);
const TRACK: Pixels = px(34.);

/// The header's inset, which lines it up with the rows' names and times.
const INSET: Pixels = px(8.);
/// The least room between the header's parts.
const HEADER_GAP: Pixels = px(10.);

/// What the live header calls the moment.
const NOW: &str = "now";

/// The track's foot, which the axis' labels have to themselves, and the room
/// over it that everyone awake fills.
const BAND: Pixels = px(14.);
const EVERYONE: Pixels = px(20.);

const CORNER: Pixels = px(6.);

const LABEL: Pixels = px(10.);
const LABEL_LINE: Pixels = px(12.);
/// Under the labels.
const LABEL_DROP: Pixels = px(1.);
/// Between a date's rule and its name.
const RULE_GAP: Pixels = px(4.);
/// The least room between a label and the track's ends.
const LABEL_CLEAR: Pixels = px(3.);
/// And between a label and the playhead: no more, or half past would lose the
/// hour beside it at the default width.
const PLAYHEAD_CLEAR: Pixels = px(1.);

const PLAYHEAD: Pixels = px(2.);

/// The line at the time peeked at, and its tooltip: how far the tooltip hangs
/// from the line and from the track, over the footer, where it hides none of
/// the places it speaks of.
const PEEK: Pixels = px(1.);
const TIP_ASIDE: Pixels = px(8.);
const TIP_DROP: Pixels = GAP;
/// Two of these and the tooltip still ends inside the window.
const TIP_LINE: Pixels = px(16.);

/// How far the pointer strays before a press is a drag rather than a click,
/// and from where it last moved the time before it peeks again.
const SLACK: Pixels = px(4.);

/// A notch for wheels that report pixels, as a trackpad does. Roughly what a
/// mouse wheel's click carries.
const NOTCH_PIXELS: f32 = 40.0;
/// gpui reports a wheel's click as three lines, as desktops scroll text.
const NOTCH_LINES: f32 = 3.0;

/// A labelled button's padding and frame, which hang out past its word so the
/// word itself sits where the header's text would.
const BUTTON_PAD: Pixels = px(7.);

/// The same live or held, so the map above holds still as a moment is held.
pub(super) fn height() -> Pixels {
    HEADER + GAP + TRACK
}

/// How many notches a wheel turned each way. Down and right are negative, as
/// they move content up and left.
pub(super) fn notches(delta: ScrollDelta) -> Point<f32> {
    match delta {
        ScrollDelta::Lines(lines) => lines.map(|lines| lines / NOTCH_LINES),
        ScrollDelta::Pixels(pixels) => pixels.map(|pixels| f32::from(pixels) / NOTCH_PIXELS),
    }
}

/// What the pointer is doing on the track.
#[derive(Default)]
pub(super) struct Pointing {
    /// The track as last laid out. Shared with its canvas, which writes it in
    /// prepaint, the only place its bounds are known.
    track: Rc<Cell<Option<Track>>>,
    /// A press on the track, until it is let go anywhere.
    press: Option<Press>,
    /// Where the pointer rested when it last clicked or moved something, on
    /// the track or off it, or when a key was pressed. What it rests on is then
    /// not what it points at: the day may have slid under it, and a peek would
    /// hide the time just set, or what was clicked, a search result say, may
    /// have gone and left it over the track. `None` once it has moved on.
    spent: Option<Point<Pixels>>,
    /// What `peek` found as this frame was rendered.
    peeked: Option<Zoned>,
}

#[derive(Clone, Copy)]
struct Track {
    hitbox: HitboxId,
    bounds: Bounds<Pixels>,
}

/// A press on the track, which slides the day from the moment it began on.
struct Press {
    from: Point<Pixels>,
    moment: Zoned,
    /// Whether that was the real time.
    live: bool,
    /// Moved too far to be a click.
    dragging: bool,
}

impl Pointing {
    /// The time the places read instead of the moment, in home's zone.
    pub(super) fn peeked(&self) -> Option<&Zoned> {
        self.peeked.as_ref()
    }

    fn dragging(&self) -> bool {
        self.press.as_ref().is_some_and(|press| press.dragging)
    }

    /// Ends `spent` once the pointer is clear of it: a hand resting on the
    /// mouse still jogs it.
    fn moved_on(&mut self, to: Point<Pixels>) {
        if self
            .spent
            .is_some_and(|from| (to - from).magnitude() >= f64::from(SLACK))
        {
            self.spent = None;
        }
    }
}

/// The header's words, apart, as each gives way differently.
struct Header {
    when: String,
    /// Whose clock a held moment is in; live, it is here's and goes unsaid.
    whose: Option<String>,
    awake: String,
}

impl Header {
    fn in_full(&self) -> String {
        let Header { when, whose, awake } = self;
        match whose {
            Some(whose) => format!("{when} {whose} · {awake}"),
            None => format!("{when} · {awake}"),
        }
    }
}

impl Elsewhere {
    /// Lets go of the track too, or a drag still on would hold the time again,
    /// and clears a moment typed in the search bar, which would stay shown.
    pub(super) fn unpin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_typed(window, cx);
        self.pinned = None;
        self.pointing.press = None;
        self.close_editor(window, cx);
    }

    /// The time under the pointer while it rests on the track: the nearest
    /// quarter hour of the clock the axis is in. Told from where the pointer
    /// is each time rather than kept, so it cannot outlast the pointing.
    fn peek(&self, now: &Zoned, window: &Window) -> Option<Zoned> {
        let track = self.pointing.track.get()?;
        if self.pointing.dragging()
            || self.pointing.spent.is_some()
            || !track.hitbox.is_hovered(window)
        {
            return None;
        }
        let across = window.mouse_position().x - track.bounds.left();
        let at = waking::Window::around(now.timestamp())
            .quarter(across / track.bounds.size.width, self.said(now).time_zone())?;
        Some(at.to_zoned(now.time_zone().clone()))
    }

    /// At the top of each render, so every part of the pass reads one time.
    /// gpui renders on a first key press, which hands the time to the keyboard:
    /// a step or a change of view shows the moment, not what the pointer was
    /// left on.
    pub(super) fn refresh_peek(&mut self, now: &Zoned, window: &Window) {
        if window.last_input_was_keyboard() {
            self.pointing.spent = Some(window.mouse_position());
        }
        self.pointing.peeked = self.peek(now, window);
    }

    /// The pointer moved, anywhere in the window or, with a button down, out
    /// of it.
    fn point(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let to = event.position;
        if self.pointing.press.is_none() {
            if event.pressed_button.is_some() {
                // Dragging something else, a row or the map, that may cross
                // the track.
                self.pointing.spent = Some(to);
            } else {
                self.pointing.moved_on(to);
            }
        } else if event.pressed_button == Some(MouseButton::Left) {
            self.drag_day(to, window, cx);
        } else {
            // The release happened where no listener saw it.
            self.pointing.press = None;
            self.pointing.spent = Some(to);
            cx.notify();
        }
        if self.peek(&self.shown(), window) != self.pointing.peeked {
            cx.notify();
        }
    }

    fn press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.pointing.moved_on(event.position);
        self.pointing.press = Some(Press {
            from: event.position,
            moment: self.shown(),
            live: self.held().is_none(),
            dragging: false,
        });
        cx.notify();
    }

    /// The day goes with the hand, so dragging right goes earlier. Counted
    /// from the press rather than the last move, so nothing is lost to
    /// rounding on the way, and a drag back to where it began undoes itself.
    fn drag_day(&mut self, to: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(press), Some(track)) = (&mut self.pointing.press, self.pointing.track.get())
        else {
            return;
        };
        let across = to.x - press.from.x;
        if !press.dragging && across.abs() < SLACK {
            return;
        }
        let begun = !press.dragging;
        press.dragging = true;
        let across = -(across / track.bounds.size.width);
        let at = dragged(&press.moment, press.live, across);
        let live = press.live && waking::steps(across) == 0;
        // As a step closes it.
        if begun {
            self.close_editor(window, cx);
        }
        if live {
            self.pinned = None;
        } else if let Some(at) = at {
            self.hold(at, window, cx);
        }
        cx.notify();
    }

    /// The end of a drag, or a click, which holds the time peeked at: the one
    /// the line and the tooltip are showing, or nothing if there is none. A
    /// click on anything else only spends the pointer, before it lands and
    /// maybe uncovers the track.
    fn release(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        // None at the end of a drag.
        let peeked = self.peek(&self.shown(), window);
        let pressed = self.pointing.press.take().is_some();
        self.pointing.spent = Some(event.position);
        if let Some(at) = peeked.filter(|_| pressed) {
            self.close_editor(window, cx);
            self.hold(at, window, cx);
        }
        cx.notify();
    }

    /// Either way of a wheel, as the track has nothing else to do with one,
    /// and the stronger of the two, as a swipe is never quite straight. Down
    /// is later, as on the map; so is right, which moves content left, and
    /// the later hours are to the right.
    fn wheel_day(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A drag counts from where it began, and would undo it.
        if self.pointing.press.is_some() {
            return;
        }
        let turned = notches(event.delta);
        let along = if turned.x.abs() > turned.y.abs() {
            turned.x
        } else {
            turned.y
        };
        self.pointing.spent = Some(event.position);
        self.scrub(along, window, cx);
        cx.notify();
    }

    /// A notch is a quarter hour, and a negative one, down or right, later. It
    /// is an ordinary pin, so everything follows it and escape undoes it.
    pub(super) fn scrub(&mut self, notches: f32, window: &mut Window, cx: &mut Context<Self>) {
        // A trackpad sends small deltas; carry the fraction to the next one.
        let carried = self.scrub_carry + notches;
        self.scrub_carry = carried.fract();
        let notches = carried.trunc();
        if notches != 0.0 {
            self.step(-(notches as i64), window, cx);
        }
    }

    /// Every place the list shows, by name and zone: here's own row, if it has
    /// one, each saved city and a guest. `None` for a zone this machine does
    /// not know.
    fn places(&self) -> (Vec<&str>, Vec<Option<&TimeZone>>) {
        let here = self
            .here
            .city
            .is_none()
            .then_some((self.here.name.as_str(), Some(&self.here.zone)));
        let saved = self
            .saved
            .iter()
            .filter_map(|geonameid| self.index.city(*geonameid))
            .chain(self.guest())
            .map(|city| (city.name.as_str(), self.zones.get(&city.timezone)));
        here.into_iter().chain(saved).unzip()
    }

    pub(super) fn render_time_bar(
        &self,
        now: &Zoned,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (names, places) = self.places();
        let said = self.said(now);
        let tip = self
            .pointing
            .peeked()
            .map(|at| self.render_tip(now, at, &names, &places));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(GAP)
            .child(self.render_moment(&said, &places, cx))
            .child(
                div()
                    .relative()
                    .child(self.render_track(&said, &places, cx))
                    .children(tip),
            )
    }

    fn header(&self, said: &Zoned, places: &[Option<&TimeZone>]) -> Header {
        let (when, whose) = if self.held().is_some() {
            let place = self.anchor().map(|(city, _)| city.name.as_str());
            let (when, whose) = clock::moment(said, place, self.format);
            (when, Some(whose))
        } else {
            (format!("{NOW} · {}", clock::dated(said.date())), None)
        };
        Header {
            when,
            whose,
            awake: awake(places, said),
        }
    }

    /// The header. Always dated, held or not: the rows' day tags are told
    /// from this date. In a narrow window the count goes first, then the end
    /// of the place's name; the time and the way back are never cut. The
    /// tooltip says whatever went.
    fn render_moment(
        &self,
        said: &Zoned,
        places: &[Option<&TimeZone>],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = theme::palette();
        let held = self.held().is_some();
        let Header { when, whose, awake } = self.header(said, places);
        let when = if held {
            StyledText::new(when)
        } else {
            StyledText::new(when).with_highlights([(0..NOW.len(), rgb(palette.blue).into())])
        };
        let moment = div()
            .id("moment")
            .min_w_0()
            .flex()
            .flex_row()
            .text_color(rgb(if held {
                palette.yellow
            } else {
                palette.text_muted
            }))
            .tooltip(Tooltip::live(cx.entity(), |this| {
                let said = this.said(&this.shown());
                this.header(&said, &this.places().1).in_full().into()
            }))
            .child(div().flex_none().child(when))
            .children(whose.map(|whose| div().min_w_0().truncate().child(format!(" {whose}"))));
        div()
            .h(HEADER)
            .flex()
            .flex_row()
            .items_center()
            .gap(HEADER_GAP)
            .px(INSET)
            .text_xs()
            .line_height(HEADER)
            .child(
                // One line high and free to wrap, so a count without room for
                // all of it lands on a second line, out of sight, and leaves
                // the first to the moment.
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .gap_x(HEADER_GAP)
                    .child(moment)
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(palette.text_faint))
                            .child(awake),
                    ),
            )
            .when(held, |header| {
                header.child(
                    // Taller than the header, into the room either side of it.
                    Button::label("unpin", "back to now")
                        .focus(self.focus.unpin.clone())
                        .rest(palette.blue)
                        .on_click(cx.listener(|this, _event, window, cx| this.unpin(window, cx)))
                        .build()
                        .flex_none()
                        .mx(-BUTTON_PAD),
                )
            })
    }

    /// As wide as the rows, whose strips cover the same hours, so the
    /// playheads line up.
    fn render_track(
        &self,
        said: &Zoned,
        places: &[Option<&TimeZone>],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = theme::palette();
        let window = waking::Window::around(said.timestamp());
        let bars = window.stretches(places).into_iter().map(|stretch| {
            let share = stretch.awake as f32 / places.len() as f32;
            div()
                .absolute()
                .bottom(BAND)
                .left(relative(stretch.span.start))
                .w(relative(stretch.span.end - stretch.span.start))
                .h(EVERYONE * share)
                .bg(rgb(if stretch.most {
                    palette.awake
                } else {
                    palette.surface
                }))
        });
        let peek = self.pointing.peeked().map(|at| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(window.fraction(at.timestamp())))
                .w(PEEK)
                .bg(rgb(palette.text_muted))
        });
        div()
            .id("track")
            .relative()
            .h(TRACK)
            .overflow_hidden()
            .bg(rgb(palette.panel))
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, cx| this.press(event, cx)),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.wheel_day(event, window, cx)
            }))
            .children(bars)
            .child(axis(window.axis(said.time_zone()), self.format))
            .children(peek)
            .child(self.playhead().top_0().bottom_0())
            // gpui clips to a rectangle, so the corners are rounded by laying
            // the window's color over them: a frame just outside the track,
            // of which only its inner corners show.
            .child(
                div()
                    .absolute()
                    .inset(-CORNER)
                    .border(CORNER)
                    .rounded(CORNER * 2.)
                    .border_color(rgb(palette.bg)),
            )
            .child(self.watch(cx))
    }

    /// Paints nothing: it measures the track and follows the pointer for it
    /// through the whole window, so a drag keeps up outside the track and a
    /// peek ends wherever the pointer goes.
    fn watch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let track = self.pointing.track.clone();
        let dragging = self.pointing.dragging();
        let moved = cx.listener(Self::point);
        let released = cx.listener(Self::release);
        let left = cx.listener(|this, _: &MouseExitEvent, window, cx| {
            // Its last place in the window would pass for where it still is.
            this.pointing.spent = Some(window.mouse_position());
            cx.notify();
        });
        canvas(
            move |bounds, window, _cx| {
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
                track.set(Some(Track { hitbox, bounds }));
            },
            move |_bounds, (), window, cx| {
                if dragging {
                    window.set_window_cursor_style(CursorStyle::ClosedHand);
                }
                // A resize or a closed page moves the track under a pointer
                // that holds still, which only this frame's layout knows. A
                // plain refresh is ignored mid-draw; this one lands.
                let this = this.read(cx);
                if this.peek(&this.shown(), window) != this.pointing.peeked {
                    window.request_animation_frame();
                }
                // On the way down, before anything under the pointer can stop
                // them.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        moved(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        released(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        left(event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// What a peek says beside its line: "15:00 in Berlin · 5 of 7 awake ·
    /// asleep: Tokyo, Sydney". Deferred to lie over the footer.
    ///
    /// The line's place is a gap that gives way, so the tooltip slides along
    /// with the line until the track's end stops it. Too long for the track,
    /// it wraps.
    fn render_tip(
        &self,
        now: &Zoned,
        at: &Zoned,
        names: &[&str],
        places: &[Option<&TimeZone>],
    ) -> impl IntoElement + use<> {
        let palette = theme::palette();
        let said = self.said(at);
        let time = clock::reading(&said, said.time_zone(), self.format).time;
        let whose = clock::whose(self.anchor().map(|(city, _)| city.name.as_str()));
        let mut text = format!("{time} {whose} · {}", awake(places, at));
        let plain = text.len();
        // One whose zone is unknown is not awake, but nobody can say it is
        // asleep. A wrapped tooltip breaks between names, not inside one.
        let asleep: Vec<String> = names
            .iter()
            .zip(places)
            .filter(|(_, zone)| zone.is_some_and(|zone| !waking::is_awake(zone, at.timestamp())))
            .map(|(name, _)| name.replace(' ', "\u{a0}"))
            .collect();
        if !asleep.is_empty() {
            text += &format!(" · asleep: {}", waking::named(&asleep));
        }
        let muted = (plain..text.len(), rgb(palette.text_muted).into());
        let line = waking::Window::around(now.timestamp()).fraction(at.timestamp());
        deferred(
            div()
                .absolute()
                .top_full()
                .left_0()
                .right_0()
                .mt(TIP_DROP)
                .flex()
                .flex_row()
                .items_start()
                .child(div().min_w_0().w(relative(line)))
                .child(div().min_w_0().w(PEEK + TIP_ASIDE))
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(palette.surface_strong))
                        .bg(rgb(palette.surface))
                        .text_xs()
                        .line_height(TIP_LINE)
                        .text_color(rgb(palette.text))
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(StyledText::new(text).with_highlights([muted])),
                ),
        )
    }

    /// Marks the moment on the track and on every row's strip, which each give
    /// it their own height.
    pub(super) fn playhead(&self) -> Div {
        let color = match self.held() {
            Some(_) => theme::palette().yellow,
            None => theme::palette().blue,
        };
        div()
            .absolute()
            .left(relative(waking::MOMENT))
            .ml(-PLAYHEAD / 2.)
            .w(PLAYHEAD)
            .bg(rgb(color))
    }
}

/// "5 of 7 awake".
fn awake(places: &[Option<&TimeZone>], at: &Zoned) -> String {
    let awake = waking::count(places, at.timestamp());
    format!("{awake} of {} awake", places.len())
}

/// The hours along the track's foot, and a rule where each date begins. Drawn
/// in a canvas, as a label is only placed once measured: one the track's end
/// would cut is left out, since half of a "12" reads as another hour, and so
/// is one the playhead would run through, as the header says that time and
/// date. A date's rule stays without its label.
fn axis(marks: Vec<(f32, Mark)>, format: Format) -> impl IntoElement {
    canvas(
        |_bounds, _window, _cx| {},
        move |track, (), window, cx| {
            let palette = theme::palette();
            let font = window.text_style().font();
            let playhead = track.left() + track.size.width * waking::MOMENT;
            let keep_off = PLAYHEAD / 2. + PLAYHEAD_CLEAR;
            for (at, mark) in marks {
                let x = track.left() + track.size.width * at;
                let (text, color) = match mark {
                    Mark::Hour(hour) => (clock::hour_mark(hour, format), palette.text_faint),
                    Mark::Day(date) => (clock::day_label(date), palette.text_muted),
                };
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: rgb(color).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(text.into(), LABEL, &[run], None);
                let left = match mark {
                    Mark::Hour(_) => x - line.width / 2.,
                    Mark::Day(_) => {
                        window.paint_quad(fill(
                            Bounds::new(point(x, track.top()), size(px(1.), track.size.height)),
                            rgb(palette.zone_line),
                        ));
                        x + RULE_GAP
                    }
                };
                let right = left + line.width;
                let fits = left >= track.left() + LABEL_CLEAR
                    && right <= track.right() - LABEL_CLEAR
                    && (right <= playhead - keep_off || left >= playhead + keep_off);
                if fits {
                    let origin = point(left, track.bottom() - LABEL_DROP - LABEL_LINE);
                    // A label that fails to paint is only a label missing.
                    line.paint(origin, LABEL_LINE, TextAlign::Left, None, window, cx)
                        .ok();
                }
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_that_moved_the_time_points_again_once_it_has_moved_on() {
        let mut pointing = Pointing {
            spent: Some(point(px(100.), px(20.))),
            ..Pointing::default()
        };
        // A hand settling, however often.
        for x in [102., 98., 101.] {
            pointing.moved_on(point(px(x), px(21.)));
            assert!(pointing.spent.is_some());
        }
        pointing.moved_on(point(px(104.), px(20.)));
        assert_eq!(pointing.spent, None);
        // For good: the same place can be pointed at like any other.
        pointing.moved_on(point(px(100.), px(20.)));
        assert_eq!(pointing.spent, None);
    }

    #[test]
    fn a_wheels_click_is_a_notch_whichever_way_it_turns() {
        let click = notches(ScrollDelta::Lines(point(0., -3.)));
        assert_eq!((click.x, click.y), (0., -1.));
        let swipe = notches(ScrollDelta::Pixels(point(px(-60.), px(20.))));
        assert_eq!((swipe.x, swipe.y), (-1.5, 0.5));
    }
}
