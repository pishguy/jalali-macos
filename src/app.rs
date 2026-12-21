//! Application initialisation and lifecycle.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
    Message,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSColor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSFontAttributeName,
    NSForegroundColorAttributeName, NSMenu, NSMenuItem, NSWorkspace,
    NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{
    NSAttributedString, NSDate, NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSPoint,
    NSRunLoop, NSString, NSTimer, NSUserDefaults,
};

use crate::calendar_ui::probe;
use crate::date_service;
use crate::fonts;
use crate::menu_bar::MenuBar;
use crate::popover::CalendarPopover;

/// Coerce a reference to an Objective-C object into `&AnyObject`.
///
/// Every `T: Message` is an Objective-C object pointer at runtime, and
/// `AnyObject` is a zero-sized opaque view of that same pointer.
fn as_any_object<T: Message>(object: &T) -> &AnyObject {
    // SAFETY: `T` is an Objective-C object, and `AnyObject` is a repr(C)
    // opaque wrapper with the same pointer representation.
    unsafe { &*(object as *const T as *const AnyObject) }
}

/// Let AppKit process pending work (popover ordering, layout) before we
/// inspect state in the verification mode.
fn spin_run_loop(seconds: f64) {
    let run_loop = NSRunLoop::currentRunLoop();
    let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
    run_loop.runUntilDate(&until);
}

/// Build the attributed title of a menu item with the bundled AradFD Medium
/// face (the context menu is the one piece of system UI whose font we can
/// choose; the dynamic label colour keeps it readable in light and dark
/// menus).
fn menu_item_title(text: &str) -> Retained<NSAttributedString> {
    let font = fonts::named(fonts::ARAD_MEDIUM, 13.0);
    let color = NSColor::labelColor();
    let font_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(font) };
    let color_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(color) };
    // SAFETY: these are immutable attribute-name constants exported by AppKit.
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let objects = [font_object, color_object];
    let attributes = NSDictionary::from_retained_objects(&keys, &objects);
    let string = NSString::from_str(text);
    // SAFETY: the dictionary holds the documented NSAttributedString keys
    // and values.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &string,
            Some(&attributes),
        )
    }
}

