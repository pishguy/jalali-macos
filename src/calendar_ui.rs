//! Native AppKit view that renders the monthly Jalali calendar popover.
//!
//! Everything is drawn by hand with CoreText (`CTLine`) and `NSBezierPath`,
//! using the bundled Vazirmatn font, so the popover matches the reference
//! design exactly and does not depend on system colours or controls.
//!
//! Layout (view coordinates, origin top-left, 988 points wide):
//! * header: right-aligned title + today's Jalali/Gregorian subtitle;
//! * controls on the left: `ماه بعد`, `امروز`, the displayed month, `ماه قبل`;
//! * a weekday strip and a Saturday-first RTL grid of 5 or 6 week rows;
//! * a footer with the colour legend.
//!
//! Months that span six weeks are 72 points taller than five-week months
//! ([`height_for_rows`]); the popover is resized through the callback
//! installed with [`CalendarView::set_on_resize`].
//!
//! The whole card can also be zoomed by the user: dragging the bottom edge
//! up or down (or the bottom corners left/right) scales every dimension
//! uniformly between 75% and 175%, limited by the visible screen area. The
//! chosen zoom is remembered in `NSUserDefaults`.
//!
//! The settings button in the top row opens a settings page where the user
//! picks the calendar font family and its size (10..22pt, default 14pt).
//! Font sizes are screen sizes: the zoom is divided out of the design-space
//! point size, so shrinking the card never shrinks the text. The settings
//! page itself is fixed Vazirmatn chrome drawn at 100%.
//!
//! Clicking a day cell selects it (clicking it again deselects) and opens an
//! occasions panel below the legend listing every holiday and occasion of
//! that day. The card grows by the wrapped height of the panel and shrinks
//! back when the selection is cleared.
//!
//! Right-clicking a day cell opens a footer editor for the user's own note
//! of that day (a native `NSTextField` over the hand-drawn chrome). Notes are
//! stored in `NSUserDefaults` through [`crate::user_events::UserEvents`] and
//! are listed first in the occasions panel when their day is selected.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBezierPath,
    NSBitmapImageFileType, NSBitmapImageRepPropertyKey, NSColor, NSCursor, NSEvent,
    NSEventModifierFlags, NSEventType, NSFont, NSGraphicsContext, NSLineCapStyle,
    NSControl, NSControlTextEditingDelegate, NSLineJoinStyle, NSMutableParagraphStyle,
    NSPopUpButton, NSTextAlignment,
    NSTextField, NSTextFieldDelegate, NSTextView, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSWritingDirection,
};
use objc2_core_foundation::{CFAttributedString, CFRetained, CGAffineTransform, CGRect};
use objc2_core_graphics::CGContext;
use objc2_core_text::{CTLine, CTLineBoundsOptions};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSUserDefaults,
};

use crate::calendar::{
    first_day_column, format_gregorian_short, format_month_header, format_today_subtitle,
    month_length, persian_num, shift_month, week_rows, JalaliDate, MONTH_NAMES, WEEKDAY_NAMES,
};
use crate::events::{self, DayMarker, EventKind};
use crate::fonts;
use crate::notify::NotifySettings;
use crate::user_events::{UserEventRecord, UserEvents};

/// Width of the popover content view at 100% zoom.
pub const CALENDAR_WIDTH: f64 = 988.0;

/// Shared typography roles, in points at the 14pt default font size. Every
/// page (calendar, settings, event editor) draws the same role with the same
/// screen size: the chosen size multiplies all roles by `size / 14`, and the
/// zoom only scales layout geometry, never the text. This keeps page titles,
/// buttons, section headings, rows and captions consistent everywhere.
pub const TYPE_PAGE_TITLE: f64 = 14.0;
pub const TYPE_SUBTITLE: f64 = 12.0;
pub const TYPE_BUTTON: f64 = 14.0;
pub const TYPE_SECTION: f64 = 13.5;
pub const TYPE_BODY: f64 = 13.5;
pub const TYPE_DAY: f64 = 14.0;
pub const TYPE_SUBLINE: f64 = 9.5;
pub const TYPE_CAPTION: f64 = 10.5;
pub const TYPE_VALUE: f64 = 18.0;

/// Zoom limits for the drag-to-resize handle.
const MIN_ZOOM: f64 = 0.75;
const MAX_ZOOM: f64 = 1.75;
/// Height of the resize strip along the bottom edge (view points).
const RESIZE_BAND_HEIGHT: f64 = 14.0;
/// Width of the left/right corner areas that resize horizontally.
const RESIZE_CORNER_WIDTH: f64 = 28.0;
/// `NSUserDefaults` key holding the last zoom chosen by the user.
const ZOOM_DEFAULTS_KEY: &str = "CalendarZoom";

/// Reference width of the settings button at the default font size; at larger
/// text the button grows from its measured label.
const SETTINGS_BUTTON_WIDTH: f64 = 104.0;

/// Height of the settings page (it is always drawn at 100% zoom).
pub const SETTINGS_HEIGHT: f64 = 590.0;
const SETTINGS_BACK_WIDTH: f64 = 98.0;
const SETTINGS_RESET_X: f64 = 133.0;
const SETTINGS_RESET_WIDTH: f64 = 124.0;
/// The settings page keeps its own fixed header geometry (always drawn at
/// 100% in Vazirmatn chrome).
const SETTINGS_BUTTON_TOP: f64 = 26.0;
const SETTINGS_ICON_CENTER_Y: f64 = 46.87;
const SETTINGS_TITLE_CENTER_Y: f64 = 34.0;
const SETTINGS_SUBTITLE_CENTER_Y: f64 = 66.0;
const SETTINGS_DIVIDER_Y: f64 = 118.0;
/// Tab bar under the header: `ظاهر` (all the font controls) and
/// `اعلان‌ها` (the alarm lead time).
const SETTINGS_TAB_TOP: f64 = 130.0;
const SETTINGS_TAB_HEIGHT: f64 = 34.0;
const SETTINGS_TAB_WIDTH: f64 = 120.0;
const SETTINGS_TAB_GAP: f64 = 8.0;
const FONT_SECTION_Y: f64 = 193.0;
const FONT_CHIP_TOP: f64 = 211.0;
const FONT_CHIP_HEIGHT: f64 = 56.0;
const FONT_CHIP_GAP: f64 = 10.0;
const FONT_CHIP_COLUMNS: usize = 4;
const FONT_CHIP_RADIUS: f64 = 10.0;
const SIZE_SECTION_Y: f64 = 363.0;
const SIZE_BUTTON_TOP: f64 = 379.0;
const SIZE_BUTTON_SIZE: f64 = 48.0;
const SIZE_MINUS_X: f64 = 25.0;
const SIZE_PLUS_X: f64 = 81.0;
const SLIDER_X0: f64 = 165.0;
const SLIDER_X1: f64 = 850.0;
const SLIDER_CENTER_Y: f64 = 403.0;
const SLIDER_TRACK_HEIGHT: f64 = 4.0;
const SLIDER_THUMB_DIAMETER: f64 = 18.0;
const SIZE_VALUE_X: f64 = 871.0;
const SIZE_VALUE_WIDTH: f64 = 92.0;
const SIZE_VALUE_HEIGHT: f64 = 44.0;
const SIZE_TICK_Y: f64 = 441.0;
const SIZE_TICKS: [u8; 5] = [10, 13, 16, 19, 22];
const PREVIEW_SECTION_Y: f64 = 467.0;
const PREVIEW_TOP: f64 = 484.0;
const PREVIEW_HEIGHT: f64 = CELL_HEIGHT;
const PREVIEW_GAP: f64 = 8.0;
const PREVIEW_CELLS: usize = 4;

/// Notifications tab: one row per unit, each a dropdown and a number field.
const NOTIFY_SECTION_Y: f64 = 193.0;
const NOTIFY_CAPTION_Y: f64 = 218.0;
const NOTIFY_ROW_TOP: f64 = 236.0;
const NOTIFY_ROW_HEIGHT: f64 = 36.0;
const NOTIFY_ROW_GAP: f64 = 14.0;
const NOTIFY_POPUP_WIDTH: f64 = 140.0;
const NOTIFY_INPUT_WIDTH: f64 = 120.0;
const NOTIFY_CONTROL_GAP: f64 = 8.0;
const NOTIFY_SAVE_TOP: f64 = 390.0;
const NOTIFY_ACTION_WIDTH: f64 = 124.0;
const NOTIFY_ACTION_HEIGHT: f64 = 41.0;
const NOTIFY_SUMMARY_Y: f64 = 455.0;

/// Occasions panel shown below the calendar footer when a day is selected.
/// Vertical metrics marked `* scale` follow the chosen font size so the panel
/// keeps its proportions at every size and zoom.
const PANEL_DIVIDER_LIFT: f64 = 14.0;
const PANEL_TOP_PAD: f64 = 12.0;
const PANEL_HEADER_LINE: f64 = 22.0;
const PANEL_HEADER_GAP: f64 = 6.0;
const PANEL_ITEM_LINE: f64 = 19.5;
const PANEL_ITEM_GAP: f64 = 5.0;
const PANEL_BOTTOM_PAD: f64 = 24.0;
const PANEL_HEADER_SIZE: f64 = TYPE_SECTION;
const PANEL_ITEM_SIZE: f64 = TYPE_BODY;
/// Bullet inset from the grid's right edge and its diameter (`* scale`).
const PANEL_BULLET_INSET: f64 = 5.0;
const PANEL_BULLET_DIAMETER: f64 = 8.5;
/// Distance from the grid's right edge to the right edge of the item text
/// (`* scale`); the bullet sits in this gutter.
const PANEL_TEXT_INDENT: f64 = 18.0;
const NO_EVENTS_TEXT: &str = "برای این روز مناسبتی ثبت نشده است";

/// Horizontal inset of the grid, dividers and header text.
const GRID_X: f64 = 25.0;
/// Top of the first week row.
const GRID_TOP: f64 = 178.0;
/// Height of one day cell. The day number, Gregorian subline and event dot
/// are spread over this height so the three rows keep clear air between them,
/// with a little extra room over the original 78pt cell so they still read as
/// three separate rows when the card is zoomed all the way out.
const CELL_HEIGHT: f64 = 86.0;
/// Gap between day cells: the 4pt reference gap plus a 2pt margin on every
/// side of each cell, so neighbouring cells (and the rows) keep a clear
/// margin at every zoom instead of looking glued together.
const CELL_GAP: f64 = 8.0;
const CELL_RADIUS: f64 = 7.0;
/// Distance between the bottom of the grid and the footer divider.
const DIVIDER_GAP: f64 = 12.0;
/// Height of the footer measured from the footer divider.
const FOOTER_HEIGHT: f64 = 55.0;
const CARD_RADIUS: f64 = 16.0;

const DIVIDER_ONE_Y: f64 = 169.0;
const WEEKDAY_CENTER_Y: f64 = 150.0;

/// Top of the first (title / settings) row and of the second (navigation)
/// row, which holds the month controls centred below the title. The second
/// row keeps a clear margin above (the header block ends at least
/// `HEADER_BOTTOM_GAP` above it) and below (the weekday labels start about
/// 17pt under its bottom edge at the default font).
const BUTTON_TOP: f64 = 22.0;
const NAV_ROW_TOP: f64 = 84.0;
const BUTTON_HEIGHT: f64 = 41.0;
const BUTTON_RADIUS: f64 = 8.0;
/// Reference widths of the navigation buttons at the default font size; at
/// larger text they grow from their measured labels.
const NEXT_BUTTON_WIDTH: f64 = 98.0;
const TODAY_BUTTON_WIDTH: f64 = 83.0;
const PREVIOUS_BUTTON_WIDTH: f64 = 98.0;

/// Vertical centre of the chevrons and target icon (slightly below the
/// button centre in the reference).
const ICON_CENTER_Y: f64 = NAV_ROW_TOP + 20.87;

/// Header block (title above today's date) on the right of the first row.
/// The block starts at `HEADER_TOP` and must end at least
/// `HEADER_BOTTOM_GAP` above the navigation row; when the chosen font makes
/// it taller or wider than the space left of the settings button, both lines
/// shrink together just enough to fit. `HEADER_LINE_GAP` is the air between
/// the two lines at the default size.
const HEADER_TOP: f64 = 14.0;
const HEADER_BOTTOM_GAP: f64 = 6.0;
const HEADER_LINE_GAP: f64 = 7.0;

/// How the free vertical space inside a day cell is shared out between its
/// top margin, the gap from the day number to the Gregorian subline, the gap
/// from the subline to the event dot and the bottom margin. The shares sum
/// to one and apply at every cell height, font family, size and zoom: a
/// larger font or a zoomed-out card simply takes a bigger bite out of the
/// margins and gaps, so the three rows never collide.
const CELL_TOP_SHARE: f64 = 0.33;
const CELL_DAY_GAP_SHARE: f64 = 0.24;
const CELL_DOT_GAP_SHARE: f64 = 0.17;
/// Unmarked cells have no dot; their two lines share the free space a little
/// more evenly (top margin, gap, bottom margin).
const CELL_UNMARKED_TOP_SHARE: f64 = 0.36;
const CELL_UNMARKED_DAY_GAP_SHARE: f64 = 0.25;
const DOT_DIAMETER: f64 = 5.5;
/// Small blue corner dot marking a day with the user's own note.
const NOTE_DOT_DIAMETER: f64 = 8.0;
const NOTE_DOT_INSET: f64 = 9.0;

/// Alarm banner shown over the weekday strip when an event's alarm is due.
const ALARM_BANNER_TOP: f64 = 130.0;
const ALARM_BANNER_HEIGHT: f64 = 36.0;
const ALARM_BANNER_RADIUS: f64 = 9.0;

/// Footer legend geometry; the y offsets are relative to the footer divider.
const LEGEND_SQUARE_CENTER_Y: f64 = 21.5;
const LEGEND_TEXT_CENTER_Y: f64 = 23.5;
const LEGEND_SQUARE_SIZE: f64 = 14.0;
const LEGEND_SQUARE_RADIUS: f64 = 4.0;
const LEGEND_SQUARE_STROKE: f64 = 1.5;
const LEGEND_SQUARE_TO_TEXT: f64 = 9.0;
const LEGEND_TEXT_TO_SQUARE: f64 = 16.0;

/// Internal event page (always drawn at 100%, like the settings page): the
/// event records of one day as editable rows, an input line to add or update
/// one, and the save / cancel actions. The page grows with the number of
/// records.
const EVENT_TITLE_CENTER_Y: f64 = 34.0;
const EVENT_SUBTITLE_CENTER_Y: f64 = 63.0;
const EVENT_DIVIDER_Y: f64 = 118.0;
const EVENT_SECTION_Y: f64 = 140.0;
const EVENT_ROW_TOP: f64 = 160.0;
const EVENT_ROW_HEIGHT: f64 = 36.0;
const EVENT_ROW_GAP: f64 = 6.0;
const EVENT_ROW_RADIUS: f64 = 8.0;
const EVENT_ROW_TEXT_INSET: f64 = 14.0;
const EVENT_ROW_DELETE_SIZE: f64 = 24.0;
const EVENT_ROW_DELETE_INSET: f64 = 6.0;
const EVENT_INPUT_GAP: f64 = 34.0;
const EVENT_INPUT_HEIGHT: f64 = 36.0;
const EVENT_INPUT_BUTTON_WIDTH: f64 = 96.0;
const EVENT_INPUT_BUTTON_GAP: f64 = 8.0;
const EVENT_TIME_FIELD_WIDTH: f64 = 148.0;
const EVENT_NOTIFY_GAP: f64 = 28.0;
const EVENT_NOTIFY_POPUP_WIDTH: f64 = 170.0;
const EVENT_NOTIFY_FIELD_WIDTH: f64 = 90.0;
const EVENT_ACTIONS_GAP: f64 = 14.0;
const EVENT_ACTION_WIDTH: f64 = 124.0;
const EVENT_ACTION_HEIGHT: f64 = 41.0;
const EVENT_ACTION_GAP: f64 = 10.0;
const EVENT_BOTTOM_PAD: f64 = 20.0;

/// AppKit has `NSTextAlignmentLeft` as an alias that the generated bindings do
/// not expose, so spell out the raw value.
const ALIGN_LEFT: NSTextAlignment = NSTextAlignment(0);

/// Popover height for a month that spans `rows` week rows (5 or 6).
///
/// 667 points for five rows, 753 for six (86 more for the extra week row).
pub fn height_for_rows(rows: u8) -> f64 {
    let rows = rows.max(5) as f64;
    grid_bottom(rows) + DIVIDER_GAP + FOOTER_HEIGHT
}

fn grid_bottom(rows: f64) -> f64 {
    GRID_TOP + rows * CELL_HEIGHT + (rows - 1.0) * CELL_GAP
}

/// Design-space font scale: the chosen size relative to the 14pt default,
/// divided by the zoom so on-screen glyphs keep the chosen size.
fn font_scale(settings: fonts::TextSettings, zoom: f64) -> f64 {
    settings.size as f64 / fonts::FONT_SIZE_DEFAULT as f64 / zoom.max(0.1)
}

/// Screen size of a typography role for the chosen settings (in points).
fn type_screen_size(settings: fonts::TextSettings, role: f64) -> f64 {
    role * f64::from(settings.size) / f64::from(fonts::FONT_SIZE_DEFAULT)
}

/// Font for a typography role drawn in the zoomed design-space context
/// (CoreGraphics scales the design space by the zoom).
fn type_font(
    settings: fonts::TextSettings,
    role: f64,
    weight: u16,
    zoom: f64,
) -> Retained<NSFont> {
    fonts::calendar(settings.family, role * font_scale(settings, zoom), weight)
}

/// Font for a typography role in a native view (an `NSTextField` or
/// `NSPopUpButton`), whose frame is zoomed but whose text is not under the
/// CoreGraphics CTM.
fn type_screen_font(
    settings: fonts::TextSettings,
    role: f64,
    weight: u16,
) -> Retained<NSFont> {
    fonts::calendar(settings.family, type_screen_size(settings, role), weight)
}

/// Full Persian date label for the occasions panel, e.g. `یکشنبه ۲۹ آذر ۱۴۰۵`.
fn format_selected_date(date: JalaliDate) -> String {
    format!(
        "{} {} {} {}",
        date.weekday_name(),
        persian_num(date.day as i32),
        date.month_name(),
        persian_num(date.year)
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CalendarState {
    display_year: i32,
    display_month: u8,
    today: JalaliDate,
}

impl CalendarState {
    fn new(today: JalaliDate) -> Self {
        Self {
            display_year: today.year,
            display_month: today.month,
            today,
        }
    }

    fn shift(&mut self, delta: i32) {
        let (year, month) = shift_month(self.display_year, self.display_month, delta);
        // Stay inside the range supported by the conversion algorithm.
        if (-61..3178).contains(&year) {
            self.display_year = year;
            self.display_month = month;
        }
    }

    /// Number of week rows the displayed month needs (5 or 6).
    fn rows(&self) -> u8 {
        week_rows(self.display_year, self.display_month).clamp(5, 6)
    }
}

/// What a grid cell holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellDay {
    /// Padding before the first day of the month (shows a dim `۰`).
    Leading,
    /// A day of the displayed month.
    InMonth(u8),
    /// Padding after the last day of the month (shows the running day index,
    /// e.g. `۳۱`).
    Trailing(u8),
}

/// Classify grid position `index` (row-major, Saturday-first) for a month
/// whose first day sits in column `offset` and whose length is `length`.
fn cell_day(index: i32, offset: i32, length: i32) -> CellDay {
    let day = index - offset + 1;
    if day < 1 {
        CellDay::Leading
    } else if day > length {
        CellDay::Trailing(day as u8)
    } else {
        CellDay::InMonth(day as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    /// `ماه قبل` button (previous month).
    Previous,
    /// `ماه بعد` button (next month).
    Next,
    /// `امروز` button.
    Today,
    /// A day of the displayed month.
    Day(u8),
    /// A padding cell before the first day (goes to the previous month).
    Leading,
    /// A padding cell after the last day (goes to the next month).
    Trailing,
    /// Gear button that opens the settings page.
    Settings,
    /// Settings page: back to the calendar.
    Back,
    /// Settings page: restore the default font and size.
    Reset,
    /// Settings page: a font family chip.
    Font(fonts::FontChoice),
    /// Settings page: decrease the font size.
    SizeMinus,
    /// Settings page: increase the font size.
    SizePlus,
    /// Settings page: the font size slider (press or drag).
    Slider,
    /// Settings page: the `ظاهر` tab.
    TabAppearance,
    /// Settings page: the `اعلان‌ها` tab.
    TabNotifications,
    /// Notifications tab: save the lead time.
    NotifySave,
    /// Event page: add the input line as a record (or update the selected one).
    EventAdd,
    /// Event page: select record `index` for editing.
    EventRow(usize),
    /// Event page: delete record `index`.
    EventRowDelete(usize),
    /// Event page: save all records and go back.
    EventSave,
    /// Event page: discard the changes.
    EventCancel,
    /// The user's note line in the occasions panel (opens its editor).
    UserEvent,
    /// The alarm banner (dismisses it).
    DismissAlarm,
}

/// Content of the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Notifications,
}

/// Which page the view currently shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Calendar,
    Settings,
    /// Editor for the user's note of one day.
    EventEditor,
}

/// Marker style of a sample cell in the settings preview row.
#[derive(Clone, Copy)]
enum PreviewStyle {
    Holiday,
    Plain,
    Religious,
    Today,
}

#[derive(Clone, Copy, Debug)]
struct CalendarLayout {
    width: f64,
    cell_width: f64,
}

impl CalendarLayout {
    fn new(width: f64) -> Self {
        let grid_width = width - 2.0 * GRID_X;
        Self {
            width,
            cell_width: (grid_width - 6.0 * CELL_GAP) / 7.0,
        }
    }

    fn grid_right(&self) -> f64 {
        self.width - GRID_X
    }

    fn divider_one(&self) -> NSRect {
        NSRect::new(
            NSPoint::new(GRID_X, DIVIDER_ONE_Y),
            NSSize::new(self.grid_right() - GRID_X, 1.0),
        )
    }

    fn divider_two(&self, rows: u8) -> NSRect {
        NSRect::new(
            NSPoint::new(GRID_X, self.grid_bottom(rows) + DIVIDER_GAP),
            NSSize::new(self.grid_right() - GRID_X, 1.0),
        )
    }

    fn grid_bottom(&self, rows: u8) -> f64 {
        grid_bottom(rows as f64)
    }

    /// Cell rect for a Saturday-first column (0 = Saturday, rightmost) and row.
    fn cell(&self, column: u8, row: u8) -> NSRect {
        let right = self.grid_right() - column as f64 * (self.cell_width + CELL_GAP);
        NSRect::new(
            NSPoint::new(
                right - self.cell_width,
                GRID_TOP + row as f64 * (CELL_HEIGHT + CELL_GAP),
            ),
            NSSize::new(self.cell_width, CELL_HEIGHT),
        )
    }

    fn grid(&self, rows: u8) -> NSRect {
        NSRect::new(
            NSPoint::new(GRID_X, GRID_TOP),
            NSSize::new(
                self.grid_right() - GRID_X,
                self.grid_bottom(rows) - GRID_TOP,
            ),
        )
    }
}

fn settings_back_button() -> NSRect {
    NSRect::new(
        NSPoint::new(GRID_X, SETTINGS_BUTTON_TOP),
        NSSize::new(SETTINGS_BACK_WIDTH, BUTTON_HEIGHT),
    )
}

fn settings_reset_button() -> NSRect {
    NSRect::new(
        NSPoint::new(SETTINGS_RESET_X, SETTINGS_BUTTON_TOP),
        NSSize::new(SETTINGS_RESET_WIDTH, BUTTON_HEIGHT),
    )
}

/// Tab `index` of the settings page, right to left: 0 = `ظاهر`, 1 = `اعلان‌ها`.
fn settings_tab_rect(index: usize) -> NSRect {
    let right = CALENDAR_WIDTH - GRID_X;
    NSRect::new(
        NSPoint::new(
            right - (index as f64 + 1.0) * SETTINGS_TAB_WIDTH - index as f64 * SETTINGS_TAB_GAP,
            SETTINGS_TAB_TOP,
        ),
        NSSize::new(SETTINGS_TAB_WIDTH, SETTINGS_TAB_HEIGHT),
    )
}

fn notify_row_y(row: usize) -> f64 {
    NOTIFY_ROW_TOP + row as f64 * (NOTIFY_ROW_HEIGHT + NOTIFY_ROW_GAP)
}

/// Unit dropdown of row `row`, at the right of the row.
fn notify_popup_rect(row: usize) -> NSRect {
    let right = CALENDAR_WIDTH - GRID_X;
    NSRect::new(
        NSPoint::new(right - NOTIFY_POPUP_WIDTH, notify_row_y(row)),
        NSSize::new(NOTIFY_POPUP_WIDTH, NOTIFY_ROW_HEIGHT),
    )
}

/// Number field of row `row`, left of its dropdown.
fn notify_input_rect(row: usize) -> NSRect {
    let popup = notify_popup_rect(row);
    NSRect::new(
        NSPoint::new(
            popup.origin.x - NOTIFY_CONTROL_GAP - NOTIFY_INPUT_WIDTH,
            popup.origin.y,
        ),
        NSSize::new(NOTIFY_INPUT_WIDTH, NOTIFY_ROW_HEIGHT),
    )
}

fn notify_save_button() -> NSRect {
    NSRect::new(
        NSPoint::new(CALENDAR_WIDTH - GRID_X - NOTIFY_ACTION_WIDTH, NOTIFY_SAVE_TOP),
        NSSize::new(NOTIFY_ACTION_WIDTH, NOTIFY_ACTION_HEIGHT),
    )
}

/// Rect of font chip `index` (0..7) in the RTL 4-column grid: the first chip
/// is at the top right, the fourth at the top left, and so on.
fn font_chip(index: usize) -> NSRect {
    let grid_width = CALENDAR_WIDTH - 2.0 * GRID_X;
    let columns = FONT_CHIP_COLUMNS as f64;
    let chip_width = (grid_width - (columns - 1.0) * FONT_CHIP_GAP) / columns;
    let row = index / FONT_CHIP_COLUMNS;
    let column = index % FONT_CHIP_COLUMNS;
    let x = CALENDAR_WIDTH
        - GRID_X
        - chip_width
        - column as f64 * (chip_width + FONT_CHIP_GAP);
    let y = FONT_CHIP_TOP + row as f64 * (FONT_CHIP_HEIGHT + FONT_CHIP_GAP);
    NSRect::new(NSPoint::new(x, y), NSSize::new(chip_width, FONT_CHIP_HEIGHT))
}

fn size_minus_button() -> NSRect {
    NSRect::new(
        NSPoint::new(SIZE_MINUS_X, SIZE_BUTTON_TOP),
        NSSize::new(SIZE_BUTTON_SIZE, SIZE_BUTTON_SIZE),
    )
}

fn size_plus_button() -> NSRect {
    NSRect::new(
        NSPoint::new(SIZE_PLUS_X, SIZE_BUTTON_TOP),
        NSSize::new(SIZE_BUTTON_SIZE, SIZE_BUTTON_SIZE),
    )
}

fn size_value_box() -> NSRect {
    NSRect::new(
        NSPoint::new(SIZE_VALUE_X, SLIDER_CENTER_Y - SIZE_VALUE_HEIGHT / 2.0),
        NSSize::new(SIZE_VALUE_WIDTH, SIZE_VALUE_HEIGHT),
    )
}

/// Horizontal position of the slider thumb for a font size (smallest at the
/// left, largest at the right).
fn slider_thumb_x(size: u8) -> f64 {
    let size = size.clamp(fonts::FONT_SIZE_MIN, fonts::FONT_SIZE_MAX);
    let fraction = (size - fonts::FONT_SIZE_MIN) as f64
        / (fonts::FONT_SIZE_MAX - fonts::FONT_SIZE_MIN) as f64;
    SLIDER_X0 + fraction * (SLIDER_X1 - SLIDER_X0)
}

/// Font size nearest to a slider x position (rounded to whole points and
/// clamped to the supported range).
fn size_from_slider_x(x: f64) -> u8 {
    let fraction = ((x - SLIDER_X0) / (SLIDER_X1 - SLIDER_X0)).clamp(0.0, 1.0);
    let span = (fonts::FONT_SIZE_MAX - fonts::FONT_SIZE_MIN) as f64;
    fonts::FONT_SIZE_MIN + (fraction * span).round() as u8
}

/// Generous hit area around the thin slider track.
fn slider_hit_rect() -> NSRect {
    NSRect::new(
        NSPoint::new(SLIDER_X0 - 12.0, SLIDER_CENTER_Y - 22.0),
        NSSize::new(SLIDER_X1 - SLIDER_X0 + 24.0, 44.0),
    )
}

/// Rect of preview cell `index` (0 = rightmost) in the settings preview row.
fn preview_cell(index: usize) -> NSRect {
    let grid_width = CALENDAR_WIDTH - 2.0 * GRID_X;
    let count = PREVIEW_CELLS as f64;
    let width = (grid_width - (count - 1.0) * PREVIEW_GAP) / count;
    let x = CALENDAR_WIDTH - GRID_X - width - index as f64 * (width + PREVIEW_GAP);
    NSRect::new(NSPoint::new(x, PREVIEW_TOP), NSSize::new(width, PREVIEW_HEIGHT))
}

/// Ink height of a single line of text, used to keep large day numbers and
/// their sublines from colliding.
fn text_ink_height(text: &str, font: &Retained<NSFont>) -> f64 {
    TextLine::new(text, font, &rgb(0, 0, 0))
        .map(|line| line.ink_top - line.ink_bottom)
        .unwrap_or(0.0)
}

/// Vertical layout of the three rows inside a day cell, measured from the
/// cell's top edge in design points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CellTextLayout {
    day_center: f64,
    subline_center: f64,
    /// Only drawn in marked cells.
    dot_center: f64,
}

