//! The time bar, over the footer in every view: the shown moment, said once,
//! and the day around it by how many places are awake.

use gpui::{
    Bounds, Context, Div, Pixels, StyledText, TextAlign, TextRun, Window, canvas, div, fill, point,
    prelude::*, px, relative, rgb, size,
};
use jiff::Zoned;
use jiff::tz::TimeZone;

use super::Elsewhere;
use super::button::Button;
use crate::clock::{self, Format};
use crate::theme;
use crate::waking::{self, Mark};

const HEADER: Pixels = px(16.);
const GAP: Pixels = px(6.);
const TRACK: Pixels = px(34.);

/// The header's inset, which lines it up with the rows' names and times.
const INSET: Pixels = px(8.);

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

const PLAYHEAD: Pixels = px(2.);

/// A labelled button's padding and frame, which hang out past its word so the
/// word itself sits where the header's text would.
const BUTTON_PAD: Pixels = px(7.);

/// The same live or held, so the map above holds still as a moment is held.
pub(super) fn height() -> Pixels {
    HEADER + GAP + TRACK
}

impl Elsewhere {
    pub(super) fn unpin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pinned = None;
        self.close_editor(window, cx);
    }

    /// The zone of every place the list shows: here's own row, if it has one,
    /// and each saved city. `None` for a zone this machine does not know.
    fn places(&self) -> Vec<Option<&TimeZone>> {
        let here = self.here.city.is_none().then_some(Some(&self.here.zone));
        let saved = self
            .saved
            .iter()
            .filter_map(|geonameid| self.index.city(*geonameid))
            .map(|city| self.zones.get(&city.timezone));
        here.into_iter().chain(saved).collect()
    }

    pub(super) fn render_time_bar(
        &self,
        now: &Zoned,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let places = self.places();
        let said = self.said(now);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(GAP)
            .child(self.render_moment(&said, &places, cx))
            .child(self.render_track(&said, &places))
    }

    /// The header. Always dated, held or not: the rows' day tags are told
    /// from this date. In a narrow window it gives way before the count and
    /// the way back do.
    fn render_moment(
        &self,
        said: &Zoned,
        places: &[Option<&TimeZone>],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = theme::palette();
        let held = self.pinned.is_some();
        let moment = div().flex_1().min_w_0().truncate();
        let moment = if held {
            let place = self.anchor().map(|(city, _)| city.name.as_str());
            moment
                .text_color(rgb(palette.yellow))
                .child(clock::moment(said, place, self.format))
        } else {
            let now = "now";
            let text = format!("{now} · {}", clock::dated(said.date()));
            moment.text_color(rgb(palette.text_muted)).child(
                StyledText::new(text).with_highlights([(0..now.len(), rgb(palette.blue).into())]),
            )
        };
        let awake = waking::count(places, said.timestamp());
        div()
            .h(HEADER)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .px(INSET)
            .text_xs()
            .line_height(HEADER)
            .child(moment)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(palette.text_faint))
                    .child(format!("{awake} of {} awake", places.len())),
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
    fn render_track(&self, said: &Zoned, places: &[Option<&TimeZone>]) -> impl IntoElement + use<> {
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
        div()
            .relative()
            .h(TRACK)
            .overflow_hidden()
            .bg(rgb(palette.panel))
            .children(bars)
            .child(axis(window.axis(said.time_zone()), self.format))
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
    }

    /// Marks the moment on the track and on every row's strip, which each give
    /// it their own height.
    pub(super) fn playhead(&self) -> Div {
        let color = match self.pinned {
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

/// The hours along the track's foot, and a rule where each date begins. Drawn
/// in a canvas, as a label is only placed once measured: one the track's end
/// would cut is left out, since half of a "12" reads as another hour.
fn axis(marks: Vec<(f32, Mark)>, format: Format) -> impl IntoElement {
    canvas(
        |_bounds, _window, _cx| {},
        move |track, (), window, cx| {
            let palette = theme::palette();
            let font = window.text_style().font();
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
                let fits = left >= track.left() + LABEL_CLEAR
                    && left + line.width <= track.right() - LABEL_CLEAR;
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
