//! Where one day gives way to the next: a dashed line down the map, and the
//! name of the day that begins east of it. The moment carries it west.

use gpui::{
    AnyElement, Bounds, Pixels, TextAlign, TextRun, canvas, fill, point, prelude::*, px, rgb, size,
};

use super::labels::{self, Slot};
use crate::clock;
use crate::geo::{self, DateLine, LonLat};
use crate::theme;

const LINE: f32 = 1.0;
/// As long as the gap after it.
const DASH: Pixels = px(3.);

const NAME_SIZE: Pixels = px(10.);
const NAME_LINE: Pixels = px(12.);
const NAME_GAP: f32 = 4.0;
/// Between the map's top and the name.
const NAME_DROP: f32 = 6.0;

/// `rect` is the map's, in the pins' own coordinates; `shown`, the part of it
/// in view, and `taken`, what the name may not lie under, are in the map's.
///
/// Drawn in a canvas, as the name is only placed once measured. The dashes are
/// quads, which gpui sets on whole pixels, as it does not a dashed path; its
/// dashed border would have 1px gaps, which all but close.
pub(super) fn render(
    line: DateLine,
    rect: Bounds<Pixels>,
    shown: Slot,
    taken: Vec<Slot>,
) -> AnyElement {
    let (across, _) = geo::project(LonLat {
        lon: line.lon,
        lat: 0.0,
    });
    let drawn = Slot {
        x: f32::from(rect.size.width) * across as f32 - LINE / 2.0,
        y: 0.0,
        w: LINE,
        h: f32::from(rect.size.height),
    };
    canvas(
        |_bounds, _window, _cx| {},
        move |bounds, (), window, cx| {
            let palette = theme::palette();
            let map = Bounds::new(bounds.origin + rect.origin, rect.size);
            let left = map.left() + px(drawn.x);
            let mut top = map.top();
            while top < map.bottom() {
                let dash = DASH.min(map.bottom() - top);
                window.paint_quad(fill(
                    Bounds::new(point(left, top), size(px(LINE), dash)),
                    rgb(palette.text_faint),
                ));
                top += DASH * 2.;
            }

            let text = format!("{} \u{2192}", clock::day_label(line.date));
            let run = TextRun {
                len: text.len(),
                font: window.text_style().font(),
                color: rgb(palette.text_muted).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let name = window
                .text_system()
                .shape_line(text.into(), NAME_SIZE, &[run], None);
            let size = (f32::from(name.width), f32::from(NAME_LINE));
            if let Some(slot) =
                labels::beside_line(&drawn, NAME_DROP, size, NAME_GAP, &shown, &taken)
            {
                let origin = map.origin + point(px(slot.x), px(slot.y));
                // A name that fails to paint is only a name missing.
                name.paint(origin, NAME_LINE, TextAlign::Left, None, window, cx)
                    .ok();
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