impl CellTextLayout {
    /// Lays out the day number, the Gregorian subline and (in a marked cell)
    /// the event dot from their measured ink.
    ///
    /// The ink heights are the tallest the cell can show (any Persian digit,
    /// any Gregorian month name, including the descender of `ژ`), and the
    /// remaining space of the cell is shared out by the `CELL_*_SHARE`
    /// proportions. Every row is centred on its own ink, matching how
    /// `draw_text` places it.
    fn new(ui: &UiFonts, marked: bool) -> Self {
        let (day_font, sub_font) = if marked {
            (&ui.today_day, &ui.today_subline)
        } else {
            (&ui.day, &ui.subline)
        };
        let day_h = max_digit_ink_height(day_font);
        let sub_h = max_subline_ink_height(sub_font);
        if marked {
            let free = (CELL_HEIGHT - day_h - sub_h - DOT_DIAMETER).max(0.0);
            let top = free * CELL_TOP_SHARE;
            let day_center = top + day_h / 2.0;
            let sub_top = top + day_h + free * CELL_DAY_GAP_SHARE;
            let subline_center = sub_top + sub_h / 2.0;
            let dot_top = sub_top + sub_h + free * CELL_DOT_GAP_SHARE;
            let dot_center = dot_top + DOT_DIAMETER / 2.0;
            Self {
                day_center,
                subline_center,
                dot_center,
            }
        } else {
            let free = (CELL_HEIGHT - day_h - sub_h).max(0.0);
            let top = free * CELL_UNMARKED_TOP_SHARE;
            let day_center = top + day_h / 2.0;
            let sub_top = top + day_h + free * CELL_UNMARKED_DAY_GAP_SHARE;
            let subline_center = sub_top + sub_h / 2.0;
            Self {
                day_center,
                subline_center,
                dot_center: subline_center,
            }
        }
    }

    /// Top edge of the day number's ink.
    #[cfg(test)]
    fn day_top(&self, ui: &UiFonts, marked: bool) -> f64 {
        let font = if marked { &ui.today_day } else { &ui.day };
        self.day_center - max_digit_ink_height(font) / 2.0
    }

    /// Top edge of the Gregorian subline's ink.
    #[cfg(test)]
    fn subline_top(&self, ui: &UiFonts, marked: bool) -> f64 {
        let font = if marked { &ui.today_subline } else { &ui.subline };
        self.subline_center - max_subline_ink_height(font) / 2.0
    }

    /// Bottom edge of the Gregorian subline's ink.
    #[cfg(test)]
    fn subline_bottom(&self, ui: &UiFonts, marked: bool) -> f64 {
        let font = if marked { &ui.today_subline } else { &ui.subline };
        self.subline_center + max_subline_ink_height(font) / 2.0
    }
}

/// Tallest ink among the ten Persian digits in `font`.
fn max_digit_ink_height(font: &Retained<NSFont>) -> f64 {
    (0..=9)
        .map(|digit| text_ink_height(&persian_num(digit), font))
        .fold(0.0, f64::max)
}

/// Tallest ink among the Gregorian short dates in `font` (the month names
/// include letters with descenders such as `ژ`).
fn max_subline_ink_height(font: &Retained<NSFont>) -> f64 {
    (1..=12)
        .map(|month| text_ink_height(&format_gregorian_short(month, 28), font))
        .fold(0.0, f64::max)
}

/// Ink width of a single line of text, used to size the controls row from
/// its labels and to wrap the occasions panel.
fn text_ink_width(text: &str, font: &Retained<NSFont>) -> f64 {
    TextLine::new(text, font, &rgb(0, 0, 0))
        .map(|line| line.ink_width())
        .unwrap_or(0.0)
}

/// Greedy word wrap for right-to-left Persian text: appends words while the
/// measured ink of the line fits `max_width`. A single word wider than
/// `max_width` is kept on its own line.
fn wrap_text(text: &str, font: &Retained<NSFont>, max_width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
            continue;
        }
        let candidate = format!("{current} {word}");
        if text_ink_width(&candidate, font) <= max_width {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Bullet drawn in front of a panel item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelBullet {
    Holiday,
    Religious,
    Other,
    /// The user's own note for the day.
    User,
}

impl PanelBullet {
    fn from_kind(kind: EventKind) -> Self {
        match kind {
            EventKind::Holiday => Self::Holiday,
            EventKind::Religious => Self::Religious,
            EventKind::Other => Self::Other,
        }
    }
}

/// One entry of the occasions panel: an optional colour bullet (none for the
/// "no occasions" message) and its wrapped lines.
struct PanelItem {
    bullet: Option<PanelBullet>,
    lines: Vec<String>,
}

/// Layout and wrapped text of the occasions panel for a selected day. All
/// coordinates are in design space (the CTM applies the zoom); `extra_height`
/// is how much taller the card becomes.
struct EventsPanel {
    divider_y: f64,
    header_center_y: f64,
    items_top_y: f64,
    item_line_height: f64,
    item_gap: f64,
    items: Vec<PanelItem>,
    event_count: usize,
    extra_height: f64,
}

impl EventsPanel {
    fn new(
        selected: JalaliDate,
        base_height: f64,
        ui: &UiFonts,
        scale: f64,
        user_records: &[UserEventRecord],
    ) -> Self {
        let divider_y = base_height - PANEL_DIVIDER_LIFT;
        let header_height = PANEL_HEADER_LINE * scale;
        let header_center_y = divider_y + PANEL_TOP_PAD + header_height / 2.0;
        let items_top_y =
            divider_y + PANEL_TOP_PAD + header_height + PANEL_HEADER_GAP * scale;
        let item_line_height = PANEL_ITEM_LINE * scale;
        let item_gap = PANEL_ITEM_GAP * scale;
        let max_text_width =
            CALENDAR_WIDTH - 2.0 * GRID_X - PANEL_TEXT_INDENT * scale;
        let events = events::events_on(selected.year, selected.month, selected.day);
        let event_count = events.len();
        // The user's own records come first, above the bundled occasions.
        let mut items: Vec<PanelItem> = user_records
            .iter()
            .map(|record| PanelItem {
                bullet: Some(PanelBullet::User),
                lines: wrap_text(&record_display(record), &ui.panel_item, max_text_width),
            })
            .collect();
        items.extend(events.iter().map(|event| PanelItem {
            bullet: Some(PanelBullet::from_kind(event.kind)),
            lines: wrap_text(event.title, &ui.panel_item, max_text_width),
        }));
        if items.is_empty() {
            items.push(PanelItem {
                bullet: None,
                lines: wrap_text(NO_EVENTS_TEXT, &ui.panel_item, max_text_width),
            });
        }
        let line_count: usize = items.iter().map(|item| item.lines.len().max(1)).sum();
        let items_height = line_count as f64 * item_line_height
            + items.len().saturating_sub(1) as f64 * item_gap;
        let design_height = items_top_y + items_height + PANEL_BOTTOM_PAD;
        Self {
            divider_y,
            header_center_y,
            items_top_y,
            item_line_height,
            item_gap,
            items,
            event_count,
            extra_height: design_height - base_height,
        }
    }
}

/// Horizontal layout of the calendar controls.
///
/// The settings button sits alone at the far left of the top row (next to the
/// title on the right). The month navigation (`ماه بعد`, `امروز`, the month
/// label and `ماه قبل`) forms a single centred group in the second row.
///
/// At or below the default font scale the buttons use the reference widths.
/// When the text is larger (a bigger chosen font size, or the same size
/// inside a zoomed-out card) the buttons and the month gap grow from the
/// measured label widths so labels, icons and the month never overlap; the
/// group stays centred on the card.
struct ControlsLayout {
    next: NSRect,
    today: NSRect,
    previous: NSRect,
    settings: NSRect,
    month_center_x: f64,
    next_chevron_x: f64,
    next_text_x: f64,
    today_text_x: f64,
    today_icon_x: f64,
    previous_text_x: f64,
    previous_chevron_x: f64,
    settings_text_x: f64,
}

impl ControlsLayout {
    fn new(ui: &UiFonts, month_text: &str, scale: f64) -> Self {
        let reference = scale <= 1.0001;
        let next_w = text_ink_width("ماه بعد", &ui.button);
        let today_w = text_ink_width("امروز", &ui.button);
        let previous_w = text_ink_width("ماه قبل", &ui.button);
        let settings_w = text_ink_width("تنظیمات", &ui.button);
        let month_w = text_ink_width(month_text, &ui.month);
        let gap_buttons = 8.0;
        let month_padding = 10.0;

        // `تنظیمات`: the label alone, centred in its button at the far left
        // of the top row.
        let settings_x = GRID_X;
        let settings_width = if reference {
            SETTINGS_BUTTON_WIDTH
        } else {
            settings_w + 32.0
        };
        let settings_rect = NSRect::new(
            NSPoint::new(settings_x, BUTTON_TOP),
            NSSize::new(settings_width, BUTTON_HEIGHT),
        );
        let settings_text_x = settings_x + settings_width / 2.0;

        // Navigation row: `ماه بعد`, `امروز`, the month label and `ماه قبل`,
        // centred as one group.
        let next_width = if reference {
            NEXT_BUTTON_WIDTH
        } else {
            22.0 + 13.0 + next_w + 18.0
        };
        let today_width = if reference {
            TODAY_BUTTON_WIDTH
        } else {
            14.0 + today_w + 12.0 + 11.0 + 18.0
        };
        let previous_width = if reference {
            PREVIOUS_BUTTON_WIDTH
        } else {
            14.0 + previous_w + 14.0 + 22.0
        };
        let total = next_width
            + gap_buttons
            + today_width
            + month_padding
            + month_w
            + month_padding
            + previous_width;
        let x0 = (CALENDAR_WIDTH - total) / 2.0;

        let next_rect = NSRect::new(
            NSPoint::new(x0, NAV_ROW_TOP),
            NSSize::new(next_width, BUTTON_HEIGHT),
        );
        let next_chevron_x = if reference { x0 + 23.8 } else { x0 + 22.0 };
        let next_text_x = if reference {
            x0 + 60.0
        } else {
            x0 + 22.0 + 13.0 + next_w / 2.0
        };

        let today_x = x0 + next_width + gap_buttons;
        let today_rect = NSRect::new(
            NSPoint::new(today_x, NAV_ROW_TOP),
            NSSize::new(today_width, BUTTON_HEIGHT),
        );
        let today_text_x = if reference {
            today_x + 29.0
        } else {
            today_x + 14.0 + today_w / 2.0
        };
        let today_icon_x = if reference {
            today_x + 59.2
        } else {
            today_x + 14.0 + today_w + 12.0 + 5.5
        };

        // Month label centred in the gap between `امروز` and `ماه قبل`.
        let month_center_x = today_x + today_width + month_padding + month_w / 2.0;

        let previous_x = today_x + today_width + month_padding + month_w + month_padding;
        let previous_rect = NSRect::new(
            NSPoint::new(previous_x, NAV_ROW_TOP),
            NSSize::new(previous_width, BUTTON_HEIGHT),
        );
        let previous_text_x = if reference {
            previous_x + 36.5
        } else {
            previous_x + 14.0 + previous_w / 2.0
        };
        let previous_chevron_x = if reference {
            previous_x + 74.93
        } else {
            previous_x + 14.0 + previous_w + 14.0 + 2.16
        };

        Self {
            next: next_rect,
            today: today_rect,
            previous: previous_rect,
            settings: settings_rect,
            month_center_x,
            next_chevron_x,
            next_text_x,
            today_text_x,
            today_icon_x,
            previous_text_x,
            previous_chevron_x,
            settings_text_x,
        }
    }

    fn right_edge(&self) -> f64 {
        self.settings.origin.x + self.settings.size.width
    }
}

/// Interactive geometry of the settings page and controls, exposed
/// crate-wide for the headless verification run so it does not duplicate the
/// layout constants.
pub(crate) mod probe {
    use super::*;

    pub(crate) fn settings_button_center() -> NSPoint {
        let ui = UiFonts::calendar(fonts::TextSettings::default(), 1.0);
        rect_center(ControlsLayout::new(&ui, "آذر ۱۴۰۵", 1.0).settings)
    }

    pub(crate) fn font_chip_center(index: usize) -> NSPoint {
        rect_center(font_chip(index))
    }

    pub(crate) fn back_center() -> NSPoint {
        rect_center(settings_back_button())
    }

    pub(crate) fn reset_center() -> NSPoint {
        rect_center(settings_reset_button())
    }

    pub(crate) fn minus_center() -> NSPoint {
        rect_center(size_minus_button())
    }

    pub(crate) fn plus_center() -> NSPoint {
        rect_center(size_plus_button())
    }

    pub(crate) fn slider_point(size: u8) -> NSPoint {
        NSPoint::new(slider_thumb_x(size), SLIDER_CENTER_Y)
    }

    /// Centre of the `ماه بعد` button for the default typography at 100% zoom.
    pub(crate) fn next_button_center() -> NSPoint {
        let ui = UiFonts::calendar(fonts::TextSettings::default(), 1.0);
        let layout = ControlsLayout::new(&ui, "آذر ۱۴۰۵", 1.0);
        rect_center(layout.next)
    }

    /// Centre of settings tab `index` (0 = ظاهر, 1 = اعلان‌ها).
    pub(crate) fn settings_tab_center(index: usize) -> NSPoint {
        rect_center(settings_tab_rect(index))
    }

    /// Centre of the notifications tab's save button.
    pub(crate) fn notify_save_center() -> NSPoint {
        rect_center(notify_save_button())
    }

    /// Centre of the grid cell of `day` in `month` (design coordinates, i.e.
    /// multiply by the zoom for view coordinates).
    pub(crate) fn day_cell_center(year: i32, month: u8, day: u8) -> NSPoint {
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        let offset = first_day_column(year, month) as i32;
        let index = offset + day as i32 - 1;
        let row = (index / 7) as u8;
        let column = (index % 7) as u8;
        rect_center(layout.cell(column, row))
    }
}

/// The day whose note is being edited in the footer editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditorState {
    date: JalaliDate,
}

/// Rows reserved for the record list: at least one, so an empty day still
/// shows its message.
fn event_list_rows(count: usize) -> usize {
    count.max(1)
}

fn event_list_height(count: usize) -> f64 {
    let rows = event_list_rows(count) as f64;
    rows * EVENT_ROW_HEIGHT + (rows - 1.0) * EVENT_ROW_GAP
}

/// Rect of record row `index` in the list.
fn event_row_rect(index: usize) -> NSRect {
    NSRect::new(
        NSPoint::new(
            GRID_X,
            EVENT_ROW_TOP + index as f64 * (EVENT_ROW_HEIGHT + EVENT_ROW_GAP),
        ),
        NSSize::new(CALENDAR_WIDTH - 2.0 * GRID_X, EVENT_ROW_HEIGHT),
    )
}

/// Delete `×` target at the left end of record row `index`.
fn event_row_delete_rect(index: usize) -> NSRect {
    let row = event_row_rect(index);
    NSRect::new(
        NSPoint::new(
            row.origin.x + EVENT_ROW_DELETE_INSET,
            row.origin.y + (EVENT_ROW_HEIGHT - EVENT_ROW_DELETE_SIZE) / 2.0,
        ),
        NSSize::new(EVENT_ROW_DELETE_SIZE, EVENT_ROW_DELETE_SIZE),
    )
}

fn event_input_top(count: usize) -> f64 {
    EVENT_ROW_TOP + event_list_height(count) + EVENT_INPUT_GAP
}

/// `افزودن` / `ثبت تغییر` button, left of the input line.
fn event_input_button(count: usize) -> NSRect {
    NSRect::new(
        NSPoint::new(GRID_X, event_input_top(count)),
        NSSize::new(EVENT_INPUT_BUTTON_WIDTH, EVENT_INPUT_HEIGHT),
    )
}

/// Native field for the optional clock time of the event (`HH:mm`), left of
/// the title field.
fn event_input_time_field(count: usize) -> NSRect {
    let button = event_input_button(count);
    NSRect::new(
        NSPoint::new(
            button.origin.x + button.size.width + EVENT_INPUT_BUTTON_GAP,
            button.origin.y,
        ),
        NSSize::new(EVENT_TIME_FIELD_WIDTH, EVENT_INPUT_HEIGHT),
    )
}

/// Native text field that adds a record or edits the selected one.
fn event_input_field(count: usize) -> NSRect {
    let time = event_input_time_field(count);
    let left = time.origin.x + time.size.width + EVENT_INPUT_BUTTON_GAP;
    NSRect::new(
        NSPoint::new(left, time.origin.y),
        NSSize::new(CALENDAR_WIDTH - GRID_X - left, EVENT_INPUT_HEIGHT),
    )
}

fn event_notify_top(count: usize) -> f64 {
    event_input_top(count) + EVENT_INPUT_HEIGHT + EVENT_NOTIFY_GAP
}

fn event_notify_popup_rect(count: usize) -> NSRect {
    let y = event_notify_top(count);
    NSRect::new(
        NSPoint::new(CALENDAR_WIDTH - GRID_X - EVENT_NOTIFY_POPUP_WIDTH, y),
        NSSize::new(EVENT_NOTIFY_POPUP_WIDTH, EVENT_INPUT_HEIGHT),
    )
}

fn event_notify_field_rect(count: usize) -> NSRect {
    let popup = event_notify_popup_rect(count);
    NSRect::new(
        NSPoint::new(popup.origin.x - EVENT_INPUT_BUTTON_GAP - EVENT_NOTIFY_FIELD_WIDTH, popup.origin.y),
        NSSize::new(EVENT_NOTIFY_FIELD_WIDTH, EVENT_INPUT_HEIGHT),
    )
}

fn event_actions_top(count: usize) -> f64 {
    event_notify_top(count) + EVENT_INPUT_HEIGHT + EVENT_ACTIONS_GAP
}

/// `ذخیره` button, at the right end of the action row.
fn event_save_button(count: usize) -> NSRect {
    NSRect::new(
        NSPoint::new(
            CALENDAR_WIDTH - GRID_X - EVENT_ACTION_WIDTH,
            event_actions_top(count),
        ),
        NSSize::new(EVENT_ACTION_WIDTH, EVENT_ACTION_HEIGHT),
    )
}

/// `لغو` button, left of `ذخیره`.
fn event_cancel_button(count: usize) -> NSRect {
    let save = event_save_button(count);
    NSRect::new(
        NSPoint::new(
            save.origin.x - EVENT_ACTION_GAP - EVENT_ACTION_WIDTH,
            save.origin.y,
        ),
        save.size,
    )
}

/// Height of the event page for `count` records.
fn event_page_height(count: usize) -> f64 {
    event_actions_top(count) + EVENT_ACTION_HEIGHT + EVENT_BOTTOM_PAD
}

/// Rect of the alarm banner, over the weekday strip.
fn alarm_banner_rect() -> NSRect {
    NSRect::new(
        NSPoint::new(GRID_X, ALARM_BANNER_TOP),
        NSSize::new(CALENDAR_WIDTH - 2.0 * GRID_X, ALARM_BANNER_HEIGHT),
    )
}

/// Jalali date stored under a `year-month-day` key.
fn date_from_key(key: &str) -> Option<JalaliDate> {
    let mut parts = key.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    JalaliDate::new(year, month, day)
}

/// Due alarms at `now` for `records` (keyed by `year-month-day`). Each
/// record uses its own lead time when set, otherwise `default_offset_minutes`
/// (the global notifications setting). Returns `(unique key, message)` pairs.
fn due_alarms(
    records: &[(String, Vec<UserEventRecord>)],
    default_offset_minutes: i64,
    now: chrono::NaiveDateTime,
) -> Vec<(String, String)> {
    let mut due = Vec::new();
    for (key, day) in records {
        let Some(date) = date_from_key(key) else {
            continue;
        };
        for record in day {
            let Some(at) = record.at.as_deref() else {
                continue;
            };
            let Some((hour, minute)) = parse_clock(at) else {
                continue;
            };
            let (gy, gm, gd) = date.to_gregorian();
            let Some(event_at) = chrono::NaiveDate::from_ymd_opt(gy, gm as u32, gd as u32)
                .and_then(|date| date.and_hms_opt(hour, minute, 0))
            else {
                continue;
            };
            let offset = record.notify_minutes.unwrap_or(default_offset_minutes).max(0);
            let alarm_at = event_at - chrono::Duration::minutes(offset);
            // Fire from the alarm time until the event time (inclusive of the
            // event minute) so a 30s refresh cadence cannot miss the window.
            if now < alarm_at || now > event_at + chrono::Duration::seconds(59) {
                continue;
            }
            due.push((
                format!("{key}|{at}|{offset}|{}", record.title),
                record_display(record),
            ));
        }
    }
    due
}

fn point_in_rect(point: NSPoint, rect: NSRect) -> bool {
    point.x >= rect.origin.x
        && point.x <= rect.origin.x + rect.size.width
        && point.y >= rect.origin.y
        && point.y <= rect.origin.y + rect.size.height
}

fn inset(rect: NSRect, dx: f64, dy: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.origin.x + dx, rect.origin.y + dy),
        NSSize::new(rect.size.width - 2.0 * dx, rect.size.height - 2.0 * dy),
    )
}

fn rect_center(rect: NSRect) -> NSPoint {
    NSPoint::new(
        rect.origin.x + rect.size.width / 2.0,
        rect.origin.y + rect.size.height / 2.0,
    )
}

/// Coerce a reference to an Objective-C object into `&AnyObject`.
fn as_any_object<T: objc2::Message + ?Sized>(object: &T) -> &AnyObject {
    // SAFETY: every `T: Message` is an Objective-C object pointer at runtime,
    // and `AnyObject` is a repr(C) opaque wrapper of the same pointer.
    unsafe { &*(object as *const T as *const AnyObject) }
}


/// Colours sampled from the reference design (sRGB).
struct Palette {
    card: Retained<NSColor>,
    card_border: Retained<NSColor>,
    cell: Retained<NSColor>,
    cell_hover: Retained<NSColor>,
    button_hover: Retained<NSColor>,
    bright: Retained<NSColor>,
    body: Retained<NSColor>,
    muted: Retained<NSColor>,
    dim: Retained<NSColor>,
    red: Retained<NSColor>,
    green: Retained<NSColor>,
    today_legend: Retained<NSColor>,
    today_text: Retained<NSColor>,
    white: Retained<NSColor>,
    grip: Retained<NSColor>,
    chip_selected: Retained<NSColor>,
    selection: Retained<NSColor>,
}

fn rgb(r: u8, g: u8, b: u8) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        r as f64 / 255.0,
        g as f64 / 255.0,
        b as f64 / 255.0,
        1.0,
    )
}

