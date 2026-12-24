use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Axis, Context, Entity, Focusable, Pixels, ScrollHandle, SharedString, Subscription, Task,
    Window, actions, div, prelude::*, px, rgb,
};
use jiff::tz::TimeZone;
use jiff::{RoundMode, Span, Unit, Zoned, ZonedRound};

mod button;
mod corners;
mod drag;
mod focus;
mod footer;
mod here;
mod map;
mod notice;
mod page;
mod resize;
mod row;
mod scrollbar;
pub(crate) mod search;
pub(crate) mod text_input;
mod time_bar;
pub(crate) mod titlebar;
mod tooltip;

use crate::cities::{self, City};
use crate::clock;
use crate::geo;
use crate::here::Here;
use crate::land;
use crate::moment::Moment;
use crate::saved;
use crate::search::SearchIndex;
use crate::settings::{self, Settings};
use crate::theme::{self, Mode};
use crate::waking::{self, STEP_MINUTES};
use crate::zones;
use focus::Focus;
use notice::{File, Kind, Notice, Notices};
use page::Page;
use scrollbar::scrollbar;
use search::{SearchEvent, SearchPicker};
use text_input::TextInput;

// The text input claims neither key, so they bubble up to the
// "PinEditor" wrapper.
actions!(pin_editor, [Commit, Cancel]);

// On a focused row, or its dot.
actions!(row, [Edit, Remove, MoveUp, MoveDown]);

// Window-wide. The search picker lets escape through only when it has
// nothing of its own to clear.
actions!(
    elsewhere,
    [
        Unpin,
        Later,
        Earlier,
        FocusNext,
        FocusPrev,
        ShowList,
        ShowMap,
        ShowSettings,
        Close
    ]
);

/// How long the window must hold still before its bounds are written, so a
/// drag writes once rather than every frame.
const BOUNDS_SETTLE: Duration = Duration::from_millis(500);

/// Between the window's stacked parts. The map reads it, with the time bar's
/// and footer's heights, to know the room they leave it.
const GAP: Pixels = px(12.);
/// Under the footer.
const PAD_BOTTOM: Pixels = px(16.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    List,
    Map,
}

/// A what-if time in effect.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pin {
    /// The row the time was typed into, or the place it was said of in the
    /// search bar, which need not be saved. `None` for one scrubbed to, or
    /// picked on the time bar.
    pub(crate) anchor: Option<u32>,
    /// The instant every row reads from, held in home's zone.
    pub(crate) at: Zoned,
}

impl Pin {
    /// A pin outlives its row's removal by reading as here, which keeps the
    /// instant the user was looking at rather than dropping back to now.
    pub(crate) fn forget(&mut self, geonameid: u32) {
        if self.anchor == Some(geonameid) {
            self.anchor = None;
        }
    }
}

