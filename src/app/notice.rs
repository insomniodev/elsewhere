//! One message at a time, in a bar above the time bar: what went wrong on disk
//! now, an undo, or that something was copied. A new notice replaces the old,
//! but for a failure, which comes back after one that is not.

use std::rc::Rc;
use std::time::Duration;

use gpui::{Context, Pixels, SharedString, Window, div, prelude::*, px, rgb};

use super::Elsewhere;
use super::button::{self, Button};
use super::tooltip::Tooltip;
use crate::theme;

/// Long enough to notice a removal was a mistake, short enough that the
/// notice is not still up long after.
pub(super) const LINGER: Duration = Duration::from_secs(8);

/// The bar's with one line of text, and a line's own.
const HEIGHT: Pixels = px(28.);
const LINE: Pixels = px(16.);

const INSET: Pixels = px(8.);
/// The dismiss button brings the rest of its own room.
const INSET_END: Pixels = px(4.);
/// A failure's edge, which comes out of `INSET`, so its text lines up with
/// any other's.
const STRIPE: Pixels = px(2.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Info,
    /// Something the user should know did not happen to a file.
    Failure(File),
}

/// What the app writes, each on its own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum File {
    Saved,
    Settings,
}

type Run = Rc<dyn Fn(&mut Elsewhere, &mut Window, &mut Context<Elsewhere>)>;

pub(super) struct Notice {
    text: SharedString,
    kind: Kind,
    /// A button's word and what it does; the notice closes first, so the
    /// action can raise another.
    action: Option<(SharedString, Run)>,
    /// `None` stays until dismissed.
    timeout: Option<Duration>,
}

impl Notice {
    pub(super) fn new(kind: Kind, text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            kind,
            action: None,
            timeout: None,
        }
    }

    pub(super) fn action(
        mut self,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Elsewhere, &mut Window, &mut Context<Elsewhere>) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(run)));
        self
    }

    pub(super) fn has_action(&self) -> bool {
        self.action.is_some()
    }

    /// For news that needs no answer; failures should stay until read.
    pub(super) fn timeout(mut self, after: Duration) -> Self {
        self.timeout = Some(after);
        self
    }

    fn failed(&self) -> bool {
        matches!(self.kind, Kind::Failure(_))
    }
}

/// The one notice up, and a failure it was shown over.
#[derive(Default)]
pub(super) struct Notices {
    up: Option<Notice>,
    /// Unread, so it is back once `up` goes. Only ever under one that is not
    /// itself a failure.
    waiting: Option<Notice>,
}

impl Notices {
    pub(super) fn up(&self) -> Option<&Notice> {
        self.up.as_ref()
    }

    fn show(&mut self, notice: Notice) {
        let failed = notice.failed();
        let over = self.up.replace(notice);
        if failed {
            self.waiting = None;
        } else if let Some(over) = over.filter(Notice::failed) {
            self.waiting = Some(over);
        }
    }

    /// Takes down the one up, read or timed out.
    fn close(&mut self) {
        self.up = self.waiting.take();
    }

    /// Brings back a failure that was dismissed, after any notice up. Nothing
    /// if one is up or waiting already.
    pub(super) fn remind(&mut self, failure: Notice) {
        match &self.up {
            None => self.up = Some(failure),
            Some(up) if !up.failed() && self.waiting.is_none() => self.waiting = Some(failure),
            Some(_) => {}
        }
    }

    /// `file` was written after all, so a failure to is not worth coming back.
    pub(super) fn written(&mut self, file: File) {
        self.waiting
            .take_if(|waiting| waiting.kind == Kind::Failure(file));
    }
}

