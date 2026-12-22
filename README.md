# تقویم جلالی · Jalali Calendar

A native macOS menu bar app that shows the current Persian (Jalali) date and
opens a monthly calendar popover when clicked. Written in Rust on top of
AppKit (`NSStatusItem` + `NSPopover`) with no webview, Electron or Tauri.

`یکشنبه ۲۹ آذر`

![Calendar popover, Azar 1405](docs/preview-dark.png)

A six-row month (Khordad 1405) grows the popover by one week row (94pt):

![Six-row month, Khordad 1405](docs/preview-6rows.png)

Clicking a day opens its occasions panel below the calendar (1 Farvardin 1405
has three occasions):

![Occasions panel for 1 Farvardin 1405](docs/preview-events.png)

## Features

- Menu bar title with Persian weekday, day and month in Persian numerals,
  rendered with the bundled **Lahzeh-FaNum-Bold** font.
- Native popover anchored to the status item, drawn entirely with CoreGraphics
  and CoreText in the bundled **Vazirmatn** variable font:
  - RTL layout, Saturday-first week, full Persian weekday names.
  - Header on the right with the title `تقویم شمسی` and, with clear air
    between the two lines, today's Jalali + Gregorian date
    (`۲۹ آذر ۱۴۰۵ مصادف با ۲۰ دسامبر ۲۰۲۶`), independent of the month being
    viewed. If the chosen font makes the block wider than the room left of
    the settings button or too tall for its band, both lines shrink together
    just enough to fit.
  - Top row: the `تنظیمات` (settings) button alone at the far left, opposite
    the title.
  - Second row, centred below the title: `ماه بعد` (next month, ‹),
    `امروز` (jump back to today, target icon), the displayed month label and
    `ماه قبل` (previous month, ›), with hover feedback and year transitions
    (Esfand ⇄ Farvardin). The group stays centred at every font size and zoom,
    with a clear margin above (14pt between the header band and the row) and
    below (the weekday strip starts about 17pt under the buttons).
  - Tall 86pt day cells whose three rows — Jalali day number, Gregorian
    subline and event dot — are laid out from their measured ink: the cell's
    free height is shared between the top margin, the day→subline gap, the
    subline→dot gap and the bottom margin, so the rows keep clear air between
    them at every font family, size and zoom, including the smallest 75%
    card where the text keeps its screen size while the cell shrinks.
  - Cells keep a clear margin on every side: an 8pt gap between neighbouring
    cells both across and down (the 4pt reference gap plus 2pt around each
    cell), so the seven columns never look glued together even at 75% zoom.
  - Today highlighted as an expanded white card; official holidays (Fridays
    and time.ir `is_holiday` days) outlined in red with a red dot; Hijri
    occasions (non-holiday) outlined in green with a green dot.
  - Cells outside the month show no fill and a dim leading `۰` / trailing
    running day number, like the reference design.
  - Legend footer explaining the red, green and today markers.
  - Popover height adapts to the month: 5 rows (707pt) or 6 rows (801pt).
  - **Resizable**: drag the grip on the bottom edge up/down to zoom the whole
    card uniformly between 75% and 175% (limited by the visible screen area),
    or drag the bottom corners left/right. The chosen size is remembered
    across launches.
  - Hovering a day shows its Jalali/Gregorian date and any holidays or
    occasions on that day as a tooltip.
  - **Occasions panel**: clicking any day of the displayed month selects it
    (blue ring) and opens a panel below the legend listing that day's
    occasions, wrapped and right-aligned, each with a coloured bullet (red
    for official holidays, green for religious occasions, muted for other
    observances). The card grows to fit the wrapped list and shrinks back
    when the day is clicked again; a day without occasions shows
    `برای این روز مناسبتی ثبت نشده است`. Changing month, pressing `امروز`
    or reopening the popover clears the selection.
  - **Your own events**: right-click a day cell to manage that day's event
    records on a dedicated event page (add, edit and delete each one); each
    record keeps the local time it was written and can have an optional clock
    time, both shown beside its title. The page follows the calendar's zoom,
    so its width always matches the calendar's. They are saved locally and
    listed above the occasions when the day is clicked, and a small blue dot
    marks days that have any.
  - **Alarms**: when an event's clock time (minus the lead time configured in
    the settings) arrives, a red banner is shown over the weekday strip, the
    popover opens and a system notification is posted.
  - **Settings page** (settings button at the top left) with two tabs:
    **ظاهر** for the calendar font family and size (with a live preview) and
    **اعلان‌ها** for the alarm lead time (day / hour / minute dropdowns and
    numbers). Everything is remembered across launches.
