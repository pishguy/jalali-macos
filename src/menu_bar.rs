//! The native macOS menu bar status item.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSMenu, NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::NSString;

use crate::fonts;

/// Owns the `NSStatusItem` shown in the system menu bar.
pub struct MenuBar {
    item: Retained<NSStatusItem>,
}

impl MenuBar {
    /// Create the status item with a compact, text-only ("variable") width.
    pub fn new(mtm: MainThreadMarker, title: &str) -> Option<Self> {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        // Remember the user's Cmd-drag position in the menu bar.
        item.setAutosaveName(Some(&NSString::from_str("JalaliCalendarStatusItem")));
        let button = item.button(mtm)?;
        // The menu bar title uses the bundled Lahzeh bold face with Persian
        // numerals instead of the system font.
        button.setFont(Some(&fonts::menu_bar(13.0)));
        button.setToolTip(Some(&NSString::from_str("تقویم جلالی")));
        let title = NSString::from_str(title);
        button.setTitle(&title);
        // No application icon next to the date, just the text.
        button.setImage(None);
        Some(Self { item })
    }

    pub fn button(&self, mtm: MainThreadMarker) -> Option<Retained<NSStatusBarButton>> {
        self.item.button(mtm)
    }

    /// Show a context menu (used for right-click).
    pub fn pop_up_menu(&self, mtm: MainThreadMarker, menu: &NSMenu) {
        let Some(button) = self.item.button(mtm) else {
            return;
        };
        // Temporarily attach the menu and click the item: AppKit tracks the
        // menu synchronously. This is the supported replacement for the
        // deprecated `popUpStatusItemMenu:`.
        self.item.setMenu(Some(menu));
        // SAFETY: the button is installed in the status bar and the menu is
        // kept alive by the caller for the duration of the tracking loop.
        unsafe { button.performClick(None) };
        self.item.setMenu(None);
    }

    pub fn set_title(&self, mtm: MainThreadMarker, title: &str) {
        if let Some(button) = self.item.button(mtm) {
            // Only touch the menu bar when the day actually changed.
            if button.title().to_string() != title {
                let title = NSString::from_str(title);
                button.setTitle(&title);
            }
        }
    }
}
