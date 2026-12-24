use gpui::{
    AnyElement, Context, FocusHandle, Pixels, SharedString, Window, div, prelude::*, px, rgb, rgba,
};

use super::button::Button;
use super::focus::Focus;
use super::page::Page;
use super::tooltip::Tooltip;
use super::{Elsewhere, View};
use crate::clock::Format;
use crate::theme;

/// The map reads it to know the room it has.
pub(super) const FOOTER_HEIGHT: Pixels = px(24.);

/// What the window's shortcuts are held with, as the tooltips name it.
const MODIFIER: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

struct Toggle {
    id: &'static str,
    icon: &'static str,
    /// Glyphs fill their box unevenly: a circle runs edge to edge where the
    /// signpost leaves a margin, so drawn equal it looks bigger.
    size: Pixels,
    /// Off, then on.
    tips: [&'static str; 2],
    /// A plain fn, so the element can outlive the borrow that built it.
    click: fn(&mut Elsewhere, &mut Window, &mut Context<Elsewhere>),
    on: fn(&Elsewhere) -> bool,
    /// Why it does nothing now, when it doesn't apply. It stays in its slot
    /// either way, so the controls never jump between views.
    unavailable: fn(&Elsewhere) -> Option<&'static str>,
    focus: fn(&Focus) -> &FocusHandle,
}

const FORMAT: Toggle = Toggle {
    id: "format",
    icon: "icons/clock-12.svg",
    size: px(14.),
    tips: ["show 12-hour time", "showing 12-hour time"],
    click: Elsewhere::toggle_format,
    on: |this| this.format == Format::Twelve,
    // Every view shows here's time, even empty, except a map with no city to
    // mark here at.
    unavailable: |this| {
        (this.saved.is_empty() && this.view == View::Map && this.here.place().is_none())
            .then_some("add a city first")
    },
    focus: |focus| &focus.format,
};

struct Segment {
    view: View,
    id: &'static str,
    icon: &'static str,
    /// Another view shown, then this one.
    tips: [&'static str; 2],
    /// The digit that, held with `MODIFIER`, shows it.
    key: char,
}

const VIEWS: [Segment; 3] = [
    Segment {
        view: View::List,
        id: "show-list",
        icon: "icons/rows.svg",
        tips: ["show as a list", "showing as a list"],
        key: '1',
    },
    Segment {
        view: View::Map,
        id: "show-map",
        icon: "icons/map.svg",
        tips: ["show on a map", "showing on a map"],
        key: '2',
    },
    Segment {
        view: View::Grid,
        id: "show-grid",
        icon: "icons/columns.svg",
        tips: ["show as a day grid", "showing as a day grid"],
        key: '3',
    },
];

const BY_CLOCK: Toggle = Toggle {
    id: "by-clock",
    icon: "icons/milestone.svg",
    size: px(16.),
    tips: ["order by clock", "ordered earliest to latest"],
    click: Elsewhere::toggle_by_clock,
    on: |this| this.by_clock,
    // Not on the map at all, where there is no order: `render_order` gives
    // the slot to the fit control.
    unavailable: |this| (this.saved.len() < 2).then_some("add a city first"),
    focus: |focus| &focus.by_clock,
};

impl Elsewhere {
    pub(super) fn switch(&mut self, to: View, window: &mut Window, cx: &mut Context<Self>) {
        // A page gives way to the view asked for.
        self.close_page(window, cx);
        if self.view == to {
            return;
        }
        // The fit and order controls trade places as the map comes and goes;
        // focus on the one leaving passes to the switch, not out of the window.
        if (self.focus.fit.is_focused(window) || self.focus.by_clock.is_focused(window))
            && let Some(i) = VIEWS.iter().position(|segment| segment.view == to)
        {
            window.focus(&self.focus.views[i].clone(), cx);
        }
        self.view = to;
        self.grid_cursor = None;
        // The map opens centred on the cities, wherever it was left.
        if to == View::Map {
            self.map_frame.set(None);
        }
        // The grid opens on now each time, wherever it was left.
        self.grid_at_now.set(false);
        // Not every view has a box for an open editor, and its focus would be
        // stranded where there is none.
        self.close_editor(window, cx);
        self.persist_settings(window, cx);
        cx.notify();
    }

