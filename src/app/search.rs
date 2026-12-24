use std::rc::Rc;

use gpui::{
    App, Axis, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, MouseDownEvent, Pixels,
    ScrollHandle, SharedString, Stateful, Window, actions, deferred, div, prelude::*, px, rgb,
};
use jiff::Zoned;

use super::footer::MODIFIER;
use super::here::tag;
use super::scrollbar::scrollbar;
use super::text_input::TextInput;
use crate::clock::{self, Format};
use crate::moment::{self, Answer, Moment};
use crate::search::SearchIndex;
use crate::theme;

// The text input claims none of these keys, so they bubble up to the
// "SearchPicker" wrapper.
actions!(search, [Confirm, ConfirmKeeping, Clear, MoveUp, MoveDown]);

pub(super) const RESULTS: usize = 8;

/// And under a moment, whose preview is in the rows the panel lies over.
const RESULTS_BESIDE: usize = 3;

/// Every row's, a moment's and a city's.
const ROW: Pixels = px(32.);

/// How far text a few pixels smaller sits below the middle of a line it
/// shares, for the two to stand on one baseline. gpui knows of none to align.
const DROP: Pixels = px(1.);

/// What the panel's rows leave of the window's height: the panel's top under
/// the title bar and the field, and its own border and padding.
const AROUND: Pixels = px(94.);

pub(super) struct SearchPicker {
    input: Entity<TextInput>,
    index: Rc<SearchIndex>,
    /// The last text seen, to tell keystrokes from the input's other
    /// notifications.
    query: String,
    /// What the text names: the panel's rows, a moment before the cities.
    answer: Answer,
    /// Into the rows; meaningless while there are none.
    selected: usize,
    /// Whether the panel is up. A click away closes it but keeps the results,
    /// so Enter still picks the highlighted one; the input's next
    /// notification, a click in it or a key, reopens it.
    open: bool,
    /// Geonameids on the list, which the results mark.
    saved: Vec<u32>,
    /// The clock the panel's times are written in.
    format: Format,
    /// The system's mono face for the times, if it has one.
    mono: Option<SharedString>,
    /// Doubles as the panel's bounds, which the dismiss guard and the
    /// scrollbar read.
    scroll: ScrollHandle,
}

pub(super) enum SearchEvent {
    /// The picker has already reset itself.
    Picked(u32),
    /// Likewise. `keep` saves the moment's place too.
    Held { moment: Moment, keep: bool },
}

/// What a row of the panel stands for.
enum Choice<'a> {
    Moment(&'a Moment),
    City(u32),
}

impl EventEmitter<SearchEvent> for SearchPicker {}

impl SearchPicker {
    pub(super) fn new(
        index: Rc<SearchIndex>,
        mono: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new("a place or a time…", cx).pad_x(px(12.)));
        window.focus(&input.focus_handle(cx), cx);
        cx.observe(&input, Self::search).detach();
        // Tabbing away would leave the panel over the rows it moved to.
        cx.on_blur(&input.focus_handle(cx), window, |this, _window, cx| {
            this.dismiss(cx)
        })
        .detach();

