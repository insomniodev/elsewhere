use gpui::{
    AnyElement, Context, FocusHandle, Pixels, SharedString, Window, div, prelude::*, px, rgb, rgba,
};

use super::button::Button;
use super::page::Page;
use super::tooltip::Tooltip;
use super::{Elsewhere, View};
use crate::theme;

/// The map reads it to know the room it has.
pub(super) const FOOTER_HEIGHT: Pixels = px(24.);

/// What the window's shortcuts are held with, as the tooltips name it.
pub(super) const MODIFIER: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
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

const VIEWS: [Segment; 2] = [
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
];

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
        // The map opens centred on the cities, wherever it was left.
        if to == View::Map {
            self.map_frame.set(None);
        }
        // The map has no box for an open editor where a label found no room,
        // and its focus would be stranded there.
        self.close_editor(window, cx);
        self.persist_settings(window, cx);
        cx.notify();
    }

    /// The footer's stops in order, leaving out the controls that do nothing
    /// now; the switch's current segment stays, so its neighbours keep their
    /// places as it changes.
    pub(super) fn footer_stops(&self) -> Vec<FocusHandle> {
        let mut stops = self.focus.views.to_vec();
        if self.view == View::Map {
            stops.push(self.focus.fit.clone());
        } else if self.order_unavailable().is_none() {
            stops.push(self.focus.by_clock.clone());
        }
        stops.push(self.focus.settings.clone());
        stops
    }

    /// Why ordering does nothing now, when it doesn't apply. The button stays
    /// in its slot either way, so the controls never jump.
    fn order_unavailable(&self) -> Option<&'static str> {
        (self.saved.len() < 2).then_some("add a city first")
    }

    fn toggle_by_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.by_clock = !self.by_clock;
        self.persist_settings(window, cx);
        cx.notify();
    }

    /// Each segment keeps the other buttons' box, so the icons line up.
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

    /// The slot before settings: centring on the map, where there is no order,
    /// and ordering on the list. One button either way, so the footer keeps
    /// its shape between views.
    fn render_order(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.view != View::Map {
            return Button::new("by-clock", "icons/milestone.svg", px(16.))
                .focus(self.focus.by_clock.clone())
                .on(self.by_clock)
                .disabled(self.order_unavailable().is_some())
                .tooltip(Tooltip::live(cx.entity(), |this| {
                    let tip = if this.by_clock {
                        "ordered earliest to latest"
                    } else {
                        "order by clock"
                    };
                    this.order_unavailable().unwrap_or(tip).into()
                }))
                .on_click(cx.listener(|this, _event, window, cx| this.toggle_by_clock(window, cx)))
                .build()
                .into_any_element();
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