impl Palette {
    fn new() -> Self {
        Self {
            card: rgb(17, 19, 24),
            card_border: rgb(36, 38, 42),
            cell: rgb(22, 24, 29),
            cell_hover: rgb(28, 31, 37),
            button_hover: rgb(26, 29, 35),
            bright: rgb(240, 240, 240),
            body: rgb(157, 163, 174),
            muted: rgb(108, 114, 127),
            dim: rgb(57, 59, 65),
            red: rgb(221, 82, 76),
            green: rgb(106, 208, 157),
            today_legend: rgb(85, 182, 133),
            today_text: rgb(10, 10, 15),
            white: rgb(255, 255, 255),
            grip: rgb(52, 56, 64),
            chip_selected: rgb(21, 34, 30),
            selection: rgb(110, 155, 242),
        }
    }
}

/// Vazirmatn faces for every role in the popover.
struct UiFonts {
    title: Retained<NSFont>,
    subtitle: Retained<NSFont>,
    button: Retained<NSFont>,
    month: Retained<NSFont>,
    weekday: Retained<NSFont>,
    day: Retained<NSFont>,
    today_day: Retained<NSFont>,
    subline: Retained<NSFont>,
    today_subline: Retained<NSFont>,
    off_month: Retained<NSFont>,
    legend: Retained<NSFont>,
    panel_header: Retained<NSFont>,
    panel_item: Retained<NSFont>,
}

impl UiFonts {
    /// Calendar faces for the chosen family and size at geometry `zoom`.
    ///
    /// Font sizes are screen sizes: the design-space point size is divided by
    /// the zoom so the CTM scale brings it back to `role * size / 14` points
    /// on screen. Resizing the card therefore never changes the text size.
    fn calendar(settings: fonts::TextSettings, zoom: f64) -> Self {
        let font = |role: f64, weight: u16| type_font(settings, role, weight, zoom);
        Self {
            title: font(TYPE_PAGE_TITLE, fonts::SEMIBOLD),
            subtitle: font(TYPE_SUBTITLE, fonts::REGULAR),
            button: font(TYPE_BUTTON, fonts::MEDIUM),
            month: font(TYPE_SECTION, fonts::SEMIBOLD),
            weekday: font(TYPE_SUBTITLE, fonts::REGULAR),
            day: font(TYPE_DAY, fonts::REGULAR),
            today_day: font(TYPE_DAY, fonts::MEDIUM),
            subline: font(TYPE_SUBLINE, fonts::REGULAR),
            today_subline: font(TYPE_SUBLINE, fonts::REGULAR),
            off_month: font(TYPE_SECTION, fonts::REGULAR),
            legend: font(TYPE_SUBTITLE, fonts::REGULAR),
            panel_header: font(PANEL_HEADER_SIZE, fonts::SEMIBOLD),
            panel_item: font(PANEL_ITEM_SIZE, fonts::REGULAR),
        }
    }
}

/// Shared page-chrome faces (settings and event pages) built from the same
/// typography roles and the chosen font family and size as the calendar.
struct ChromeFonts {
    title: Retained<NSFont>,
    subtitle: Retained<NSFont>,
    button: Retained<NSFont>,
    section: Retained<NSFont>,
    caption: Retained<NSFont>,
    tick: Retained<NSFont>,
    value: Retained<NSFont>,
}

impl ChromeFonts {
    /// Chrome for the chosen settings. Sizes are screen sizes (like the
    /// calendar's typography), so zooming out never shrinks the text; the
    /// design-space CTM multiplies by `zoom`, which `type_font` divides out.
    fn for_settings(settings: fonts::TextSettings, zoom: f64) -> Self {
        let font = |role: f64, weight: u16| type_font(settings, role, weight, zoom);
        Self {
            title: font(TYPE_PAGE_TITLE, fonts::SEMIBOLD),
            subtitle: font(TYPE_SUBTITLE, fonts::REGULAR),
            button: font(TYPE_BUTTON, fonts::MEDIUM),
            section: font(TYPE_SECTION, fonts::SEMIBOLD),
            caption: font(TYPE_CAPTION, fonts::REGULAR),
            tick: font(TYPE_CAPTION, fonts::REGULAR),
            value: font(TYPE_VALUE, fonts::SEMIBOLD),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Center,
    Right,
    #[allow(dead_code)]
    Left,
}

/// A single shaped line of text plus its tight ink bounds.
///
/// Bounds are relative to the line origin with y pointing up (CoreText
/// convention). [`TextLine::draw`] converts them to the flipped view
/// coordinates used by the calendar.
struct TextLine {
    line: CFRetained<CTLine>,
    ink_left: f64,
    ink_right: f64,
    ink_top: f64,
    ink_bottom: f64,
}

impl TextLine {
    fn new(text: &str, font: &Retained<NSFont>, color: &Retained<NSColor>) -> Option<Self> {
        let style = NSMutableParagraphStyle::new();
        style.setAlignment(ALIGN_LEFT);
        style.setBaseWritingDirection(NSWritingDirection::RightToLeft);

        let font_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(font.clone()) };
        let color_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(color.clone()) };
        let style_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(style) };
        // SAFETY: these are immutable attribute-name constants exported by AppKit.
        let keys = unsafe {
            [
                objc2_app_kit::NSFontAttributeName,
                objc2_app_kit::NSForegroundColorAttributeName,
                objc2_app_kit::NSParagraphStyleAttributeName,
            ]
        };
        let objects = [font_object, color_object, style_object];
        let attributes = NSDictionary::from_retained_objects(&keys, &objects);

        let string = NSString::from_str(text);
        // SAFETY: the dictionary holds the documented NSAttributedString keys
        // and values.
        let attributed = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &string,
                Some(&attributes),
            )
        };
        // SAFETY: NSAttributedString is toll-free bridged to CFAttributedString.
        let cf: &CFAttributedString =
            unsafe { &*(Retained::as_ptr(&attributed) as *const CFAttributedString) };
        // SAFETY: `cf` is a valid attributed string for the duration of the call.
        let line = unsafe { CTLine::with_attributed_string(cf) };
        // SAFETY: `line` is a valid CTLine.
        let bounds: CGRect =
            unsafe { line.bounds_with_options(CTLineBoundsOptions::UseGlyphPathBounds) };
        let ink_left = bounds.origin.x;
        let ink_right = bounds.origin.x + bounds.size.width;
        let ink_bottom = bounds.origin.y;
        let ink_top = bounds.origin.y + bounds.size.height;
        if ink_right.partial_cmp(&ink_left) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        Some(Self {
            line,
            ink_left,
            ink_right,
            ink_top,
            ink_bottom,
        })
    }

    fn ink_width(&self) -> f64 {
        self.ink_right - self.ink_left
    }

    /// Draw the line with the centre of its ink at `center_y` (view
    /// coordinates, y down). `anchor_x` is where the ink's left edge, centre
    /// or right edge goes, depending on `align`.
    fn draw(&self, ctx: &CGContext, anchor_x: f64, center_y: f64, align: Align) {
        let x = match align {
            Align::Center => anchor_x - (self.ink_left + self.ink_right) / 2.0,
            Align::Right => anchor_x - self.ink_right,
            Align::Left => anchor_x - self.ink_left,
        };
        let baseline = center_y + (self.ink_top + self.ink_bottom) / 2.0;
        // The view is flipped (y grows downwards) while CoreText glyph
        // outlines are y-up, so the text matrix flips y around the baseline.
        // Without this the glyphs would be drawn upside down.
        let text_matrix = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        // SAFETY: `ctx` is the current drawing context and `self.line` is a
        // valid CTLine.
        unsafe {
            CGContext::set_text_matrix(Some(ctx), text_matrix);
            CGContext::set_text_position(Some(ctx), x, baseline);
            self.line.draw(ctx);
        }
    }
}

fn draw_text(
    ctx: &CGContext,
    text: &str,
    font: &Retained<NSFont>,
    color: &Retained<NSColor>,
    anchor_x: f64,
    center_y: f64,
    align: Align,
) {
    if let Some(line) = TextLine::new(text, font, color) {
        line.draw(ctx, anchor_x, center_y, align);
    }
}

fn fill_rounded(rect: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

/// Stroke a rounded rectangle with the stroke fully inside `rect`.
fn stroke_rounded_inside(rect: NSRect, radius: f64, width: f64, color: &NSColor) {
    let half = width / 2.0;
    let path_rect = inset(rect, half, half);
    let path_radius = (radius - half).max(0.0);
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        path_rect,
        path_radius,
        path_radius,
    );
    path.setLineWidth(width);
    color.setStroke();
    path.stroke();
}

fn fill_rect(rect: NSRect, color: &NSColor) {
    color.setFill();
    NSBezierPath::fillRect(rect);
}

fn fill_oval(center: NSPoint, diameter: f64, color: &NSColor) {
    let rect = NSRect::new(
        NSPoint::new(center.x - diameter / 2.0, center.y - diameter / 2.0),
        NSSize::new(diameter, diameter),
    );
    color.setFill();
    NSBezierPath::bezierPathWithOvalInRect(rect).fill();
}

/// A thin, 16pt-style chevron: 8.3pt wide and 8.8pt tall with a 0.9pt
/// round-capped stroke, matching the reference controls.
fn draw_chevron(center: NSPoint, pointing_right: bool, color: &NSColor) {
    let dx = if pointing_right { 2.16 } else { -2.16 };
    let dy = 4.37;
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(center.x - dx, center.y - dy));
    path.lineToPoint(NSPoint::new(center.x + dx, center.y));
    path.lineToPoint(NSPoint::new(center.x - dx, center.y + dy));
    path.setLineWidth(0.88);
    path.setLineCapStyle(NSLineCapStyle::Round);
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    color.setStroke();
    path.stroke();
}

/// Small `×` for deleting a record row.
fn draw_cross(center: NSPoint, color: &NSColor) {
    let arm = 3.5;
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(center.x - arm, center.y - arm));
    path.lineToPoint(NSPoint::new(center.x + arm, center.y + arm));
    path.moveToPoint(NSPoint::new(center.x - arm, center.y + arm));
    path.lineToPoint(NSPoint::new(center.x + arm, center.y - arm));
    path.setLineWidth(1.4);
    path.setLineCapStyle(NSLineCapStyle::Round);
    color.setStroke();
    path.stroke();
}

/// Convert Persian and Arabic-Indic digits to ASCII digits; every other
/// character passes through.
fn normalize_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '۰'..='۹' => char::from_u32(c as u32 - 0x06F0 + '0' as u32).unwrap_or(c),
            '٠'..='٩' => char::from_u32(c as u32 - 0x0660 + '0' as u32).unwrap_or(c),
            c => c,
        })
        .collect()
}

/// Parse a typed clock time into `HH:mm` (24-hour): accepts Persian or
/// Arabic digits, `H`, `H:M` and `H:MM`. `None` means invalid text, while
/// `Some(None)` is the empty text ("no time").
fn parse_event_time(text: &str) -> Option<Option<String>> {
    let text = normalize_digits(text.trim());
    if text.is_empty() {
        return Some(None);
    }
    let (hour, minute) = match text.split_once(':') {
        Some((hour, minute)) => (hour, minute),
        None => (text.as_str(), "0"),
    };
    if hour.is_empty()
        || minute.is_empty()
        || !hour.chars().all(|c| c.is_ascii_digit())
        || !minute.chars().all(|c| c.is_ascii_digit())
        || hour.len() > 2
        || minute.len() > 2
    {
        return None;
    }
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(Some(format!("{hour:02}:{minute:02}")))
}

/// Parse a stored `HH:mm` clock into its hour and minute.
fn parse_clock(text: &str) -> Option<(u32, u32)> {
    let (hour, minute) = text.split_once(':')?;
    Some((hour.parse().ok()?, minute.parse().ok()?))
}

/// Persian digits for a stored `HH:mm` clock, e.g. `14:05` → `۱۴:۰۵`.
fn persian_clock(time: &str) -> String {
    time.chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32(0x06F0 + (c as u32 - '0' as u32)).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// Title and optional event clock on one line, e.g. `سالگرد ازدواج، ساعت ۱۸:۳۰`.
/// The automatic creation time is kept in storage but not shown in the UI.
fn record_display(record: &UserEventRecord) -> String {
    let mut out = record.title.clone();
    if let Some(at) = record.at.as_deref() {
        out.push_str("، ساعت ");
        out.push_str(&persian_clock(at));
    }
    out
}

/// Shorten `text` with an ellipsis until its ink fits `max_width`.
fn truncate_to_width(text: &str, font: &Retained<NSFont>, max_width: f64) -> String {
    if text_ink_width(text, font) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for end in (1..chars.len()).rev() {
        let candidate: String = chars[..end].iter().collect::<String>() + "…";
        if text_ink_width(&candidate, font) <= max_width {
            return candidate;
        }
    }
    "…".to_string()
}

/// The "today" target icon: a 9.5pt ring with a 1pt stroke and a small
/// 3.3pt ring in the middle (the reference icon has a hollow centre).
fn draw_target_icon(center: NSPoint, color: &NSColor) {
    let outer_radius = 5.05;
    let outer = NSRect::new(
        NSPoint::new(center.x - outer_radius, center.y - outer_radius),
        NSSize::new(outer_radius * 2.0, outer_radius * 2.0),
    );
    let outer_path = NSBezierPath::bezierPathWithOvalInRect(outer);
    outer_path.setLineWidth(1.0);
    color.setStroke();
    outer_path.stroke();

    let inner_radius = 1.66;
    let inner = NSRect::new(
        NSPoint::new(center.x - inner_radius, center.y - inner_radius),
        NSSize::new(inner_radius * 2.0, inner_radius * 2.0),
    );
    let inner_path = NSBezierPath::bezierPathWithOvalInRect(inner);
    inner_path.setLineWidth(0.85);
    inner_path.stroke();
}

/// Plus or minus glyph for the font size stepper buttons.
fn draw_plus_minus(center: NSPoint, plus: bool, color: &NSColor) {
    let half = 5.0;
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(center.x - half, center.y));
    path.lineToPoint(NSPoint::new(center.x + half, center.y));
    if plus {
        path.moveToPoint(NSPoint::new(center.x, center.y - half));
        path.lineToPoint(NSPoint::new(center.x, center.y + half));
    }
    path.setLineWidth(1.6);
    path.setLineCapStyle(NSLineCapStyle::Round);
    color.setStroke();
    path.stroke();
}

/// Check mark drawn inside a selected font chip's green badge.
fn draw_check_mark(center: NSPoint, color: &NSColor) {
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(center.x - 3.4, center.y + 0.2));
    path.lineToPoint(NSPoint::new(center.x - 0.9, center.y + 2.7));
    path.lineToPoint(NSPoint::new(center.x + 3.6, center.y - 2.8));
    path.setLineWidth(1.5);
    path.setLineCapStyle(NSLineCapStyle::Round);
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    color.setStroke();
    path.stroke();
}

/// Called with the new content size whenever the displayed month needs a
/// different number of week rows or the user changes the zoom.
type ResizeCallback = Rc<dyn Fn(NSSize)>;

/// Which part of the bottom edge started a resize drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeZone {
    Bottom,
    Left,
    Right,
}

/// State captured when a resize drag starts. Screen coordinates are used so
/// the moving popover window does not contaminate the drag delta.
#[derive(Clone, Copy, Debug)]
struct ResizeDrag {
    zone: ResizeZone,
    start_scale: f64,
    start_screen: NSPoint,
    design_height: f64,
}

fn clamp_zoom(zoom: f64, max: f64) -> f64 {
    if !zoom.is_finite() {
        return 1.0;
    }
    zoom.clamp(MIN_ZOOM, max.max(MIN_ZOOM))
}

/// New zoom after dragging the bottom edge `dy` screen points (positive is
/// up): dragging down makes the card bigger.
fn scale_from_vertical_drag(start: f64, dy: f64, design_height: f64) -> f64 {
    clamp_zoom(start - dy / design_height, MAX_ZOOM)
}

/// New zoom after dragging a bottom corner `dx` screen points (positive is
/// right). The left corner mirrors the horizontal direction.
fn scale_from_horizontal_drag(start: f64, dx: f64, zone: ResizeZone) -> f64 {
    let delta = match zone {
        ResizeZone::Right => dx,
        ResizeZone::Left => -dx,
        ResizeZone::Bottom => 0.0,
    };
    clamp_zoom(start + delta / CALENDAR_WIDTH, MAX_ZOOM)
}

/// The zoom chosen on a previous launch, clamped to the supported range.
fn stored_zoom() -> f64 {
    let defaults = NSUserDefaults::standardUserDefaults();
    let value = defaults.doubleForKey(&NSString::from_str(ZOOM_DEFAULTS_KEY));
    if value > 0.0 {
        clamp_zoom(value, MAX_ZOOM)
    } else {
        1.0
    }
}

pub struct CalendarViewIvars {
    state: Cell<CalendarState>,
    hover: Cell<Option<Hit>>,
    zoom: Cell<f64>,
    resize_drag: Cell<Option<ResizeDrag>>,
    page: Cell<Page>,
    settings: Cell<fonts::TextSettings>,
    slider_drag: Cell<bool>,
    selected: Cell<Option<JalaliDate>>,
    on_resize: RefCell<Option<ResizeCallback>>,
    /// Selected tab of the settings page.
    settings_tab: Cell<SettingsTab>,
    /// Native unit dropdowns and number fields of the notifications tab.
    notify_popups: [Retained<NSPopUpButton>; 3],
    notify_fields: [Retained<NSTextField>; 3],
    /// The user's own notes, keyed by day.
    user_events: UserEvents,
    /// Lead time before an event shown as an alarm.
    notify: Cell<NotifySettings>,
    /// Messages of the alarm banner (empty when no alarm is shown).
    alarm: RefCell<Vec<String>>,
    /// Alarms already shown in this session, so each one fires once.
    fired_alarms: RefCell<BTreeSet<String>>,
    /// Day whose note is being edited, when the footer editor is open.
    editor: Cell<Option<EditorState>>,
    /// Draft records of the event page, edited until they are saved.
    event_draft: RefCell<Vec<UserEventRecord>>,
    /// Index of the draft record loaded into the input field, if any.
    editing_index: Cell<Option<usize>>,
    /// Native input fields of the event page (title and optional clock time,
    /// hidden while not editing).
    event_field: Retained<NSTextField>,
    event_time_field: Retained<NSTextField>,
    /// Per-event alarm lead time (unit + value); "پیش‌فرض" means use the
    /// global notifications setting.
    event_notify_popup: Retained<NSPopUpButton>,
    event_notify_field: Retained<NSTextField>,
    /// Delegate that turns Escape in the field into a cancel.
    event_field_delegate: RefCell<Option<Retained<EventFieldDelegate>>>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements that this class breaks,
    // and all UI access happens on the main thread.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CalendarViewIvars]
    pub struct CalendarView;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for CalendarView {}

    impl CalendarView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            // Top-left origin makes the layout maths read naturally.
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            // The popover is borderless; accept the first click so selecting a
            // day works without an extra focus click.
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            self.draw();
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            if self.page() == Page::Calendar {
                if let Some(zone) = self.resize_zone(point) {
                    let start_screen = self
                        .window()
                        .map(|window| window.convertPointToScreen(event.locationInWindow()))
                        .unwrap_or(point);
                    self.ivars().resize_drag.set(Some(ResizeDrag {
                        zone,
                        start_scale: self.zoom(),
                        start_screen,
                        design_height: self.design_height(),
                    }));
                    return;
                }
            }
            match self.hit_test(point) {
                Some(Hit::Previous) | Some(Hit::Leading) => self.shift_month(-1),
                Some(Hit::Next) | Some(Hit::Trailing) => self.shift_month(1),
                Some(Hit::Today) => self.reset_to_today(),
                Some(Hit::Day(day)) => self.toggle_selection(day),
                Some(Hit::Settings) => self.show_settings(),
                Some(Hit::Back) => self.show_calendar(),
                Some(Hit::Reset) => self.reset_settings(),
                Some(Hit::Font(choice)) => self.set_font_choice(choice),
                Some(Hit::SizeMinus) => self.step_font_size(-1),
                Some(Hit::SizePlus) => self.step_font_size(1),
                Some(Hit::Slider) => {
                    self.ivars().slider_drag.set(true);
                    let zoom = self.zoom();
                    self.apply_slider_point(NSPoint::new(point.x / zoom, point.y / zoom));
                }
                Some(Hit::EventAdd) => self.commit_event_input(),
                Some(Hit::EventRow(index)) => self.edit_event_row(index),
                Some(Hit::EventRowDelete(index)) => self.delete_event_row(index),
                Some(Hit::EventSave) => self.save_event_editor(),
                Some(Hit::EventCancel) => self.cancel_event_editor(),
                Some(Hit::UserEvent) => {
                    if let Some(date) = self.ivars().selected.get() {
                        self.open_event_editor(date);
                    }
                }
                Some(Hit::DismissAlarm) => self.dismiss_alarm(),
                Some(Hit::TabAppearance) => self.set_settings_tab(SettingsTab::Appearance),
                Some(Hit::TabNotifications) => self.set_settings_tab(SettingsTab::Notifications),
                Some(Hit::NotifySave) => self.save_notify_settings(),
                None => {}
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            if self.ivars().slider_drag.get() {
                let zoom = self.zoom();
                self.apply_slider_point(NSPoint::new(point.x / zoom, point.y / zoom));
                return;
            }
            let Some(drag) = self.ivars().resize_drag.get() else {
                return;
            };
            let Some(window) = self.window() else {
                return;
            };
            let current = window.convertPointToScreen(event.locationInWindow());
            let dx = current.x - drag.start_screen.x;
            let dy = current.y - drag.start_screen.y;
            let zoom = match drag.zone {
                ResizeZone::Bottom => {
                    scale_from_vertical_drag(drag.start_scale, dy, drag.design_height)
                }
                ResizeZone::Left | ResizeZone::Right => {
                    scale_from_horizontal_drag(drag.start_scale, dx, drag.zone)
                }
            };
            self.set_zoom(zoom);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            if self.ivars().resize_drag.take().is_some() {
                self.save_zoom();
            }
            if self.ivars().slider_drag.take() {
                self.ivars().settings.get().save();
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            if self.page() != Page::Calendar {
                return;
            }
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let Some(date) = self.day_at(point) else {
                return;
            };
            // A note being written is committed before switching days.
            if self.ivars().editor.get().is_some() {
                self.save_event_editor();
            }
            self.open_event_editor(date);
        }

        /// Action of the input field: Enter adds or updates a record.
        #[unsafe(method(commitEventInput:))]
        fn commit_event_input_action(&self, _sender: Option<&AnyObject>) {
            self.commit_event_input();
        }

        #[unsafe(method(resetCursorRects))]
        // The replacement `frameResizeCursorFromPosition:inDirections:` is
        // macOS 15+, while the app supports macOS 11+.
        #[allow(deprecated)]
        fn reset_cursor_rects(&self) {
            if self.page() != Page::Calendar {
                return;
            }
            let size = self.bounds().size;
            let y = size.height - RESIZE_BAND_HEIGHT;
            if y < 0.0 {
                return;
            }
            let up_down = NSCursor::resizeUpDownCursor();
            let left_right = NSCursor::resizeLeftRightCursor();
            let middle = (size.width - 2.0 * RESIZE_CORNER_WIDTH).max(0.0);
            self.addCursorRect_cursor(
                NSRect::new(
                    NSPoint::new(RESIZE_CORNER_WIDTH, y),
                    NSSize::new(middle, RESIZE_BAND_HEIGHT),
                ),
                &up_down,
            );
            self.addCursorRect_cursor(
                NSRect::new(
                    NSPoint::new(0.0, y),
                    NSSize::new(RESIZE_CORNER_WIDTH, RESIZE_BAND_HEIGHT),
                ),
                &left_right,
            );
            self.addCursorRect_cursor(
                NSRect::new(
                    NSPoint::new(size.width - RESIZE_CORNER_WIDTH, y),
                    NSSize::new(RESIZE_CORNER_WIDTH, RESIZE_BAND_HEIGHT),
                ),
                &left_right,
            );
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let hit = self.hit_test(point);
            if hit != self.ivars().hover.get() {
                self.ivars().hover.set(hit);
                self.update_tooltip(hit);
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            if self.ivars().hover.get().is_some() {
                self.ivars().hover.set(None);
                self.update_tooltip(None);
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            if let Some(window) = self.window() {
                window.setAcceptsMouseMovedEvents(true);
            }
        }
    }
);

struct EventFieldDelegateIvars {
    view: Weak<CalendarView>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this delegate only
    // acts on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = EventFieldDelegateIvars]
    struct EventFieldDelegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for EventFieldDelegate {}

    // SAFETY: NSControlTextEditingDelegate has no safety requirements.
    unsafe impl NSControlTextEditingDelegate for EventFieldDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn control_text_view_do_command_by_selector(
            &self,
            _control: &NSControl,
            _text_view: &NSTextView,
            command_selector: Sel,
        ) -> objc2::runtime::Bool {
            // Escape leaves the event page.
            if command_selector == sel!(cancelOperation:) {
                if let Some(view) = self.ivars().view.load() {
                    view.cancel_event_editor();
                }
                return true.into();
            }
            false.into()
        }
    }

    // SAFETY: NSTextFieldDelegate has no safety requirements.
    unsafe impl NSTextFieldDelegate for EventFieldDelegate {}
);

impl EventFieldDelegate {
    fn new(mtm: MainThreadMarker, view: &CalendarView) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(EventFieldDelegateIvars {
            view: Weak::from(view),
        });
        // SAFETY: `init` is NSObject's designated initialiser.
        unsafe { msg_send![super(this), init] }
    }
}