pub struct Elsewhere {
    picker: Entity<SearchPicker>,
    index: Rc<SearchIndex>,
    /// Geonameids, in the order the user arranged.
    saved: Vec<u32>,
    /// Why the saved file could not be read. It exists, so writing `saved`
    /// over it would lose its contents.
    saved_unreadable: Option<SharedString>,
    /// Likewise for the settings file.
    settings_unreadable: Option<SharedString>,
    /// What the settings file holds, so only a change is written.
    settings_written: Settings,
    /// Restarted by each move or resize; dropping it cancels the write.
    settings_settle: Option<Task<()>>,
    _bounds: Subscription,
    /// The palette picked in settings, or the desktop's.
    theme: Mode,
    /// Follows the desktop's light or dark preference as it changes.
    _appearance: Subscription,
    notices: Notices,
    /// Dropping it keeps the notice up.
    notice_timer: Option<Task<()>>,
    zones: clock::Zones,
    /// What every view calls this machine's zone, refreshed each render.
    here: Here,
    /// The row being dragged, by geonameid.
    drag: Option<u32>,
    /// The row under the pointer, which shows its remove button.
    hovered: Option<u32>,
    /// The row washed to show where it is, until `reveal_timer` clears it.
    revealed: Option<u32>,
    /// Whether the list still has to scroll to `revealed`, which it can only
    /// do from the frame's order.
    reveal_pending: bool,
    reveal_timer: Option<Task<()>>,
    // View preferences, kept in the settings file with the window's bounds.
    view: View,
    /// Ordered by UTC offset rather than by hand.
    by_clock: bool,
    format: clock::Format,
    /// The desktop's title bar and frame rather than the app's.
    system_frame: bool,
    /// Over the view while open, which it leaves as it was.
    page: Option<Page>,
    page_scroll: ScrollHandle,
    /// `None` follows the real clock.
    pinned: Option<Pin>,
    /// The moment the search bar reads, which every view shows over `pinned`
    /// for as long as its text stands there. Taken from the bar each render
    /// rather than kept, so it cannot outlast the text.
    typed: Option<Pin>,
    /// `pinned` as it was when the editor opened, live time included, so
    /// cancelling puts back exactly that, less an anchor removed meanwhile.
    /// `None` while no editor is open.
    pre_edit: Option<Option<Pin>>,
    /// The row being typed over, and its input.
    editing: Option<(u32, Entity<TextInput>)>,
    /// Doubles as the list's bounds, which the scrollbar reads.
    saved_scroll: ScrollHandle,
    /// Shared because the map's canvas closures outlive the render borrow.
    land: Rc<Vec<Vec<geo::LonLat>>>,
    /// Shared for the same reason as `land`.
    zone_borders: Rc<Vec<Vec<geo::LonLat>>>,
    /// Written by the map canvas in prepaint, the only place the map's rect is
    /// known, for whatever is laid over the map to read back.
    map_layout: Rc<Cell<Option<map::Layout>>>,
    map_scroll: ScrollHandle,
    /// The map's middle, kept between fits. `None` centres it on the cities
    /// on the next frame. Shared for the same reason as `map_layout`.
    map_frame: Rc<Cell<Option<map::Frame>>>,
    /// A place the map has yet to have in view, as a share of the world's
    /// width. Shared for the same reason, where it can tell whether it has.
    map_sought: Rc<Cell<Option<f32>>>,
    /// The guest the map last showed, to tell a new one by. `None` with
    /// another view up.
    map_guest: Option<u32>,
    /// A drag on the map's body in progress. Shared with the listeners that
    /// follow the pointer outside the map.
    map_pan: Rc<Cell<Option<map::Pan>>>,
    /// Wheel motion over the map or the time bar that has not yet added up to
    /// a whole notch.
    scrub_carry: f32,
    /// What the pointer is doing on the time bar's track.
    pointing: time_bar::Pointing,
    focus: Focus,
    /// The system's mono face for the times, if it has one.
    mono: Option<SharedString>,
    /// Dropping it stops the clock.
    _tick: Task<()>,
}

