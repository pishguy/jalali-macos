//! Lifecycle of the calendar `NSPopover`.

use std::rc::Rc;

use objc2::rc::{Retained, Weak};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSView, NSViewController};
use objc2_foundation::{NSRectEdge, NSSize};

use crate::calendar::JalaliDate;
use crate::calendar_ui::CalendarView;

/// Keeps the popover, its view controller and the calendar view alive.
pub struct CalendarPopover {
    popover: Retained<NSPopover>,
    _view_controller: Retained<NSViewController>,
    calendar_view: Retained<CalendarView>,
}

impl CalendarPopover {
    pub fn new(mtm: MainThreadMarker, today: JalaliDate) -> Self {
        let calendar_view = CalendarView::new(mtm, today);

        let view_controller = NSViewController::new(mtm);
        view_controller.setView(&calendar_view);

        let popover = NSPopover::new(mtm);
        // Semitransient: clicking anywhere outside closes it, while clicking
        // the status item itself keeps it open so our toggle can close it.
        popover.setBehavior(NSPopoverBehavior::Semitransient);
        popover.setAnimates(false);
        popover.setContentViewController(Some(&view_controller));
        popover.setContentSize(calendar_view.content_size());

        // Months span five or six week rows and the user can zoom the card;
        // resize the popover whenever the view reports a new content size.
        // The callback holds a weak reference so the popover and view can be
        // released independently.
        let weak_popover = Weak::from(&popover);
        calendar_view.set_on_resize(Rc::new(move |size: NSSize| {
            if let Some(popover) = weak_popover.load() {
                popover.setContentSize(size);
            }
        }));

        Self {
            popover,
            _view_controller: view_controller,
            calendar_view,
        }
    }

    /// Open anchored to `positioning_view` (the status bar button), or close
    /// if it is already open. A single popover instance is reused, so
    /// duplicate popovers cannot be created.
    pub fn toggle(&self, positioning_view: &NSView) {
        if self.popover.isShown() {
            self.popover.close();
        } else {
            // Reopening always starts on the calendar at the current Jalali
            // month, even if the popover was closed on the settings page.
            self.calendar_view.show_calendar();
            self.calendar_view.reset_to_today();
            self.popover.showRelativeToRect_ofView_preferredEdge(
                positioning_view.bounds(),
                positioning_view,
                NSRectEdge::MinY,
            );
        }
    }

    pub fn update_today(&self, today: JalaliDate) {
        self.calendar_view.update_today(today);
    }

    pub fn is_shown(&self) -> bool {
        self.popover.isShown()
    }

    pub fn close(&self) {
        self.popover.close();
    }

    pub fn calendar_view(&self) -> &CalendarView {
        &self.calendar_view
    }
}