        Self {
            input,
            index,
            query: String::new(),
            answer: Answer::default(),
            selected: 0,
            open: true,
            saved: Vec::new(),
            format: Format::default(),
            mono,
            scroll: ScrollHandle::new(),
        }
    }

    /// The input has no change event, so this runs on every notification,
    /// cursor moves included, and re-searches only when the text changed.
    fn search(&mut self, input: Entity<TextInput>, cx: &mut Context<Self>) {
        if input.read(cx).text() == self.query {
            if !self.open {
                self.open = true;
                cx.notify();
            }
            return;
        }
        self.open = true;
        self.query = input.read(cx).text().to_string();
        // A moment is settled as it is typed, so the one Enter holds is the
        // one that was shown, whatever the clock has done since.
        self.answer = moment::answer(&self.query, &self.index, &Zoned::now(), RESULTS);
        if self.answer.moment.is_some() {
            self.answer.places.truncate(RESULTS_BESIDE);
        }
        // Back to the top hit, so plain Enter saves the best match.
        self.selected = 0;
        cx.notify();
    }

    /// Leaves `query` and `answer` alone, which Enter still acts on.
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// The list's cities, for the results to mark, and its clock; the owner
    /// calls it each frame.
    pub(super) fn follow(&mut self, saved: &[u32], format: Format) {
        if self.saved != saved {
            self.saved = saved.to_vec();
        }
        self.format = format;
    }

    /// The moment the text in the field names, for as long as it stands there.
    pub(super) fn moment(&self) -> Option<&Moment> {
        self.answer.moment.as_ref()
    }

    /// Nothing matched what was typed, which is told rather than left blank.
    fn missed(&self) -> bool {
        self.open && self.rows() == 0 && !self.query.trim().is_empty()
    }

    /// `query` is cleared with the input text so `search()` stays quiet.
    pub(super) fn reset(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.reset(window, cx));
        self.query.clear();
        self.answer = Answer::default();
        self.selected = 0;
        self.open = true;
        cx.notify();
    }

    /// The query, not the results: a dismissed panel leaves the text in the
    /// input, and the list still sits under it.
    pub(super) fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    fn rows(&self) -> usize {
        usize::from(self.answer.moment.is_some()) + self.answer.places.len()
    }

    /// The panel's row `at` from the top.
    fn choice(&self, at: usize) -> Option<Choice<'_>> {
        let Answer { moment, places } = &self.answer;
        match (moment, at) {
            (Some(moment), 0) => Some(Choice::Moment(moment)),
            (Some(_), at) => places.get(at - 1).copied().map(Choice::City),
            (None, at) => places.get(at).copied().map(Choice::City),
        }
    }

    fn pick(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        let event = match self.choice(at) {
            Some(Choice::Moment(moment)) => SearchEvent::Held {
                moment: moment.clone(),
                keep: false,
            },
            Some(Choice::City(geonameid)) => SearchEvent::Picked(geonameid),
            None => return,
        };
        self.reset(window, cx);
        cx.emit(event);
    }

    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(self.selected, window, cx);
    }

    /// Whichever row is selected: it is the moment's place that is kept.
    fn confirm_keeping(&mut self, _: &ConfirmKeeping, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moment) = self.answer.moment.take() else {
            return;
        };
        self.reset(window, cx);
        cx.emit(SearchEvent::Held { moment, keep: true });
    }

    fn clear(&mut self, _: &Clear, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing to clear, so the window gets the key.
        if self.query.is_empty() {
            cx.propagate();
            return;
        }
        self.reset(window, cx);
    }

    fn move_up(&mut self, _: &MoveUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }

    fn move_down(&mut self, _: &MoveDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected + 1, cx);
    }

    fn select(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(last) = self.rows().checked_sub(1) else {
            return;
        };
        self.open = true;
        self.selected = at.min(last);
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    /// The name of the moment's place while it is not on the list: what
    /// keeping it would add.
    fn unsaved(&self) -> Option<&str> {
        let place = self.answer.moment.as_ref()?.place?;
        let city = self.index.city(place)?;
        (!self.saved.contains(&place)).then_some(city.name.as_str())
    }

    /// Under the rows of a moment, what the keys do now.
    fn keys(&self) -> String {
        let also = self
            .unsaved()
            .map(|name| format!(" · {MODIFIER}+enter also keeps {name}"));
        match self.choice(self.selected) {
            Some(Choice::City(geonameid)) if self.saved.contains(&geonameid) => {
                "enter shows it among your places".to_string()
            }
            Some(Choice::City(_)) => "enter adds it to your places".to_string(),
            _ => format!("enter holds the moment{}", also.unwrap_or_default()),
        }
    }

    fn render_choice(&self, at: usize, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let row = match self.choice(at)? {
            Choice::Moment(moment) => self.render_moment(moment),
            Choice::City(geonameid) => self.render_city(geonameid)?,
        };
        let palette = theme::palette();
        Some(
            row.h(ROW)
                .px_2()
                .rounded_md()
                // The overflow `truncate` sets lets a flex item shrink below
                // its content, so in a short window rows would squash instead
                // of scrolling.
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .when(at == self.selected, |row| row.bg(rgb(palette.surface)))
                .hover(|style| style.bg(rgb(palette.surface)))
                .active(|style| style.opacity(0.8))
                .on_click(cx.listener(move |this, _event, window, cx| this.pick(at, window, cx))),
        )
    }

    /// "17:00 in Lisbon · Fri 11 Dec", and the same moment here: with its
    /// weekday if that is another day's, as a row tells it. A moment said in
    /// here's clock has said that already.
    fn render_moment(&self, moment: &Moment) -> Stateful<Div> {
        let palette = theme::palette();
        let said = &moment.said;
        let place = moment.place.and_then(|id| self.index.city(id));
        let time = clock::reading(said, said.time_zone(), self.format).time;
        let whose = clock::whose(place.map(|city| city.name.as_str()));
        let here = place.map(|_| {
            let here = clock::reading(said, Zoned::now().time_zone(), self.format);
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .children(here.day.map(|day| tag(day).relative().top(DROP)))
                .child(
                    div()
                        .when_some(self.mono.clone(), Styled::font_family)
                        .text_size(px(14.))
                        .text_color(rgb(palette.yellow))
                        .child(here.time),
                )
                .child(
                    tag("here")
                        .relative()
                        .top(DROP)
                        .text_color(rgb(palette.blue)),
                )
        });
        div()
            .id("result-moment")
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().min_w_0().truncate().child(format!("{time} {whose}")))
                    .child(
                        div()
                            .flex_none()
                            .relative()
                            .top(DROP)
                            .text_size(px(13.))
                            .text_color(rgb(palette.text_muted))
                            .child(format!("\u{a0}· {}", clock::dated(said.date()))),
                    ),
            )
            .children(here)
    }

    /// Stepped back under a moment, which it is then the second choice to.
    fn render_city(&self, geonameid: u32) -> Option<Stateful<Div>> {
        let city = self.index.city(geonameid)?;
        let beside = self.answer.moment.is_some();
        let mark = if self.saved.contains(&geonameid) {
            Some("saved")
        } else {
            beside.then_some("add to your places")
        };
        let row = div()
            .id(("result", geonameid as usize))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(beside, |label| {
                        label.text_color(rgb(theme::palette().text_muted))
                    })
                    .child(self.index.label(city)),
            )
            .children(mark.map(tag));
        Some(row)
    }

    fn render_missed(&self) -> Div {
        div().px_2().py_1().child("No cities found").child(
            div()
                .text_sm()
                .text_color(rgb(theme::palette().text_faint))
                .child("Try the city's name alone, or add a region or country after a comma."),
        )
    }
}