impl CalendarView {
    pub fn new(mtm: MainThreadMarker, today: JalaliDate) -> Retained<Self> {
        let state = CalendarState::new(today);
        let zoom = stored_zoom();
        let frame = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(
                CALENDAR_WIDTH * zoom,
                height_for_rows(state.rows()) * zoom,
            ),
        );
        let event_field = NSTextField::new(mtm);
        let event_time_field = NSTextField::new(mtm);
        let event_notify_popup = NSPopUpButton::new(mtm);
        let event_notify_field = NSTextField::new(mtm);
        let notify_popups = [
            NSPopUpButton::new(mtm),
            NSPopUpButton::new(mtm),
            NSPopUpButton::new(mtm),
        ];
        let notify_fields = [
            NSTextField::new(mtm),
            NSTextField::new(mtm),
            NSTextField::new(mtm),
        ];
        let this = Self::alloc(mtm).set_ivars(CalendarViewIvars {
            state: Cell::new(state),
            hover: Cell::new(None),
            zoom: Cell::new(zoom),
            resize_drag: Cell::new(None),
            page: Cell::new(Page::Calendar),
            settings: Cell::new(fonts::TextSettings::load()),
            slider_drag: Cell::new(false),
            selected: Cell::new(None),
            on_resize: RefCell::new(None),
            settings_tab: Cell::new(SettingsTab::Appearance),
            notify_popups,
            notify_fields,
            user_events: UserEvents::load(),
            notify: Cell::new(NotifySettings::load()),
            alarm: RefCell::new(Vec::new()),
            fired_alarms: RefCell::new(BTreeSet::new()),
            editor: Cell::new(None),
            event_draft: RefCell::new(Vec::new()),
            editing_index: Cell::new(None),
            event_field,
            event_time_field,
            event_notify_popup,
            event_notify_field,
            event_field_delegate: RefCell::new(None),
        });
        // SAFETY: `initWithFrame:` is NSView's designated initialiser and our
        // ivars are already installed.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the tracking area is not retained by AppKit, and the view
        // outlives it (it is owned by the same popover).
        let owner: &AnyObject = unsafe { &*(Retained::as_ptr(&view) as *const AnyObject) };
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                mtm.alloc::<NSTrackingArea>(),
                view.bounds(),
                options,
                Some(owner),
                None,
            )
        };
        view.addTrackingArea(&area);
        view.setup_event_field(mtm);
        view.setup_notify_controls();
        view
    }

    /// Number of week rows the displayed month needs (5 or 6).
    pub fn rows(&self) -> u8 {
        self.ivars().state.get().rows()
    }

    /// Current zoom (1.0 = the reference design size).
    pub fn zoom(&self) -> f64 {
        self.ivars().zoom.get()
    }

    /// Size the popover content should have. Every page keeps the calendar's
    /// current width: the settings page follows the zoom too, so opening it
    /// never changes the popover width; the calendar height also follows the
    /// row count and the occasions panel.
    pub fn content_size(&self) -> NSSize {
        match self.page() {
            Page::Settings => NSSize::new(
                CALENDAR_WIDTH * self.zoom(),
                SETTINGS_HEIGHT * self.zoom(),
            ),
            // The event page is part of the calendar card: it follows the
            // current zoom so its width matches the calendar's.
            Page::EventEditor => NSSize::new(
                CALENDAR_WIDTH * self.zoom(),
                event_page_height(self.draft_len()) * self.zoom(),
            ),
            Page::Calendar => NSSize::new(
                CALENDAR_WIDTH * self.zoom(),
                self.design_height() * self.zoom(),
            ),
        }
    }

    /// Design-space height of the calendar card at the current zoom's absence
    /// (i.e. at 100%): the week grid, footer and, when a day is selected, the
    /// occasions panel below the legend.
    fn design_height(&self) -> f64 {
        let base = height_for_rows(self.rows());
        let Some(selected) = self.ivars().selected.get() else {
            return base;
        };
        let settings = self.ivars().settings.get();
        let zoom = self.zoom();
        let ui = UiFonts::calendar(settings, zoom);
        let records = self.ivars().user_events.get(selected);
        let panel = EventsPanel::new(
            selected,
            base,
            &ui,
            font_scale(settings, zoom),
            &records,
        );
        base + panel.extra_height
    }

    /// The day whose occasions panel is open, if any.
    pub fn selected_date(&self) -> Option<JalaliDate> {
        self.ivars().selected.get()
    }

    /// Whether the settings page is currently displayed.
    pub fn is_showing_settings(&self) -> bool {
        self.page() == Page::Settings
    }

    /// Current font family and size chosen by the user.
    pub fn text_settings(&self) -> fonts::TextSettings {
        self.ivars().settings.get()
    }

    /// Apply and persist font family/size (size is clamped to 10..=22).
    pub fn set_text_settings(&self, settings: fonts::TextSettings) {
        let settings = settings.clamped();
        self.ivars().settings.set(settings);
        settings.save();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Switch the settings page between its appearance and notifications
    /// tabs.
    fn set_settings_tab(&self, tab: SettingsTab) {
        if self.ivars().settings_tab.get() == tab {
            return;
        }
        self.ivars().settings_tab.set(tab);
        self.refresh_notify_controls();
        self.setNeedsDisplay(true);
    }

    /// Open the settings page (resizes the popover to the fixed page size).
    pub fn show_settings(&self) {
        if self.page() == Page::Settings {
            return;
        }
        self.cancel_event_editor();
        self.ivars().page.set(Page::Settings);
        self.ivars().settings_tab.set(SettingsTab::Appearance);
        self.ivars().resize_drag.set(None);
        self.ivars().slider_drag.set(false);
        self.after_page_change();
        self.refresh_notify_controls();
    }

    /// Return from the settings page to the calendar at the current zoom.
    pub fn show_calendar(&self) {
        if self.page() == Page::Calendar {
            return;
        }
        self.ivars().page.set(Page::Calendar);
        self.ivars().slider_drag.set(false);
        self.after_page_change();
        self.refresh_notify_controls();
    }

    /// Change the zoom (clamped to the supported range and the visible
    /// screen). The popover is resized through the callback.
    pub fn set_zoom(&self, zoom: f64) {
        let zoom = clamp_zoom(zoom, self.max_zoom());
        if (self.ivars().zoom.get() - zoom).abs() < 0.0001 {
            return;
        }
        self.ivars().zoom.set(zoom);
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Install the callback invoked with the new content size whenever the
    /// row count or the zoom changes.
    pub fn set_on_resize(&self, callback: ResizeCallback) {
        *self.ivars().on_resize.borrow_mut() = Some(callback);
    }

    /// Feed a synthetic press/drag/release sequence through the same mouse
    /// handlers AppKit uses (verification mode only).
    pub fn simulate_drag(&self, down: &NSEvent, drag: &NSEvent, up: &NSEvent) {
        // SAFETY: `mouseDown:`, `mouseDragged:` and `mouseUp:` are implemented
        // on CalendarView in the `define_class!` block above.
        unsafe {
            let _: () = msg_send![self, mouseDown: down];
            let _: () = msg_send![self, mouseDragged: drag];
            let _: () = msg_send![self, mouseUp: up];
        }
    }

    /// Feed a synthetic click through the same mouse handlers AppKit uses
    /// (verification mode only).
    pub fn simulate_click(&self, down: &NSEvent, up: &NSEvent) {
        // SAFETY: `mouseDown:` and `mouseUp:` are implemented on CalendarView
        // in the `define_class!` block above.
        unsafe {
            let _: () = msg_send![self, mouseDown: down];
            let _: () = msg_send![self, mouseUp: up];
        }
    }

    /// Centre of the settings button in view coordinates for the
    /// currently displayed month, font settings and zoom (verification mode
    /// only).
    pub fn settings_button_center_in_view(&self) -> NSPoint {
        let state = self.ivars().state.get();
        let settings = self.ivars().settings.get();
        let zoom = self.zoom();
        let scale = settings.size as f64 / fonts::FONT_SIZE_DEFAULT as f64 / zoom.max(0.1);
        let ui = UiFonts::calendar(settings, zoom);
        let month_text = format_month_header(state.display_year, state.display_month);
        let center = rect_center(ControlsLayout::new(&ui, &month_text, scale).settings);
        NSPoint::new(center.x * zoom, center.y * zoom)
    }

    /// Synthesize a click at a view-space point (top-left origin, already
    /// including zoom) and feed it through the real mouse handlers
    /// (verification mode only).
    pub fn simulate_click_at(&self, point: NSPoint) {
        let Some(window) = self.window() else {
            return;
        };
        let window_point = self.convertPoint_toView(point, None);
        let make = |kind: NSEventType| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                window_point,
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                0.0,
            )
        };
        if let (Some(down), Some(up)) = (
            make(NSEventType::LeftMouseDown),
            make(NSEventType::LeftMouseUp),
        ) {
            self.simulate_click(&down, &up);
        }
    }

    /// Configure the event page's input fields once the view exists: dark
    /// look, RTL alignment, Enter action and the delegate that cancels on
    /// Escape.
    fn setup_event_field(&self, mtm: MainThreadMarker) {
        let configure = |field: &NSTextField, placeholder: &str| {
            field.setHidden(true);
            field.setEditable(true);
            field.setSelectable(true);
            field.setBezeled(true);
            field.setDrawsBackground(true);
            field.setAlignment(NSTextAlignment::Right);
            field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
            // Follow the card's dark look even when the system is in light mode.
            // SAFETY: appearance name constants are immutable AppKit statics.
            if let Some(dark) = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) } {
                field.setAppearance(Some(&dark));
            }
            // SAFETY: `commitEventInput:` is implemented on CalendarView, and
            // the view outlives the fields it owns.
            unsafe {
                field.setTarget(Some(as_any_object(self)));
                field.setAction(Some(sel!(commitEventInput:)));
            }
        };
        configure(&self.ivars().event_field, "عنوان رویداد");
        configure(&self.ivars().event_time_field, "۱۸:۳۰");
        self.addSubview(&self.ivars().event_field);
        self.addSubview(&self.ivars().event_time_field);

        // Per-event notification lead time: popup (default/unit) + number.
        let popup = &self.ivars().event_notify_popup;
        popup.setHidden(true);
        popup.addItemWithTitle(&NSString::from_str("پیش‌فرض"));
        for unit in crate::notify::NotifyUnit::ALL {
            popup.addItemWithTitle(&NSString::from_str(unit.label()));
        }
        popup.selectItemAtIndex(0);
        if let Some(dark) = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) } {
            popup.setAppearance(Some(&dark));
        }
        self.addSubview(popup);

        let nfield = &self.ivars().event_notify_field;
        nfield.setHidden(true);
        nfield.setEditable(true);
        nfield.setSelectable(true);
        nfield.setBezeled(true);
        nfield.setDrawsBackground(true);
        nfield.setAlignment(NSTextAlignment::Right);
        nfield.setPlaceholderString(Some(&NSString::from_str("۰")));
        if let Some(dark) = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) } {
            nfield.setAppearance(Some(&dark));
        }
        unsafe {
            nfield.setTarget(Some(as_any_object(self)));
            nfield.setAction(Some(sel!(commitEventInput:)));
        }
        self.addSubview(nfield);

        let delegate = EventFieldDelegate::new(mtm, self);
        // SAFETY: the delegate is kept alive in the view's ivars and
        // implements NSTextFieldDelegate.
        unsafe {
            self.ivars()
                .event_field
                .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            self.ivars()
                .event_time_field
                .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            self.ivars()
                .event_notify_field
                .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        *self.ivars().event_field_delegate.borrow_mut() = Some(delegate);
    }

    /// Configure the notifications tab's native controls (hidden until the
    /// tab is shown).
    fn setup_notify_controls(&self) {
        let settings = self.ivars().notify.get();
        for row in 0..3 {
            let popup = &self.ivars().notify_popups[row];
            popup.setFrame(notify_popup_rect(row));
            for unit in crate::notify::NotifyUnit::ALL {
                popup.addItemWithTitle(&NSString::from_str(unit.label()));
            }
            popup.selectItemAtIndex(
                crate::notify::NotifyUnit::ALL
                    .iter()
                    .position(|unit| *unit == settings.rows[row].0)
                    .unwrap_or(0) as isize,
            );
            popup.setHidden(true);
            self.addSubview(popup);

            let field = &self.ivars().notify_fields[row];
            field.setFrame(notify_input_rect(row));
            field.setEditable(true);
            field.setSelectable(true);
            field.setBezeled(true);
            field.setDrawsBackground(true);
            field.setAlignment(NSTextAlignment::Right);
            field.setPlaceholderString(Some(&NSString::from_str("۰")));
            // SAFETY: appearance name constants are immutable AppKit statics.
            if let Some(dark) =
                unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) }
            {
                field.setAppearance(Some(&dark));
            }
            field.setHidden(true);
            self.addSubview(field);
        }
    }

    /// Scale the native notification controls to the current zoom (the page
    /// keeps the calendar width, so the settings chrome follows it).
    fn layout_notify_controls(&self) {
        let zoom = self.zoom();
        let settings = self.ivars().settings.get();
        let control_font = type_screen_font(settings, TYPE_BODY, fonts::MEDIUM);
        for row in 0..3 {
            let popup = &self.ivars().notify_popups[row];
            let rect = notify_popup_rect(row);
            popup.setFrame(NSRect::new(
                NSPoint::new(rect.origin.x * zoom, rect.origin.y * zoom),
                NSSize::new(rect.size.width * zoom, rect.size.height * zoom),
            ));
            popup.setFont(Some(&control_font));
            let field = &self.ivars().notify_fields[row];
            let rect = notify_input_rect(row);
            field.setFrame(NSRect::new(
                NSPoint::new(rect.origin.x * zoom, rect.origin.y * zoom),
                NSSize::new(rect.size.width * zoom, rect.size.height * zoom),
            ));
            field.setFont(Some(&control_font));
        }
    }

    /// Show the native notification controls only on the notifications tab
    /// and keep their values in step with the saved lead time.
    fn refresh_notify_controls(&self) {
        let settings = self.ivars().notify.get();
        let show = self.page() == Page::Settings
            && self.ivars().settings_tab.get() == SettingsTab::Notifications;
        for row in 0..3 {
            let (unit, value) = settings.rows[row];
            let popup = &self.ivars().notify_popups[row];
            popup.selectItemAtIndex(
                crate::notify::NotifyUnit::ALL
                    .iter()
                    .position(|candidate| *candidate == unit)
                    .unwrap_or(0) as isize,
            );
            popup.setHidden(!show);
            let field = &self.ivars().notify_fields[row];
            field.setStringValue(&NSString::from_str(&value.to_string()));
            field.setHidden(!show);
        }
    }

    /// Read the dropdowns and number fields, convert typed Persian digits to
    /// English, clamp each value to its unit and persist the lead time.
    fn save_notify_settings(&self) {
        let mut rows = [(crate::notify::NotifyUnit::Days, 0u32); 3];
        for (row, slot) in rows.iter_mut().enumerate() {
            let index = self.ivars().notify_popups[row].indexOfSelectedItem().max(0) as usize;
            let unit = crate::notify::NotifyUnit::ALL[index % 3];
            let typed = self.ivars().notify_fields[row].stringValue().to_string();
            let value = normalize_digits(typed.trim())
                .parse::<u32>()
                .unwrap_or(0)
                .min(unit.max());
            self.ivars().notify_fields[row]
                .setStringValue(&NSString::from_str(&value.to_string()));
            *slot = (unit, value);
        }
        let total: i64 = rows
            .iter()
            .map(|(unit, value)| unit.minutes() * i64::from(*value))
            .sum();
        // The lead time is stored as a total, so the rows come back in their
        // canonical روز / ساعت / دقیقه order.
        let settings = NotifySettings::from_total_minutes(total);
        settings.save();
        self.set_notify_settings(settings);
        self.refresh_notify_controls();
        // Re-evaluate alarms with the new lead time.
        let _ = self.check_alarms(chrono::Local::now().naive_local());
        self.setNeedsDisplay(true);
    }

    /// Centre of the user's note line in the occasions panel, when it is
    /// shown (verification mode only).
    pub fn user_note_hit_center(&self) -> Option<NSPoint> {
        self.user_note_hit_rect().map(rect_center)
    }

    /// The configured lead time before an event.
    pub fn notify_settings(&self) -> NotifySettings {
        self.ivars().notify.get()
    }

    /// Apply the lead time (the settings page persists it separately).
    pub fn set_notify_settings(&self, settings: NotifySettings) {
        self.ivars().notify.set(settings);
        self.setNeedsDisplay(true);
    }

    /// Check every event with a clock time against `now`; newly due alarms
    /// are added to the banner and returned (each one only fires once per
    /// session).
    pub fn check_alarms(&self, now: chrono::NaiveDateTime) -> Vec<String> {
        let offset = self.ivars().notify.get().total_minutes();
        let all = self.ivars().user_events.all();
        let mut fired = self.ivars().fired_alarms.borrow_mut();
        let mut messages = Vec::new();
        for (key, message) in due_alarms(&all, offset, now) {
            if fired.insert(key) {
                messages.push(message);
            }
        }
        if !messages.is_empty() {
            self.ivars()
                .alarm
                .borrow_mut()
                .extend(messages.iter().cloned());
            self.setNeedsDisplay(true);
        }
        messages
    }

    /// Messages currently shown in the alarm banner.
    pub fn alarm_messages(&self) -> Vec<String> {
        self.ivars().alarm.borrow().clone()
    }

    /// Close the alarm banner.
    pub fn dismiss_alarm(&self) {
        if self.ivars().alarm.borrow_mut().pop().is_some() {
            self.ivars().alarm.borrow_mut().clear();
            self.setNeedsDisplay(true);
        }
    }

    /// The user's own records for a day, in order.
    pub fn user_records(&self, date: JalaliDate) -> Vec<UserEventRecord> {
        self.ivars().user_events.get(date)
    }

    /// Re-read the saved notes from `NSUserDefaults` (the verification run
    /// restores the user's values through this).
    pub fn reload_user_notes(&self) {
        self.ivars().user_events.reload();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Open the event page for `date` (right click on a day cell, or a click
    /// on an existing note in the occasions panel).
    fn open_event_editor(&self, date: JalaliDate) {
        let existing = self.ivars().user_events.get(date);
        self.ivars().editor.set(Some(EditorState { date }));
        *self.ivars().event_draft.borrow_mut() = existing;
        self.ivars().editing_index.set(None);
        self.ivars()
            .event_field
            .setStringValue(&NSString::from_str(""));
        self.ivars()
            .event_time_field
            .setStringValue(&NSString::from_str(""));
        self.set_event_notify_fields(None);
        self.ivars().page.set(Page::EventEditor);
        self.layout_event_field();
        self.ivars().event_field.setHidden(false);
        self.ivars().event_time_field.setHidden(false);
        self.ivars().event_notify_popup.setHidden(false);
        self.ivars().event_notify_field.setHidden(false);
        self.ivars()
            .event_time_field
            .setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(&self.ivars().event_field));
        }
        self.after_page_change();
    }

    /// Number of draft records on the event page.
    fn draft_len(&self) -> usize {
        self.ivars().event_draft.borrow().len()
    }

    /// Add the input line as a record, or update the record being edited.
    fn commit_event_input(&self) {
        if self.page() != Page::EventEditor {
            return;
        }
        let text = self.ivars().event_field.stringValue().to_string();
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let typed_time = self.ivars().event_time_field.stringValue().to_string();
        let Some(at) = parse_event_time(&typed_time) else {
            // Invalid clock: flag the field instead of dropping the input.
            self.ivars()
                .event_time_field
                .setTextColor(Some(&objc2_app_kit::NSColor::systemRedColor()));
            return;
        };
        self.ivars()
            .event_time_field
            .setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
        let notify_minutes = self.event_notify_minutes_from_fields();
        {
            let mut draft = self.ivars().event_draft.borrow_mut();
            match self.ivars().editing_index.get() {
                // Editing keeps the record's creation time.
                Some(index) if index < draft.len() => {
                    draft[index].title = text;
                    draft[index].at = at;
                    draft[index].notify_minutes = notify_minutes;
                }
                _ => {
                    let mut record = UserEventRecord::now(&text);
                    record.at = at;
                    record.notify_minutes = notify_minutes;
                    draft.push(record);
                }
            }
        }
        self.ivars().editing_index.set(None);
        self.ivars()
            .event_field
            .setStringValue(&NSString::from_str(""));
        self.ivars()
            .event_time_field
            .setStringValue(&NSString::from_str(""));
        self.set_event_notify_fields(None);
        self.layout_event_field();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Load record `index` into the input line for editing.
    fn edit_event_row(&self, index: usize) {
        let Some((title, at, notify_minutes)) = self
            .ivars()
            .event_draft
            .borrow()
            .get(index)
            .map(|record| (record.title.clone(), record.at.clone(), record.notify_minutes))
        else {
            return;
        };
        self.ivars().editing_index.set(Some(index));
        self.ivars()
            .event_field
            .setStringValue(&NSString::from_str(&title));
        self.ivars()
            .event_time_field
            .setStringValue(&NSString::from_str(at.as_deref().unwrap_or("")));
        self.set_event_notify_fields(notify_minutes);
        self.ivars()
            .event_time_field
            .setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(&self.ivars().event_field));
        }
        self.setNeedsDisplay(true);
    }

    /// Delete record `index` from the draft.
    fn delete_event_row(&self, index: usize) {
        {
            let mut draft = self.ivars().event_draft.borrow_mut();
            if index >= draft.len() {
                return;
            }
            draft.remove(index);
        }
        match self.ivars().editing_index.get() {
            Some(editing) if editing == index => {
                self.ivars().editing_index.set(None);
                self.ivars()
                    .event_field
                    .setStringValue(&NSString::from_str(""));
                self.ivars()
                    .event_time_field
                    .setStringValue(&NSString::from_str(""));
                self.set_event_notify_fields(None);
                self.ivars()
                    .event_time_field
                    .setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
            }
            Some(editing) if editing > index => {
                self.ivars().editing_index.set(Some(editing - 1));
            }
            _ => {}
        }
        self.layout_event_field();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Leave the event page without keeping the draft.
    pub fn cancel_event_editor(&self) {
        if self.ivars().editor.get().is_none() {
            return;
        }
        self.close_event_editor();
        self.after_page_change();
    }

    /// Save the draft records and go back to the calendar.
    pub fn save_event_editor(&self) {
        let Some(editor) = self.ivars().editor.get() else {
            return;
        };
        let draft = self.ivars().event_draft.borrow().clone();
        self.ivars().user_events.set(editor.date, &draft);
        self.close_event_editor();
        // Check immediately so an alarm due now/soon is not delayed until the
        // next 30s refresh tick.
        let _ = self.check_alarms(chrono::Local::now().naive_local());
        self.after_page_change();
    }

    fn close_event_editor(&self) {
        if self.ivars().editor.take().is_none() {
            return;
        }
        if let Some(window) = self.window() {
            window.makeFirstResponder(None);
        }
        self.ivars().event_field.setHidden(true);
        self.ivars().event_time_field.setHidden(true);
        self.ivars().event_notify_popup.setHidden(true);
        self.ivars().event_notify_field.setHidden(true);
        self.ivars()
            .event_time_field
            .setStringValue(&NSString::from_str(""));
        self.set_event_notify_fields(None);
        self.ivars()
            .event_time_field
            .setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
        self.ivars().event_draft.borrow_mut().clear();
        self.ivars().editing_index.set(None);
        if self.page() == Page::EventEditor {
            self.ivars().page.set(Page::Calendar);
        }
    }

    /// Whether the event page is currently open.
    pub fn is_editing_event(&self) -> bool {
        self.ivars().editor.get().is_some()
    }

    /// Type into the event page's input field (verification mode only; a real
    /// user types into the native field).
    pub fn set_event_editor_text(&self, text: &str) {
        self.ivars()
            .event_field
            .setStringValue(&NSString::from_str(text));
    }

    /// Type a clock time into the event page's time field (verification
    /// mode only).
    pub(crate) fn set_event_editor_time_text(&self, text: &str) {
        self.ivars()
            .event_time_field
            .setStringValue(&NSString::from_str(text));
    }

    /// Set dropdown unit and number text of notifications row `row`
    /// (verification mode only).
    pub(crate) fn set_notify_row(
        &self,
        row: usize,
        unit: crate::notify::NotifyUnit,
        text: &str,
    ) {
        let index = crate::notify::NotifyUnit::ALL
            .iter()
            .position(|candidate| *candidate == unit)
            .unwrap_or(0);
        self.ivars().notify_popups[row].selectItemAtIndex(index as isize);
        self.ivars().notify_fields[row].setStringValue(&NSString::from_str(text));
    }

    /// Text of notifications row `row`'s number field (verification mode
    /// only).
    pub(crate) fn notify_field_text(&self, row: usize) -> String {
        self.ivars().notify_fields[row].stringValue().to_string()
    }

    /// Visibility, frame and item count of notifications row `row`'s dropdown
    /// (verification mode only).
    pub(crate) fn notify_popup_state(&self, row: usize) -> (bool, NSRect, isize) {
        let popup = &self.ivars().notify_popups[row];
        (popup.isHidden(), popup.frame(), popup.numberOfItems())
    }

    /// The event page's draft records (verification mode only).
    pub(crate) fn event_draft(&self) -> Vec<UserEventRecord> {
        self.ivars().event_draft.borrow().clone()
    }

    /// Convert a design-space point of the event page to view coordinates.
    fn event_page_point(&self, point: NSPoint) -> NSPoint {
        let zoom = self.zoom();
        NSPoint::new(point.x * zoom, point.y * zoom)
    }

    /// Whether the event page's clock-time field is visible (verification
    /// mode only).
    pub(crate) fn event_time_field_visible(&self) -> bool {
        !self.ivars().event_time_field.isHidden()
    }

    /// Frame of the event page's clock-time field in view coordinates
    /// (verification mode only).
    pub(crate) fn event_time_field_frame(&self) -> NSRect {
        self.ivars().event_time_field.frame()
    }

    fn event_notify_minutes_from_fields(&self) -> Option<i64> {
        let index = self.ivars().event_notify_popup.indexOfSelectedItem();
        if index <= 0 {
            return None;
        }
        let unit = crate::notify::NotifyUnit::ALL
            .get((index - 1) as usize)
            .copied()
            .unwrap_or(crate::notify::NotifyUnit::Minutes);
        let typed = self.ivars().event_notify_field.stringValue().to_string();
        let value = normalize_digits(typed.trim()).parse::<u32>().unwrap_or(0).min(unit.max());
        Some(unit.minutes() * i64::from(value))
    }

    fn set_event_notify_fields(&self, notify_minutes: Option<i64>) {
        let popup = &self.ivars().event_notify_popup;
        let field = &self.ivars().event_notify_field;
        match notify_minutes {
            None => {
                popup.selectItemAtIndex(0);
                field.setStringValue(&NSString::from_str("0"));
            }
            Some(total) => {
                let total = total.max(0);
                // Pick a unit that represents the total exactly when possible.
                let (idx, value) = if total % (24 * 60) == 0 {
                    (1isize, (total / (24 * 60)) as u32) // days
                } else if total % 60 == 0 {
                    (2isize, (total / 60) as u32) // hours
                } else {
                    (3isize, total as u32) // minutes
                };
                // Clamp to unit max; fall back to minutes if too large.
                let (idx, value) = match idx {
                    1 if value > 30 => (2, (total / 60) as u32),
                    2 if value > 23 => (3, total as u32),
                    _ => (idx, value),
                };
                let (idx, value) = if idx == 2 && value > 23 { (3, total.min(59) as u32) } else { (idx, value) };
                popup.selectItemAtIndex(idx);
                field.setStringValue(&NSString::from_str(&value.to_string()));
            }
        }
    }

    /// Centre of the input's add/update button (verification mode only).
    pub(crate) fn event_add_center(&self) -> NSPoint {
        self.event_page_point(rect_center(event_input_button(self.draft_len())))
    }

    /// Centre of the page's save button (verification mode only).
    pub(crate) fn event_save_center(&self) -> NSPoint {
        self.event_page_point(rect_center(event_save_button(self.draft_len())))
    }

    /// Centre of the page's cancel button (verification mode only).
    pub(crate) fn event_cancel_center(&self) -> NSPoint {
        self.event_page_point(rect_center(event_cancel_button(self.draft_len())))
    }

    /// Centre of record row `index` (verification mode only).
    pub(crate) fn event_row_center(&self, index: usize) -> NSPoint {
        self.event_page_point(rect_center(event_row_rect(index)))
    }

    /// Centre of the delete target of record `index` (verification mode only).
    pub(crate) fn event_row_delete_center(&self, index: usize) -> NSPoint {
        self.event_page_point(rect_center(event_row_delete_rect(index)))
    }

    /// Keep the input field's frame and font in step with the event page
    /// (which is always at 100%).
    fn layout_event_field(&self) {
        let count = self.draft_len();
        let zoom = self.zoom();
        let settings = self.ivars().settings.get();
        let field_font = type_screen_font(settings, TYPE_BODY, fonts::REGULAR);
        let rect = event_input_field(count);
        let field = &self.ivars().event_field;
        field.setFrame(NSRect::new(
            NSPoint::new(rect.origin.x * zoom, rect.origin.y * zoom),
            NSSize::new(rect.size.width * zoom, rect.size.height * zoom),
        ));
        field.setFont(Some(&field_font));
        let time = event_input_time_field(count);
        let time_field = &self.ivars().event_time_field;
        time_field.setFrame(NSRect::new(
            NSPoint::new(time.origin.x * zoom, time.origin.y * zoom),
            NSSize::new(time.size.width * zoom, time.size.height * zoom),
        ));
        time_field.setFont(Some(&field_font));

        let popup_rect = event_notify_popup_rect(count);
        let popup = &self.ivars().event_notify_popup;
        popup.setFrame(NSRect::new(
            NSPoint::new(popup_rect.origin.x * zoom, popup_rect.origin.y * zoom),
            NSSize::new(popup_rect.size.width * zoom, popup_rect.size.height * zoom),
        ));
        popup.setFont(Some(&field_font));
        let nrect = event_notify_field_rect(count);
        let nfield = &self.ivars().event_notify_field;
        nfield.setFrame(NSRect::new(
            NSPoint::new(nrect.origin.x * zoom, nrect.origin.y * zoom),
            NSSize::new(nrect.size.width * zoom, nrect.size.height * zoom),
        ));
        nfield.setFont(Some(&field_font));
    }

    /// The day cell under `point` (view coordinates), if it is a day of the
    /// displayed month.
    fn day_at(&self, point: NSPoint) -> Option<JalaliDate> {
        let zoom = self.zoom();
        let point = NSPoint::new(point.x / zoom, point.y / zoom);
        let state = self.ivars().state.get();
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        let rows = state.rows();
        if !point_in_rect(point, layout.grid(rows)) {
            return None;
        }
        let column = ((layout.grid_right() - point.x) / (layout.cell_width + CELL_GAP)).floor();
        let row = ((point.y - GRID_TOP) / (CELL_HEIGHT + CELL_GAP)).floor();
        if !(0.0..7.0).contains(&column) || !(0.0..rows as f64).contains(&row) {
            return None;
        }
        let (column, row) = (column as u8, row as u8);
        if !point_in_rect(point, layout.cell(column, row)) {
            return None;
        }
        let index = row as i32 * 7 + column as i32;
        let offset = first_day_column(state.display_year, state.display_month) as i32;
        let length = month_length(state.display_year, state.display_month) as i32;
        match cell_day(index, offset, length) {
            CellDay::InMonth(day) => {
                JalaliDate::new(state.display_year, state.display_month, day)
            }
            _ => None,
        }
    }

    /// Synthesize a right click at a view-space point and feed it through
    /// the real right-click handler (verification mode only).
    pub fn simulate_right_click_at(&self, point: NSPoint) {
        let Some(window) = self.window() else {
            return;
        };
        let window_point = self.convertPoint_toView(point, None);
        let Some(event) =
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::RightMouseDown,
                window_point,
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                0.0,
            )
        else {
            return;
        };
        // SAFETY: `rightMouseDown:` is implemented on CalendarView.
        unsafe {
            let _: () = msg_send![self, rightMouseDown: &*event];
        }
    }

    /// Return to the current month (also used when the popover reopens).
    pub fn reset_to_today(&self) {
        self.cancel_event_editor();
        let today = crate::date_service::today();
        self.ivars().state.set(CalendarState::new(today));
        self.ivars().selected.set(None);
        self.after_state_change();
    }

    /// Display an arbitrary month (used by the verification snapshot and
    /// available for future date-picker flows).
    pub fn show_month(&self, year: i32, month: u8) {
        if !(1..=12).contains(&month) || !(-61..3178).contains(&year) {
            return;
        }
        self.cancel_event_editor();
        let mut state = self.ivars().state.get();
        state.display_year = year;
        state.display_month = month;
        self.ivars().state.set(state);
        self.ivars().selected.set(None);
        self.after_state_change();
    }

    /// Refresh the "today" marker, following it if the day rolled over while
    /// the same month was being displayed.
    pub fn update_today(&self, today: JalaliDate) {
        let mut state = self.ivars().state.get();
        let was_showing_today_month =
            state.display_year == state.today.year && state.display_month == state.today.month;
        state.today = today;
        if was_showing_today_month {
            state.display_year = today.year;
            state.display_month = today.month;
        }
        self.ivars().state.set(state);
        self.ivars().selected.set(None);
        self.after_state_change();
    }

    /// Render the calendar into a PNG, used for visual verification in
    /// environments where the screen cannot be captured.
    pub fn snapshot_png(
        &self,
        path: &std::path::Path,
        appearance: &NSAppearance,
    ) -> Result<(), String> {
        self.setAppearance(Some(appearance));
        let bounds = self.bounds();
        let representation = self
            .bitmapImageRepForCachingDisplayInRect(bounds)
            .ok_or_else(|| "could not create bitmap representation".to_string())?;
        self.cacheDisplayInRect_toBitmapImageRep(bounds, &representation);

        let properties = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::new();
        let png = unsafe {
            representation
                .representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
        }
        .ok_or_else(|| "PNG encoding failed".to_string())?;
        std::fs::write(path, png.to_vec()).map_err(|error| error.to_string())
    }

    /// Reset hover, tooltip and size after the displayed month changed.
    fn after_state_change(&self) {
        self.ivars().hover.set(None);
        self.update_tooltip(None);
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    fn page(&self) -> Page {
        self.ivars().page.get()
    }

    /// Reset hover, tooltip and size after switching between the calendar
    /// and the settings page.
    fn after_page_change(&self) {
        self.ivars().hover.set(None);
        self.update_tooltip(None);
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    fn set_font_choice(&self, choice: fonts::FontChoice) {
        let mut settings = self.ivars().settings.get();
        if settings.family == choice {
            return;
        }
        settings.family = choice;
        self.ivars().settings.set(settings);
        settings.save();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Change the font size by `delta` whole points (clamped) and persist it.
    fn step_font_size(&self, delta: i64) {
        let mut settings = self.ivars().settings.get();
        let size = fonts::clamp_font_size(settings.size as i64 + delta);
        if settings.size == size {
            return;
        }
        settings.size = size;
        self.ivars().settings.set(settings);
        settings.save();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Set the size from a slider position. Persisting is deferred to
    /// mouse-up while dragging, immediate for a single click.
    fn apply_slider_point(&self, point: NSPoint) {
        let mut settings = self.ivars().settings.get();
        let size = size_from_slider_x(point.x);
        if settings.size == size {
            return;
        }
        settings.size = size;
        self.ivars().settings.set(settings);
        if !self.ivars().slider_drag.get() {
            settings.save();
        }
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    fn reset_settings(&self) {
        let defaults = fonts::TextSettings::default();
        self.ivars().settings.set(defaults);
        defaults.save();
        self.sync_frame();
        self.setNeedsDisplay(true);
    }

    /// Resize the view (and through the callback, the popover) to the current
    /// zoom and number of week rows.
    fn sync_frame(&self) {
        let size = self.content_size();
        self.layout_notify_controls();
        let mut frame = self.frame();
        if (frame.size.width - size.width).abs() < 0.01
            && (frame.size.height - size.height).abs() < 0.01
        {
            return;
        }
        frame.size = size;
        self.setFrame(frame);
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
        }
        let callback = self.ivars().on_resize.borrow().clone();
        if let Some(callback) = callback {
            callback(size);
        }
    }

    /// Largest zoom that still fits on the screen (and never above
    /// [`MAX_ZOOM`]).
    fn max_zoom(&self) -> f64 {
        let Some(window) = self.window() else {
            return MAX_ZOOM;
        };
        let Some(screen) = window.screen() else {
            return MAX_ZOOM;
        };
        let visible = screen.visibleFrame();
        let by_width = (visible.size.width - 48.0) / CALENDAR_WIDTH;
        let by_height = (visible.size.height - 140.0) / self.design_height();
        MAX_ZOOM
            .min(by_width)
            .min(by_height)
            .max(MIN_ZOOM)
    }

    /// Which resize strip (if any) contains `point` (view coordinates).
    fn resize_zone(&self, point: NSPoint) -> Option<ResizeZone> {
        let size = self.bounds().size;
        if point.y < size.height - RESIZE_BAND_HEIGHT {
            return None;
        }
        if point.x < RESIZE_CORNER_WIDTH {
            Some(ResizeZone::Left)
        } else if point.x > size.width - RESIZE_CORNER_WIDTH {
            Some(ResizeZone::Right)
        } else {
            Some(ResizeZone::Bottom)
        }
    }

    fn save_zoom(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        defaults.setDouble_forKey(self.zoom(), &NSString::from_str(ZOOM_DEFAULTS_KEY));
    }

    fn shift_month(&self, delta: i32) {
        let mut state = self.ivars().state.get();
        state.shift(delta);
        self.ivars().state.set(state);
        self.ivars().selected.set(None);
        self.after_state_change();
    }

    /// Select a day of the displayed month (showing its occasions panel) or
    /// deselect it when it is already selected.
    fn toggle_selection(&self, day: u8) {
        let state = self.ivars().state.get();
        let Some(date) = JalaliDate::new(state.display_year, state.display_month, day) else {
            return;
        };
        let selected = if self.ivars().selected.get() == Some(date) {
            None
        } else {
            Some(date)
        };
        self.ivars().selected.set(selected);
        self.after_state_change();
    }

    fn hit_test(&self, point: NSPoint) -> Option<Hit> {
        match self.page() {
            Page::Calendar => self.hit_test_calendar(point),
            Page::Settings => self.hit_test_settings(point),
            Page::EventEditor => self.hit_test_event_page(point),
        }
    }

    fn hit_test_event_page(&self, point: NSPoint) -> Option<Hit> {
        let zoom = self.zoom();
        let point = NSPoint::new(point.x / zoom, point.y / zoom);
        let count = self.draft_len();
        for index in 0..count {
            if point_in_rect(point, event_row_delete_rect(index)) {
                return Some(Hit::EventRowDelete(index));
            }
        }
        for index in 0..count {
            if point_in_rect(point, event_row_rect(index)) {
                return Some(Hit::EventRow(index));
            }
        }
        if point_in_rect(point, event_input_button(count)) {
            return Some(Hit::EventAdd);
        }
        if point_in_rect(point, event_save_button(count)) {
            return Some(Hit::EventSave);
        }
        if point_in_rect(point, event_cancel_button(count)) {
            return Some(Hit::EventCancel);
        }
        None
    }

    /// Rect of the user's note line in the occasions panel, when a day with a
    /// note is selected (it is the first item of the panel).
    fn user_note_hit_rect(&self) -> Option<NSRect> {
        let selected = self.ivars().selected.get()?;
        let records = self.ivars().user_events.get(selected);
        if records.is_empty() {
            return None;
        }
        let settings = self.ivars().settings.get();
        let zoom = self.zoom();
        let ui = UiFonts::calendar(settings, zoom);
        let scale = font_scale(settings, zoom);
        let top = height_for_rows(self.rows()) - PANEL_DIVIDER_LIFT
            + PANEL_TOP_PAD
            + PANEL_HEADER_LINE * scale
            + PANEL_HEADER_GAP * scale;
        let max_text_width = CALENDAR_WIDTH - 2.0 * GRID_X - PANEL_TEXT_INDENT * scale;
        let lines: usize = records
            .iter()
            .map(|record| {
                wrap_text(&record_display(record), &ui.panel_item, max_text_width)
                    .len()
                    .max(1)
            })
            .sum();
        let gaps = records.len().saturating_sub(1) as f64 * PANEL_ITEM_GAP * scale;
        Some(NSRect::new(
            NSPoint::new(GRID_X, top),
            NSSize::new(
                CALENDAR_WIDTH - 2.0 * GRID_X,
                lines as f64 * PANEL_ITEM_LINE * scale + gaps,
            ),
        ))
    }

    fn hit_test_calendar(&self, point: NSPoint) -> Option<Hit> {
        // Layout and drawing work in the fixed design space; convert the
        // mouse location from the zoomed view coordinates.
        let zoom = self.zoom();
        let point = NSPoint::new(point.x / zoom, point.y / zoom);
        let state = self.ivars().state.get();
        let settings = self.ivars().settings.get();
        let scale = settings.size as f64 / fonts::FONT_SIZE_DEFAULT as f64 / zoom.max(0.1);
        let ui = UiFonts::calendar(settings, zoom);
        let month_text = format_month_header(state.display_year, state.display_month);
        let controls = ControlsLayout::new(&ui, &month_text, scale);
        if point_in_rect(point, controls.next) {
            return Some(Hit::Next);
        }
        if point_in_rect(point, controls.previous) {
            return Some(Hit::Previous);
        }
        if point_in_rect(point, controls.today) {
            return Some(Hit::Today);
        }
        if point_in_rect(point, controls.settings) {
            return Some(Hit::Settings);
        }
        if !self.ivars().alarm.borrow().is_empty() && point_in_rect(point, alarm_banner_rect()) {
            return Some(Hit::DismissAlarm);
        }
        let rows = state.rows();
        if let Some(rect) = self.user_note_hit_rect() {
            if point_in_rect(point, rect) {
                return Some(Hit::UserEvent);
            }
        }
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        if point_in_rect(point, layout.grid(rows)) {
            let column =
                ((layout.grid_right() - point.x) / (layout.cell_width + CELL_GAP)).floor();
            let row = ((point.y - GRID_TOP) / (CELL_HEIGHT + CELL_GAP)).floor();
            if (0.0..7.0).contains(&column) && (0.0..rows as f64).contains(&row) {
                let (column, row) = (column as u8, row as u8);
                // Clicks that land in the gap between cells hit nothing.
                if !point_in_rect(point, layout.cell(column, row)) {
                    return None;
                }
                let index = row as i32 * 7 + column as i32;
                let offset = first_day_column(state.display_year, state.display_month) as i32;
                let length = month_length(state.display_year, state.display_month) as i32;
                return Some(match cell_day(index, offset, length) {
                    CellDay::Leading => Hit::Leading,
                    CellDay::Trailing(_) => Hit::Trailing,
                    CellDay::InMonth(day) => Hit::Day(day),
                });
            }
        }
        None
    }

    fn hit_test_settings(&self, point: NSPoint) -> Option<Hit> {
        // Layout and drawing work in the design space scaled by the current
        // zoom, so convert the view point back to design coordinates.
        let zoom = self.zoom();
        let point = NSPoint::new(point.x / zoom, point.y / zoom);
        if point_in_rect(point, settings_back_button()) {
            return Some(Hit::Back);
        }
        if point_in_rect(point, settings_tab_rect(0)) {
            return Some(Hit::TabAppearance);
        }
        if point_in_rect(point, settings_tab_rect(1)) {
            return Some(Hit::TabNotifications);
        }
        if self.ivars().settings_tab.get() == SettingsTab::Notifications {
            if point_in_rect(point, notify_save_button()) {
                return Some(Hit::NotifySave);
            }
            // The native dropdowns and number fields handle their own
            // clicks; nothing else of the appearance tab is visible.
            return None;
        }
        if point_in_rect(point, settings_reset_button()) {
            return Some(Hit::Reset);
        }
        for (index, choice) in fonts::FontChoice::ALL.iter().enumerate() {
            if point_in_rect(point, font_chip(index)) {
                return Some(Hit::Font(*choice));
            }
        }
        if point_in_rect(point, size_minus_button()) {
            return Some(Hit::SizeMinus);
        }
        if point_in_rect(point, size_plus_button()) {
            return Some(Hit::SizePlus);
        }
        if point_in_rect(point, slider_hit_rect()) {
            return Some(Hit::Slider);
        }
        None
    }

    /// Show the holidays/occasions of the hovered day as a tooltip.
    fn update_tooltip(&self, hit: Option<Hit>) {
        let text = match hit {
            Some(Hit::Day(day)) => {
                let state = self.ivars().state.get();
                let events = events::events_on(state.display_year, state.display_month, day);
                let records = JalaliDate::new(state.display_year, state.display_month, day)
                    .map(|date| self.ivars().user_events.get(date))
                    .unwrap_or_default();
                if events.is_empty() && records.is_empty() {
                    None
                } else {
                    let mut out = format!(
                        "{} {}",
                        persian_num(day as i32),
                        MONTH_NAMES[(state.display_month - 1) as usize]
                    );
                    if !records.is_empty() {
                        out.push('\n');
                        out.push_str("رویداد شما — ");
                        let shown: Vec<String> = records.iter().map(record_display).collect();
                        out.push_str(&shown.join("، "));
                    }
                    for event in events {
                        out.push('\n');
                        match event.kind {
                            EventKind::Holiday => out.push_str("تعطیل رسمی — "),
                            EventKind::Religious => out.push_str("مناسبت مذهبی — "),
                            EventKind::Other => {}
                        }
                        out.push_str(event.title);
                    }
                    Some(out)
                }
            }
            Some(Hit::Previous) | Some(Hit::Leading) => Some("ماه قبل".to_string()),
            Some(Hit::Next) | Some(Hit::Trailing) => Some("ماه بعد".to_string()),
            Some(Hit::Today) => Some("رفتن به امروز".to_string()),
            Some(Hit::Settings) => Some("تنظیمات".to_string()),
            Some(Hit::UserEvent) => Some("ویرایش رویداد شما".to_string()),
            Some(Hit::DismissAlarm) => Some("بستن آلارم".to_string()),
            Some(Hit::TabAppearance) => Some("ظاهر تقویم".to_string()),
            Some(Hit::TabNotifications) => Some("اعلان‌ها".to_string()),
            Some(Hit::Back) => Some("بازگشت به تقویم".to_string()),
            Some(Hit::Reset) => Some("بازنشانی به فونت و اندازهٔ پیش‌فرض".to_string()),
            Some(Hit::Font(_))
            | Some(Hit::SizeMinus)
            | Some(Hit::SizePlus)
            | Some(Hit::Slider)
            | Some(Hit::EventAdd)
            | Some(Hit::EventRow(_))
            | Some(Hit::EventRowDelete(_))
            | Some(Hit::EventSave)
            | Some(Hit::EventCancel)
            | Some(Hit::NotifySave)
            | None => None,
        };
        match text {
            Some(text) => self.setToolTip(Some(&NSString::from_str(&text))),
            None => self.setToolTip(None),
        }
    }

    fn draw_button_background(&self, rect: NSRect, hovered: bool, palette: &Palette) {
        fill_rounded(
            rect,
            BUTTON_RADIUS,
            if hovered {
                &palette.button_hover
            } else {
                &palette.card
            },
        );
        stroke_rounded_inside(rect, BUTTON_RADIUS, 1.0, &palette.card_border);
    }

    fn draw(&self) {
        let page = self.page();
        let zoom = self.zoom();
        let design_height = match page {
            Page::Calendar => self.design_height(),
            Page::Settings => SETTINGS_HEIGHT,
            Page::EventEditor => event_page_height(self.draft_len()),
        };
        let palette = Palette::new();

        let Some(graphics) = NSGraphicsContext::currentContext() else {
            return;
        };
        let ctx = graphics.CGContext();
        // Grayscale antialiasing without stem darkening, like the reference
        // (browser-style) rendering; the default font smoothing makes every
        // glyph noticeably heavier.
        CGContext::set_should_antialias(Some(&ctx), true);
        CGContext::set_should_smooth_fonts(Some(&ctx), false);
        CGContext::set_allows_font_smoothing(Some(&ctx), false);
        CGContext::set_should_subpixel_position_fonts(Some(&ctx), true);
        CGContext::set_should_subpixel_quantize_fonts(Some(&ctx), false);

        // Everything below is laid out in the fixed 988-point design space
        // and scaled uniformly to the current zoom (the settings page too,
        // so the popover width never changes when it opens).
        CGContext::save_g_state(Some(&ctx));
        CGContext::concat_ctm(
            Some(&ctx),
            CGAffineTransform {
                a: zoom,
                b: 0.0,
                c: 0.0,
                d: zoom,
                tx: 0.0,
                ty: 0.0,
            },
        );
        let card = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(CALENDAR_WIDTH, design_height),
        );

        // Card background and 1pt border.
        fill_rect(card, &palette.card);
        stroke_rounded_inside(card, CARD_RADIUS, 1.0, &palette.card_border);

        match page {
            Page::Calendar => self.draw_calendar(&ctx, &palette, zoom, design_height),
            Page::Settings => self.draw_settings(&ctx, &palette),
            Page::EventEditor => self.draw_event_page(&ctx, &palette),
        }

        CGContext::restore_g_state(Some(&ctx));
    }

    /// Draw the calendar page in design space (the CTM already applies `zoom`).
    fn draw_calendar(
        &self,
        ctx: &CGContext,
        palette: &Palette,
        zoom: f64,
        design_height: f64,
    ) {
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        let state = self.ivars().state.get();
        let hover = self.ivars().hover.get();
        let rows = state.rows();
        let settings = self.ivars().settings.get();
        let ui = UiFonts::calendar(settings, zoom);
        let scale = font_scale(settings, zoom);
        let base_height = height_for_rows(rows);
        let selected = self.ivars().selected.get();
        let panel = selected.map(|date| {
            let records = self.ivars().user_events.get(date);
            EventsPanel::new(date, base_height, &ui, scale, &records)
        });
        let month_text = format_month_header(state.display_year, state.display_month);
        let controls = ControlsLayout::new(&ui, &month_text, scale);

        // Header: title and today's date, right-aligned to the grid edge and
        // stacked at the top of the first row. When the chosen font makes the
        // two lines wider than the room left of the settings button, or too
        // tall to end above the navigation row, both shrink together just
        // enough to keep the block inside that space.
        let right = layout.grid_right();
        let title_text = "تقویم شمسی";
        let subtitle_text = format_today_subtitle(state.today);
        let natural_title = ui.title.clone();
        let natural_subtitle = ui.subtitle.clone();
        let title_w = text_ink_width(title_text, &natural_title);
        let subtitle_w = text_ink_width(&subtitle_text, &natural_subtitle);
        let widest = title_w.max(subtitle_w);
        let available_w = (right - controls.right_edge() - 16.0).max(0.0);
        let width_fit = if widest > available_w && widest > 0.0 {
            available_w / widest
        } else {
            1.0
        };
        let natural_block = text_ink_height(title_text, &natural_title)
            + HEADER_LINE_GAP * scale
            + text_ink_height(&subtitle_text, &natural_subtitle);
        let available_h = (NAV_ROW_TOP - HEADER_BOTTOM_GAP - HEADER_TOP).max(0.0);
        let height_fit = if natural_block > available_h && natural_block > 0.0 {
            available_h / natural_block
        } else {
            1.0
        };
        let header_fit = width_fit.min(height_fit).min(1.0);
        let (title_font, subtitle_font) = if header_fit < 0.999 {
            (
                fonts::calendar(
                    settings.family,
                    TYPE_PAGE_TITLE * scale * header_fit,
                    fonts::SEMIBOLD,
                ),
                fonts::calendar(
                    settings.family,
                    TYPE_SUBTITLE * scale * header_fit,
                    fonts::REGULAR,
                ),
            )
        } else {
            (natural_title, natural_subtitle)
        };
        let title_h = text_ink_height(title_text, &title_font);
        let subtitle_h = text_ink_height(&subtitle_text, &subtitle_font);
        let header_gap = HEADER_LINE_GAP * scale * header_fit;
        let title_center_y = HEADER_TOP + title_h / 2.0;
        let subtitle_center_y = HEADER_TOP + title_h + header_gap + subtitle_h / 2.0;
        draw_text(
            ctx,
            title_text,
            &title_font,
            &palette.bright,
            right,
            title_center_y,
            Align::Right,
        );
        draw_text(
            ctx,
            &subtitle_text,
            &subtitle_font,
            &palette.muted,
            right,
            subtitle_center_y,
            Align::Right,
        );

        // Controls: the month navigation group sits centred in the second
        // row, the settings button alone at the far left of the first row.
        let control_y = NAV_ROW_TOP + BUTTON_HEIGHT / 2.0;
        let settings_y = BUTTON_TOP + BUTTON_HEIGHT / 2.0;

        let next = controls.next;
        self.draw_button_background(next, hover == Some(Hit::Next), palette);
        draw_chevron(
            NSPoint::new(controls.next_chevron_x, ICON_CENTER_Y),
            false,
            &palette.body,
        );
        draw_text(
            ctx,
            "ماه بعد",
            &ui.button,
            &palette.body,
            controls.next_text_x,
            control_y,
            Align::Center,
        );

        let today = controls.today;
        self.draw_button_background(today, hover == Some(Hit::Today), palette);
        draw_text(
            ctx,
            "امروز",
            &ui.button,
            &palette.body,
            controls.today_text_x,
            control_y,
            Align::Center,
        );
        draw_target_icon(
            NSPoint::new(controls.today_icon_x, ICON_CENTER_Y),
            &palette.body,
        );

        draw_text(
            ctx,
            &month_text,
            &ui.month,
            &palette.bright,
            controls.month_center_x,
            control_y,
            Align::Center,
        );

        let previous = controls.previous;
        self.draw_button_background(previous, hover == Some(Hit::Previous), palette);
        draw_text(
            ctx,
            "ماه قبل",
            &ui.button,
            &palette.body,
            controls.previous_text_x,
            control_y,
            Align::Center,
        );
        draw_chevron(
            NSPoint::new(controls.previous_chevron_x, ICON_CENTER_Y),
            true,
            &palette.body,
        );

        let settings_button = controls.settings;
        self.draw_button_background(settings_button, hover == Some(Hit::Settings), palette);
        draw_text(
            ctx,
            "تنظیمات",
            &ui.button,
            &palette.body,
            controls.settings_text_x,
            settings_y,
            Align::Center,
        );

        // Weekday strip.
        fill_rect(layout.divider_one(), &palette.card_border);
        for column in 0..7u8 {
            let cell = layout.cell(column, 0);
            draw_text(
                ctx,
                WEEKDAY_NAMES[column as usize],
                &ui.weekday,
                &palette.muted,
                rect_center(cell).x,
                WEEKDAY_CENTER_Y,
                Align::Center,
            );
        }

        // Day grid.
        let offset = first_day_column(state.display_year, state.display_month) as i32;
        let length = month_length(state.display_year, state.display_month) as i32;
        let marked_text = CellTextLayout::new(&ui, true);
        let unmarked_text = CellTextLayout::new(&ui, false);
        for row in 0..rows {
            for column in 0..7u8 {
                let index = row as i32 * 7 + column as i32;
                let cell = layout.cell(column, row);
                let cx = rect_center(cell).x;
                let top = cell.origin.y;
                match cell_day(index, offset, length) {
                    CellDay::Leading => {
                        draw_text(
                            ctx,
                            &persian_num(0),
                            &ui.off_month,
                            &palette.dim,
                            cx,
                            top + CELL_HEIGHT / 2.0,
                            Align::Center,
                        );
                    }
                    CellDay::Trailing(day) => {
                        draw_text(
                            ctx,
                            &persian_num(day as i32),
                            &ui.off_month,
                            &palette.dim,
                            cx,
                            top + CELL_HEIGHT / 2.0,
                            Align::Center,
                        );
                    }
                    CellDay::InMonth(day) => {
                        let is_today = state.today.year == state.display_year
                            && state.today.month == state.display_month
                            && state.today.day == day;
                        let is_friday = column == 6;
                        let marker = if is_friday {
                            DayMarker::Holiday
                        } else {
                            events::marker(state.display_year, state.display_month, day)
                        };
                        let (_, gregorian_month, gregorian_day) =
                            JalaliDate::new(state.display_year, state.display_month, day)
                                .map(JalaliDate::to_gregorian)
                                .unwrap_or((0, 1, 1));
                        let subline = format_gregorian_short(gregorian_month, gregorian_day);
                        let marked = marker != DayMarker::None;
                        let marker_color = match marker {
                            DayMarker::Holiday => &palette.red,
                            DayMarker::Religious => &palette.green,
                            DayMarker::None => &palette.muted,
                        };
                        let is_selected = selected
                            == JalaliDate::new(state.display_year, state.display_month, day);
                        let has_note = JalaliDate::new(
                            state.display_year,
                            state.display_month,
                            day,
                        )
                        .map(|date| self.ivars().user_events.has(date))
                        .unwrap_or(false);

                        if is_today {
                            // White card grown by 1pt on every side; the
                            // marker border is 2pt just inside it.
                            let expanded = inset(cell, -1.0, -1.0);
                            fill_rounded(expanded, CELL_RADIUS + 1.0, &palette.white);
                            if marked {
                                stroke_rounded_inside(
                                    expanded,
                                    CELL_RADIUS + 1.0,
                                    2.0,
                                    marker_color,
                                );
                            }
                            if is_selected {
                                // Blue accent ring just outside the white card
                                // so the marker border and white fill stay visible.
                                stroke_rounded_inside(
                                    inset(expanded, -0.5, -0.5),
                                    CELL_RADIUS + 1.5,
                                    1.5,
                                    &palette.selection,
                                );
                            }
                            draw_text(
                                ctx,
                                &persian_num(day as i32),
                                &ui.today_day,
                                &palette.today_text,
                                cx,
                                top + marked_text.day_center,
                                Align::Center,
                            );
                            draw_text(
                                ctx,
                                &subline,
                                &ui.today_subline,
                                &palette.muted,
                                cx,
                                top + marked_text.subline_center,
                                Align::Center,
                            );
                            if marked {
                                fill_oval(
                                    NSPoint::new(cx, top + marked_text.dot_center),
                                    DOT_DIAMETER,
                                    marker_color,
                                );
                            }
                            if has_note {
                                // Small blue corner dot for the user's own note.
                                fill_oval(
                                    NSPoint::new(
                                        cell.origin.x + NOTE_DOT_INSET,
                                        cell.origin.y + NOTE_DOT_INSET,
                                    ),
                                    NOTE_DOT_DIAMETER,
                                    &palette.selection,
                                );
                            }
                        } else {
                            let hovered = hover == Some(Hit::Day(day));
                            fill_rounded(
                                cell,
                                CELL_RADIUS,
                                if hovered || is_selected {
                                    &palette.cell_hover
                                } else {
                                    &palette.cell
                                },
                            );
                            if marked {
                                stroke_rounded_inside(cell, CELL_RADIUS, 1.0, marker_color);
                            }
                            if is_selected {
                                // Ring drawn 1.5pt outside the cell so it never
                                // covers the marker outline.
                                stroke_rounded_inside(
                                    inset(cell, -1.5, -1.5),
                                    CELL_RADIUS + 1.5,
                                    1.5,
                                    &palette.selection,
                                );
                            }
                            let text = if marked {
                                marked_text
                            } else {
                                unmarked_text
                            };
                            draw_text(
                                ctx,
                                &persian_num(day as i32),
                                &ui.day,
                                &palette.body,
                                cx,
                                top + text.day_center,
                                Align::Center,
                            );
                            draw_text(
                                ctx,
                                &subline,
                                &ui.subline,
                                &palette.muted,
                                cx,
                                top + text.subline_center,
                                Align::Center,
                            );
                            if marked {
                                fill_oval(
                                    NSPoint::new(cx, top + text.dot_center),
                                    DOT_DIAMETER,
                                    marker_color,
                                );
                            }
                            if has_note {
                                // Small blue corner dot for the user's own note.
                                fill_oval(
                                    NSPoint::new(
                                        cell.origin.x + NOTE_DOT_INSET,
                                        cell.origin.y + NOTE_DOT_INSET,
                                    ),
                                    NOTE_DOT_DIAMETER,
                                    &palette.selection,
                                );
                            }
                        }
                    }
                }
            }
        }

        // Footer: divider and legend, laid out right-to-left.
        let divider_two = layout.divider_two(rows);
        fill_rect(divider_two, &palette.card_border);
        let square_cy = divider_two.origin.y + LEGEND_SQUARE_CENTER_Y;
        let text_cy = divider_two.origin.y + LEGEND_TEXT_CENTER_Y;
        let mut cursor = layout.grid_right();
        let legend_items: [(&str, &Retained<NSColor>, bool); 3] = [
            ("تعطیل رسمی", &palette.red, false),
            ("ولادت و مناسبت مذهبی", &palette.green, false),
            ("امروز", &palette.today_legend, true),
        ];
        for (label, color, is_today) in legend_items {
            // The "today" swatch mirrors the today cell: 1pt larger on every
            // side, sharing the same centre as a regular swatch.
            let expand = if is_today { 1.0 } else { 0.0 };
            let square = NSRect::new(
                NSPoint::new(
                    cursor - LEGEND_SQUARE_SIZE - expand,
                    square_cy - LEGEND_SQUARE_SIZE / 2.0 - expand,
                ),
                NSSize::new(
                    LEGEND_SQUARE_SIZE + 2.0 * expand,
                    LEGEND_SQUARE_SIZE + 2.0 * expand,
                ),
            );
            stroke_rounded_inside(
                square,
                LEGEND_SQUARE_RADIUS + expand,
                LEGEND_SQUARE_STROKE,
                color,
            );
            cursor -= LEGEND_SQUARE_SIZE;
            let text_right = cursor - LEGEND_SQUARE_TO_TEXT;
            if let Some(line) = TextLine::new(label, &ui.legend, &palette.muted) {
                line.draw(ctx, text_right, text_cy, Align::Right);
                cursor = text_right - line.ink_width();
            } else {
                cursor = text_right;
            }
            cursor -= LEGEND_TEXT_TO_SQUARE;
        }

        // Occasions panel for the selected day, below the legend.
        if let (Some(date), Some(panel)) = (selected, panel.as_ref()) {
            let grid_right = layout.grid_right();
            fill_rect(
                NSRect::new(
                    NSPoint::new(GRID_X, panel.divider_y),
                    NSSize::new(grid_right - GRID_X, 1.0),
                ),
                &palette.card_border,
            );
            draw_text(
                ctx,
                &format_selected_date(date),
                &ui.panel_header,
                &palette.bright,
                grid_right,
                panel.header_center_y,
                Align::Right,
            );
            let count_text = if panel.event_count == 0 {
                "بدون مناسبت".to_string()
            } else {
                format!("{} مناسبت", persian_num(panel.event_count as i32))
            };
            draw_text(
                ctx,
                &count_text,
                &ui.legend,
                &palette.muted,
                GRID_X,
                panel.header_center_y,
                Align::Left,
            );
            let mut y = panel.items_top_y;
            for item in &panel.items {
                for (line_index, line) in item.lines.iter().enumerate() {
                    let center_y = y + panel.item_line_height / 2.0;
                    if line_index == 0 {
                        if let Some(kind) = item.bullet {
                            let color = match kind {
                                PanelBullet::Holiday => &palette.red,
                                PanelBullet::Religious => &palette.green,
                                PanelBullet::Other => &palette.muted,
                                PanelBullet::User => &palette.selection,
                            };
                            fill_oval(
                                NSPoint::new(
                                    grid_right - PANEL_BULLET_INSET * scale,
                                    center_y,
                                ),
                                PANEL_BULLET_DIAMETER * scale,
                                color,
                            );
                        }
                    }
                    let color = match item.bullet {
                        Some(PanelBullet::User) => {
                            if hover == Some(Hit::UserEvent) {
                                &palette.selection
                            } else {
                                &palette.bright
                            }
                        }
                        Some(_) => &palette.body,
                        None => &palette.muted,
                    };
                    if let Some(text) = TextLine::new(line, &ui.panel_item, color) {
                        text.draw(
                            ctx,
                            grid_right - PANEL_TEXT_INDENT * scale,
                            center_y,
                            Align::Right,
                        );
                    }
                    y += panel.item_line_height;
                }
                y += panel.item_gap;
            }
        }

        // Alarm banner over the weekday strip (dismissed by a click).
        let alarm = self.ivars().alarm.borrow().clone();
        if !alarm.is_empty() {
            let banner = alarm_banner_rect();
            fill_rounded(banner, ALARM_BANNER_RADIUS, &palette.cell);
            stroke_rounded_inside(banner, ALARM_BANNER_RADIUS, 1.5, &palette.red);
            let text = truncate_to_width(
                &format!("آلارم: {}", alarm.join("، ")),
                &ui.legend,
                banner.size.width - 56.0,
            );
            draw_text(
                ctx,
                &text,
                &ui.legend,
                &palette.bright,
                banner.origin.x + banner.size.width - 12.0,
                rect_center(banner).y,
                Align::Right,
            );
            draw_cross(
                NSPoint::new(banner.origin.x + 18.0, rect_center(banner).y),
                &palette.muted,
            );
        }

        // Drag-to-resize handle: a subtle pill centred on the bottom edge.
        let grip_width = 34.0;
        let grip_height = 4.0;
        let grip = NSRect::new(
            NSPoint::new((CALENDAR_WIDTH - grip_width) / 2.0, design_height - 10.0),
            NSSize::new(grip_width, grip_height),
        );
        fill_rounded(grip, grip_height / 2.0, &palette.grip);

    }

    /// Draw the event page in design space (always at 100%). Its native text
    /// field is a subview and paints itself on top.
    fn draw_event_page(&self, ctx: &CGContext, palette: &Palette) {
        let Some(editor) = self.ivars().editor.get() else {
            return;
        };
        let settings = self.ivars().settings.get();
        let zoom = self.zoom();
        let chrome = ChromeFonts::for_settings(settings, zoom);
        let hover = self.ivars().hover.get();
        let right = CALENDAR_WIDTH - GRID_X;
        let draft = self.ivars().event_draft.borrow().clone();
        let count = draft.len();
        let editing = self.ivars().editing_index.get();

        // Header: title and the full date on the right.
        draw_text(
            ctx,
            "رویدادهای روز",
            &chrome.title,
            &palette.bright,
            right,
            EVENT_TITLE_CENTER_Y,
            Align::Right,
        );
        draw_text(
            ctx,
            &format_selected_date(editor.date),
            &chrome.subtitle,
            &palette.muted,
            right,
            EVENT_SUBTITLE_CENTER_Y,
            Align::Right,
        );
        fill_rect(
            NSRect::new(
                NSPoint::new(GRID_X, EVENT_DIVIDER_Y),
                NSSize::new(right - GRID_X, 1.0),
            ),
            &palette.card_border,
        );

        // Section label with the record count on the left.
        draw_text(
            ctx,
            "رویدادها",
            &chrome.section,
            &palette.bright,
            right,
            EVENT_SECTION_Y,
            Align::Right,
        );
        let count_text = match count {
            0 => "بدون رویداد".to_string(),
            n => format!("{} رویداد", persian_num(n as i32)),
        };
        draw_text(
            ctx,
            &count_text,
            &chrome.caption,
            &palette.muted,
            GRID_X,
            EVENT_SECTION_Y,
            Align::Left,
        );

        // Record rows: text on the right, a delete target on the left.
        let row_font = type_font(settings, TYPE_BODY, fonts::REGULAR, zoom);
        if draft.is_empty() {
            let row = event_row_rect(0);
            draw_text(
                ctx,
                "رویدادی برای این روز ثبت نشده است",
                &type_font(settings, TYPE_SUBTITLE, fonts::REGULAR, zoom),
                &palette.muted,
                rect_center(row).x,
                rect_center(row).y,
                Align::Center,
            );
        }
        let time_font = type_font(settings, TYPE_SUBTITLE, fonts::REGULAR, zoom);
        for (index, record) in draft.iter().enumerate() {
            let row = event_row_rect(index);
            let active = editing == Some(index);
            fill_rounded(row, EVENT_ROW_RADIUS, &palette.cell);
            stroke_rounded_inside(
                row,
                EVENT_ROW_RADIUS,
                if active { 1.5 } else { 1.0 },
                if active {
                    &palette.selection
                } else {
                    &palette.card_border
                },
            );
            // Title on the right, then the optional event clock beside
            // it on the left. The automatic creation time is stored but
            // intentionally not shown.
            let at_text = record
                .at
                .as_deref()
                .map(|at| format!("ساعت {}", persian_clock(at)))
                .unwrap_or_default();
            let at_width = if at_text.is_empty() {
                0.0
            } else {
                text_ink_width(&at_text, &time_font) + 8.0
            };
            let max_width = row.size.width
                - 2.0 * EVENT_ROW_TEXT_INSET
                - EVENT_ROW_DELETE_SIZE
                - EVENT_ROW_DELETE_INSET
                - at_width;
            let short = truncate_to_width(&record.title, &row_font, max_width);
            let title_right = row.origin.x + row.size.width - EVENT_ROW_TEXT_INSET;
            let center_y = rect_center(row).y;
            draw_text(ctx, &short, &row_font, &palette.body, title_right, center_y, Align::Right);
            let cursor = title_right - text_ink_width(&short, &row_font) - 8.0;
            if !at_text.is_empty() {
                draw_text(
                    ctx,
                    &at_text,
                    &time_font,
                    &palette.selection,
                    cursor,
                    center_y,
                    Align::Right,
                );
            }
            let delete = event_row_delete_rect(index);
            draw_cross(
                rect_center(delete),
                if hover == Some(Hit::EventRowDelete(index)) {
                    &palette.red
                } else {
                    &palette.muted
                },
            );
        }

        // Input line: labelled native fields (subviews) plus the
        // add/update button.
        let caption_font = type_font(settings, TYPE_CAPTION, fonts::REGULAR, zoom);
        let input_top = event_input_top(count);
        let caption_y = input_top - 14.0;
        let title_field = event_input_field(count);
        let time_field = event_input_time_field(count);
        draw_text(
            ctx,
            "عنوان رویداد",
            &caption_font,
            &palette.muted,
            title_field.origin.x + title_field.size.width,
            caption_y,
            Align::Right,
        );
        draw_text(
            ctx,
            "ساعت (اختیاری)",
            &caption_font,
            &palette.muted,
            time_field.origin.x + time_field.size.width,
            caption_y,
            Align::Right,
        );

        let notify_top = event_notify_top(count);
        let notify_caption_y = notify_top - 14.0;
        let notify_popup = event_notify_popup_rect(count);
        let notify_field = event_notify_field_rect(count);
        draw_text(
            ctx,
            "اعلان این رویداد (خالی = پیش‌فرض تنظیمات)",
            &caption_font,
            &palette.muted,
            notify_popup.origin.x + notify_popup.size.width,
            notify_caption_y,
            Align::Right,
        );
        // small labels for the controls
        draw_text(
            ctx,
            "مقدار",
            &caption_font,
            &palette.muted,
            notify_field.origin.x + notify_field.size.width,
            notify_caption_y,
            Align::Right,
        );

        let add = event_input_button(count);
        self.draw_button_background(add, hover == Some(Hit::EventAdd), palette);
        draw_text(
            ctx,
            if editing.is_some() { "ثبت تغییر" } else { "افزودن" },
            &chrome.button,
            if editing.is_some() {
                &palette.selection
            } else {
                &palette.body
            },
            rect_center(add).x,
            rect_center(add).y,
            Align::Center,
        );

        // Actions.
        let cancel = event_cancel_button(count);
        self.draw_button_background(cancel, hover == Some(Hit::EventCancel), palette);
        draw_text(
            ctx,
            "لغو",
            &chrome.button,
            &palette.body,
            rect_center(cancel).x,
            rect_center(cancel).y,
            Align::Center,
        );

        let save = event_save_button(count);
        fill_rounded(save, BUTTON_RADIUS, &palette.selection);
        draw_text(
            ctx,
            "ذخیره",
            &chrome.button,
            &palette.card,
            rect_center(save).x,
            rect_center(save).y,
            Align::Center,
        );
    }

    /// Draw the settings page in design space (always at 100% zoom).
    fn draw_settings(&self, ctx: &CGContext, palette: &Palette) {
        let hover = self.ivars().hover.get();
        let settings = self.ivars().settings.get();
        let chrome = ChromeFonts::for_settings(settings, self.zoom());
        let right = CALENDAR_WIDTH - GRID_X;
        let control_y = SETTINGS_BUTTON_TOP + BUTTON_HEIGHT / 2.0;

        // Header: title and subtitle on the right, back and reset on the left.
        draw_text(
            ctx,
            "تنظیمات",
            &chrome.title,
            &palette.bright,
            right,
            SETTINGS_TITLE_CENTER_Y,
            Align::Right,
        );
        draw_text(
            ctx,
            "فونت و اندازهٔ نوشته‌های تقویم",
            &chrome.subtitle,
            &palette.muted,
            right,
            SETTINGS_SUBTITLE_CENTER_Y,
            Align::Right,
        );

        let back = settings_back_button();
        self.draw_button_background(back, hover == Some(Hit::Back), palette);
        draw_chevron(
            NSPoint::new(back.origin.x + 24.0, SETTINGS_ICON_CENTER_Y),
            true,
            &palette.body,
        );
        draw_text(
            ctx,
            "بازگشت",
            &chrome.button,
            &palette.body,
            back.origin.x + 66.5,
            control_y,
            Align::Center,
        );

        let tab = self.ivars().settings_tab.get();
        if tab == SettingsTab::Appearance {
            let reset = settings_reset_button();
            self.draw_button_background(reset, hover == Some(Hit::Reset), palette);
            draw_text(
                ctx,
                "بازنشانی",
                &chrome.button,
                &palette.body,
                rect_center(reset).x,
                control_y,
                Align::Center,
            );
        }

        fill_rect(
            NSRect::new(
                NSPoint::new(GRID_X, SETTINGS_DIVIDER_Y),
                NSSize::new(right - GRID_X, 1.0),
            ),
            &palette.card_border,
        );

        // Tabs: `ظاهر` (the font controls) and `اعلان‌ها` (the alarm lead time).
        for (index, (label, value)) in [
            ("ظاهر", SettingsTab::Appearance),
            ("اعلان‌ها", SettingsTab::Notifications),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = settings_tab_rect(index);
            let selected = tab == value;
            fill_rounded(
                rect,
                9.0,
                if selected {
                    &palette.chip_selected
                } else {
                    &palette.cell
                },
            );
            if selected {
                stroke_rounded_inside(rect, 9.0, 1.5, &palette.green);
            } else {
                stroke_rounded_inside(rect, 9.0, 1.0, &palette.card_border);
            }
            draw_text(
                ctx,
                label,
                &chrome.button,
                if selected {
                    &palette.bright
                } else {
                    &palette.body
                },
                rect_center(rect).x,
                rect_center(rect).y,
                Align::Center,
            );
        }

        if tab == SettingsTab::Notifications {
            self.draw_settings_notifications(ctx, palette, &chrome);
            return;
        }

        // Font family chips: 4 columns right-to-left, each label drawn in its
        // own face so every choice previews itself.
        draw_text(
            ctx,
            "فونت",
            &chrome.section,
            &palette.bright,
            right,
            FONT_SECTION_Y,
            Align::Right,
        );
        for (index, choice) in fonts::FontChoice::ALL.iter().enumerate() {
            let choice = *choice;
            let chip = font_chip(index);
            let selected = settings.family == choice;
            let hovered = hover == Some(Hit::Font(choice));
            fill_rounded(
                chip,
                FONT_CHIP_RADIUS,
                if selected {
                    &palette.chip_selected
                } else if hovered {
                    &palette.cell_hover
                } else {
                    &palette.cell
                },
            );
            if selected {
                stroke_rounded_inside(chip, FONT_CHIP_RADIUS, 1.5, &palette.green);
            } else {
                stroke_rounded_inside(chip, FONT_CHIP_RADIUS, 1.0, &palette.card_border);
            }
            // Chip labels use each face at a size that follows the chosen
            // font size, so the previews grow and shrink with the setting.
            let label_font = fonts::calendar(
                choice,
                f64::from(settings.size) / self.zoom().max(0.1),
                fonts::MEDIUM,
            );
            draw_text(
                ctx,
                choice.label(),
                &label_font,
                if selected {
                    &palette.bright
                } else {
                    &palette.body
                },
                chip.origin.x + chip.size.width - 18.0,
                chip.origin.y + 20.0,
                Align::Right,
            );
            draw_text(
                ctx,
                choice.caption(),
                &chrome.caption,
                &palette.muted,
                chip.origin.x + chip.size.width - 18.0,
                chip.origin.y + 43.5,
                Align::Right,
            );
            if selected {
                let badge = NSPoint::new(chip.origin.x + 28.0, rect_center(chip).y);
                fill_oval(badge, 18.0, &palette.green);
                draw_check_mark(badge, &palette.today_text);
            }
        }

        // Font size: minus/plus stepper, slider, tick labels and value box.
        draw_text(
            ctx,
            "اندازهٔ فونت",
            &chrome.section,
            &palette.bright,
            right,
            SIZE_SECTION_Y,
            Align::Right,
        );

        let minus = size_minus_button();
        self.draw_button_background(minus, hover == Some(Hit::SizeMinus), palette);
        draw_plus_minus(
            rect_center(minus),
            false,
            if settings.size > fonts::FONT_SIZE_MIN {
                &palette.body
            } else {
                &palette.dim
            },
        );

        let plus = size_plus_button();
        self.draw_button_background(plus, hover == Some(Hit::SizePlus), palette);
        draw_plus_minus(
            rect_center(plus),
            true,
            if settings.size < fonts::FONT_SIZE_MAX {
                &palette.body
            } else {
                &palette.dim
            },
        );

        let track = NSRect::new(
            NSPoint::new(SLIDER_X0, SLIDER_CENTER_Y - SLIDER_TRACK_HEIGHT / 2.0),
            NSSize::new(SLIDER_X1 - SLIDER_X0, SLIDER_TRACK_HEIGHT),
        );
        fill_rounded(track, SLIDER_TRACK_HEIGHT / 2.0, &palette.card_border);
        let thumb_x = slider_thumb_x(settings.size);
        let filled = NSRect::new(
            track.origin,
            NSSize::new((thumb_x - SLIDER_X0).max(0.0), SLIDER_TRACK_HEIGHT),
        );
        if filled.size.width > 0.0 {
            fill_rounded(filled, SLIDER_TRACK_HEIGHT / 2.0, &palette.green);
        }
        fill_oval(
            NSPoint::new(thumb_x, SLIDER_CENTER_Y),
            SLIDER_THUMB_DIAMETER,
            &palette.white,
        );

        for tick in SIZE_TICKS {
            draw_text(
                ctx,
                &persian_num(tick as i32),
                &chrome.tick,
                &palette.muted,
                slider_thumb_x(tick),
                SIZE_TICK_Y,
                Align::Center,
            );
        }

        let value_box = size_value_box();
        fill_rounded(value_box, 10.0, &palette.cell);
        stroke_rounded_inside(value_box, 10.0, 1.0, &palette.card_border);
        draw_text(
            ctx,
            &persian_num(settings.size as i32),
            &chrome.value,
            &palette.bright,
            rect_center(value_box).x + 7.0,
            rect_center(value_box).y,
            Align::Center,
        );
        draw_text(
            ctx,
            "pt",
            &chrome.tick,
            &palette.muted,
            value_box.origin.x + 16.0,
            rect_center(value_box).y + 1.0,
            Align::Center,
        );

        // Live preview: four cells in the chosen family and size.
        draw_text(
            ctx,
            "پیش‌نمایش",
            &chrome.section,
            &palette.bright,
            right,
            PREVIEW_SECTION_Y,
            Align::Right,
        );
        let preview_fonts = UiFonts::calendar(settings, 1.0);
        let preview_marked = CellTextLayout::new(&preview_fonts, true);
        let preview_unmarked = CellTextLayout::new(&preview_fonts, false);
        let samples: [(u8, PreviewStyle); PREVIEW_CELLS] = [
            (27, PreviewStyle::Holiday),
            (28, PreviewStyle::Plain),
            (29, PreviewStyle::Religious),
            (30, PreviewStyle::Today),
        ];
        for (index, (day, style)) in samples.into_iter().enumerate() {
            let cell = preview_cell(index);
            let cx = rect_center(cell).x;
            let top = cell.origin.y;
            let (_, gregorian_month, gregorian_day) = JalaliDate::new(1405, 9, day)
                .map(JalaliDate::to_gregorian)
                .unwrap_or((0, 1, 1));
            let subline = format_gregorian_short(gregorian_month, gregorian_day);
            let day_text = persian_num(day as i32);
            match style {
                PreviewStyle::Today => {
                    let expanded = inset(cell, -1.0, -1.0);
                    fill_rounded(expanded, CELL_RADIUS + 1.0, &palette.white);
                    draw_text(
                        ctx,
                        &day_text,
                        &preview_fonts.today_day,
                        &palette.today_text,
                        cx,
                        top + preview_marked.day_center,
                        Align::Center,
                    );
                    draw_text(
                        ctx,
                        &subline,
                        &preview_fonts.today_subline,
                        &palette.muted,
                        cx,
                        top + preview_marked.subline_center,
                        Align::Center,
                    );
                }
                PreviewStyle::Plain => {
                    fill_rounded(cell, CELL_RADIUS, &palette.cell);
                    draw_text(
                        ctx,
                        &day_text,
                        &preview_fonts.day,
                        &palette.body,
                        cx,
                        top + preview_unmarked.day_center,
                        Align::Center,
                    );
                    draw_text(
                        ctx,
                        &subline,
                        &preview_fonts.subline,
                        &palette.muted,
                        cx,
                        top + preview_unmarked.subline_center,
                        Align::Center,
                    );
                }
                PreviewStyle::Holiday | PreviewStyle::Religious => {
                    let color = if matches!(style, PreviewStyle::Holiday) {
                        &palette.red
                    } else {
                        &palette.green
                    };
                    fill_rounded(cell, CELL_RADIUS, &palette.cell);
                    stroke_rounded_inside(cell, CELL_RADIUS, 1.0, color);
                    draw_text(
                        ctx,
                        &day_text,
                        &preview_fonts.day,
                        &palette.body,
                        cx,
                        top + preview_marked.day_center,
                        Align::Center,
                    );
                    draw_text(
                        ctx,
                        &subline,
                        &preview_fonts.subline,
                        &palette.muted,
                        cx,
                        top + preview_marked.subline_center,
                        Align::Center,
                    );
                    fill_oval(
                        NSPoint::new(cx, top + preview_marked.dot_center),
                        DOT_DIAMETER,
                        color,
                    );
                }
            }
        }
    }

    /// Notifications tab: the lead-time rows (native controls) and the save
    /// action with a summary of the saved lead time.
    fn draw_settings_notifications(
        &self,
        ctx: &CGContext,
        palette: &Palette,
        chrome: &ChromeFonts,
    ) {
        let hover = self.ivars().hover.get();
        let right = CALENDAR_WIDTH - GRID_X;
        draw_text(
            ctx,
            "اعلان قبل از رویداد",
            &chrome.section,
            &palette.bright,
            right,
            NOTIFY_SECTION_Y,
            Align::Right,
        );
        draw_text(
            ctx,
            "برای هر ردیف واحد را از منو انتخاب کنید و عدد را وارد کنید؛ اعداد فارسی خودکار به انگلیسی تبدیل می‌شوند",
            &chrome.caption,
            &palette.muted,
            right,
            NOTIFY_CAPTION_Y,
            Align::Right,
        );

        let save = notify_save_button();
        self.draw_button_background(save, hover == Some(Hit::NotifySave), palette);
        draw_text(
            ctx,
            "ذخیره",
            &chrome.button,
            &palette.body,
            rect_center(save).x,
            rect_center(save).y,
            Align::Center,
        );

        draw_text(
            ctx,
            &format!("اعلان {}", self.ivars().notify.get().summary()),
            &chrome.subtitle,
            &palette.muted,
            right,
            NOTIFY_SUMMARY_Y,
            Align::Right,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_drag_maps_to_zoom_and_clamps() {
        // Bottom edge: dragging down (negative dy) grows, up shrinks.
        assert!((scale_from_vertical_drag(1.0, -55.0, 550.0) - 1.1).abs() < 1e-9);
        assert!((scale_from_vertical_drag(1.0, 55.0, 550.0) - 0.9).abs() < 1e-9);
        assert_eq!(scale_from_vertical_drag(1.0, 100_000.0, 550.0), MIN_ZOOM);
        assert_eq!(scale_from_vertical_drag(1.0, -100_000.0, 550.0), MAX_ZOOM);
        // Bottom corners: dragging outwards grows, inwards shrinks.
        assert!(
            (scale_from_horizontal_drag(1.0, 98.8, ResizeZone::Right) - 1.1).abs() < 1e-9
        );
        assert!(
            (scale_from_horizontal_drag(1.0, -98.8, ResizeZone::Left) - 1.1).abs() < 1e-9
        );
        assert!(
            (scale_from_horizontal_drag(1.0, -98.8, ResizeZone::Right) - 0.9).abs() < 1e-9
        );
        assert_eq!(
            scale_from_horizontal_drag(1.0, 100_000.0, ResizeZone::Right),
            MAX_ZOOM
        );
        assert_eq!(clamp_zoom(f64::NAN, MAX_ZOOM), 1.0);
        assert_eq!(clamp_zoom(0.1, MAX_ZOOM), MIN_ZOOM);
    }

    #[test]
    fn heights_match_the_reference() {
        assert_eq!(height_for_rows(5), 707.0);
        assert_eq!(height_for_rows(6), 801.0);
        assert_eq!(height_for_rows(6) - height_for_rows(5), 94.0);
        // Azar 1405 starts on Sunday and has 30 days: five rows.
        assert_eq!(week_rows(1405, 9), 5);
        // Khordad 1405 starts on Friday and has 31 days: six rows.
        assert_eq!(week_rows(1405, 3), 6);
    }

    #[test]
    fn rtl_cells_start_on_the_right() {
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        let saturday = layout.cell(0, 0);
        let friday = layout.cell(6, 0);
        assert!(saturday.origin.x > friday.origin.x);
        assert!((saturday.origin.x + saturday.size.width - (CALENDAR_WIDTH - GRID_X)).abs() < 1e-9);
        assert!((friday.origin.x - GRID_X).abs() < 1e-9);
        assert!((saturday.origin.y - GRID_TOP).abs() < 1e-9);
        assert!((saturday.size.height - CELL_HEIGHT).abs() < 1e-9);
        // 7 cells and 6 gaps fill the grid width exactly.
        let grid_width = 7.0 * layout.cell_width + 6.0 * CELL_GAP;
        assert!((grid_width - (CALENDAR_WIDTH - 2.0 * GRID_X)).abs() < 1e-9);
        // A cell in the next row is one cell plus gap lower.
        let second_row = layout.cell(0, 1);
        assert!((second_row.origin.y - saturday.origin.y - CELL_HEIGHT - CELL_GAP).abs() < 1e-9);
    }

    #[test]
    fn layout_fits_inside_the_popover() {
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        for rows in [5u8, 6] {
            let height = height_for_rows(rows);
            let grid = layout.grid(rows);
            assert!((grid.origin.y + grid.size.height - layout.grid_bottom(rows)).abs() < 1e-9);
            let divider = layout.divider_two(rows);
            assert!((divider.origin.y - layout.grid_bottom(rows) - DIVIDER_GAP).abs() < 1e-9);
            assert!(divider.origin.y + 1.0 < height);
            // Legend sits comfortably inside the remaining footer space.
            let legend_center = divider.origin.y + LEGEND_SQUARE_CENTER_Y;
            let half = LEGEND_SQUARE_SIZE / 2.0 + 1.0;
            assert!(legend_center - half > divider.origin.y);
            assert!(legend_center + half < height);
        }
    }

    #[test]
    fn controls_are_centred_below_the_title_with_settings_on_the_left() {
        let ui = UiFonts::calendar(fonts::TextSettings::default(), 1.0);
        let controls = ControlsLayout::new(&ui, "آذر ۱۴۰۵", 1.0);
        let next = controls.next;
        let today = controls.today;
        let previous = controls.previous;
        let settings = controls.settings;
        let grid_right = CALENDAR_WIDTH - GRID_X;

        // Settings alone at the far left of the top row.
        assert!((settings.origin.x - GRID_X).abs() < 1e-9);
        assert!((settings.origin.y - BUTTON_TOP).abs() < 1e-9);
        assert!((settings.size.width - SETTINGS_BUTTON_WIDTH).abs() < 1e-9);

        // Navigation group in the second row, centred on the card.
        let left = next.origin.x;
        let right = previous.origin.x + previous.size.width;
        assert!(((left + right) / 2.0 - CALENDAR_WIDTH / 2.0).abs() < 1e-9);
        assert!((next.size.width - NEXT_BUTTON_WIDTH).abs() < 1e-9);
        assert!((today.size.width - TODAY_BUTTON_WIDTH).abs() < 1e-9);
        assert!((previous.size.width - PREVIOUS_BUTTON_WIDTH).abs() < 1e-9);
        assert!(next.origin.x < today.origin.x && today.origin.x < previous.origin.x);
        let month_w = text_ink_width("آذر ۱۴۰۵", &ui.month);
        assert!(controls.month_center_x - month_w / 2.0 > today.origin.x + today.size.width);
        assert!(controls.month_center_x + month_w / 2.0 < previous.origin.x);
        for button in [next, today, previous] {
            assert!((button.origin.y - NAV_ROW_TOP).abs() < 1e-9);
            assert!((button.size.height - BUTTON_HEIGHT).abs() < 1e-9);
        }
        // Both rows stay clear of the grid edges and of the weekday strip.
        let (row_one, row_two, weekday, header) =
            (BUTTON_TOP, NAV_ROW_TOP, WEEKDAY_CENTER_Y, HEADER_TOP);
        assert!(left > GRID_X && right < grid_right);
        assert!(row_two + BUTTON_HEIGHT < weekday - 12.0);
        assert!(row_one + BUTTON_HEIGHT < row_two);
        assert!(row_one < header + 10.0);
    }

    #[test]
    fn second_row_and_cells_keep_clear_margins() {
        // The navigation row sits between the header block and the weekday
        // strip with room above and below at every font scale: the header
        // band ends `HEADER_BOTTOM_GAP` above the row, and the weekday ink
        // (at the default font) starts well below the row's bottom edge.
        let (row_two, button_h, header_bottom_gap, header_top, weekday) =
            (NAV_ROW_TOP, BUTTON_HEIGHT, HEADER_BOTTOM_GAP, HEADER_TOP, WEEKDAY_CENTER_Y);
        let header_band = row_two - header_bottom_gap - header_top;
        assert!(header_band >= 46.0, "header band {header_band}");
        assert!(row_two - header_bottom_gap > BUTTON_TOP + button_h);
        let default_weekday_half = 5.5;
        let gap_below = weekday - default_weekday_half - (row_two + button_h);
        assert!(gap_below >= 16.0, "gap below nav row {gap_below}");

        // Every cell carries a 2pt margin on each side on top of the 4pt
        // reference gap, horizontally and vertically.
        let gap = CELL_GAP;
        assert!(gap >= 8.0);
        let layout = CalendarLayout::new(CALENDAR_WIDTH);
        let saturday = layout.cell(0, 0);
        let sunday = layout.cell(1, 0);
        let horizontal_gap = saturday.origin.x - (sunday.origin.x + sunday.size.width);
        assert!((horizontal_gap - gap).abs() < 1e-9);
        let below = layout.cell(0, 1);
        let vertical_gap = below.origin.y - (saturday.origin.y + saturday.size.height);
        assert!((vertical_gap - gap).abs() < 1e-9);
    }

    #[test]
    fn cell_days_cover_azar_1405() {
        let offset = first_day_column(1405, 9) as i32;
        let length = month_length(1405, 9) as i32;
        assert_eq!((offset, length), (1, 30));
        let cells: Vec<CellDay> = (0..35).map(|i| cell_day(i, offset, length)).collect();
        // Saturday of the first row is the leading padding cell (0).
        assert_eq!(cells[0], CellDay::Leading);
        // 1 Azar is Sunday, the second column.
        assert_eq!(cells[1], CellDay::InMonth(1));
        // 29 Azar is in the last row, Sunday column (index 29).
        assert_eq!(cells[29], CellDay::InMonth(29));
        // 30 Azar is Monday; Tuesday..Friday are the trailing 31..34.
        assert_eq!(cells[30], CellDay::InMonth(30));
        assert_eq!(cells[31], CellDay::Trailing(31));
        assert_eq!(cells[34], CellDay::Trailing(34));
        assert_eq!(cells.iter().filter(|c| matches!(c, CellDay::InMonth(_))).count(), 30);
    }

    #[test]
    fn cell_days_handle_multiple_leading_cells() {
        // A month whose first day is Thursday (column 5): 5 leading cells.
        let cells: Vec<CellDay> = (0..35).map(|i| cell_day(i, 5, 30)).collect();
        for cell in &cells[..5] {
            assert_eq!(*cell, CellDay::Leading);
        }
        assert_eq!(cells[5], CellDay::InMonth(1));
        assert_eq!(cells[34], CellDay::InMonth(30));
        // A 31-day month starting on Friday (column 6) needs six rows and
        // ends with five trailing cells numbered 32..36.
        let cells: Vec<CellDay> = (0..42).map(|i| cell_day(i, 6, 31)).collect();
        assert_eq!(cells[6], CellDay::InMonth(1));
        assert_eq!(cells[36], CellDay::InMonth(31));
        assert_eq!(cells[37], CellDay::Trailing(32));
        assert_eq!(cells[41], CellDay::Trailing(36));
    }

    #[test]
    fn state_navigation_wraps_years() {
        let today = JalaliDate::new(1405, 2, 15).unwrap();
        let mut state = CalendarState::new(today);
        assert_eq!(state.rows(), 5);
        state.shift(1);
        assert_eq!((state.display_year, state.display_month), (1405, 3));
        assert_eq!(state.rows(), 6);
        state.shift(-13);
        assert_eq!((state.display_year, state.display_month), (1404, 2));
        assert_eq!(state.today, today);
    }

    #[test]
    fn calendar_fonts_keep_their_screen_size_when_zoomed() {
        let settings = fonts::TextSettings::default();
        let at_100 = UiFonts::calendar(settings, 1.0);
        assert!((at_100.day.pointSize() - 14.0).abs() < 1e-9);
        assert!((at_100.subline.pointSize() - 9.5).abs() < 1e-9);
        for zoom in [MIN_ZOOM, 0.9, 1.0, 1.25, MAX_ZOOM] {
            let ui = UiFonts::calendar(settings, zoom);
            // The design-space point size grows when the card is zoomed out
            // so that the on-screen size (after the CTM scale) stays 14pt.
            assert!((ui.day.pointSize() * zoom - 14.0).abs() < 1e-6, "zoom {zoom}");
            assert!((ui.today_day.pointSize() * zoom - 14.0).abs() < 1e-6);
            assert!((ui.subline.pointSize() * zoom - 9.5).abs() < 1e-6);
            assert!((ui.title.pointSize() * zoom - 14.0).abs() < 1e-6);
            assert!((ui.legend.pointSize() * zoom - 12.0).abs() < 1e-6);
        }
        // A user-chosen size scales every role and ignores the zoom.
        let large = fonts::TextSettings {
            family: fonts::FontChoice::Lahzeh,
            size: 21,
        };
        let ui = UiFonts::calendar(large, MIN_ZOOM);
        assert!((ui.day.pointSize() * MIN_ZOOM - 21.0).abs() < 1e-6);
        assert!((ui.subline.pointSize() * MIN_ZOOM - 9.5 * 1.5).abs() < 1e-6);
        assert!(ui.day.fontName().to_string().starts_with("Lahzeh"));
        // Static families are used for every role, whatever the weight.
        let arad = fonts::TextSettings {
            family: fonts::FontChoice::AradBlack,
            size: 14,
        };
        let ui = UiFonts::calendar(arad, 1.0);
        assert_eq!(ui.day.fontName().to_string(), "AradFD-Black");
        assert_eq!(ui.title.fontName().to_string(), "AradFD-Black");
    }

    #[test]
    fn all_pages_share_the_same_typography_roles() {
        // The settings and event pages use the same role sizes as the
        // calendar at every size and zoom (screen sizes stay independent of
        // zoom), and they follow the chosen family.
        let small = fonts::TextSettings {
            family: fonts::FontChoice::Vazirmatn,
            size: 14,
        };
        let large = fonts::TextSettings {
            family: fonts::FontChoice::AradBold,
            size: 19,
        };
        let small_ui = UiFonts::calendar(small, 1.0);
        let large_ui = UiFonts::calendar(large, 0.75);
        let small_chrome = ChromeFonts::for_settings(small, 1.0);
        let large_chrome = ChromeFonts::for_settings(large, 0.75);
        // Same roles have exactly the same screen size on both pages.
        assert!(
            (large_chrome.title.pointSize() * 0.75 - large_ui.title.pointSize() * 0.75).abs()
                < 1e-6
        );
        assert!(
            (large_chrome.section.pointSize() - large_ui.month.pointSize()).abs() < 1e-6
        );
        assert!(
            (large_chrome.subtitle.pointSize() * 0.75
                - large_ui.subtitle.pointSize() * 0.75)
                .abs()
                < 1e-6
        );
        assert!(
            (large_chrome.button.pointSize() * 0.75
                - large_ui.button.pointSize() * 0.75)
                .abs()
                < 1e-6
        );
        // Screen sizes at 75% equal the 100% design-space sizes.
        let large_at_100 = ChromeFonts::for_settings(large, 1.0);
        assert!(
            (large_chrome.title.pointSize() * 0.75 - large_at_100.title.pointSize()).abs() < 1e-6
        );
        // Changing the font size scales every role proportionally.
        let ratio = large_at_100.title.pointSize() / small_chrome.title.pointSize();
        assert!((ratio - 19.0 / 14.0).abs() < 1e-6);
        assert!(
            large_chrome
                .title
                .fontName()
                .to_string()
                .to_lowercase()
                .contains("arad")
        );
        assert!((small_ui.day.pointSize() - TYPE_DAY).abs() < 1e-9);
    }

    #[test]
    fn settings_layout_fits_and_is_rtl() {
        // Chips: first at the top right, four columns, two rows.
        let first = font_chip(0);
        let fourth = font_chip(3);
        let fifth = font_chip(4);
        let last = font_chip(6);
        assert!((first.origin.x + first.size.width - (CALENDAR_WIDTH - GRID_X)).abs() < 1e-9);
        assert!((first.origin.y - FONT_CHIP_TOP).abs() < 1e-9);
        assert!(first.origin.x > fourth.origin.x);
        assert!((fifth.origin.x - first.origin.x).abs() < 1e-9);
        assert!(fifth.origin.y > first.origin.y);
        assert!(last.origin.x < fifth.origin.x);
        for index in 0..fonts::FontChoice::ALL.len() {
            let chip = font_chip(index);
            assert!(chip.origin.x >= GRID_X - 1e-9);
            assert!(chip.origin.x + chip.size.width <= CALENDAR_WIDTH - GRID_X + 1e-9);
            assert!(chip.origin.y + chip.size.height < SIZE_SECTION_Y);
        }
        // Everything on the page stays inside the fixed page height.
        for rect in [
            settings_back_button(),
            settings_reset_button(),
            size_minus_button(),
            size_plus_button(),
            size_value_box(),
            slider_hit_rect(),
        ] {
            assert!(rect.origin.y >= 0.0);
            assert!(rect.origin.y + rect.size.height <= SETTINGS_HEIGHT);
        }
        let plus = size_plus_button();
        assert!(slider_hit_rect().origin.x > plus.origin.x + plus.size.width);
        assert!(
            slider_hit_rect().origin.x + slider_hit_rect().size.width
                < size_value_box().origin.x
        );
        for index in 0..PREVIEW_CELLS {
            let cell = preview_cell(index);
            assert!(cell.origin.x >= GRID_X - 1e-9);
            assert!(cell.origin.x + cell.size.width <= CALENDAR_WIDTH - GRID_X + 1e-9);
            assert!(cell.origin.y + cell.size.height + 1.0 < SETTINGS_HEIGHT);
        }
        assert!(preview_cell(0).origin.x > preview_cell(3).origin.x);
        // The settings page keeps its own fixed header: back and reset on
        // the left of the top row, title and subtitle on the right.
        let back = settings_back_button();
        let reset = settings_reset_button();
        assert!((back.origin.x - GRID_X).abs() < 1e-9);
        assert!((back.origin.y - SETTINGS_BUTTON_TOP).abs() < 1e-9);
        assert!(reset.origin.x > back.origin.x + back.size.width);
        assert!((reset.size.height - BUTTON_HEIGHT).abs() < 1e-9);
        let (settings_subtitle, settings_divider, font_section) =
            (SETTINGS_SUBTITLE_CENTER_Y, SETTINGS_DIVIDER_Y, FONT_SECTION_Y);
        assert!(settings_subtitle + 8.0 < settings_divider);
        assert!(settings_divider < font_section);
        // Tabs sit between the header divider and the appearance content,
        // right to left (ظاهر first).
        let (appearance, notifications) = (settings_tab_rect(0), settings_tab_rect(1));
        assert!(appearance.origin.y > settings_divider);
        assert!((appearance.origin.y - notifications.origin.y).abs() < 1e-9);
        assert!(appearance.origin.x > notifications.origin.x);
        assert!(
            appearance.origin.x + appearance.size.width
                <= CALENDAR_WIDTH - GRID_X + 1e-9
        );
        assert!(appearance.origin.y + appearance.size.height < font_section);
    }

    #[test]
    fn notifications_tab_layout_fits() {
        let right = CALENDAR_WIDTH - GRID_X;
        let (row_top, save_top) = (NOTIFY_ROW_TOP, NOTIFY_SAVE_TOP);
        for row in 0..3 {
            let popup = notify_popup_rect(row);
            let input = notify_input_rect(row);
            assert!((popup.origin.y - notify_row_y(row)).abs() < 1e-9);
            assert!((popup.origin.y - input.origin.y).abs() < 1e-9);
            assert!((popup.origin.x + popup.size.width - right).abs() < 1e-9);
            assert!(input.origin.x + input.size.width < popup.origin.x);
            assert!(input.origin.x > GRID_X);
            if row < 2 {
                assert!(popup.origin.y + popup.size.height < notify_row_y(row + 1));
            }
            assert!(popup.origin.y + popup.size.height < save_top);
        }
        assert!(row_top > NOTIFY_CAPTION_Y);
        let save = notify_save_button();
        assert!((save.origin.x + save.size.width - right).abs() < 1e-9);
        assert!(save.origin.y + save.size.height < NOTIFY_SUMMARY_Y);
        let (summary, height) = (NOTIFY_SUMMARY_Y, SETTINGS_HEIGHT);
        assert!(summary + 10.0 < height);
        let tab = settings_tab_rect(0);
        let (section, caption) = (NOTIFY_SECTION_Y, NOTIFY_CAPTION_Y);
        assert!(tab.origin.y + tab.size.height < section);
        assert!(section < caption);
    }

    #[test]
    fn slider_maps_between_min_and_max() {
        assert!((slider_thumb_x(fonts::FONT_SIZE_MIN) - SLIDER_X0).abs() < 1e-9);
        assert!((slider_thumb_x(fonts::FONT_SIZE_MAX) - SLIDER_X1).abs() < 1e-9);
        assert_eq!(size_from_slider_x(SLIDER_X0), fonts::FONT_SIZE_MIN);
        assert_eq!(size_from_slider_x(SLIDER_X1), fonts::FONT_SIZE_MAX);
        assert_eq!(size_from_slider_x(SLIDER_X0 - 50.0), fonts::FONT_SIZE_MIN);
        assert_eq!(size_from_slider_x(SLIDER_X1 + 50.0), fonts::FONT_SIZE_MAX);
        for size in fonts::FONT_SIZE_MIN..=fonts::FONT_SIZE_MAX {
            let x = slider_thumb_x(size);
            assert_eq!(size_from_slider_x(x), size, "size {size} at x {x}");
        }
    }

    #[test]
    fn controls_layout_matches_reference_and_grows_cleanly() {
        let default = fonts::TextSettings::default();
        let ui = UiFonts::calendar(default, 1.0);
        let controls = ControlsLayout::new(&ui, "آذر ۱۴۰۵", 1.0);
        assert_eq!(controls.next.size.width, NEXT_BUTTON_WIDTH);
        assert_eq!(controls.today.size.width, TODAY_BUTTON_WIDTH);
        assert_eq!(controls.previous.size.width, PREVIOUS_BUTTON_WIDTH);
        assert_eq!(controls.settings.size.width, SETTINGS_BUTTON_WIDTH);
        assert_eq!(controls.next.origin.y, NAV_ROW_TOP);
        assert_eq!(controls.settings.origin.y, BUTTON_TOP);
        assert_eq!(controls.next_chevron_x, controls.next.origin.x + 23.8);
        assert_eq!(controls.previous_chevron_x, controls.previous.origin.x + 74.93);
        assert_eq!(
            controls.settings_text_x,
            controls.settings.origin.x + controls.settings.size.width / 2.0
        );

        // Even at the largest text in the smallest card the navigation group
        // stays centred, in order, inside the card and clear of each other
        // and of the month label, and the settings button stays on the left.
        let largest = fonts::TextSettings {
            family: fonts::FontChoice::Lahzeh,
            size: fonts::FONT_SIZE_MAX,
        };
        let zoom = MIN_ZOOM;
        let scale = largest.size as f64 / fonts::FONT_SIZE_DEFAULT as f64 / zoom;
        let ui = UiFonts::calendar(largest, zoom);
        let grid_right = CALENDAR_WIDTH - GRID_X;
        for month in ["آذر ۱۴۰۵", "فروردین ۱۴۰۵", "اسفند ۱۴۰۵"] {
            let controls = ControlsLayout::new(&ui, month, scale);
            let rects = [controls.next, controls.today, controls.previous];
            for pair in rects.windows(2) {
                assert!(
                    pair[0].origin.x + pair[0].size.width < pair[1].origin.x,
                    "{month}"
                );
            }
            for rect in rects {
                assert_eq!(rect.origin.y, NAV_ROW_TOP);
                assert_eq!(rect.size.height, BUTTON_HEIGHT);
                assert!(rect.origin.x > GRID_X, "{month}");
                assert!(rect.origin.x + rect.size.width < grid_right, "{month}");
            }
            let left = controls.next.origin.x;
            let right = controls.previous.origin.x + controls.previous.size.width;
            assert!(((left + right) / 2.0 - CALENDAR_WIDTH / 2.0).abs() < 1e-9, "{month}");
            let month_w = text_ink_width(month, &ui.month);
            assert!(
                controls.month_center_x - month_w / 2.0
                    > controls.today.origin.x + controls.today.size.width,
                "{month}"
            );
            assert!(
                controls.month_center_x + month_w / 2.0 < controls.previous.origin.x,
                "{month}"
            );
            // Settings stays at the far left of the top row, inside the grid.
            assert!((controls.settings.origin.x - GRID_X).abs() < 1e-9);
            assert_eq!(controls.settings.origin.y, BUTTON_TOP);
            assert!(controls.settings.origin.x + controls.settings.size.width < grid_right);
            // The label is centred inside its button.
            assert!(controls.settings_text_x > controls.settings.origin.x);
            assert!(controls.settings_text_x < controls.settings.origin.x + controls.settings.size.width);
        }
    }

    #[test]
    fn cell_rows_keep_clear_air_at_every_size_and_zoom() {
        // At the default 14pt / 100% the cell has roomy margins above the
        // day and below the dot and clear gaps between the three rows.
        let ui = UiFonts::calendar(fonts::TextSettings::default(), 1.0);
        let default = CellTextLayout::new(&ui, true);
        let day_top = default.day_top(&ui, true);
        let day_bottom = default.day_center + max_digit_ink_height(&ui.today_day) / 2.0;
        let sub_top = default.subline_top(&ui, true);
        let sub_bottom = default.subline_bottom(&ui, true);
        let dot_top = default.dot_center - DOT_DIAMETER / 2.0;
        let dot_bottom = default.dot_center + DOT_DIAMETER / 2.0;
        assert!(day_top >= 19.0, "day top {day_top}");
        assert!(
            sub_top - day_bottom >= 14.0,
            "day-sub gap {}",
            sub_top - day_bottom
        );
        assert!(
            dot_top - sub_bottom >= 9.5,
            "sub-dot gap {}",
            dot_top - sub_bottom
        );
        assert!(
            CELL_HEIGHT - dot_bottom >= 15.0,
            "bottom {}",
            CELL_HEIGHT - dot_bottom
        );

        // For every family, size and zoom the three rows stay apart and
        // inside the cell. The gaps are measured in design points and, for
        // the tightest cases (largest text in the 75% card), on screen too.
        let check = |settings: fonts::TextSettings, zoom: f64| {
            let ui = UiFonts::calendar(settings, zoom);
            for marked in [false, true] {
                let text = CellTextLayout::new(&ui, marked);
                let day_font = if marked { &ui.today_day } else { &ui.day };
                let day_top = text.day_top(&ui, marked);
                let day_bottom = text.day_center + max_digit_ink_height(day_font) / 2.0;
                let sub_top = text.subline_top(&ui, marked);
                let sub_bottom = text.subline_bottom(&ui, marked);
                let gap = sub_top - day_bottom;
                assert!(
                    day_top >= 0.99,
                    "{settings:?} zoom {zoom} marked {marked}: day top {day_top}"
                );
                assert!(
                    gap >= 6.0,
                    "{settings:?} zoom {zoom} marked {marked}: gap {gap}"
                );
                assert!(
                    gap * zoom >= 4.5,
                    "{settings:?} zoom {zoom} marked {marked}: screen gap {}",
                    gap * zoom
                );
                if marked {
                    let dot_top = text.dot_center - DOT_DIAMETER / 2.0;
                    let dot_bottom = text.dot_center + DOT_DIAMETER / 2.0;
                    let dot_gap = dot_top - sub_bottom;
                    assert!(
                        dot_gap >= 4.0,
                        "{settings:?} zoom {zoom}: dot gap {dot_gap}"
                    );
                    assert!(
                        dot_gap * zoom >= 3.0,
                        "{settings:?} zoom {zoom}: screen dot gap {}",
                        dot_gap * zoom
                    );
                    assert!(
                        dot_bottom <= CELL_HEIGHT - 0.99,
                        "{settings:?} zoom {zoom}: dot bottom {dot_bottom}"
                    );
                } else {
                    assert!(
                        sub_bottom <= CELL_HEIGHT - 0.99,
                        "{settings:?} zoom {zoom}: sub bottom {sub_bottom}"
                    );
                }
            }
        };
        for family in fonts::FontChoice::ALL {
            for size in [
                fonts::FONT_SIZE_MIN,
                14,
                16,
                18,
                20,
                fonts::FONT_SIZE_MAX,
            ] {
                for zoom in [MIN_ZOOM, 0.85, 1.0, 1.25, MAX_ZOOM] {
                    check(fonts::TextSettings { family, size }, zoom);
                }
            }
        }

        // The configuration that first showed the collision: Arad Bold 19pt
        // in the 75% card. The day number, subline and dot keep clear air
        // between them instead of touching.
        let ui = UiFonts::calendar(
            fonts::TextSettings {
                family: fonts::FontChoice::AradBold,
                size: 19,
            },
            MIN_ZOOM,
        );
        let text = CellTextLayout::new(&ui, true);
        let gap1 = text.subline_top(&ui, true)
            - (text.day_center + max_digit_ink_height(&ui.today_day) / 2.0);
        let gap2 = (text.dot_center - DOT_DIAMETER / 2.0) - text.subline_bottom(&ui, true);
        assert!(gap1 >= 9.0, "Arad Bold 19 @ 75%: day-sub gap {gap1}");
        assert!(gap2 >= 6.0, "Arad Bold 19 @ 75%: sub-dot gap {gap2}");
        assert!(
            gap1 * MIN_ZOOM >= 6.5,
            "on-screen day-sub gap {}",
            gap1 * MIN_ZOOM
        );
        assert!(
            gap2 * MIN_ZOOM >= 4.5,
            "on-screen sub-dot gap {}",
            gap2 * MIN_ZOOM
        );
    }

    fn panel_for(
        date: JalaliDate,
        settings: fonts::TextSettings,
        zoom: f64,
    ) -> (EventsPanel, f64) {
        panel_for_note(date, settings, zoom, None)
    }

    fn panel_for_note(
        date: JalaliDate,
        settings: fonts::TextSettings,
        zoom: f64,
        note: Option<&str>,
    ) -> (EventsPanel, f64) {
        let ui = UiFonts::calendar(settings, zoom);
        let scale = font_scale(settings, zoom);
        let rows = week_rows(date.year, date.month).clamp(5, 6);
        let base = height_for_rows(rows);
        let records: Vec<UserEventRecord> = note
            .map(|note| {
                vec![UserEventRecord {
                    title: note.to_string(),
                    time: String::new(),
                    at: None,
                    notify_minutes: None,
                }]
            })
            .unwrap_or_default();
        (EventsPanel::new(date, base, &ui, scale, &records), scale)
    }

    #[test]
    fn selected_date_label_is_persian_and_complete() {
        let date = JalaliDate::new(1405, 9, 29).unwrap();
        assert_eq!(format_selected_date(date), "یکشنبه ۲۹ آذر ۱۴۰۵");
        let date = JalaliDate::new(1405, 1, 1).unwrap();
        assert_eq!(format_selected_date(date), "شنبه ۱ فروردین ۱۴۰۵");
    }

    #[test]
    fn events_panel_lists_events_and_grows_the_card() {
        let defaults = fonts::TextSettings::default();
        let today = JalaliDate::new(1405, 9, 29).unwrap();
        let (panel, _) = panel_for(today, defaults, 1.0);
        assert_eq!(panel.event_count, 1);
        assert_eq!(panel.items.len(), 1);
        assert_eq!(panel.items[0].bullet, Some(PanelBullet::Religious));
        assert_eq!(panel.items[0].lines, vec!["ولادت امام محمد تقی (ع)".to_string()]);
        assert_eq!(panel.divider_y, height_for_rows(5) - PANEL_DIVIDER_LIFT);
        // One line: top pad + header + gap + line + bottom pad.
        let expected = PANEL_TOP_PAD
            + PANEL_HEADER_LINE
            + PANEL_HEADER_GAP
            + PANEL_ITEM_LINE
            + PANEL_BOTTOM_PAD
            - PANEL_DIVIDER_LIFT;
        assert!((panel.extra_height - expected).abs() < 1e-9, "{}", panel.extra_height);
        assert!(panel.extra_height > 0.0);

        // Yalda is an "other" occasion with a muted bullet.
        let yalda = JalaliDate::new(1405, 9, 30).unwrap();
        let (panel, _) = panel_for(yalda, defaults, 1.0);
        assert_eq!(panel.event_count, 1);
        assert_eq!(panel.items[0].bullet, Some(PanelBullet::Other));
        assert_eq!(panel.items[0].lines, vec!["جشن شب یلدا، شب چلّه".to_string()]);

        // A day without occasions shows the muted message, no bullet.
        let empty = JalaliDate::new(1405, 9, 28).unwrap();
        let (panel, _) = panel_for(empty, defaults, 1.0);
        assert_eq!(panel.event_count, 0);
        assert_eq!(panel.items.len(), 1);
        assert_eq!(panel.items[0].bullet, None);
        assert_eq!(panel.items[0].lines.concat(), NO_EVENTS_TEXT);
        assert!(panel.extra_height > 0.0);

        // 1 Farvardin has three occasions, so the panel is taller than the
        // one-event panel and keeps the source order.
        let nowruz = JalaliDate::new(1405, 1, 1).unwrap();
        let (panel, _) = panel_for(nowruz, defaults, 1.0);
        assert_eq!(panel.event_count, 3);
        let bullets: Vec<_> = panel.items.iter().map(|item| item.bullet).collect();
        assert_eq!(
            bullets,
            vec![
                Some(PanelBullet::Holiday),
                Some(PanelBullet::Other),
                Some(PanelBullet::Holiday)
            ]
        );
        assert_eq!(panel.items[0].lines[0], "جشن نوروز/جشن سال نو");
        let (single, _) = panel_for(today, defaults, 1.0);
        assert!(panel.extra_height > single.extra_height);
    }

    #[test]
    fn event_times_parse_and_normalise() {
        assert_eq!(parse_event_time(""), Some(None));
        assert_eq!(parse_event_time("  "), Some(None));
        assert_eq!(parse_event_time("18:30"), Some(Some("18:30".to_string())));
        assert_eq!(parse_event_time("8:5"), Some(Some("08:05".to_string())));
        assert_eq!(parse_event_time("18"), Some(Some("18:00".to_string())));
        // Persian and Arabic-Indic digits are accepted and normalised.
        assert_eq!(parse_event_time("۱۸:۳۰"), Some(Some("18:30".to_string())));
        assert_eq!(parse_event_time("١٨:٣٠"), Some(Some("18:30".to_string())));
        assert_eq!(normalize_digits("۱۲۳۴۵۶۷۸۹۰"), "1234567890");
        // Out of range or non-numeric text is invalid.
        assert_eq!(parse_event_time("24:00"), None);
        assert_eq!(parse_event_time("18:60"), None);
        assert_eq!(parse_event_time("abc"), None);
        assert_eq!(parse_event_time("18:3x"), None);
        assert_eq!(parse_event_time(":30"), None);
        assert_eq!(parse_event_time("18:300"), None);
    }

    #[test]
    fn due_alarms_respect_the_lead_time_and_the_event_time() {
        let day = JalaliDate::new(1405, 9, 29).unwrap();
        let records = vec![(
            "1405-9-29".to_string(),
            vec![UserEventRecord {
                title: "جلسه".to_string(),
                time: "09:00".to_string(),
                at: Some("18:30".to_string()),
                notify_minutes: None,
            }],
        )];
        let (gy, gm, gd) = day.to_gregorian();
        let at = |hour, minute| {
            chrono::NaiveDate::from_ymd_opt(gy, gm as u32, gd as u32)
                .unwrap()
                .and_hms_opt(hour, minute, 0)
                .unwrap()
        };
        // One hour before: due from 17:30 until the event itself.
        assert!(due_alarms(&records, 60, at(17, 29)).is_empty());
        assert_eq!(due_alarms(&records, 60, at(17, 30)).len(), 1);
        assert_eq!(due_alarms(&records, 60, at(18, 29)).len(), 1);
        // A minute after the event it is no longer due.
        assert!(due_alarms(&records, 60, at(18, 31)).is_empty());
        // A day before: due exactly one day earlier.
        let alarm = at(18, 30) - chrono::Duration::minutes(24 * 60);
        assert_eq!(due_alarms(&records, 24 * 60, alarm).len(), 1);
        assert!(due_alarms(&records, 24 * 60, alarm - chrono::Duration::minutes(1)).is_empty());
        // Without a lead time the alarm is at the event time itself.
        assert!(due_alarms(&records, 0, at(18, 29)).is_empty());
        assert_eq!(due_alarms(&records, 0, at(18, 30)).len(), 1);
        // Records without a clock time never alarm.
        let untimed = vec![(
            "1405-9-29".to_string(),
            vec![UserEventRecord {
                title: "بدون ساعت".to_string(),
                time: "09:00".to_string(),
                at: None,
                notify_minutes: None,
            }],
        )];
        assert!(due_alarms(&untimed, 60, at(18, 30)).is_empty());

        // Per-event lead time overrides the global default.
        let custom = vec![(
            "1405-9-29".to_string(),
            vec![UserEventRecord {
                title: "جلسه".to_string(),
                time: "09:00".to_string(),
                at: Some("18:30".to_string()),
                notify_minutes: Some(10),
            }],
        )];
        // Global is 60 min, but record says 10 min => alarm at 18:20, not 17:30.
        assert!(due_alarms(&custom, 60, at(17, 30)).is_empty());
        assert!(due_alarms(&custom, 60, at(18, 20)).len() == 1);
        // None means use global.
        let fallback = vec![(
            "1405-9-29".to_string(),
            vec![UserEventRecord {
                title: "جلسه".to_string(),
                time: "09:00".to_string(),
                at: Some("18:30".to_string()),
                notify_minutes: None,
            }],
        )];
        assert!(due_alarms(&fallback, 60, at(17, 30)).len() == 1);
    }

    #[test]
    fn event_page_layout_grows_with_the_records() {
        // Empty and single-record days reserve one row for the message.
        assert_eq!(event_page_height(0), event_page_height(1));
        // Each extra record adds one row and its gap.
        let step = EVENT_ROW_HEIGHT + EVENT_ROW_GAP;
        for count in 1..5 {
            let delta = event_page_height(count + 1) - event_page_height(count);
            assert!((delta - step).abs() < 1e-9, "count {count}: {delta}");
        }
        for count in 0..5 {
            let page = event_page_height(count);
            let input = event_input_field(count);
            let add = event_input_button(count);
            let save = event_save_button(count);
            let cancel = event_cancel_button(count);
            for rect in [input, add, save, cancel] {
                assert!(rect.origin.x >= GRID_X);
                assert!(rect.origin.x + rect.size.width <= CALENDAR_WIDTH - GRID_X + 1e-9);
                assert!(rect.origin.y + rect.size.height < page);
            }
            for index in 0..count.max(1) {
                let row = event_row_rect(index);
                assert!(row.origin.y + row.size.height <= input.origin.y);
                let delete = event_row_delete_rect(index);
                assert!(delete.origin.x >= row.origin.x);
                assert!(delete.origin.x + delete.size.width <= row.origin.x + row.size.width);
                assert!((rect_center(delete).y - rect_center(row).y).abs() < 1e-9);
            }
            assert!(add.origin.x + add.size.width < input.origin.x);
            assert!(input.origin.y + input.size.height < save.origin.y);
            assert!(cancel.origin.x < save.origin.x);
            assert!((cancel.origin.y - save.origin.y).abs() < 1e-9);
        }
        let (title, subtitle, divider, section, row_top) = (
            EVENT_TITLE_CENTER_Y,
            EVENT_SUBTITLE_CENTER_Y,
            EVENT_DIVIDER_Y,
            EVENT_SECTION_Y,
            EVENT_ROW_TOP,
        );
        assert!(title > 10.0);
        assert!(title < subtitle);
        assert!(subtitle + 8.0 < divider);
        assert!(divider < section);
        assert!(section < row_top);
        let row_height = EVENT_ROW_HEIGHT;
        assert!(row_height >= 32.0);
    }

    #[test]
    fn user_note_is_listed_first_in_the_panel() {
        let defaults = fonts::TextSettings::default();
        let today = JalaliDate::new(1405, 9, 29).unwrap();
        let note = "سالگرد ازدواج";
        let (with_note, _) = panel_for_note(today, defaults, 1.0, Some(note));
        let (without, _) = panel_for(today, defaults, 1.0);
        assert_eq!(with_note.event_count, 1);
        assert_eq!(with_note.items.len(), 2);
        assert_eq!(with_note.items[0].bullet, Some(PanelBullet::User));
        assert_eq!(with_note.items[0].lines, vec![note.to_string()]);
        assert_eq!(with_note.items[1].bullet, Some(PanelBullet::Religious));
        assert!(with_note.extra_height > without.extra_height);

        // Several notes of one day are listed in order before the occasions.
        let ui = UiFonts::calendar(defaults, 1.0);
        let records = vec![
            UserEventRecord {
                title: "سالگرد ازدواج".to_string(),
                time: "09:30".to_string(),
                at: None,
                notify_minutes: None,
            },
            UserEventRecord {
                title: "قرار دکتر".to_string(),
                time: "14:05".to_string(),
                at: None,
                notify_minutes: None,
            },
        ];
        let multi = EventsPanel::new(today, height_for_rows(5), &ui, 1.0, &records);
        assert_eq!(multi.items.len(), 3);
        assert_eq!(multi.items[0].bullet, Some(PanelBullet::User));
        // Creation time is stored but not shown; only the optional event
        // clock (at) is shown when present.
        assert_eq!(multi.items[0].lines, vec!["سالگرد ازدواج".to_string()]);
        assert_eq!(multi.items[1].bullet, Some(PanelBullet::User));
        assert_eq!(multi.items[1].lines, vec!["قرار دکتر".to_string()]);
        assert_eq!(multi.items[2].bullet, Some(PanelBullet::Religious));
        // A two-record panel is taller than a one-record panel.
        let one = EventsPanel::new(today, height_for_rows(5), &ui, 1.0, &records[..1]);
        assert!(multi.extra_height > one.extra_height);

        // The optional event clock is shown when present.
        let timed = vec![UserEventRecord {
            title: "جلسه کاری".to_string(),
            time: "09:30".to_string(),
            at: Some("18:30".to_string()),
            notify_minutes: None,
        }];
        let timed_panel = EventsPanel::new(today, height_for_rows(5), &ui, 1.0, &timed);
        assert_eq!(
            timed_panel.items[0].lines,
            vec!["جلسه کاری، ساعت ۱۸:۳۰".to_string()]
        );

        // A note alone on a day without occasions replaces the empty message.
        let empty = JalaliDate::new(1405, 9, 28).unwrap();
        let (panel, _) = panel_for_note(empty, defaults, 1.0, Some(note));
        assert_eq!(panel.event_count, 0);
        assert_eq!(panel.items.len(), 1);
        assert_eq!(panel.items[0].bullet, Some(PanelBullet::User));

        // A long note wraps and grows the card.
        let long = concat!(
            "جشن شب یلدا، شب چلّهٔ ایرانیان با شعرخوانی و خوردن هندوانه و آجیل کنار خانواده ",
            "— برنامهٔ ویژهٔ این شب با حضور دوستان و آشنایان و موسیقی زنده تا بامداد ادامه دارد ",
            "و هر سال بزرگ‌تر از پارسال برگزار می‌شود"
        );
        let (wrapped, _) = panel_for_note(empty, defaults, 1.0, Some(long));
        assert!(wrapped.items[0].lines.len() > 1);
        let (short, _) = panel_for_note(empty, defaults, 1.0, Some(note));
        assert!(wrapped.extra_height > short.extra_height);
    }

    #[test]
    fn long_occasions_wrap_inside_the_panel() {
        // The longest title in the bundled data (7 Mehr 1405, 93 characters)
        // fits on one line at the default 14pt, but must wrap once the font
        // grows inside a small card.
        let date = JalaliDate::new(1405, 7, 7).unwrap();
        let events = events::events_on(1405, 7, 7);
        assert_eq!(events.len(), 3);
        assert!(events[1].title.chars().count() > 90);
        let settings = fonts::TextSettings {
            family: fonts::FontChoice::Vazirmatn,
            size: fonts::FONT_SIZE_MAX,
        };
        let zoom = MIN_ZOOM;
        let (panel, scale) = panel_for(date, settings, zoom);
        let ui = UiFonts::calendar(settings, zoom);
        let max_width = CALENDAR_WIDTH - 2.0 * GRID_X - PANEL_TEXT_INDENT * scale;
        assert_eq!(panel.event_count, 3);
        let long = &panel.items[1];
        assert!(long.lines.len() > 1, "expected wrapping, got {:?}", long.lines);
        assert_eq!(long.lines.join(" "), events[1].title);
        for line in &long.lines {
            assert!(text_ink_width(line, &ui.panel_item) <= max_width + 1e-6, "{line}");
        }
        // Each wrapped line adds one line height to the panel.
        let line_count: usize = panel.items.iter().map(|item| item.lines.len()).sum();
        assert!(line_count > panel.items.len());
        let expected_extra = PANEL_TOP_PAD + PANEL_HEADER_LINE * scale
            + PANEL_HEADER_GAP * scale
            + line_count as f64 * PANEL_ITEM_LINE * scale
            + (panel.items.len() - 1) as f64 * PANEL_ITEM_GAP * scale
            + PANEL_BOTTOM_PAD
            - PANEL_DIVIDER_LIFT;
        assert!((panel.extra_height - expected_extra).abs() < 1e-9);

        // Wrap every event of that day at every family/size/zoom stress
        // combination: no multi-word line may exceed the text column and no
        // text may be lost or reordered.
        for family in [
            fonts::FontChoice::Vazirmatn,
            fonts::FontChoice::Lahzeh,
            fonts::FontChoice::AradBlack,
        ] {
            for size in [fonts::FONT_SIZE_MIN, 14, 18, fonts::FONT_SIZE_MAX] {
                for zoom in [MIN_ZOOM, 1.0, MAX_ZOOM] {
                    let settings = fonts::TextSettings { family, size };
                    let ui = UiFonts::calendar(settings, zoom);
                    let scale = font_scale(settings, zoom);
                    let max_width = CALENDAR_WIDTH - 2.0 * GRID_X - PANEL_TEXT_INDENT * scale;
                    for event in &events {
                        let lines = wrap_text(event.title, &ui.panel_item, max_width);
                        assert_eq!(lines.join(" "), event.title, "{settings:?} zoom {zoom}");
                        for line in &lines {
                            // A single unbreakable word may overflow; every
                            // multi-word line must fit the column.
                            if line.split_whitespace().count() > 1 {
                                assert!(
                                    text_ink_width(line, &ui.panel_item) <= max_width + 1e-6,
                                    "{settings:?} zoom {zoom}: {line}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn panel_scale_follows_font_size_not_zoom() {
        let defaults = fonts::TextSettings::default();
        assert_eq!(font_scale(defaults, 1.0), 1.0);
        assert!((font_scale(defaults, 0.75) - 1.0 / 0.75).abs() < 1e-12);
        let large = fonts::TextSettings {
            family: fonts::FontChoice::Vazirmatn,
            size: 22,
        };
        assert!((font_scale(large, 1.0) - 22.0 / 14.0).abs() < 1e-12);
        // The panel always grows the card, at 100% and at 75% zoom, and a
        // larger font makes it taller.
        let date = JalaliDate::new(1405, 1, 1).unwrap();
        let (full, _) = panel_for(date, defaults, 1.0);
        let (small, _) = panel_for(date, defaults, 0.75);
        assert!(full.extra_height > 0.0 && small.extra_height > 0.0);
        // At 75% zoom the default 14pt font is drawn at 14/0.75 design
        // points, so its panel is never shorter than at 100%.
        assert!(small.extra_height >= full.extra_height - 1e-9);
        let eighteen = fonts::TextSettings {
            family: fonts::FontChoice::Lahzeh,
            size: 18,
        };
        let (large_panel, _) = panel_for(date, eighteen, 0.75);
        assert!(large_panel.extra_height > full.extra_height);
    }
}
