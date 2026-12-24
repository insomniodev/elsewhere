use std::time::Duration;

use gpui::{
    AnimationExt, App, Context, Div, ElementId, Entity, Focusable, HoverListenerMode, Pixels,
    SharedString, SpringAnimation, SpringConfig, Stateful, Window, deferred, div, prelude::*, px,
    relative, rgb, rgba,
};
use jiff::Zoned;
use jiff::tz::TimeZone;

use super::button::Button;
use super::drag::{DragRow, drop_target};
use super::focus::{keyboard_only, ring};
use super::here::{hint, tag};
use super::notice::{Kind, Notice};
use super::text_input::{PAD, TextInput};
use super::tooltip::Tooltip;
use super::{Cancel, Commit, Edit, Elsewhere, MoveDown, MoveUp, Pin, Remove};
use crate::clock;
use crate::theme;
use crate::waking;

/// Fixed so the reading and the editor share a box and a row does not reflow
/// as its digits change. The longest reading in a 0.6em mono at 16px, which
/// every face on the list is, plus the text input's padding either side, so
/// the editor hugs the digits.
fn time_width(format: clock::Format) -> Pixels {
    px(format.glyphs() as f32 * 9.6) + PAD * 2.
}

/// A reading's line and the padding above and below it, which the editor
/// takes too: one box, a little shorter than the row's line, so it opens
/// where the reading was and moves nothing.
const TIME_LINE: Pixels = px(20.);
const TIME_PAD: Pixels = px(3.);

/// The name and time's line, which the hover wash and focus ring fill.
const LINE: Pixels = px(30.);

/// Over the line. With the pixel the insertion line keeps, 7 in all.
const LEAD: Pixels = px(6.);

/// The day strip, and its room under the line. The playhead stands proud of
/// it by `PROUD` above and below.
const STRIP: Pixels = px(4.);
const STRIP_GAP: Pixels = px(5.);
const PROUD: Pixels = px(3.);

/// The label's inset from the hover wash's edge. The wash cannot hang out
/// into the window padding: the list is a scroll container and clips on both
/// axes, which would square off the row's left corners.
const WASH: Pixels = px(8.);

/// The time's inset from the row's right edge, which with the text
/// input's padding makes the digits' inset the label's.
const EDGE: Pixels = px(2.);

/// The remove button's room once slid open: the button and the row's gap.
const REMOVE: Pixels = px(36.);

/// The remove button's side where it rides a map label's small text.
pub(super) const REMOVE_SMALL: Pixels = px(16.);

/// Critically damped, so the slide eases out without a bounce, and settles
/// in about 120ms.
const SLIDE: SpringConfig = SpringConfig::new(1600., 80., 1.);

/// The keep button's word.
const KEEP_LINE: Pixels = px(15.);

/// Between rows. Under the last one too, where the playhead would otherwise
/// be cut by the list's edge.
const GAP: Pixels = px(6.);

/// Long enough to notice a removal was a mistake, short enough that the
/// notice is not still up long after.
const UNDO: Duration = Duration::from_secs(8);

/// How long a revealed row keeps its wash.
const REVEAL: Duration = Duration::from_millis(1500);