#[derive(Default)]
pub struct AppDelegateIvars {
    menu_bar: OnceCell<MenuBar>,
    popover: OnceCell<CalendarPopover>,
    timer: OnceCell<Retained<NSTimer>>,
    context_menu: OnceCell<Retained<NSMenu>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this delegate only
    // touches AppKit on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    pub struct AppDelegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: NSApplicationDelegate has no safety requirements.
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.setup();
        }
    }

    impl AppDelegate {
        #[unsafe(method(togglePopover:))]
        fn toggle_popover(&self, _sender: Option<&AnyObject>) {
            let mtm = self.mtm();
            let is_right_click = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .map(|event| event.r#type() == NSEventType::RightMouseDown)
                .unwrap_or(false);

            if let (Some(menu_bar), Some(popover)) =
                (self.ivars().menu_bar.get(), self.ivars().popover.get())
            {
                if is_right_click {
                    popover.close();
                    if let Some(menu) = self.ivars().context_menu.get() {
                        menu_bar.pop_up_menu(mtm, menu);
                    }
                    return;
                }
                if let Some(button) = menu_bar.button(mtm) {
                    popover.toggle(&button);
                }
            }
        }

        #[unsafe(method(quitApp:))]
        fn quit_app(&self, _sender: Option<&AnyObject>) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }

        #[unsafe(method(refreshDate:))]
        fn refresh_date(&self, _timer: &NSTimer) {
            self.refresh();
        }

        #[unsafe(method(wakeUp:))]
        fn wake_up(&self, _notification: &NSNotification) {
            // Timers do not fire while the machine is asleep; catch up now.
            self.refresh();
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars::default());
        // SAFETY: `init` is NSObject's designated initialiser.
        unsafe { msg_send![super(this), init] }
    }

    fn setup(&self) {
        let mtm = self.mtm();
        let app = NSApplication::sharedApplication(mtm);
        // Accessory apps live in the menu bar with no Dock icon and no window.
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        // Register the bundled Vazirmatn, Lahzeh and AradFD fonts before any
        // UI is created.
        fonts::register();

        let Some(menu_bar) = MenuBar::new(mtm, &date_service::menu_bar_title()) else {
            return;
        };
        if let Some(button) = menu_bar.button(mtm) {
            // SAFETY: the delegate outlives the status item, and
            // `togglePopover:` is implemented above.
            unsafe {
                button.setTarget(Some(as_any_object(self)));
                button.setAction(Some(sel!(togglePopover:)));
            }
            // Left click toggles the popover, right click opens the menu.
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseDown);
        }

        let context_menu = NSMenu::new(mtm);
        // SAFETY: `quitApp:` is implemented above and the menu item is kept
        // alive by the menu, which is kept alive in our ivars.
        let quit_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc::<NSMenuItem>(),
                &NSString::from_str("خروج از تقویم جلالی"),
                Some(sel!(quitApp:)),
                &NSString::from_str("q"),
            )
        };
        quit_item.setAttributedTitle(Some(&menu_item_title("خروج از تقویم جلالی")));
        // SAFETY: the delegate outlives the menu item.
        unsafe { quit_item.setTarget(Some(as_any_object(self))) };
        context_menu.addItem(&quit_item);
        let _ = self.ivars().context_menu.set(context_menu);

        let popover = CalendarPopover::new(mtm, date_service::today());
        let _ = self.ivars().menu_bar.set(menu_bar);
        let _ = self.ivars().popover.set(popover);

        // Refresh twice a minute so a midnight rollover is picked up quickly.
        // SAFETY: `refreshDate:` is implemented above and the delegate lives
        // for the lifetime of the application.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                30.0,
                as_any_object(self),
                sel!(refreshDate:),
                None,
                true,
            )
        };
        let _ = self.ivars().timer.set(timer);

        // Also refresh immediately after the machine wakes from sleep.
        // NSWorkspace notifications are posted on its own notification
        // centre, not the default one.
        // SAFETY: `wakeUp:` is implemented above and the observer lives as
        // long as the delegate.
        unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    as_any_object(self),
                    sel!(wakeUp:),
                    Some(NSWorkspaceDidWakeNotification),
                    None,
                );
        }

        self.verify_if_requested();
    }

    /// Headless smoke test used during development. When `JALALI_VERIFY_DIR`
    /// is set, it records the real status-item state, simulates a click on the
    /// menu bar button, renders snapshots of the calendar (the current month
    /// and a six-row month) and checks that the popover resizes, then exits.
    /// It is inert in normal use.
    fn verify_if_requested(&self) {
        let Some(directory) = std::env::var_os("JALALI_VERIFY_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let _ = std::fs::create_dir_all(&directory);

        let mtm = self.mtm();
        let mut report = String::new();
        report.push_str(&format!(
            "menu bar title: {}\n",
            date_service::menu_bar_title()
        ));
        report.push_str(&format!("today: {}\n", date_service::today()));
        report.push_str(&format!(
            "menu bar visible: {}\n",
            NSMenu::menuBarVisible(mtm)
        ));

        if let Some(menu_bar) = self.ivars().menu_bar.get() {
            if let Some(button) = menu_bar.button(mtm) {
                // Let the status item finish being installed before
                // inspecting its geometry or simulating a click.
                spin_run_loop(0.3);
                report.push_str(&format!("status button title: {}\n", button.title()));
                report.push_str(&format!(
                    "status button font: {}\n",
                    button
                        .font()
                        .map(|font| font.fontName().to_string())
                        .unwrap_or_default()
                ));
                match button.window() {
                    Some(window) => report.push_str(&format!(
                        "status item window: visible={}, frame={:?}, level={}\n",
                        window.isVisible(),
                        window.frame(),
                        window.level()
                    )),
                    None => report.push_str("status item window: none\n"),
                }
                report.push_str(&format!(
                    "status button target/action wired: {}/{}\n",
                    button.target().is_some(),
                    button.action().is_some()
                ));
                // SAFETY: the button is fully configured; this exercises the
                // same target/action path as a real mouse click.
                unsafe { button.performClick(None) };
                spin_run_loop(0.4);
                if let Some(popover) = self.ivars().popover.get() {
                    let view = popover.calendar_view();
                    // Remember the user's saved typography so the verification
                    // run never changes how the real app looks afterwards.
                    let defaults = NSUserDefaults::standardUserDefaults();
                    let font_key = NSString::from_str(fonts::FONT_DEFAULTS_KEY);
                    let size_key = NSString::from_str(fonts::FONT_SIZE_DEFAULTS_KEY);
                    let zoom_key = NSString::from_str("CalendarZoom");
                    let saved_font = defaults.stringForKey(&font_key);
                    let saved_size_present = defaults.objectForKey(&size_key).is_some();
                    let saved_zoom_present = defaults.objectForKey(&zoom_key).is_some();
                    let original_settings = view.text_settings();
                    let original_zoom = view.zoom();
                    // First capture the card exactly as the user's saved
                    // typography and zoom render it, so the layout can be
                    // checked in their own configuration too.
                    // SAFETY: appearance name constants are immutable AppKit statics.
                    let dark_saved = unsafe {
                        objc2_app_kit::NSAppearance::appearanceNamed(
                            objc2_app_kit::NSAppearanceNameDarkAqua,
                        )
                    };
                    if let Some(dark) = dark_saved.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-saved.png"), dark) {
                            Ok(()) => report.push_str(&format!(
                                "snapshot saved look (font={:?}, zoom={}): ok\n",
                                original_settings, original_zoom
                            )),
                            Err(error) => {
                                report.push_str(&format!("snapshot saved look: {error}\n"))
                            }
                        }
                    }
                    // The remaining snapshots are rendered at 100% zoom with
                    // the default typography so they stay comparable with the
                    // reference.
                    view.set_text_settings(fonts::TextSettings::default());
                    view.set_zoom(1.0);
                    spin_run_loop(0.2);
                    report.push_str(&format!(
                        "popover shown after click: {}\n",
                        popover.is_shown()
                    ));
                    report.push_str(&format!(
                        "today month: rows={}, view frame={:?}\n",
                        view.rows(),
                        view.frame()
                    ));
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (today month): visible={}, frame={:?}\n",
                            window.isVisible(),
                            window.frame()
                        ));
                    }

                    // SAFETY: appearance name constants are immutable AppKit statics.
                    let dark = unsafe {
                        objc2_app_kit::NSAppearance::appearanceNamed(
                            objc2_app_kit::NSAppearanceNameDarkAqua,
                        )
                    };
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar.png"), dark) {
                            Ok(()) => report.push_str("snapshot today month: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot today month: {error}\n"))
                            }
                        }
                    }

                    // A six-row month: the view and the popover must grow by
                    // 72 points.
                    view.show_month(1405, 3);
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "six-row month (1405-03): rows={}, view frame={:?}\n",
                        view.rows(),
                        view.frame()
                    ));
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (1405-03): frame={:?}\n",
                            window.frame()
                        ));
                    }
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-6rows.png"), dark) {
                            Ok(()) => report.push_str("snapshot six-row month: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot six-row month: {error}\n"))
                            }
                        }
                    }

                    // Back to today: the popover shrinks again.
                    view.reset_to_today();
                    spin_run_loop(0.3);
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (back to today): frame={:?}\n",
                            window.frame()
                        ));
                    }

                    // Occasions panel: clicking a day cell opens the panel
                    // below the legend and grows the card; clicking the same
                    // day again deselects and shrinks it back. All coordinates
                    // below are design points scaled by the current zoom.
                    fn click_day(
                        view: &crate::calendar_ui::CalendarView,
                        year: i32,
                        month: u8,
                        day: u8,
                    ) {
                        let center = probe::day_cell_center(year, month, day);
                        let zoom = view.zoom();
                        view.simulate_click_at(NSPoint::new(center.x * zoom, center.y * zoom));
                        spin_run_loop(0.25);
                    }
                    fn frame_size(view: &crate::calendar_ui::CalendarView) -> (f64, f64) {
                        let frame = view.frame();
                        (frame.size.width, frame.size.height)
                    }
                    fn snapshot(
                        view: &crate::calendar_ui::CalendarView,
                        dark: Option<&objc2_app_kit::NSAppearance>,
                        report: &mut String,
                        directory: &std::path::Path,
                        name: &str,
                    ) {
                        if let Some(dark) = dark {
                            match view.snapshot_png(&directory.join(name), dark) {
                                Ok(()) => report.push_str(&format!("snapshot {name}: ok\n")),
                                Err(error) => {
                                    report.push_str(&format!("snapshot {name}: {error}\n"))
                                }
                            }
                        }
                    }

                    // 29 Azar 1405 is today and has one religious occasion.
                    click_day(view, 1405, 9, 29);
                    report.push_str(&format!(
                        "select 1405-09-29 (today, 1 event): selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-today.png");

                    // 28 Azar has no occasion at all: the panel shows the
                    // empty-day message and is shorter.
                    click_day(view, 1405, 9, 28);
                    report.push_str(&format!(
                        "select 1405-09-28 (no events): selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-empty.png");

                    // Clicking the same day again deselects it.
                    click_day(view, 1405, 9, 28);
                    report.push_str(&format!(
                        "deselect 1405-09-28 by second click: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));

                    // 30 Azar: Yalda (an "other" occasion, muted bullet).
                    click_day(view, 1405, 9, 30);
                    report.push_str(&format!(
                        "select 1405-09-30 (Yalda): selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-yalda.png");

                    // Navigating to another month clears the selection.
                    view.simulate_click_at(probe::next_button_center());
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "after next-month click: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));

                    // 1 Farvardin has three occasions, one of them wrapping.
                    view.show_month(1405, 1);
                    spin_run_loop(0.25);
                    click_day(view, 1405, 1, 1);
                    report.push_str(&format!(
                        "select 1405-01-01 (3 events): selected={:?}, rows={}, frame={:?}\n",
                        view.selected_date(),
                        view.rows(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-nowruz.png");
                    click_day(view, 1405, 1, 1);
                    report.push_str(&format!(
                        "deselect 1405-01-01: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    // A six-row month: the panel sits below the taller grid.
                    view.show_month(1405, 3);
                    spin_run_loop(0.25);
                    click_day(view, 1405, 3, 3);
                    report.push_str(&format!(
                        "select 1405-03-03 (6 rows, 2 events): selected={:?}, rows={}, frame={:?}\n",
                        view.selected_date(),
                        view.rows(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-6rows.png");
                    view.reset_to_today();
                    spin_run_loop(0.25);

                    // A selected day with the large font inside the 75% card:
                    // the card grows by the zoomed panel height and the panel
                    // text keeps its on-screen size.
                    view.set_text_settings(fonts::TextSettings {
                        family: fonts::FontChoice::Lahzeh,
                        size: 18,
                    });
                    view.set_zoom(0.75);
                    spin_run_loop(0.25);
                    click_day(view, 1405, 9, 29);
                    report.push_str(&format!(
                        "select 1405-09-29 (Lahzeh 18pt, 75%): selected={:?}, zoom={}, frame={:?}, window={:?}\n",
                        view.selected_date(),
                        view.zoom(),
                        frame_size(view),
                        view.window().map(|window| window.frame())
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-lahzeh18-zoom75.png");
                    click_day(view, 1405, 9, 29);
                    report.push_str(&format!(
                        "deselect 1405-09-29 (Lahzeh 18pt, 75%): selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    view.set_zoom(1.0);
                    view.set_text_settings(fonts::TextSettings::default());
                    spin_run_loop(0.25);

                    // The largest font with three occasions: the panel wraps
                    // and the card grows to fit.
                    view.set_text_settings(fonts::TextSettings {
                        family: fonts::FontChoice::Vazirmatn,
                        size: fonts::FONT_SIZE_MAX,
                    });
                    view.show_month(1405, 1);
                    spin_run_loop(0.25);
                    click_day(view, 1405, 1, 1);
                    report.push_str(&format!(
                        "select 1405-01-01 (22pt, 3 events): selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-22.png");
                    view.set_text_settings(fonts::TextSettings::default());
                    view.reset_to_today();
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "after reset to today: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));

                    // User events: right-clicking a day opens the event page,
                    // where records are added one by one; saving stores them in
                    // NSUserDefaults and the occasions panel lists them above
                    // the bundled occasions. The user's own records for that
                    // day are restored at the end.
                    let user_day = crate::calendar::JalaliDate::new(1405, 9, 29).unwrap();
                    // Keep the raw defaults value so the user's records are
                    // restored exactly (including values still stored in the
                    // older string format).
                    let user_events_key =
                        NSString::from_str(crate::user_events::USER_EVENTS_DEFAULTS_KEY);
                    let saved_user_events = defaults.objectForKey(&user_events_key);
                    let day_center = probe::day_cell_center(1405, 9, 29);
                    view.simulate_right_click_at(day_center);
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "right click opens event page: editing={}, frame={:?}\n",
                        view.is_editing_event(),
                        frame_size(view)
                    ));
                    // Two records for the same day, added one at a time.
                    for title in ["سالگرد ازدواج", "قرار دکتر"] {
                        view.set_event_editor_text(title);
                        let add = view.event_add_center();
                        view.simulate_click_at(add);
                        spin_run_loop(0.1);
                    }
                    report.push_str(&format!(
                        "event draft after adding two records: {:?}\n",
                        view.event_draft()
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "event-editor.png");
                    let save = view.event_save_center();
                    view.simulate_click_at(save);
                    spin_run_loop(0.25);
                    // Re-read the records from NSUserDefaults to prove they
                    // really round-trip through the defaults.
                    view.reload_user_notes();
                    report.push_str(&format!(
                        "event records saved: editing={}, notes after reload={:?}\n",
                        view.is_editing_event(),
                        view.user_records(user_day)
                    ));
                    click_day(view, 1405, 9, 29);
                    report.push_str(&format!(
                        "select day with user events: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "events-user.png");
                    // Clicking the notes block in the panel opens the page.
                    if let Some(center) = view.user_note_hit_center() {
                        view.simulate_click_at(center);
                        spin_run_loop(0.2);
                        report.push_str(&format!(
                            "click on user events block opens page: editing={}, draft={:?}\n",
                            view.is_editing_event(),
                            view.event_draft()
                        ));
                        // Edit the first record: click its row, change the
                        // text and press the update button.
                        let row = view.event_row_center(0);
                        view.simulate_click_at(row);
                        spin_run_loop(0.1);
                        view.set_event_editor_text("سالگرد ازدواج و شام");
                        let update = view.event_add_center();
                        view.simulate_click_at(update);
                        spin_run_loop(0.1);
                        report.push_str(&format!(
                            "event draft after editing a record: {:?}\n",
                            view.event_draft()
                        ));
                        let save = view.event_save_center();
                        view.simulate_click_at(save);
                        spin_run_loop(0.25);
                        view.reload_user_notes();
                        report.push_str(&format!(
                            "edited record saved: {:?}\n",
                            view.user_records(user_day)
                        ));
                    }

                    // A clock time for the first record, typed with Persian
                    // digits: it is normalised to English digits on save.
                    view.simulate_right_click_at(day_center);
                    spin_run_loop(0.2);
                    report.push_str(&format!(
                        "event clock field visible: {}, frame={:?}\n",
                        view.event_time_field_visible(),
                        view.event_time_field_frame()
                    ));
                    view.simulate_click_at(view.event_row_center(0));
                    spin_run_loop(0.1);
                    view.set_event_editor_time_text("۱۸:۳۰");
                    snapshot(
                        view,
                        dark.as_deref(),
                        &mut report,
                        &directory,
                        "event-editor-time.png",
                    );
                    view.simulate_click_at(view.event_add_center());
                    spin_run_loop(0.1);
                    report.push_str(&format!(
                        "record with typed Persian clock: {:?}\n",
                        view.event_draft()
                    ));
                    view.simulate_click_at(view.event_save_center());
                    spin_run_loop(0.2);
                    view.reload_user_notes();
                    report.push_str(&format!(
                        "clock time normalised on save: {:?}\n",
                        view.user_records(user_day)
                    ));
                    // A new record with a title and an hour:minute clock
                    // typed through the visible input fields.
                    view.simulate_right_click_at(day_center);
                    spin_run_loop(0.2);
                    view.set_event_editor_text("جلسه کاری");
                    view.set_event_editor_time_text("۹:۵");
                    view.simulate_click_at(view.event_add_center());
                    spin_run_loop(0.1);
                    report.push_str(&format!(
                        "new record with hour:minute clock: {:?}\n",
                        view.event_draft()
                    ));
                    view.simulate_click_at(view.event_save_center());
                    spin_run_loop(0.2);
                    report.push_str(&format!(
                        "clock field hidden after saving: {}\n",
                        !view.event_time_field_visible()
                    ));
                    view.reload_user_notes();
                    report.push_str(&format!(
                        "new record with clock saved: {:?}\n",
                        view.user_records(user_day)
                    ));

                    // The alarm fires one hour before (the default lead
                    // time), shows the banner and only fires once.
                    let original_notify = view.notify_settings();
                    let notify_key = NSString::from_str(crate::notify::NOTIFY_TOTAL_KEY);
                    let saved_notify = defaults.objectForKey(&notify_key);
                    view.set_notify_settings(crate::notify::NotifySettings::default());
                    let (gy, gm, gd) = user_day.to_gregorian();
                    let at = |hour, minute| {
                        chrono::NaiveDate::from_ymd_opt(gy, gm as u32, gd as u32)
                            .unwrap()
                            .and_hms_opt(hour, minute, 0)
                            .unwrap()
                    };
                    let due = view.check_alarms(at(17, 30));
                    report.push_str(&format!(
                        "alarm due one hour before: {:?}, banner={:?}\n",
                        due,
                        view.alarm_messages()
                    ));
                    snapshot(view, dark.as_deref(), &mut report, &directory, "alarm.png");
                    view.dismiss_alarm();
                    let again = view.check_alarms(at(17, 31));
                    report.push_str(&format!(
                        "alarm fires once and is dismissed: again={again:?}, banner={:?}\n",
                        view.alarm_messages()
                    ));
                    view.set_notify_settings(original_notify);
                    match &saved_notify {
                        // SAFETY: restoring the exact object that was read
                        // from the defaults under the same key.
                        Some(value) => unsafe {
                            defaults.setObject_forKey(Some(&**value), &notify_key)
                        },
                        None => defaults.removeObjectForKey(&notify_key),
                    }
                    // Right-clicking again shows the saved records; deleting
                    // all rows and saving shrinks the panel back.
                    view.simulate_right_click_at(day_center);
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "event page pre-filled: editing={}, draft={:?}\n",
                        view.is_editing_event(),
                        view.event_draft()
                    ));
                    for _ in 0..3 {
                        let delete = view.event_row_delete_center(0);
                        view.simulate_click_at(delete);
                        spin_run_loop(0.1);
                    }
                    let save = view.event_save_center();
                    view.simulate_click_at(save);
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "event records deleted: editing={}, notes={:?}, frame={:?}\n",
                        view.is_editing_event(),
                        view.user_records(user_day),
                        frame_size(view)
                    ));
                    click_day(view, 1405, 9, 29);
                    report.push_str(&format!(
                        "after deselect: selected={:?}, frame={:?}\n",
                        view.selected_date(),
                        frame_size(view)
                    ));
                    // `لغو` discards what was typed or deleted in the draft.
                    view.simulate_right_click_at(day_center);
                    spin_run_loop(0.25);
                    view.set_event_editor_text("متن موقت");
                    let cancel = view.event_cancel_center();
                    view.simulate_click_at(cancel);
                    spin_run_loop(0.25);
                    report.push_str(&format!(
                        "event page cancelled: editing={}, notes={:?}\n",
                        view.is_editing_event(),
                        view.user_records(user_day)
                    ));
                    match &saved_user_events {
                        // SAFETY: restoring the exact object that was read from
                        // the defaults under the same key.
                        Some(value) => unsafe {
                            defaults.setObject_forKey(Some(&**value), &user_events_key)
                        },
                        None => defaults.removeObjectForKey(&user_events_key),
                    }
                    view.reload_user_notes();

                    // Resizing: a 25% zoom must resize the view and the
                    // popover, and render a scaled snapshot.
                    view.set_zoom(1.25);
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "zoomed view frame: {:?}, zoom={}\n",
                        view.frame(),
                        view.zoom()
                    ));
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (125% zoom): frame={:?}\n",
                            window.frame()
                        ));
                    }
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-zoomed.png"), dark) {
                            Ok(()) => report.push_str("snapshot zoomed month: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot zoomed month: {error}\n"))
                            }
                        }
                    }
                    // A six-row month at the same zoom must stay scaled.
                    view.show_month(1405, 3);
                    spin_run_loop(0.2);
                    report.push_str(&format!(
                        "zoomed six-row view frame: {:?}\n",
                        view.frame()
                    ));
                    view.reset_to_today();
                    spin_run_loop(0.2);

                    view.set_zoom(1.0);
                    spin_run_loop(0.3);
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (back to 100%): frame={:?}\n",
                            window.frame()
                        ));
                    }

                    // Simulate a real mouse drag on the bottom edge: 70.7pt
                    // (10% of the 707pt five-row card) down must zoom to 110%, and
                    // releasing must persist the zoom in NSUserDefaults.
                    if let Some(window) = view.window() {
                        let bounds = view.bounds();
                        let start_view = NSPoint::new(bounds.size.width / 2.0, bounds.size.height - 5.0);
                        let start_window = view.convertPoint_toView(start_view, None);
                        let start_screen = window.convertPointToScreen(start_window);
                        let target_screen = NSPoint::new(start_screen.x, start_screen.y - 70.7);
                        let target_window = window.convertPointFromScreen(target_screen);
                        let make_event = |kind: NSEventType, location: NSPoint| {
                            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                                kind,
                                location,
                                NSEventModifierFlags::empty(),
                                0.0,
                                window.windowNumber(),
                                None,
                                0,
                                1,
                                0.0,
                            )
                        };
                        if let (Some(down), Some(drag), Some(up)) = (
                            make_event(NSEventType::LeftMouseDown, start_window),
                            make_event(NSEventType::LeftMouseDragged, target_window),
                            make_event(NSEventType::LeftMouseUp, target_window),
                        ) {
                            view.simulate_drag(&down, &drag, &up);
                            spin_run_loop(0.2);
                            report.push_str(&format!(
                                "drag-resized view: zoom={}, frame={:?}\n",
                                view.zoom(),
                                view.frame()
                            ));
                            let defaults = NSUserDefaults::standardUserDefaults();
                            let key = NSString::from_str("CalendarZoom");
                            report.push_str(&format!(
                                "saved zoom after drag: {}\n",
                                defaults.doubleForKey(&key)
                            ));
                            // Do not leave the test zoom behind for real runs:
                            // put the user's saved zoom back.
                            if saved_zoom_present {
                                defaults.setDouble_forKey(original_zoom, &key);
                            } else {
                                defaults.removeObjectForKey(&key);
                            }
                            view.set_zoom(1.0);
                            spin_run_loop(0.3);
                            if let Some(window) = view.window() {
                                report.push_str(&format!(
                                    "popover window (after drag reset): frame={:?}\n",
                                    window.frame()
                                ));
                            }
                        }
                    }

                    // Settings page: open it by clicking the settings button
                    // in the top row (the view is at 100% zoom here).
                    view.simulate_click_at(probe::settings_button_center());
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "settings opened by click: showing={}, frame={:?}, settings={:?}\n",
                        view.is_showing_settings(),
                        view.frame(),
                        view.text_settings()
                    ));
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (settings): frame={:?}\n",
                            window.frame()
                        ));
                    }
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("settings.png"), dark) {
                            Ok(()) => report.push_str("snapshot settings page: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot settings page: {error}\n"))
                            }
                        }
                    }

                    // Click the Lahzeh chip (index 1), press "+" twice, click
                    // the slider at 20pt and then "-" once: 14 -> 16 -> 20 -> 19.
                    view.simulate_click_at(probe::font_chip_center(1));
                    view.simulate_click_at(probe::plus_center());
                    view.simulate_click_at(probe::plus_center());
                    spin_run_loop(0.1);
                    report.push_str(&format!(
                        "after chip + 2x plus: {:?}\n",
                        view.text_settings()
                    ));
                    view.simulate_click_at(probe::slider_point(20));
                    view.simulate_click_at(probe::minus_center());
                    spin_run_loop(0.1);
                    report.push_str(&format!(
                        "after slider(20) + minus: {:?}\n",
                        view.text_settings()
                    ));
                    report.push_str(&format!(
                        "saved defaults: font={:?}, size={}\n",
                        defaults
                            .stringForKey(&font_key)
                            .map(|value| value.to_string()),
                        defaults.integerForKey(&size_key)
                    ));

                    // Notifications tab: rows with unit dropdowns, Persian
                    // digits normalised on save, lead time persisted.
                    view.simulate_click_at(probe::settings_tab_center(1));
                    spin_run_loop(0.15);
                    view.set_notify_row(0, crate::notify::NotifyUnit::Hours, "۱۳");
                    view.set_notify_row(1, crate::notify::NotifyUnit::Minutes, "۴۵");
                    view.set_notify_row(2, crate::notify::NotifyUnit::Days, "0");
                    view.simulate_click_at(probe::notify_save_center());
                    spin_run_loop(0.15);
                    report.push_str(&format!(
                        "notify popups: {:?} {:?} {:?}\n",
                        view.notify_popup_state(0),
                        view.notify_popup_state(1),
                        view.notify_popup_state(2)
                    ));
                    report.push_str(&format!(
                        "notify tab saved: {:?}, fields=[{:?}, {:?}, {:?}], stored={:?}\n",
                        view.notify_settings(),
                        view.notify_field_text(0),
                        view.notify_field_text(1),
                        view.notify_field_text(2),
                        crate::notify::NotifySettings::load()
                    ));
                    snapshot(
                        view,
                        dark.as_deref(),
                        &mut report,
                        &directory,
                        "settings-notifications.png",
                    );
                    // Restore the user's lead time.
                    view.set_notify_settings(original_notify);
                    match &saved_notify {
                        // SAFETY: restoring the exact object that was read
                        // from the defaults under the same key.
                        Some(value) => unsafe {
                            defaults.setObject_forKey(Some(&**value), &notify_key)
                        },
                        None => defaults.removeObjectForKey(&notify_key),
                    }
                    view.simulate_click_at(probe::settings_tab_center(0));
                    spin_run_loop(0.1);

                    // Back to the calendar by clicking "بازگشت".
                    view.simulate_click_at(probe::back_center());
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "back to calendar by click: showing_settings={}, frame={:?}, settings={:?}\n",
                        view.is_showing_settings(),
                        view.frame(),
                        view.text_settings()
                    ));
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-lahzeh19.png"), dark) {
                            Ok(()) => report.push_str("snapshot Lahzeh 19pt calendar: ok\n"),
                            Err(error) => {
                                report.push_str(&format!(
                                    "snapshot Lahzeh 19pt calendar: {error}\n"
                                ))
                            }
                        }
                    }

                    // Explicit 18pt Lahzeh at 100%, then shrink the card to
                    // 75%: the text must keep its on-screen size.
                    view.set_text_settings(fonts::TextSettings {
                        family: fonts::FontChoice::Lahzeh,
                        size: 18,
                    });
                    spin_run_loop(0.2);
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-lahzeh18.png"), dark) {
                            Ok(()) => report.push_str("snapshot Lahzeh 18pt calendar: ok\n"),
                            Err(error) => {
                                report.push_str(&format!(
                                    "snapshot Lahzeh 18pt calendar: {error}\n"
                                ))
                            }
                        }
                    }
                    view.set_zoom(0.75);
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "Lahzeh 18pt at 75% zoom: zoom={}, frame={:?}\n",
                        view.zoom(),
                        view.frame()
                    ));
                    if let Some(window) = view.window() {
                        report.push_str(&format!(
                            "popover window (Lahzeh 18pt, 75%): frame={:?}\n",
                            window.frame()
                        ));
                    }
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-zoom75.png"), dark) {
                            Ok(()) => report.push_str("snapshot Lahzeh 18pt at 75%: ok\n"),
                            Err(error) => {
                                report.push_str(&format!(
                                    "snapshot Lahzeh 18pt at 75%: {error}\n"
                                ))
                            }
                        }
                    }

                    // The event page opened from the 75% card: it follows
                    // the card's zoom, so its width matches the calendar's
                    // and its rows stay inside the page.
                    let day_center = probe::day_cell_center(1405, 9, 29);
                    let zoom = view.zoom();
                    view.simulate_right_click_at(NSPoint::new(
                        day_center.x * zoom,
                        day_center.y * zoom,
                    ));
                    spin_run_loop(0.25);
                    view.set_event_editor_text("سالگرد ازدواج");
                    report.push_str(&format!(
                        "editor at 75%: editing={}, frame={:?}\n",
                        view.is_editing_event(),
                        frame_size(view)
                    ));
                    snapshot(
                        view,
                        dark.as_deref(),
                        &mut report,
                        &directory,
                        "event-editor-zoom75.png",
                    );
                    let cancel = view.event_cancel_center();
                    view.simulate_click_at(cancel);
                    spin_run_loop(0.2);

                    // The settings page is always drawn at 100% even when the
                    // calendar behind it is zoomed out, and "بازنشانی" restores
                    // the default font and size.
                    // The view is zoomed to 75% and uses a larger font, so
                    // the controls have moved: ask the view where its settings
                    // button currently is (in view coordinates).
                    let settings_button = view.settings_button_center_in_view();
                    view.simulate_click_at(settings_button);
                    spin_run_loop(0.3);
                    report.push_str(&format!(
                        "settings opened at 75% zoom: showing={}, frame={:?}, window={:?}\n",
                        view.is_showing_settings(),
                        view.frame(),
                        view.window().map(|window| window.frame())
                    ));
                    // Opening settings must not change the popover width.
                    if let Some(window) = view.window() {
                        let width = window.frame().size.width;
                        let expected = crate::calendar_ui::CALENDAR_WIDTH * view.zoom();
                        report.push_str(&format!(
                            "settings width kept at 75%: window_width={width}, expected={expected}\n"
                        ));
                    }
                    if !view.is_showing_settings() {
                        report.push_str("ERROR: settings page did not open at 75% zoom\n");
                    }
                    view.set_text_settings(fonts::TextSettings {
                        family: fonts::FontChoice::AradBlack,
                        size: fonts::FONT_SIZE_MAX,
                    });
                    spin_run_loop(0.1);
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("settings-arad22.png"), dark) {
                            Ok(()) => report.push_str("snapshot settings (AradFD Black 22pt): ok\n"),
                            Err(error) => {
                                report.push_str(&format!(
                                    "snapshot settings (AradFD Black 22pt): {error}\n"
                                ))
                            }
                        }
                    }
                    let reset = probe::reset_center();
                    let zoom = view.zoom();
                    view.simulate_click_at(NSPoint::new(reset.x * zoom, reset.y * zoom));
                    spin_run_loop(0.1);
                    report.push_str(&format!(
                        "after reset click: {:?}\n",
                        view.text_settings()
                    ));

                    // Stress cases: the largest allowed font size at 100% and
                    // inside the smallest (75%) card.
                    view.set_text_settings(fonts::TextSettings {
                        family: fonts::FontChoice::Vazirmatn,
                        size: fonts::FONT_SIZE_MAX,
                    });
                    view.show_calendar();
                    spin_run_loop(0.2);
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-22.png"), dark) {
                            Ok(()) => report.push_str("snapshot 22pt calendar: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot 22pt calendar: {error}\n"))
                            }
                        }
                    }
                    view.set_zoom(0.75);
                    spin_run_loop(0.3);
                    if let Some(dark) = dark.as_ref() {
                        match view.snapshot_png(&directory.join("calendar-22-zoom75.png"), dark) {
                            Ok(()) => report.push_str("snapshot 22pt at 75%: ok\n"),
                            Err(error) => {
                                report.push_str(&format!("snapshot 22pt at 75%: {error}\n"))
                            }
                        }
                    }
                    view.set_zoom(1.0);
                    spin_run_loop(0.2);

                    // Restore the user's saved typography and zoom, and leave
                    // the defaults exactly as they were (keys that did not
                    // exist before are removed again).
                    view.set_text_settings(original_settings);
                    view.show_calendar();
                    view.set_zoom(original_zoom);
                    if saved_font.is_none() {
                        defaults.removeObjectForKey(&font_key);
                    }
                    if !saved_size_present {
                        defaults.removeObjectForKey(&size_key);
                    }
                    if saved_zoom_present {
                        defaults.setDouble_forKey(original_zoom, &zoom_key);
                    } else {
                        defaults.removeObjectForKey(&zoom_key);
                    }
                    spin_run_loop(0.2);

                    // SAFETY: same as above; the second click closes it.
                    unsafe { button.performClick(None) };
                    spin_run_loop(0.4);
                    report.push_str(&format!(
                        "popover shown after second click: {}\n",
                        popover.is_shown()
                    ));
                }
            }
        }

        let _ = std::fs::write(directory.join("report.txt"), report);
        std::process::exit(0);
    }

    fn refresh(&self) {
        let today = date_service::today();
        let mtm = self.mtm();
        if let Some(menu_bar) = self.ivars().menu_bar.get() {
            menu_bar.set_title(mtm, &crate::calendar::format_menu_bar(today));
        }
        if let Some(popover) = self.ivars().popover.get() {
            popover.update_today(today);
            self.check_alarms(popover);
        }
    }

    /// Show due event alarms: open the popover on the calendar and post a
    /// system notification. In verification mode the run drives the alarm
    /// check itself, so this stays out of its way.
    fn check_alarms(&self, popover: &CalendarPopover) {
        if std::env::var_os("JALALI_VERIFY_DIR").is_some() {
            return;
        }
        let now = chrono::Local::now().naive_local();
        let due = popover.calendar_view().check_alarms(now);
        if due.is_empty() {
            return;
        }
        let mtm = self.mtm();
        if !popover.is_shown() {
            if let Some(button) = self.ivars().menu_bar.get().and_then(|bar| bar.button(mtm)) {
                popover.toggle(&button);
            }
        }
        for message in due {
            post_notification(&message);
        }
    }
}