impl Elsewhere {
    /// `settings` comes from `main`, which read it to place the window.
    pub fn new(
        settings: Result<Settings, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let index = Rc::new(SearchIndex::new(cities::load()));
        let mono = row::mono(cx);
        let picker = cx.new(|cx| SearchPicker::new(index.clone(), mono.clone(), window, cx));
        cx.subscribe_in(&picker, window, Self::picked).detach();
        cx.observe_in(&picker, window, Self::typing).detach();

        let loaded = saved::load();
        let saved_unreadable = loaded.as_ref().err().map(|e| unreadable(e, "changes"));
        let mut saved = loaded.unwrap_or_default();
        let settings_unreadable = settings
            .as_ref()
            .err()
            .map(|e| unreadable(e, "preferences"));
        let settings = settings.unwrap_or_default();
        // A regenerated dataset may have dropped a city saved by an older run.
        saved.retain(|id| index.city(*id).is_some());
        // Up front, so restored rows show a time on the first frame.
        let mut zones = clock::Zones::new();
        for geonameid in &saved {
            if let Some(city) = index.city(*geonameid) {
                zones.resolve(&city.timezone);
            }
        }

        let here = here::locate(&index, &saved, Zoned::now().time_zone().clone(), None);

        // Before the first frame, and on every change after.
        cx.set_window_appearance(settings.theme.appearance());
        theme::show(settings.theme, theme::desktop(window.appearance()));
        let appearance = cx.observe_window_appearance(window, |this, window, _| {
            theme::show(this.theme, theme::desktop(window.appearance()));
            // The palette is read while rendering, so every view redraws.
            window.refresh();
        });

        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.settings_settle = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(BOUNDS_SETTLE).await;
                this.update_in(cx, |this, window, cx| this.persist_settings(window, cx))
                    .ok();
            }));
        });
        // The list matters more, so its warning wins the one slot.
        let mut notices = Notices::default();
        for (file, unreadable) in [
            (File::Saved, &saved_unreadable),
            (File::Settings, &settings_unreadable),
        ] {
            if let Some(text) = unreadable {
                notices.remind(Notice::new(Kind::Failure(file), text.clone()));
            }
        }

        Self {
            picker,
            index,
            saved,
            saved_unreadable,
            settings_unreadable,
            view: settings.view,
            by_clock: settings.by_clock,
            format: settings.format,
            system_frame: settings.system_frame,
            theme: settings.theme,
            page: None,
            page_scroll: ScrollHandle::new(),
            settings_written: settings,
            settings_settle: None,
            _bounds: bounds,
            _appearance: appearance,
            notices,
            notice_timer: None,
            zones,
            here,
            drag: None,
            hovered: None,
            revealed: None,
            reveal_pending: false,
            reveal_timer: None,
            pinned: None,
            typed: None,
            pre_edit: None,
            editing: None,
            saved_scroll: ScrollHandle::new(),
            land: Rc::new(land::load()),
            zone_borders: Rc::new(zones::load()),
            map_layout: Rc::new(Cell::new(None)),
            map_scroll: ScrollHandle::new(),
            map_frame: Rc::new(Cell::new(None)),
            map_sought: Rc::new(Cell::new(None)),
            map_guest: None,
            map_pan: Rc::new(Cell::new(None)),
            scrub_carry: 0.,
            pointing: time_bar::Pointing::default(),
            focus: Focus::new(cx),
            mono,
            _tick: tick(cx),
        }
    }

    fn picked(
        &mut self,
        _picker: &Entity<SearchPicker>,
        event: &SearchEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchEvent::Picked(geonameid) => self.save(*geonameid, cx),
            SearchEvent::Held { moment, keep } => {
                let pin = self.pin_of(moment);
                // As a pick shows where its place is.
                if let Some(anchor) = pin.anchor {
                    self.reveal(anchor, cx);
                }
                self.pinned = Some(pin);
                if let Some(place) = moment.place.filter(|_| *keep) {
                    self.save(place, cx);
                }
                cx.notify();
            }
        }
    }

    /// An open editor would keep showing its own time over the one the search
    /// bar previews, so it closes as tab out of it does, but for the focus,
    /// which stays with the typing.
    fn typing(
        &mut self,
        picker: Entity<SearchPicker>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing.is_some() && picker.read(cx).moment().is_some() {
            self.settle_editor(window, cx);
            window.focus(&picker.focus_handle(cx), cx);
        }
    }

    /// `moment` as every view reads one.
    fn pin_of(&mut self, moment: &Moment) -> Pin {
        if let Some(city) = moment.place.and_then(|place| self.index.city(place)) {
            self.zones.resolve(&city.timezone);
        }
        Pin {
            anchor: moment.place,
            at: moment.said.with_time_zone(Zoned::now().time_zone().clone()),
        }
    }

    /// At the top of each render, before anything reads the time.
    fn refresh_typed(&mut self, cx: &App) {
        let moment = self.picker.read(cx).moment().cloned();
        self.typed = moment.map(|moment| self.pin_of(&moment));
    }

    /// Holds the moment the search bar reads and clears the bar, as Enter
    /// there does, for whatever is about to move that moment or end it.
    pub(super) fn settle_typed(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(pin) = self.typed.take() {
            self.pinned = Some(pin);
            self.picker
                .update(cx, |picker, cx| picker.reset(window, cx));
        }
    }

    /// The moment every view reads in the real clock's place, if any: the one
    /// being typed, else the one held.
    fn held(&self) -> Option<&Pin> {
        self.typed.as_ref().or(self.pinned.as_ref())
    }

    /// The city a held moment was said of, by geonameid, unless here stands
    /// for it: that moment is in here's clock, and no view shows here twice.
    fn anchored(&self) -> Option<u32> {
        let anchor = self.held()?.anchor?;
        (!self.here.stands_for(anchor)).then_some(anchor)
    }

    /// The place a moment was said of that is not on the list, which joins it
    /// for as long as the moment is held.
    fn guest(&self) -> Option<&City> {
        let anchor = self.anchored()?;
        if self.saved.contains(&anchor) {
            return None;
        }
        self.index.city(anchor)
    }

    /// Writes the list to disk, unless the file could not be read at startup,
    /// in which case the warning comes back if it was dismissed.
    pub(super) fn persist(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = &self.saved_unreadable {
            let warning = Notice::new(Kind::Failure(File::Saved), text.clone());
            self.notices.remind(warning);
            cx.notify();
            return;
        }
        match saved::save(&self.saved) {
            Ok(()) => self.notices.written(File::Saved),
            Err(e) => {
                let notice = Notice::new(Kind::Failure(File::Saved), e)
                    .action("retry", |this, _window, cx| this.persist(cx));
                self.show_notice(notice, cx);
            }
        }
    }

    /// Writes the view preferences and the window's bounds, if they changed
    /// since the last write. Guarded like `persist`.
    pub(super) fn persist_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The restore bounds while maximized, which is what a relaunch wants.
        let bounds = window.window_bounds().get_bounds();
        let settings = Settings {
            view: self.view,
            by_clock: self.by_clock,
            format: self.format,
            theme: self.theme,
            system_frame: self.system_frame,
            size: Some(bounds.size),
            origin: Some(bounds.origin),
        };
        if settings == self.settings_written {
            return;
        }
        if let Some(text) = &self.settings_unreadable {
            let warning = Notice::new(Kind::Failure(File::Settings), text.clone());
            self.notices.remind(warning);
            cx.notify();
            return;
        }
        match settings::save(&settings) {
            Ok(()) => {
                self.settings_written = settings;
                self.notices.written(File::Settings);
            }
            Err(e) => {
                let notice = Notice::new(Kind::Failure(File::Settings), e)
                    .action("retry", |this, window, cx| {
                        this.persist_settings(window, cx)
                    });
                self.show_notice(notice, cx);
            }
        }
    }

    fn save(&mut self, geonameid: u32, cx: &mut Context<Self>) {
        if !self.saved.contains(&geonameid) {
            self.saved.push(geonameid);
            if let Some(city) = self.index.city(geonameid) {
                self.zones.resolve(&city.timezone);
            }
            self.persist(cx);
        }
        // New or already there, a pick shows where its place is: by clock drops
        // a new row wherever its offset falls, and a saved one may be off
        // screen, as a pin may on the map.
        self.reveal(geonameid, cx);
    }

    /// Holds `at`, a time with no row behind it: a step, or one picked on the
    /// time bar. So it keeps any anchor already pinned and otherwise reads as
    /// here.
    fn hold(&mut self, at: Zoned, window: &Window, cx: &mut Context<Self>) {
        self.settle_typed(window, cx);
        let anchor = self.pinned.as_ref().and_then(|pin| pin.anchor);
        self.pinned = Some(Pin { anchor, at });
        cx.notify();
    }

    /// Taken as an editor opens, for `restore_pin`.
    pub(super) fn snapshot_pin(&mut self) {
        self.pre_edit = Some(self.pinned.clone());
    }

    /// Puts back the pin, or live time, from before the editor opened.
    pub(super) fn restore_pin(&mut self) {
        if let Some(pinned) = self.pre_edit.take() {
            self.pinned = pinned;
        }
    }

    /// The saved cities in the order the list shows them.
    /// Derived so the stored order stays the hand-arranged one. By clock goes
    /// by each zone's offset at the shown instant, so DST moves a city as its
    /// clock does; a zone tzdb lacks falls back to its solar offset.
    fn order(&self) -> Vec<u32> {
        if self.by_clock {
            let at = self.shown().timestamp();
            saved::by_clock(
                self.saved
                    .iter()
                    .filter_map(|geonameid| {
                        let city = self.index.city(*geonameid)?;
                        let offset = match self.zones.get(&city.timezone) {
                            Some(zone) => zone.to_offset(at).seconds(),
                            None => (city.longitude * 240.0) as i32,
                        };
                        Some((*geonameid, offset, city.longitude))
                    })
                    .collect(),
            )
        } else {
            self.saved.clone()
        }
    }

    /// The instant every view reads: a pin simply stands in for the clock.
    fn shown(&self) -> Zoned {
        self.held().map_or_else(Zoned::now, |pin| pin.at.clone())
    }

    /// The instant the places' clocks are read at: `now`, the shown one, but
    /// for as long as the pointer peeks at another on the time bar.
    fn read_at<'a>(&'a self, now: &'a Zoned) -> &'a Zoned {
        self.pointing.peeked().unwrap_or(now)
    }

    /// What `zone`'s clock reads in the list and on the map. The day is told
    /// against the date the time bar's header names, which a peek leaves be.
    fn reading(&self, now: &Zoned, zone: &TimeZone) -> clock::Reading {
        clock::reading_beside(self.said(now).date(), self.read_at(now), zone, self.format)
    }

    /// Whether the places' times are other than the real one, and colored so.
    fn reads_held(&self) -> bool {
        self.held().is_some() || self.pointing.peeked().is_some()
    }

    /// The city whose clock a held moment was said in, and that clock. `None`
    /// is here's.
    fn anchor(&self) -> Option<(&City, &TimeZone)> {
        let city = self.index.city(self.anchored()?)?;
        Some((city, self.zones.get(&city.timezone)?))
    }

    /// `now`, the shown instant, in the clock it was said in: the anchor's,
    /// else here's. A place's day tag is told against its date.
    fn said(&self, now: &Zoned) -> Zoned {
        self.anchor()
            .map_or_else(|| now.clone(), |(_, zone)| now.with_time_zone(zone.clone()))
    }

    /// The one window is the whole app, so closing it quits, as the title
    /// bar's close does. The window's bounds may not have settled into the
    /// settings yet.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_settings(window, cx);
        window.remove_window();
        cx.quit();
    }

    /// Moves the shown instant `steps` quarter hours, as `stepped` does. An
    /// open editor would keep showing the typed time, so it closes first. Not
    /// from a page, which shows no time to move.
    fn step(&mut self, steps: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.is_some() {
            return;
        }
        self.close_editor(window, cx);
        if let Some(at) = stepped(&self.shown(), self.held().is_none(), steps) {
            self.hold(at, window, cx);
        }
    }
}