/// Best first. Mono rather than `tnum`, which several of gpui's fallback sans
/// faces lack, and which cannot be asked for without naming a family anyway.
const MONO: [&str; 8] = [
    "JetBrains Mono",
    "IBM Plex Mono",
    "SF Mono",
    "Menlo",
    "Cascadia Mono",
    "Adwaita Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

/// gpui matches a family name exactly and silently falls back to the UI font,
/// so the list is checked against what is installed.
pub(super) fn mono(cx: &App) -> Option<SharedString> {
    let installed = cx.text_system().all_font_names();
    MONO.iter()
        .find(|family| installed.iter().any(|name| name == *family))
        .map(|family| SharedString::from(*family))
}

/// What each of the list's items is set in. A row's top edge is where a drop
/// before it shows its line, live only while `open`; the rest wear it unlit,
/// so all keep one pitch.
fn item(open: bool) -> Div {
    drop_target(div(), open).pb(GAP)
}

/// The line a row's name and time share.
fn line() -> Div {
    div()
        .relative()
        .h(LINE)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .pl(WASH)
        .pr(EDGE)
        .rounded_md()
}

/// A day tag beside a time, pulled in over the padding the time's box has
/// around its digits, so the gap is told from them. That box shows only as a
/// ring, on the one time whose date is never tagged, or under the pointer.
fn day_tag(day: String) -> Div {
    tag(day).mr(-PAD)
}

/// Around the time whose clock a held moment was said in.
fn anchor_ring() -> Div {
    ring().border_color(rgb(theme::palette().yellow_dim))
}

impl Elsewhere {
    /// Written at once, with an undo that puts the city back where it stood
    /// in the hand order. Notices are single, so a second removal replaces
    /// the first's notice, and only the latest can be undone.
    pub(super) fn delete(&mut self, geonameid: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.saved.iter().position(|id| *id == geonameid) else {
            return;
        };
        self.saved.remove(at);
        // Its row is gone before the pointer can be seen to leave it.
        if self.hovered == Some(geonameid) {
            self.hovered = None;
        }
        // The pin an open editor would put back forgets it too.
        let before = self.pre_edit.iter_mut().flatten();
        for pin in self.pinned.iter_mut().chain(before) {
            pin.forget(geonameid);
        }
        let name = self
            .index
            .city(geonameid)
            .map_or_else(String::new, |city| city.name.clone());
        // Before the write, so a failure to write replaces it.
        self.show_notice(
            Notice::new(Kind::Info, format!("removed {name}"))
                .action("undo", move |this, window, cx| {
                    this.restore(geonameid, at, window, cx)
                })
                .timeout(UNDO),
            cx,
        );
        self.persist(cx);
        if self
            .editing
            .as_ref()
            .is_some_and(|(id, _)| *id == geonameid)
        {
            self.close_editor(window, cx);
        }
        cx.notify();
    }

    /// Unless the city came back some other way meanwhile. An undo from the
    /// keyboard takes focus to the row it brought back; a click leaves focus
    /// where it was, as clicks do.
    fn restore(&mut self, geonameid: u32, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved.contains(&geonameid) {
            return;
        }
        self.saved.insert(at.min(self.saved.len()), geonameid);
        self.persist(cx);
        self.reveal(geonameid, cx);
        if self.focus.notice_action.is_focused(window)
            && let Some(row) = self.focus.row(geonameid)
        {
            window.focus(&row.clone(), cx);
        }
    }

    /// Ctrl+↑/↓ on a focused row: the keyboard's drag, so in the hand order
    /// only, and nothing at either end.
    fn shift(&mut self, geonameid: u32, up: bool, cx: &mut Context<Self>) {
        if self.by_clock {
            return;
        }
        let Some(at) = self.saved.iter().position(|id| *id == geonameid) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        let Some(to) = to.filter(|to| *to < self.saved.len()) else {
            return;
        };
        self.saved.swap(at, to);
        self.persist(cx);
        self.saved_scroll
            .scroll_to_item(to + usize::from(self.here.city.is_none()));
        cx.notify();
    }

    /// Scrolls the list to the row on its next frame, or the map to the pin,
    /// and washes it briefly, so a place that comes back, or is picked, is
    /// found where it landed.
    pub(super) fn reveal(&mut self, geonameid: u32, cx: &mut Context<Self>) {
        self.reveal_pin(geonameid);
        self.revealed = Some(geonameid);
        self.reveal_pending = true;
        // Replacing the task cancels an earlier reveal's fade.
        self.reveal_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REVEAL).await;
            this.update(cx, |this, cx| {
                this.revealed = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Opens on the current reading, selected: typing replaces it and an
    /// arrow key drops the cursor in to nudge it. It is the placeholder too,
    /// for when the field is cleared. The moment's, whatever the row shows: a
    /// key can open it while the pointer peeks at another time. One still in
    /// the search bar is held first, so it is what cancelling goes back to.
    pub(super) fn edit(&mut self, geonameid: u32, window: &mut Window, cx: &mut Context<Self>) {
        let zone = self
            .index
            .city(geonameid)
            .and_then(|city| self.zones.get(&city.timezone));
        // Only a row whose zone resolved can anchor a pin.
        let Some(zone) = zone else {
            return;
        };
        let current = clock::reading(&self.shown(), zone, self.format).time;
        self.settle_typed(window, cx);
        // Filled before `retime` observes, so opening pins nothing.
        let input = cx.new(|cx| {
            TextInput::new(current.clone(), cx)
                .with_text(current)
                .sized(TIME_LINE, TIME_PAD)
        });
        // Not over one already open, which is still the editor's own pin
        // and focus.
        if self.editing.is_none() {
            self.snapshot_pin();
            self.focus.before_edit = window.focused(cx);
        }
        window.focus(&input.focus_handle(cx), cx);
        cx.observe(&input, Self::retime).detach();
        self.editing = Some((geonameid, input));
        cx.notify();
    }

    /// Re-pins on each keystroke that leaves a whole time, so the other rows
    /// follow as the user types; other text keeps the last pin. On the pin's
    /// day, if there is one, so a typed time keeps the day being explored.
    fn retime(&mut self, input: Entity<TextInput>, cx: &mut Context<Self>) {
        let Some((geonameid, editor)) = &self.editing else {
            return;
        };
        if *editor != input {
            return;
        }
        let reference = self
            .pinned
            .as_ref()
            .map_or_else(Zoned::now, |pin| pin.at.clone());
        if let Some(city) = self.index.city(*geonameid)
            && let Some(zone) = self.zones.get(&city.timezone)
            && let Some(pinned) = clock::pin(input.read(cx).text(), zone, &reference)
        {
            self.pinned = Some(Pin {
                anchor: Some(*geonameid),
                at: pinned,
            });
        }
        // Even unpinned, for the hint.
        cx.notify();
    }

    /// Keeps the pin typed. Cleared text backs out as escape does; text that
    /// is not a time keeps the editor open under its hint.
    fn commit(&mut self, _: &Commit, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, input)) = &self.editing else {
            return;
        };
        let text = input.read(cx).text();
        if text.trim().is_empty() {
            self.cancel(&Cancel, window, cx);
        } else if clock::wall(text).is_some() {
            self.close_editor(window, cx);
        }
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_pin();
        self.close_editor(window, cx);
    }

    /// Tab out of the editor: a whole time stays pinned, anything else goes
    /// back to what was shown before.
    pub(super) fn settle_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let whole = self
            .editing
            .as_ref()
            .is_some_and(|(_, input)| clock::wall(input.read(cx).text()).is_some());
        if !whole {
            self.restore_pin();
        }
        self.close_editor(window, cx);
    }

    /// Focus goes back where it was, so an edit opened from a row returns to
    /// it and one opened by a click returns to the search. With no editor
    /// open, focus stays put.
    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pre_edit = None;
        if self.editing.take().is_some() {
            let back = self
                .focus
                .before_edit
                .take()
                .unwrap_or_else(|| self.picker.focus_handle(cx));
            window.focus(&back, cx);
        }
        cx.notify();
    }

    /// Enter and escape fall through the text input, so the wrapper
    /// carries the context that catches them. The map opens the same editor.
    /// `render_invalid` is its hint, for the caller to place.
    pub(super) fn render_editor(&self, input: &Entity<TextInput>, cx: &mut Context<Self>) -> Div {
        div()
            .relative()
            .key_context("PinEditor")
            .on_action(cx.listener(Self::commit))
            .on_action(cx.listener(Self::cancel))
            .w(time_width(self.format))
            .child(
                div()
                    .w_full()
                    .when_some(self.mono.clone(), Styled::font_family)
                    .child(input.clone()),
            )
    }

    /// What to type instead, while the editor's text is not a time. Floated
    /// under its parent's right end, so nothing moves as it comes and goes.
    pub(super) fn render_invalid(&self, input: &Entity<TextInput>, cx: &App) -> Option<Div> {
        let text = input.read(cx).text();
        let invalid = !text.trim().is_empty() && clock::wall(text).is_none();
        invalid.then(|| {
            div()
                .absolute()
                .top_full()
                .right_0()
                .pl_1()
                .pr(PAD)
                .rounded_sm()
                .bg(rgb(theme::palette().bg))
                .whitespace_nowrap()
                .text_xs()
                .text_color(rgb(theme::palette().red))
                .child("try 9:30 pm or 21:30")
        })
    }

    /// Set where the first saved row will go.
    pub(super) fn render_empty(&self) -> impl IntoElement + use<> {
        item(false).pt(LEAD).child(line().child(hint()))
    }

    /// Here's own row while no saved city is in the zone: first, and neither
    /// a handle nor a drop target, since it is not one of the cities. Its
    /// time reads like a row's but does not open the editor, which edits
    /// saved cities.
    pub(super) fn render_here_row(&self, now: &Zoned) -> impl IntoElement + use<> {
        let zone = &self.here.zone;
        let awake = waking::is_awake(zone, self.read_at(now).timestamp());
        let name = self.render_name(
            "name-here".into(),
            self.here.name.clone(),
            self.here_detail(now),
            true,
            awake,
            now,
        );
        let anchor = self.held().and_then(|pin| pin.anchor);
        let anchor = anchor.filter(|anchor| self.here.stands_for(*anchor));
        self.fixed_row(item(false), name, zone, anchor, now)
    }

    /// The place a moment was said of while it is not on the list: last,
    /// whatever the order, with a button that saves it. As fixed as here's
    /// row, being no saved city either; a row dropped on it goes to the end of
    /// those, which is where it stands.
    pub(super) fn render_guest_row(
        &self,
        now: &Zoned,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let city = self.guest()?;
        // A moment is only ever said in a clock this machine knows.
        let zone = self.zones.get(&city.timezone)?;
        let label = self.index.label(city);
        let detail = clock::city_detail(&label, Some(zone), now);
        let awake = waking::is_awake(zone, self.read_at(now).timestamp());
        let name = self
            .render_name("name-guest".into(), label, detail, false, awake, now)
            .child(self.render_keep(city.geonameid, cx));
        let target = item(!self.by_clock).when(!self.by_clock, |row| {
            row.on_drop(
                cx.listener(|this, row: &DragRow, _window, cx| this.drop(row.geonameid, None, cx)),
            )
        });
        Some(self.fixed_row(target, name, zone, Some(city.geonameid), now))
    }

    /// Saves a guest, from its row or its label on the map.
    pub(super) fn render_keep(&self, geonameid: u32, cx: &mut Context<Self>) -> Stateful<Div> {
        Button::label("keep", "keep")
            .focus(self.focus.keep.clone())
            .rest(theme::palette().yellow)
            .tooltip(Tooltip::text("add to your places"))
            .on_click(cx.listener(move |this, _event, _window, cx| this.save(geonameid, cx)))
            .build()
            .flex_none()
            .min_w_0()
            .h_auto()
            .py(px(1.))
            .rounded_sm()
            .border_color(rgb(theme::palette().yellow_dim))
            .text_xs()
            .line_height(KEEP_LINE)
    }

    /// A row that is not one of the saved cities, set in `item`: it is no
    /// handle, cannot be removed, and its time does not open the editor.
    /// `anchor` is the city a held moment was said of, if this row is its: the
    /// time is ringed, and the row washed when revealed.
    fn fixed_row(
        &self,
        item: Div,
        name: Div,
        zone: &TimeZone,
        anchor: Option<u32>,
        now: &Zoned,
    ) -> Div {
        let reading = self.reading(now, zone);
        let awake = waking::is_awake(zone, self.read_at(now).timestamp());
        item.pt(LEAD)
            .flex()
            .flex_col()
            .gap(STRIP_GAP)
            .child(
                line()
                    .when(anchor.is_some() && self.revealed == anchor, |line| {
                        line.bg(rgba(theme::palette().wash))
                    })
                    .child(name)
                    .children(reading.day.map(day_tag))
                    .child(
                        div().w(time_width(self.format)).flex().justify_end().child(
                            self.time_box(awake)
                                .child(reading.time)
                                .when(anchor.is_some(), |cell| cell.child(anchor_ring())),
                        ),
                    ),
            )
            .child(self.render_strip(Some(zone), now))
    }

    /// A reading's box, around its digits, in the color of its state: a held
    /// time is amber and a live one plain, and either steps back where it is
    /// asleep.
    fn time_box(&self, awake: bool) -> Div {
        let palette = theme::palette();
        let color = match (self.reads_held(), awake) {
            (false, true) => palette.text,
            (false, false) => palette.text_faint,
            (true, true) => palette.yellow,
            (true, false) => palette.yellow_dim,
        };
        div()
            .relative()
            // The text input's, so the digits hold still when the editor
            // opens.
            .px(PAD)
            .py(TIME_PAD)
            .line_height(TIME_LINE)
            .rounded_md()
            .when_some(self.mono.clone(), Styled::font_family)
            .text_color(rgb(color))
    }

    /// The place's waking day under its line, over the 24 hours every strip
    /// shares, and the moment as a playhead that never moves. A zone that did
    /// not resolve has the playhead alone.
    fn render_strip(&self, zone: Option<&TimeZone>, now: &Zoned) -> impl IntoElement + use<> {
        let palette = theme::palette();
        let spans = zone.map_or_else(Vec::new, |zone| {
            waking::Window::around(now.timestamp()).awake(zone)
        });
        div()
            .relative()
            .h(STRIP)
            .rounded(STRIP / 2.)
            .bg(rgb(palette.strip))
            .children(spans.into_iter().map(|span| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(span.start))
                    .w(relative(span.end - span.start))
                    .rounded(STRIP / 2.)
                    .bg(rgb(palette.awake))
            }))
            .child(self.playhead().top(-PROUD).bottom(-PROUD).rounded(px(1.)))
    }

    /// The name, stepped back where it is asleep, with the "here" mark beside
    /// it when it is here. The mark goes next to the name rather than out by
    /// the time with the day tag, as the name is what it describes. Hovering
    /// the name gives `detail`, and shows the whole label when it is cut short.
    fn render_name(
        &self,
        id: ElementId,
        name: String,
        detail: String,
        here: bool,
        awake: bool,
        now: &Zoned,
    ) -> Div {
        let color = if awake {
            theme::palette().text_muted
        } else {
            theme::palette().text_faint
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id(id)
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(color))
                    .tooltip(Tooltip::text(detail))
                    .child(name),
            )
            .when(here, |name| name.child(self.here_tag("here-row", now)))
    }

    /// `use<>`: the row borrows none of the arguments, so `render` can build
    /// the list inside a closure that holds `cx`.
    pub(super) fn render_row(
        &self,
        geonameid: u32,
        now: &Zoned,
        dragging: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let city = self.index.city(geonameid)?;
        let focus = self.focus.row(geonameid)?.clone();
        let focused = self.focus.on(&focus);
        let label = self.index.label(city);
        let zone = self.zones.get(&city.timezone);
        let detail = clock::city_detail(&label, zone, now);
        let reading = zone.map(|zone| self.reading(now, zone));
        // Nobody can say that a place whose zone is unknown is asleep.
        let awake = zone.is_none_or(|zone| waking::is_awake(zone, self.read_at(now).timestamp()));
        let hovered = self.hovered == Some(geonameid);
        let anchor = self.held().is_some_and(|pin| pin.anchor == Some(geonameid));
        // Only a row whose zone resolved can anchor a pin.
        let known = reading.is_some();
        let (time, day) = match reading {
            Some(reading) => (reading.time, reading.day),
            None => (clock::UNKNOWN.to_string(), None),
        };
        // Dropped on, a row takes the other before it, in the hand-arranged
        // order only; by-clock rows do not drag, as a drop between them would
        // move nothing.
        let target = item(!self.by_clock).when(!self.by_clock, |row| {
            row.on_drop(cx.listener(move |this, row: &DragRow, _window, cx| {
                this.drop(row.geonameid, Some(geonameid), cx)
            }))
        });
        let time_cell = match &self.editing {
            Some((editing, input)) if *editing == geonameid => {
                self.render_editor(input, cx).into_any_element()
            }
            // The cell is fixed so the column lines up; the box hugs the
            // digits so the hover wash and the anchor's ring sit around them,
            // and the editor opens over it.
            _ => div()
                .w(time_width(self.format))
                .flex()
                .justify_end()
                .child(
                    self.time_box(awake)
                        .id(("time", geonameid as usize))
                        .when(known, |cell| {
                            cell.cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::palette().surface)))
                                .on_click(cx.listener(move |this, _event, window, cx| {
                                    this.edit(geonameid, window, cx)
                                }))
                        })
                        .child(time)
                        .when(anchor, |cell| cell.child(anchor_ring())),
                )
                .into_any_element(),
        };
        let invalid = self
            .editing
            .as_ref()
            .filter(|(editing, _)| *editing == geonameid)
            .and_then(|(_, input)| self.render_invalid(input, cx));
        Some(
            target.child(
                keyboard_only(div().id(("row", geonameid as usize)).track_focus(&focus))
                    .key_context("Row")
                    .when(known, |row| {
                        row.on_action(cx.listener(move |this, _: &Edit, window, cx| {
                            this.edit(geonameid, window, cx)
                        }))
                    })
                    .on_action(cx.listener(move |this, _: &Remove, window, cx| {
                        this.delete(geonameid, window, cx)
                    }))
                    .on_action(cx.listener(move |this, _: &MoveUp, _window, cx| {
                        this.shift(geonameid, true, cx)
                    }))
                    .on_action(cx.listener(move |this, _: &MoveDown, _window, cx| {
                        this.shift(geonameid, false, cx)
                    }))
                    .pt(LEAD)
                    .flex()
                    .flex_col()
                    .gap(STRIP_GAP)
                    // By the pointer alone, so a key press lifts neither the
                    // wash nor the remove button from under it.
                    .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                    .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                        if *hovered {
                            this.hovered = Some(geonameid);
                        } else if this.hovered == Some(geonameid) {
                            this.hovered = None;
                        }
                        cx.notify();
                    }))
                    // The whole row is the handle; there is no grip.
                    .when(!self.by_clock, |row| {
                        row.cursor_grab().on_drag(
                            DragRow {
                                geonameid,
                                label: label.clone(),
                            },
                            Self::drag_preview(cx),
                        )
                    })
                    .when(dragging && self.drag == Some(geonameid), |row| {
                        row.opacity(0.4)
                    })
                    .child(
                        line()
                            // Not a click target: the wash shows the row is
                            // live for its remove button and as a drag handle,
                            // so only the time and the button take a pointer
                            // cursor. The name's tooltip says what the row is.
                            .when(hovered || self.revealed == Some(geonameid), |line| {
                                line.bg(rgba(theme::palette().wash))
                            })
                            // A flex item's automatic minimum is its content,
                            // so a long label would shove the time past the
                            // right edge. `min_w_0` lets it give way and
                            // truncate instead.
                            .child(self.render_name(
                                ("name", geonameid as usize).into(),
                                label,
                                detail,
                                self.here.city == Some(geonameid),
                                awake,
                                now,
                            ))
                            .children(day.map(day_tag))
                            // One box with no gap, so a closed remove button
                            // leaves none behind.
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .child(time_cell)
                                    .child(self.render_remove(geonameid, focused || hovered, cx)),
                            )
                            .when(focused, |line| line.child(ring()))
                            // Off the line rather than the editor, which the
                            // remove button pushes over: it covers the strip
                            // out to the row's edge, so no stub shows past
                            // it. As tall as the strip and the gap either
                            // side, to sit centred on it, and deferred so it
                            // paints past the list's clip under the last row.
                            .children(invalid.map(|hint| {
                                deferred(hint.pr(EDGE + PAD).line_height(STRIP_GAP * 2. + STRIP))
                            })),
                    )
                    .child(self.render_strip(zone, now)),
            ),
        )
    }

    /// Takes no room until the row is hovered or focused, then slides open
    /// from the right edge, pushing the time over, so the times sit flush at
    /// rest. Shut, it clips the button away, so it is only ever clicked with
    /// the row under the pointer. Focused, it says what Delete does.
    fn render_remove(
        &self,
        geonameid: u32,
        shown: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .flex_none()
            .flex()
            .justify_end()
            .overflow_hidden()
            .child(
                Button::new("remove", "icons/x.svg", px(12.))
                    .key(geonameid as usize)
                    .rest(theme::palette().text_muted)
                    .hover(theme::palette().red)
                    .tooltip(Tooltip::text("remove"))
                    .on_click(cx.listener(move |this, _event, window, cx| {
                        this.delete(geonameid, window, cx)
                    }))
                    .build()
                    .flex_none()
                    // The time's, so the two hover washes match.
                    .h(TIME_LINE + TIME_PAD * 2.),
            )
            // A row new to the list starts at rest rather than sliding shut.
            .with_spring(
                ("remove-slide", geonameid as usize),
                SpringAnimation::new(SLIDE)
                    .to(if shown { REMOVE } else { px(0.) })
                    .with_epsilon(0.5),
                |slot, width| slot.w(width).opacity((width / REMOVE).clamp(0., 1.)),
            )
    }

    /// For the map's labels. Shown only while `group` is hovered, which has to
    /// contain it, so it is only ever clicked in sight; a focused dot has
    /// Delete instead.
    pub(super) fn render_remove_small(
        &self,
        geonameid: u32,
        group: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        Button::new("remove", "icons/x.svg", px(8.))
            .key(geonameid as usize)
            .rest(theme::palette().text_muted)
            .hover(theme::palette().red)
            .tooltip(Tooltip::text("remove"))
            .on_click(
                cx.listener(move |this, _event, window, cx| this.delete(geonameid, window, cx)),
            )
            .build()
            .flex_none()
            .w(REMOVE_SMALL)
            .h(REMOVE_SMALL)
            .opacity(0.)
            .group_hover(group, |style| style.opacity(1.))
    }
}