impl Elsewhere {
    pub(super) fn show_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        // Replacing the task cancels the previous notice's timer.
        self.notice_timer = notice.timeout.map(|after| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(after).await;
                this.update(cx, |this, cx| {
                    this.notices.close();
                    cx.notify();
                })
                .ok();
            })
        });
        self.notices.show(notice);
        cx.notify();
    }

    pub(super) fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notices.close();
        self.notice_timer = None;
        cx.notify();
    }

    /// Above the time bar rather than under the search: the list keeps its top
    /// edge and only loses room at the bottom, so no row moves when a notice
    /// comes or goes. Wraps rather than truncates, since a path and an error
    /// seldom fit one line at the window's narrowest.
    pub(super) fn render_notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let notice = self.notices.up()?;
        let failure = notice.failed();
        let action = notice.action.as_ref().map(|(label, run)| {
            let run = run.clone();
            Button::label("notice-action", label.clone())
                .focus(self.focus.notice_action.clone())
                .rest(theme::palette().text)
                .on_click(cx.listener(move |this, _event, window, cx| {
                    this.dismiss_notice(cx);
                    run(this, window, cx);
                }))
                .build()
                .flex_none()
        });
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_none()
                .gap_1()
                .min_h(HEIGHT)
                .pl(INSET)
                .pr(INSET_END)
                .rounded_md()
                .bg(rgb(theme::palette().panel))
                // A stripe rather than a frame: enough to tell a failure
                // without shouting over the list.
                .when(failure, |bar| {
                    bar.pl(INSET - STRIPE)
                        .border_l(STRIPE)
                        .border_color(rgb(theme::palette().red))
                })
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // Its own, as the buttons are nearly the bar's height.
                        .py((HEIGHT - LINE) / 2.)
                        .line_height(LINE)
                        .line_clamp(3)
                        .text_ellipsis()
                        .text_color(rgb(if failure {
                            theme::palette().text
                        } else {
                            theme::palette().text_muted
                        }))
                        .child(notice.text.clone()),
                )
                .children(action)
                .child(
                    Button::new("notice-dismiss", "icons/x.svg", px(12.))
                        .focus(self.focus.notice_dismiss.clone())
                        .hover(theme::palette().text)
                        .tooltip(Tooltip::text("dismiss"))
                        .on_click(cx.listener(|this, _event, _window, cx| this.dismiss_notice(cx)))
                        .build()
                        .flex_none()
                        .w(button::HEIGHT),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(file: File, text: &'static str) -> Notice {
        Notice::new(Kind::Failure(file), text).action("retry", |_, _, _| {})
    }

    fn passing(text: &'static str) -> Notice {
        Notice::new(Kind::Info, text).timeout(LINGER)
    }

    fn up(notices: &Notices) -> Option<&str> {
        notices.up().map(|notice| notice.text.as_ref())
    }

    #[test]
    fn a_failure_is_back_with_its_action_once_a_passing_notice_goes() {
        let mut notices = Notices::default();
        notices.show(failure(File::Saved, "can't save"));
        // However many pass over it.
        notices.show(passing("copied"));
        notices.show(passing("copied again"));
        assert_eq!(up(&notices), Some("copied again"));
        notices.close();
        assert_eq!(up(&notices), Some("can't save"));
        assert!(notices.up().is_some_and(Notice::has_action));
        // Read now, so it goes for good.
        notices.close();
        assert_eq!(up(&notices), None);
    }

    #[test]
    fn a_passing_notice_is_replaced_for_good() {
        let mut notices = Notices::default();
        notices.show(passing("removed"));
        notices.show(passing("copied"));
        notices.close();
        assert_eq!(up(&notices), None);
    }

    #[test]
    fn a_newer_failure_replaces_an_older_one_even_while_it_waits() {
        let mut notices = Notices::default();
        notices.show(failure(File::Saved, "older"));
        notices.show(passing("copied"));
        notices.show(failure(File::Settings, "newer"));
        assert_eq!(up(&notices), Some("newer"));
        notices.close();
        assert_eq!(up(&notices), None);
    }

    #[test]
    fn a_failure_does_not_come_back_once_its_file_is_written() {
        let mut notices = Notices::default();
        notices.show(failure(File::Saved, "can't save"));
        notices.show(passing("removed"));
        notices.written(File::Settings);
        assert!(notices.waiting.is_some());
        notices.written(File::Saved);
        assert_eq!(up(&notices), Some("removed"));
        notices.close();
        assert_eq!(up(&notices), None);
    }

    #[test]
    fn a_reminder_waits_for_a_passing_notice_and_never_doubles() {
        let mut notices = Notices::default();
        notices.show(passing("copied"));
        notices.remind(failure(File::Saved, "can't read"));
        notices.remind(failure(File::Settings, "another"));
        assert_eq!(up(&notices), Some("copied"));
        notices.close();
        assert_eq!(up(&notices), Some("can't read"));
        notices.remind(failure(File::Settings, "another"));
        notices.close();
        assert_eq!(up(&notices), None);
        notices.remind(failure(File::Saved, "can't read"));
        assert_eq!(up(&notices), Some("can't read"));
    }
}