    /// The footer's stops in order, leaving out the controls that do nothing
    /// now; the switch's current segment stays, so its neighbours keep their
    /// places as it changes.
    pub(super) fn footer_stops(&self) -> Vec<FocusHandle> {
        let mut stops = self.focus.views.to_vec();
        if (FORMAT.unavailable)(self).is_none() {
            stops.push(self.focus.format.clone());
        }
        if self.view == View::Map {
            stops.push(self.focus.fit.clone());
        } else if (BY_CLOCK.unavailable)(self).is_none() {
            stops.push(self.focus.by_clock.clone());
        }
        stops.push(self.focus.settings.clone());
        stops
    }

    fn toggle_by_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.by_clock = !self.by_clock;
        self.persist_settings(window, cx);
        cx.notify();
    }

    fn toggle_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.format = match self.format {
            Format::TwentyFour => Format::Twelve,
            Format::Twelve => Format::TwentyFour,
        };
        self.persist_settings(window, cx);
        cx.notify();
    }

    fn render_toggle(
        &self,
        toggle: &'static Toggle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Toggle {
            id,
            icon,
            size,
            tips,
            click,
            on,
            unavailable,
            focus,
        } = *toggle;
        let reason = unavailable(self);
        Button::new(id, icon, size)
            .focus(focus(&self.focus).clone())
            .on(on(self))
            .disabled(reason.is_some())
            .tooltip(Tooltip::live(cx.entity(), move |this| {
                unavailable(this).unwrap_or(tips[on(this) as usize]).into()
            }))
            .on_click(cx.listener(move |this, _event, window, cx| click(this, window, cx)))
            .build()
    }

    /// Each segment keeps the toggles' box, so the icons line up.
    fn render_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .rounded_md()
            .bg(rgb(theme::palette().panel))
            .children(VIEWS.iter().zip(&self.focus.views).map(|(segment, focus)| {
                let Segment {
                    view,
                    id,
                    icon,
                    tips,
                    key,
                } = *segment;
                Button::new(id, icon, px(16.))
                    .focus(focus.clone())
                    .on(self.view == view)
                    .current(self.view == view)
                    .wash(rgba(theme::palette().wash))
                    .tooltip(Tooltip::live(cx.entity(), move |this| {
                        let tip = tips[(this.view == view) as usize];
                        SharedString::from(format!("{tip} · {MODIFIER}+{key}"))
                    }))
                    .on_click(
                        cx.listener(move |this, _event, window, cx| this.switch(view, window, cx)),
                    )
                    .build()
            }))
    }

    /// The last slot on the right: centring on the map, where there is no
    /// order, and ordering everywhere else. One button either way, so the
    /// format toggle beside it never moves.
    fn render_order(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.view != View::Map {
            return self.render_toggle(&BY_CLOCK, cx).into_any_element();
        }
        Button::new("fit", "icons/fit.svg", px(14.))
            .focus(self.focus.fit.clone())
            .tooltip(Tooltip::text("centre the map on your cities"))
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.map_frame.set(None);
                cx.notify();
            }))
            .build()
            .into_any_element()
    }

    /// Always there at a fixed height, so the list above never shifts as
    /// controls come and go.
    pub(super) fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .justify_between()
            .items_center()
            .h(FOOTER_HEIGHT)
            .text_xs()
            .child(self.render_switch(cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(self.render_toggle(&FORMAT, cx))
                    .child(self.render_order(cx))
                    .child(
                        Button::new("settings", "icons/settings.svg", px(15.))
                            .focus(self.focus.settings.clone())
                            .tooltip(Tooltip::text(format!("settings · {MODIFIER}+,")))
                            .on_click(cx.listener(|this, _event, window, cx| {
                                this.open_page(Page::Settings, window, cx)
                            }))
                            .build(),
                    ),
            )
    }
}