- Right-click on the menu bar item opens a context menu (quit, in the bundled
  **AradFD-Medium** font).
- Refreshes every 30 seconds, so a midnight rollover is picked up promptly;
  also refreshes immediately after the Mac wakes from sleep.
- Follows the system timezone and clock; no Dock icon and no application
  window (`LSUIElement` / accessory app).

## Requirements

- macOS 11 or newer, Apple Silicon or Intel.
- Rust stable (1.73+) and the Xcode Command Line Tools (`xcode-select --install`).

## Build, test, run

```sh
cargo test          # calendar, formatting, event and UI layout unit tests
cargo run           # run from the terminal (menu bar item appears)
```

Build a real `.app` bundle:

```sh
./scripts/bundle.sh         # or: make bundle
open "dist/Jalali Calendar.app"
```

The bundle is self-contained (a single Rust binary, `Info.plist`, the font
files and `AppIcon.icns`), ad-hoc code signed, and keeps running without a
terminal. Quit it by right-clicking the menu bar item or with
`pkill -f jalali-menu-bar` (there is no Dock icon).

The app icon is `resources/AppIcon.icns`, generated from
`resources/AppIcon.svg` (a calendar glyph on a rounded, warm off-white
square). To regenerate it after changing the SVG, render it with
`rsvg-convert`, compose it with a background, and run `iconutil -c icns` over
the resulting `.iconset`.

## Fonts

The app does not use system fonts for its own UI. The typefaces live in
`resources/fonts/`, taken from the Sage theme's `public/fonts` folder
(`AradFD-*.ttf` directly; the two `.woff2`-only faces, Vazirmatn and
Lahzeh-FaNum, converted to `.ttf` so CoreText can load them):

| Font | Role |
| --- | --- |
| `Vazirmatn-Variable.ttf` | Default calendar font, using the variable `wght` axis (400–600) for titles, controls, day numbers, legend and occasions panel; also every piece of the settings page and font chips' chrome. |
| `Lahzeh-FaNum-Bold.ttf` | Menu bar date title (13pt); also selectable as a calendar font. |
| `AradFD-Medium.ttf` | Context menu item (`خروج از تقویم جلالی`, 13pt). |
| `AradFD-Thin/Light/Bold/Black.ttf` | Selectable calendar fonts (and registered as the available AradFD palette, exercised by the font tests). |

All seven files are embedded into the binary with `include_bytes!`, written on
first launch (or when changed) to
`~/Library/Application Support/JalaliCalendar/fonts`, and registered with
CoreText for the process (`CTFontManagerRegisterFontsForURL`). That makes
`cargo run` and the `.app` bundle behave identically. The bundle additionally
ships the fonts in `Contents/Resources/fonts` with `ATSApplicationFontsPath`,
and `fonts::named` / `fonts::ui` only fall back to the system font if a bundled
face fails to register.

## Resizing the popover

The card is drawn in a fixed 988-point design space and scaled uniformly, so
resizing never distorts the layout or typography. The small pill centred on
the bottom edge is the resize handle:

- drag it **down** to grow the card, **up** to shrink it (up/down cursor);
- drag the **bottom-left / bottom-right corner** outwards or inwards to do the
  same with a left/right cursor.

Zoom is clamped to 75%–175% and to what fits inside the screen's visible
frame. The size is saved in `NSUserDefaults` (`CalendarZoom`) when the mouse
is released, so the popover reopens at the size you chose; month changes keep
the current zoom while still adding/removing the extra week row for six-row
months. The 100% size is 988×707 for five rows and 988×801 for six.

![Popover at 125% zoom](docs/preview-zoomed.png)

## Settings