/// Post a macOS notification. Tries the deprecated
/// NSUserNotificationCenter first (delivered as the app itself), then falls
/// back to osascript.
fn post_notification(message: &str) {
    unsafe {
        // NSUserNotificationCenter.defaultUserNotificationCenter
        let Some(cls) = objc2::runtime::AnyClass::get(c"NSUserNotificationCenter") else {
            post_notification_osascript(message);
            return;
        };
        let center: *mut AnyObject = objc2::msg_send![cls, defaultUserNotificationCenter];
        if center.is_null() {
            post_notification_osascript(message);
            return;
        }
        let Some(note_cls) = objc2::runtime::AnyClass::get(c"NSUserNotification") else {
            post_notification_osascript(message);
            return;
        };
        let note: *mut AnyObject = objc2::msg_send![note_cls, new];
        if note.is_null() {
            post_notification_osascript(message);
            return;
        }
        let title = NSString::from_str("تقویم شمسی");
        let subtitle = NSString::from_str("آلارم رویداد");
        let body = NSString::from_str(message);
        let _: () = objc2::msg_send![note, setTitle: Some(&*title)];
        let _: () = objc2::msg_send![note, setSubtitle: Some(&*subtitle)];
        let _: () = objc2::msg_send![note, setInformativeText: Some(&*body)];
        let _: () = objc2::msg_send![center, deliverNotification: note];
        let _: () = objc2::msg_send![note, release];
    }
}

fn post_notification_osascript(message: &str) {
    let escaped = message.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display notification \"{escaped}\" with title \"تقویم شمسی\" subtitle \"آلارم رویداد\" sound name \"Ping\""
    );
    let _ = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .spawn();
}

/// Set up the application and run its event loop. Never returns until quit.
pub fn run() {
    let mtm = MainThreadMarker::new().expect("AppKit must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    drop(delegate);
}