/// The warning for a file that exists but could not be read, saying what is
/// at stake.
fn unreadable(error: &str, what: &str) -> SharedString {
    format!("{error}; {what} won't be saved").into()
}

/// `steps` quarter hours from `from`: by whole quarters from where a held time
/// is, or as `from_live` goes from a `live` one. Quarters as they pass, so none
/// is lost or doubled where the clocks change.
fn stepped(from: &Zoned, live: bool, steps: i64) -> Option<Zoned> {
    if live {
        from_live(from, steps)
    } else {
        from.checked_add(Span::new().minutes(steps * STEP_MINUTES))
            .ok()
    }
}

/// `steps` quarter hours from the real clock, the first of them to the next
/// quarter boundary that way: from 12:04, +1 is 12:15 and −1 is 12:00. A time
/// already on a boundary moves a whole quarter, so a step always moves.
fn from_live(now: &Zoned, steps: i64) -> Option<Zoned> {
    let quarter = |n: i64| Span::new().minutes(n * STEP_MINUTES);
    let floor = now
        .round(
            ZonedRound::new()
                .smallest(Unit::Minute)
                .increment(STEP_MINUTES)
                .mode(RoundMode::Trunc),
        )
        .ok()?;
    let boundary = match steps.signum() {
        0 => return Some(now.clone()),
        1 => floor.checked_add(quarter(1)).ok()?,
        _ if floor == *now => floor.checked_sub(quarter(1)).ok()?,
        _ => floor,
    };
    boundary.checked_add(quarter(steps - steps.signum())).ok()
}