The settings button (`تنظیمات`) at the top left opens a settings page that
keeps the calendar's current width (it follows the zoom rather than resizing
the popover), with two tabs. All three pages (calendar, settings and event
editor) share one set of typography roles — page title, subtitle, button,
section heading, body, caption and value — drawn in the chosen font family
and screen-sized from the chosen font size (`role × size / 14`), so zooming
out never shrinks text and equivalent elements have the same size on every
page. The settings chrome, event page rows, native inputs and notification
controls update live while you change the settings:

### ظاهر (appearance)

- **Font family** — chips for Vazirmatn, Lahzeh, AradFD Thin, Light, Medium,
  Bold and Black, each label drawn in its own face. The choice applies to
  every text in the calendar card (title, controls, weekdays, day numbers,
  Gregorian sublines, legend and the occasions panel).
- **Font size** — a slider from 10pt to 22pt (default 14pt), with `−` / `+`
  buttons, plus a live preview of four day cells (today, marked, unmarked).
- **`بازنشانی`** restores Vazirmatn at 14pt; **`بازگشت`** returns to the
  calendar.

The font size is a **screen size**: shrinking the card with the resize grip
never shrinks the text, it only gives it less room, and the layout adapts
(controls widen from their measured labels, the header date line shrinks if
needed, and inside each day cell the day number, subline and dot are placed
from their measured ink so the three rows keep clear gaps even at 75% zoom
with 22pt text). Font family and size are stored in `NSUserDefaults` as
`CalendarFont` (e.g. `vazirmatn`, `lahzeh`, `aradblack`) and
`CalendarFontSize` (integer points).

![Settings page, appearance tab](docs/preview-settings.png)

### اعلان‌ها (notifications)

The lead time before an event's alarm: three rows, each a unit dropdown
(روز / ساعت / دقیقه) and a number. Typed Persian or Arabic-Indic digits are
normalised to English on save (and written back into the fields), values are
clamped to their unit (days ≤ 30, hours ≤ 23, minutes ≤ 59) and the total is
stored in `NSUserDefaults` (`CalendarNotifyMinutes`), so the page always
reopens with the canonical day / hour / minute split. The summary under the
save button shows the active lead time, e.g. `اعلان ۱۳ ساعت و ۴۵ دقیقه قبل از
رویداد`.

![Settings page, notifications tab](docs/preview-settings-notifications.png)

Calendar with Lahzeh at 18pt, and the same font inside the 75% card with a
selected day (text keeps its screen size, the card grows by the zoomed panel):

![Calendar with Lahzeh 18pt](docs/preview-lahzeh.png)

![Lahzeh 18pt at 75% zoom with occasions panel](docs/preview-events-zoom75.png)

## Holidays and occasions

Holidays and occasions for the current Jalali year (1405) are loaded from
[time.ir/event-year](https://www.time.ir/event-year) and bundled offline in
`src/events_data.rs` (234 events for 1405), so the app never waits on the
network while drawing.

- **Red — تعطیل رسمی**: Fridays, plus every day time.ir flags as `is_holiday`
  (e.g. Nowruz, Eid al-Fitr, official mourning days).
- **Green — ولادت و مناسبت مذهبی**: non-holiday occasions originating from the
  Hijri calendar (births, martyrdom commemorations, …). Red wins over green.
- **No marker**: cultural/national/international observances (Yalda, Teachers'
  Day, …) are still stored and shown in the day's tooltip and in the
  occasions panel when the day is clicked.

Clicking a day cell lists every occasion of that day in the occasions panel
below the legend (up to three on 1 Farvardin; 188 days of 1405 carry at least
one occasion). The panel header repeats the selected date in full
(`یکشنبه ۲۹ آذر ۱۴۰۵`) with a count on the left (`۲ مناسبت`) or `بدون مناسبت`,
followed by the wrapped titles. The same bundled data backs both the panel and
the tooltip, and it matches the saved time.ir page (`monasebatha.txt`).

![Occasions panel for a day without occasions](docs/preview-events-empty.png)

Refresh the data after time.ir updates it:

```sh
python3 scripts/fetch_events.py                 # fetches the live page
python3 scripts/fetch_events.py --html page.html  # or parse a saved copy
```

The script updates `EVENTS_YEAR` and the table; years without bundled data
simply show Fridays as holidays.

## Your own events

Right-click any day of the displayed month to open the event page, a full
internal page with the day's full date and one row per event record. The page
follows the calendar's zoom (at 75% it is 741pt wide like the calendar, at
100% 988pt), so it never changes the popover's width:

- **any number of records per day**: type in the input line and press
  `افزودن` (or Enter) to add a record; click a row to load it into the line
  and `ثبت تغییر` updates it; the `×` at the left of a row deletes it;
- each record stores the local time it was added (`HH:mm` in
  `NSUserDefaults`) and shows it beside the title (e.g. `سالگرد ازدواج ۱۵:۴۸`)
  both on the page and in the occasions list; editing keeps the original
  time;
- the labelled clock field (`ساعت (اختیاری)`) next to the title field takes an
  **optional event time** — type hour and minute such as `18:30`, `8:5` or
  just `18`; Persian and Arabic-Indic digits are accepted and normalised to
  English. An invalid clock is flagged in red instead of dropping the input.
  The time is stored with the record and shown as `ساعت ۱۸:۳۰` in the row and
  in the occasions list;
- each event can also have its own **notification lead time** (the row under
  the fields). The popup selects `پیش‌فرض` or a unit (`روز` / `ساعت` / `دقیقه`)
  and the number field sets the value:
  - `پیش‌فرض` → use the global notification lead time from Settings > اعلان‌ها.
  - a specific value → this event uses its own lead time (for example `جلسه کاری`
    = `۱ ساعت` before, `خرید منزل` = `۱۰ دقیقه` before).
  The per-event value is saved with the record (`notifyMinutes`, minutes). If a
  record has no per-event value (or was created before this feature), the global
  setting is used automatically.
- `ذخیره` writes every record and goes back, `لغو` (or Escape) discards the
  whole draft;
- the page grows and shrinks with the number of records, so the rows never
  collide with the input line or the actions;
- clicking the events block in the occasions panel opens the same page
  again, so existing records are one click away from being edited or
  deleted;
- days with records show a small blue dot in their top-left corner and each
  record is listed first in the occasions panel (blue bullet, bright text)
  when the day is clicked, above the bundled time.ir occasions;
- records are stored in `NSUserDefaults` under `CalendarUserEvents` as a
  dictionary of `year-month-day` → an array of `{title, time}` dictionaries,
  so they survive relaunches (values written by older versions read as
  records without a time, one per line).

The event page (right click on 29 Azar) and the same day selected with its
note listed above the bundled occasion:

![Event page](docs/preview-event-editor.png)

![A user event above the occasions](docs/preview-user-event.png)

When the alarm of an event falls due (its clock time minus the configured
lead time), the app opens the popover and shows a red banner over the weekday
strip; clicking the banner (or its `×`) dismisses it. A system notification
with the same text is posted through `osascript` at the same moment. Each
alarm only fires once per run.

![Alarm banner](docs/preview-alarm.png)

## Project layout

```
src/
  calendar.rs      Jalali <-> Gregorian conversion, leap years, month lengths,
                   weekdays, Saturday-first positioning, Persian numerals,
                   header/subtitle formatting. Pure Rust, fully unit tested.
  date_service.rs  Current date in the system timezone (chrono::Local) and the
                   optional JALALI_VERIFY_TODAY override.
  events.rs        Event classification (holiday / religious / other), day
                   markers and lookups into the bundled data.
  events_data.rs   Generated table of time.ir events for 1405.
  fonts.rs         Embedded font registration and Vazirmatn/Lahzeh/AradFD
                   lookups.
  notify.rs        Alarm lead time (day / hour / minute rows) in NSUserDefaults.
  user_events.rs   The user's own per-day records (title, written time,
                   optional clock time), persisted in NSUserDefaults.
  menu_bar.rs      NSStatusBar / NSStatusItem creation and title updates.
  popover.rs       NSPopover lifecycle, anchoring, show/close behaviour and
                   content-size updates when the month row count changes.
  calendar_ui.rs   Custom NSView that draws the card, controls, grid, icons,
                   legend, settings page and occasions panel with
                   CoreGraphics/CoreText, and handles mouse interaction
                   (navigation, hover, tooltips, today, day selection, font
                   settings and drag-to-resize).
  app.rs           NSApplication setup, status-item wiring, context menu,
                   midnight timer, wake notification and the headless
                   verification mode.
  main.rs          Module tree and entry point.
```