impl Focusable for SearchPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for SearchPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = (self.open && self.rows() > 0) || self.missed();
        // The results float over the saved list so the rows below hold still
        // while the user types.
        div()
            .relative()
            .key_context("SearchPicker")
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::confirm_keeping))
            .on_action(cx.listener(Self::clear))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .child(self.input.clone())
            .children(shown.then(|| {
                let rows: Vec<_> = (0..self.rows())
                    .filter_map(|at| self.render_choice(at, cx))
                    .collect();
                deferred(
                    div()
                        .occlude()
                        .absolute()
                        .top_full()
                        .left_0()
                        .right_0()
                        .mt_1()
                        .p_1()
                        .rounded_md()
                        .bg(rgb(theme::palette().panel))
                        .border_1()
                        .border_color(rgb(theme::palette().surface))
                        .shadow_lg()
                        .on_mouse_down_out(cx.listener(
                            |this, event: &MouseDownEvent, _window, cx| {
                                // A click on the input above keeps it open.
                                if event.position.y < this.scroll.bounds().top() {
                                    return;
                                }
                                this.dismiss(cx)
                            },
                        ))
                        .child(
                            div()
                                .id("results")
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .max_h(window.viewport_size().height - AROUND)
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .children(self.missed().then(|| self.render_missed()))
                                .children(rows)
                                .children(self.answer.moment.is_some().then(|| {
                                    div()
                                        .flex_shrink_0()
                                        .px_2()
                                        .pt_1()
                                        .pb_0p5()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::palette().text_faint))
                                        .child(self.keys())
                                })),
                        )
                        // After the rows, so a press on the bar is its own.
                        .child(scrollbar(
                            "search-bar",
                            &self.scroll,
                            Axis::Vertical,
                            px(2.),
                        )),
                )
            }))
    }
}