/// `from` with the day dragged `across` a share of the time bar's width, later
/// if positive. From a `live` time, the quarter hour nearest what the hand
/// brought to the playhead, as a click there holds; a step's first quarter is
/// a short one, and would fall behind the hand. A held time keeps its minutes
/// past the quarter, as it does when stepped.
fn dragged(from: &Zoned, live: bool, across: f32) -> Option<Zoned> {
    if !live {
        return stepped(from, false, waking::steps(across));
    }
    let zone = from.time_zone();
    let at = from.timestamp().checked_add(waking::passing(across)).ok()?;
    Some(waking::nearest_quarter(at, zone)?.to_zoned(zone.clone()))
}

/// Re-renders on each minute boundary rather than polling.
fn tick(cx: &mut Context<Elsewhere>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(clock::until_next_minute(&Zoned::now()))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                // The window is gone.
                break;
            }
        }
    })
}

impl Render for Elsewhere {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui refreshes the window once a drag ends, however it ended, so this
        // is where a cancelled drag is forgotten.
        let dragging = cx.has_active_drag();
        if !dragging {
            self.drag = None;
        }
        // Rows off screen never see the pointer leave, so the hover goes with
        // the list.
        if self.page.is_some() || self.view != View::List {
            self.hovered = None;
        }

