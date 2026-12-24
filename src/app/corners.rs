//! Rounded corners for what is painted rather than laid out. gpui clips to a
//! rectangle, so they are rounded by laying the window's color over them.

use gpui::{IntoElement, Pixels, div, prelude::*, px, rgb};

use crate::theme;

const CORNER: Pixels = px(6.);

/// Rounds off what is painted before it in its parent, which has to be
/// positioned: a frame just outside the parent, of which only the inner
/// corners show. A parent with no clear room of `CORNER` around it has to
/// clip what overflows it.
pub(super) fn corners() -> impl IntoElement {
    div()
        .absolute()
        .inset(-CORNER)
        .border(CORNER)
        .rounded(CORNER * 2.)
        .border_color(rgb(theme::palette().bg))
}