Calendar and event logic are independent of AppKit so they can be tested
without a GUI.

## Calendar accuracy

The conversion uses the arithmetic 33-year-cycle algorithm from
`jalaali-js` (Borkowski's algorithm), valid for Jalali years -61..=3177.
Unit tests cover:

- Gregorian → Jalali and Jalali → Gregorian known dates (including Nowruz).
- A day-by-day round trip through the Julian Day Number over 1925–2075.
- Leap years (`Esfand` 30 days) and month lengths.
- Weekday calculation cross-checked against `chrono` for 1990–2050.
- Saturday-first column positioning and 5/6 week-row counts.
- Month navigation and year transitions.
- Persian numeral formatting, menu bar, month header and today subtitle strings.
- Bundled event ordering/validity, holiday/religious classification (e.g.
  9, 22 and 29 Azar green; 1 and 25 Farvardin, 6 Khordad and 22 Bahman red;
  Yalda as a non-marking "other" occasion), and that other years have no
  bundled events.
- UI layout (centred navigation row, settings button on the left, RTL cells,
  heights), off-month cell indices, responsive controls at every font size
  and zoom, day-cell text spacing, and
  the occasions panel (height growth per event and per wrapped line, empty
  day message, long titles wrapping inside the text column across font
  families, sizes and zooms).

## Rendering notes

- Text is shaped with CoreText (`CTLineCreateWithAttributedString`) and drawn
  with `CTLineDraw` at an explicit text position. The view is flipped, so the
  text matrix is set to `(1, 0, 0, -1, 0, 0)` before positioning; without it
  glyphs render upside down.
- Each line is centred using its tight glyph-path ink bounds
  (`CTLineGetBoundsWithOptions(.useGlyphPathBounds)`), so labels line up
  optically with the reference rather than by font metrics.
- Font smoothing (stem darkening) is disabled on the context
  (`set_should_smooth_fonts(false)`, `set_allows_font_smoothing(false)`) and
  subpixel positioning is on, which matches the reference's grayscale
  antialiasing weight. Font roles and weights were calibrated against the
  reference screenshot's ink mass.
- Day cells lay out the day number, Gregorian subline and dot as a centred
  column inside the 86pt cell from their measured ink (`CellTextLayout`): the
  tallest Persian digit and the tallest Gregorian short date (month names
  include descenders such as `ژ`) set the ink heights, and the remaining
  height is shared out by fixed proportions — 33% above the day, 24% between
  day and subline, 17% between subline and dot and 26% below the dot (an
  unmarked cell without a dot uses 36% / 25% / 39%). A larger font or a
  zoomed-out card therefore takes space from the margins and gaps
  proportionally instead of letting the rows touch; at the default 14pt /
  100% the gaps are about 15pt and 10.5pt and stay at least 5.4pt and 3.8pt
  on screen for the largest 22pt text in the 75% card.
  Cells are separated by 8pt (`CELL_GAP`: 4pt reference gap plus a 2pt margin
  on each side), which also sets the grid's width and height.
- Zooming is a single `CGContext` CTM scale applied before drawing in the
  design space; hit-testing divides the mouse location by the zoom, and drag
  deltas are measured in screen coordinates so the moving popover window does
  not feed back into the resize.

## Development helpers

Setting `JALALI_VERIFY_DIR` runs a headless self-check instead of the normal
event loop: it records the real status-item state (title, font, window frame,
target/action wiring), simulates a click on the menu bar button (checking that
the popover opens and closes), renders dark PNG snapshots of the calendar view
(`calendar.png` for the current month and `calendar-6rows.png` for Khordad
1405, checking that the popover resizes from 707 to 801 points of content and
back), writes everything to that directory and exits. Before switching to the
defaults it captures `calendar-saved.png` exactly as the user's saved
typography and zoom render the card. This is handy on
machines where screen capture is not available.

It also checks the occasions panel through real synthetic clicks on the day
cells: 29 Azar (today, one religious occasion, 988×777), 28 Azar (no
occasions, empty-day message), 30 Azar (Yalda, muted bullet), 1 Farvardin
(three occasions, 988×826), 3 Khordad in a six-row month (988×895), the
second click on the same day deselecting and shrinking the card back to
707pt, a month-navigation click clearing the selection, and a selected day
with Lahzeh 18pt inside the 75% card (741×608). Snapshots are written as
`events-*.png`.

The event page is exercised through its real handlers too: a right click on
29 Azar opens it, two records are added through the input line and the
`افزودن` button (`event-editor.png`), `ذخیره` stores both (re-read from
`NSUserDefaults` to prove they round-trip), clicking the day lists them above
the occasion and grows the card to 826pt (`events-user.png`), clicking the
events block in the panel reopens the page, one record is edited through its
row and saved again, right-clicking the day pre-fills the page, deleting both
rows and saving shrinks the card back, `لغو` discards the draft, and opening
the page from the 75% card still shows the same 100% page
(`event-editor-zoom75.png`). The user's own records for that day are restored
afterwards. It also checks that the clock field is visible on the event page,
types a clock time with Persian digits (`۱۸:۳۰`), snapshots the page
(`event-editor-time.png`), checks that it is stored as `18:30`, adds a new
record with a title and an hour:minute clock (`جلسه کاری`, `۹:۵` → `09:05`),
and confirms the clock field is hidden again after saving. Then it fires the
alarm an hour before with a synthetic clock, verifies the banner appears once,
snapshots it (`alarm.png`) and dismisses it.

Resizing is checked too: it zooms to 125% (verifying the view and popover
grow to 1235×884 content / 1261×910 window, and that a six-row month at that
zoom is 1002pt tall), renders `calendar-zoomed.png`, returns to 100%, then
sends a synthetic press-drag-release 70.7pt (10% of 707) down on the bottom
edge and checks that the view zooms to 110% (1087×778) and that
`NSUserDefaults` stores the zoom on mouse-up.

The settings page is opened by clicking `تنظیمات`, exercised with real clicks
on the Lahzeh chip, `+`/`−` and the slider (`settings.png`,
`settings-arad22.png`, `calendar-lahzeh19.png`, `calendar-lahzeh18.png`,
`calendar-zoom75.png`), and stress-tested with Vazirmatn at 22pt at 100% and
75% zoom (`calendar-22.png`, `calendar-22-zoom75.png`). On the notifications
tab it sets the three unit dropdowns and types Persian digit values, saves and
checks that the values were normalised to English and persisted as one total
(`settings-notifications.png`). The verification run saves and restores the
user's `CalendarFont`, `CalendarFontSize`, `CalendarZoom`, `CalendarNotifyMinutes`
and `CalendarUserEvents` defaults exactly, so it never changes how the real app
looks.

Pair it with `JALALI_VERIFY_TODAY=1405-09-29` (a Jalali `year-month-day`) to
pin "today" to 29 Azar 1405, which reproduces the reference design:

```sh
JALALI_VERIFY_DIR=/tmp/jalali-verify JALALI_VERIFY_TODAY=1405-09-29 \
  ./target/debug/jalali-menu-bar
```

`docs/preview-*.png` are the snapshots from this verification run:
`preview-dark.png` (988×707), `preview-6rows.png` (988×801),
`preview-zoomed.png` (1235×884 at 125%), `preview-events.png` (1 Farvardin,
988×826), `preview-events-empty.png` (988×777), `preview-settings.png`
(988×590), `preview-lahzeh.png` (988×707) and `preview-events-zoom75.png`
(741×608). When no day is selected the card shows only the calendar; the
occasions panel and selection ring appear only after a day is clicked.

## Future work

- Launch at login (`SMAppService` on macOS 13+) is intentionally not
  implemented yet; the app is already an `LSUIElement` agent, so enabling it
  later is a small addition.
- Fetch/refresh events for future years automatically; currently a new year
  needs `scripts/fetch_events.py --year <year>` and a rebuild.