        self.refresh_typed(cx);
        // One reading for the whole pass, so the rows agree.
        let now = self.shown();
        self.refresh_here(&now);
        // Who is a guest goes by here.
        self.reveal_guest();
        self.refresh_peek(&now, window);
        let order = self.order();
        // A search in progress floats its results over the list, so the hint
        // waits until the input is clear again, and a guest is in its place.
        let empty = order.is_empty() && self.guest().is_none() && !self.picker.read(cx).searching();
        self.picker
            .update(cx, |picker, _| picker.follow(&self.saved, self.format));
        // A saved city in the zone stands in for here's row.
        let here_row = self.here.city.is_none();
        if self.reveal_pending {
            self.reveal_pending = false;
            let own = here_row.then_some(self.here.seat);
            let guest = self.guest().map(|city| city.geonameid);
            let places = order.iter().copied().chain(guest);
            let mut rows = own.into_iter().chain(places.map(Some));
            if let Some(i) = self
                .revealed
                .and_then(|id| rows.position(|row| row == Some(id)))
            {
                // Held by the handle until the list is next laid out, should
                // another view be up.
                self.saved_scroll.scroll_to_item(i);
            }
        }
        self.tab_stops(&order, here_row, window, cx);
        let system_frame = titlebar::system_frame(window);
        div()
            .key_context("Elsewhere")
            // Before the press lands, so what it opens takes focus from here.
            .capture_any_mouse_down(
                cx.listener(|this, _, window, cx| this.release_focus(window, cx)),
            )
            // Esc leaves a page before it unpins.
            .on_action(cx.listener(|this, _: &Unpin, window, cx| {
                if this.page.is_some() {
                    this.close_page(window, cx);
                } else {
                    this.unpin(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Later, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &Earlier, window, cx| this.step(-1, window, cx)))
            .on_action(
                cx.listener(|this, _: &FocusNext, window, cx| this.focus_step(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FocusPrev, window, cx| this.focus_step(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowList, window, cx| this.switch(View::List, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowMap, window, cx| this.switch(View::Map, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.open_page(Page::Settings, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(GAP)
            .px_4()
            .pb(PAD_BOTTOM)
            .bg(rgb(theme::palette().bg))
            .text_color(rgb(theme::palette().text))
            // The title bar sits in what would be the top padding.
            .map(|root| {
                if system_frame {
                    root.pt_4()
                } else {
                    root.pt_1().child(self.render_titlebar(window, cx))
                }
            })
            .map(|root| match self.page {
                Some(page) => root
                    .child(self.render_page(page, cx))
                    .children(self.render_notice(cx)),
                None => self.render_main(root, &now, &order, empty, here_row, dragging, cx),
            })
            // Last, so they lie over everything else.
            .children(resize::handles(window))
    }
}

impl Elsewhere {
    /// The search, the view, the time bar and the footer, which a page stands
    /// in for.
    #[allow(clippy::too_many_arguments)]
    fn render_main(
        &self,
        root: gpui::Div,
        now: &Zoned,
        order: &[u32],
        empty: bool,
        here_row: bool,
        dragging: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let now = now.clone();
        root.child(self.picker.clone())
            // Scrolls on its own so the input and toolbar stay put. `min_h_0`
            // lets this flex child shrink below its content and overflow.
            .child(div().relative().flex_1().min_h_0().map(|region| {
                match self.view {
                    View::Map => region.child(self.render_map(&self.saved, &now, empty, cx)),
                    View::List => {
                        region
                            .child(
                                div()
                                    .id("saved")
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.saved_scroll)
                                    .when(here_row, |list| list.child(self.render_here_row(&now)))
                                    .when(empty, |list| list.child(self.render_empty()))
                                    .children(order.iter().filter_map(|geonameid| {
                                        self.render_row(*geonameid, &now, dragging, cx)
                                    }))
                                    .children(self.render_guest_row(&now, cx))
                                    .when(
                                        !self.by_clock && dragging && self.drag.is_some(),
                                        |list| list.child(self.render_drop_tail(cx)),
                                    ),
                            )
                            // Over the rows' right edge, short of the times.
                            .child(scrollbar(
                                "saved-bar",
                                &self.saved_scroll,
                                Axis::Vertical,
                                px(2.),
                            ))
                    }
                }
            }))
            .children(self.render_notice(cx))
            // Next to the footer, so a notice coming or going never moves it.
            .child(self.render_time_bar(&now, cx))
            .child(self.render_footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(datetime: &str) -> Zoned {
        format!("{datetime}[America/Guayaquil]")
            .parse()
            .expect("a valid zoned datetime")
    }

    fn time(zoned: Option<Zoned>) -> String {
        zoned.expect("a step").time().to_string()
    }

    #[test]
    fn the_first_step_from_live_lands_on_the_next_quarter_that_way() {
        let now = at("2026-11-01T12:04:30");
        assert_eq!(time(from_live(&now, 1)), "12:15:00");
        assert_eq!(time(from_live(&now, -1)), "12:00:00");
        // The rest are whole quarters on from there.
        assert_eq!(time(from_live(&now, 3)), "12:45:00");
        assert_eq!(time(from_live(&now, -3)), "11:30:00");
    }

    #[test]
    fn a_live_time_on_a_boundary_still_moves_a_quarter() {
        let now = at("2026-11-01T12:00:00");
        assert_eq!(time(from_live(&now, 1)), "12:15:00");
        assert_eq!(time(from_live(&now, -1)), "11:45:00");
    }

    #[test]
    fn the_first_step_crosses_midnight() {
        let now = at("2026-11-01T23:50:00");
        let next = from_live(&now, 1).expect("a step");
        assert_eq!(
            next.to_string(),
            "2026-11-02T00:00:00-05:00[America/Guayaquil]"
        );
    }

    #[test]
    fn a_held_time_moves_by_whole_quarters_from_where_it_is() {
        let held = at("2026-11-01T17:10:00");
        assert_eq!(time(stepped(&held, false, 1)), "17:25:00");
        assert_eq!(time(stepped(&held, false, -2)), "16:40:00");
        assert_eq!(time(stepped(&held, true, 1)), "17:15:00");
    }

    /// What shows once `hour`'s mark on the axis around `from` is dragged to
    /// the playhead, the hand `off` by a share of the track.
    fn bring(hour: i8, from: &Zoned, live: bool, off: f32) -> String {
        let marks = waking::Window::around(from.timestamp()).axis(from.time_zone());
        let (x, _) = marks
            .iter()
            .find(|(_, mark)| *mark == waking::Mark::Hour(hour))
            .expect("the hour's mark");
        let shown = dragged(from, live, x - waking::MOMENT + off);
        shown.expect("a drag").datetime().to_string()
    }

    #[test]
    fn dragging_an_hour_to_the_playhead_from_live_holds_that_hour() {
        // A pixel of the default window's track, either way.
        for off in [-1. / 368., 0., 1. / 368.] {
            // The marks to the right, later, then those to the left.
            for (now, hour, expected) in [
                ("2026-12-23T21:37:20", 6, "2026-12-24T06:00:00"),
                ("2026-12-23T12:14:00", 15, "2026-12-23T15:00:00"),
                ("2026-12-23T21:37:20", 18, "2026-12-23T18:00:00"),
                ("2026-12-23T12:14:00", 9, "2026-12-23T09:00:00"),
                ("2026-12-23T12:01:00", 9, "2026-12-23T09:00:00"),
            ] {
                assert_eq!(bring(hour, &at(now), true, off), expected, "{now}, {off}");
            }
        }
    }

    #[test]
    fn dragging_a_held_time_keeps_its_minutes_past_the_quarter() {
        let held = at("2026-11-01T17:37:00");
        let step = 1. / 96.;
        assert_eq!(time(dragged(&held, false, step)), "17:52:00");
        assert_eq!(time(dragged(&held, false, -2. * step)), "17:07:00");
        // So a drag back to where it began undoes itself.
        assert_eq!(time(dragged(&held, false, 0.)), "17:37:00");
    }

    #[test]
    fn dragging_an_hour_to_the_playhead_shows_it_across_a_change_of_clocks() {
        // The nights New York's clocks go forward, then back, from 9 pm.
        for (eve, change) in [
            ("2026-03-07T21:00:00", "2026-03-08"),
            ("2026-10-31T21:00:00", "2026-11-01"),
        ] {
            let held: Zoned = format!("{eve}[America/New_York]")
                .parse()
                .expect("a valid zoned datetime");
            for live in [false, true] {
                assert_eq!(bring(6, &held, live, 0.), format!("{change}T06:00:00"));
            }
        }
    }

    #[test]
    fn removing_the_anchor_keeps_the_instant_as_here() {
        let at = at("2026-11-02T01:45:00");
        let mut pin = Pin {
            anchor: Some(3652462),
            at: at.clone(),
        };
        pin.forget(2643743);
        assert_eq!(pin.anchor, Some(3652462));
        pin.forget(3652462);
        assert_eq!(pin, Pin { anchor: None, at });
    }
}
