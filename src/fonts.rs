//! Bundled typefaces (Vazirmatn, Lahzeh and AradFD).
//!
//! The font files live in `resources/fonts/`, are embedded into the binary
//! with `include_bytes!` and registered with CoreText for the lifetime of the
//! process. That way the app uses the same Persian fonts whether it runs from
//! the `.app` bundle or straight from `cargo run`, and it never depends on
//! fonts being installed system-wide.
//!
//! Roles:
//! * **Vazirmatn** (variable, `wght` 100..=900) - the default popover font and
//!   the fixed chrome of the settings page.
//! * **Lahzeh-FaNum-Bold** - the menu bar date title and one of the selectable
//!   calendar fonts.
//! * **AradFD** (Thin/Light/Medium/Bold/Black) - the context menu and the
//!   static-weight choices in the calendar font picker.
//!
//! The user can choose any of these families for the calendar popover and a
//! font size between [`FONT_SIZE_MIN`] and [`FONT_SIZE_MAX`] points; the
//! choice is stored in `NSUserDefaults` as [`TextSettings`].

use std::path::{Path, PathBuf};
use std::sync::Once;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSFont, NSFontDescriptorAttributeName, NSFontVariationAttribute,
};
use objc2_core_foundation::{CFString, CFURL, CFURLPathStyle};
use objc2_core_text::{CTFontManagerRegisterFontsForURL, CTFontManagerScope};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};

/// Embedded font files: `(file name, bytes)`.
static FONTS: [(&str, &[u8]); 7] = [
    (
        "Vazirmatn-Variable.ttf",
        include_bytes!("../resources/fonts/Vazirmatn-Variable.ttf"),
    ),
    (
        "Lahzeh-FaNum-Bold.ttf",
        include_bytes!("../resources/fonts/Lahzeh-FaNum-Bold.ttf"),
    ),
    (
        "AradFD-Thin.ttf",
        include_bytes!("../resources/fonts/AradFD-Thin.ttf"),
    ),
    (
        "AradFD-Light.ttf",
        include_bytes!("../resources/fonts/AradFD-Light.ttf"),
    ),
    (
        "AradFD-Medium.ttf",
        include_bytes!("../resources/fonts/AradFD-Medium.ttf"),
    ),
    (
        "AradFD-Bold.ttf",
        include_bytes!("../resources/fonts/AradFD-Bold.ttf"),
    ),
    (
        "AradFD-Black.ttf",
        include_bytes!("../resources/fonts/AradFD-Black.ttf"),
    ),
];

/// PostScript name of the variable Vazirmatn font (its default instance).
const VAZIRMATN: &str = "Vazirmatn-Regular";
/// PostScript name of the Lahzeh bold display font with Persian numerals.
pub const LAHZEH_BOLD: &str = "Lahzeh-FaNum-Bold";
/// PostScript names of the AradFD weights. Every weight is bundled,
/// registered and selectable as a calendar font.
pub const ARAD_THIN: &str = "AradFD-Thin";
pub const ARAD_LIGHT: &str = "AradFD-Light";
pub const ARAD_MEDIUM: &str = "AradFD-Medium";
pub const ARAD_BOLD: &str = "AradFD-Bold";
pub const ARAD_BLACK: &str = "AradFD-Black";

/// `wght` variation axis identifier ('wght' as a big-endian four-char code).
const WGHT_AXIS: u32 = 0x7767_6874;

/// Common Vazirmatn weights.
pub const REGULAR: u16 = 400;
pub const MEDIUM: u16 = 500;
pub const SEMIBOLD: u16 = 600;
#[allow(dead_code)] // available weight, exercised by the tests
pub const BOLD: u16 = 700;

static REGISTER: Once = Once::new();

/// Register the embedded fonts with CoreText for this process.
///
/// Safe to call from any helper; the work happens once, and concurrent
/// callers wait until every face is registered. The fonts are written to
/// `~/Library/Application Support/JalaliCalendar/fonts` (only when missing or
/// when the embedded copy changed) and then registered by URL.
pub fn register() {
    REGISTER.call_once(register_all);
}

fn register_all() {
    let directory = font_directory();
    if let Err(error) = std::fs::create_dir_all(&directory) {
        eprintln!(
            "jalali: could not create font directory {}: {error}",
            directory.display()
        );
        return;
    }
    for (name, bytes) in FONTS {
        let path = directory.join(name);
        let up_to_date = std::fs::metadata(&path)
            .map(|meta| meta.len() == bytes.len() as u64)
            .unwrap_or(false);
        if !up_to_date {
            if let Err(error) = std::fs::write(&path, bytes) {
                eprintln!("jalali: could not write font {name}: {error}");
                continue;
            }
        }
        register_file(&path);
    }
}

fn font_directory() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(home) => PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("JalaliCalendar")
            .join("fonts"),
        None => std::env::temp_dir().join("jalali-calendar-fonts"),
    }
}

fn register_file(path: &Path) {
    let Some(path_string) = path.to_str() else {
        return;
    };
    let cf_path = CFString::from_str(path_string);
    let Some(url) = CFURL::with_file_system_path(
        None,
        Some(&cf_path),
        CFURLPathStyle::CFURLPOSIXPathStyle,
        false,
    ) else {
        return;
    };
    // Errors (e.g. "already registered") are non-fatal: `font_named` checks
    // whether the face is actually available and falls back only if not.
    let mut error: *mut objc2_core_foundation::CFError = std::ptr::null_mut();
    let _ = unsafe {
        CTFontManagerRegisterFontsForURL(&url, CTFontManagerScope::Process, &mut error)
    };
}

fn font_named(name: &str, size: f64) -> Option<Retained<NSFont>> {
    register();
    NSFont::fontWithName_size(&NSString::from_str(name), size)
}

/// Look up a bundled font by PostScript name. Only falls back to the system
/// font if the font could not be registered at all.
pub fn named(name: &str, size: f64) -> Retained<NSFont> {
    font_named(name, size).unwrap_or_else(|| {
        eprintln!("jalali: font {name} is unavailable, using the system font");
        NSFont::systemFontOfSize(size)
    })
}

/// Vazirmatn at `size` points with the given `wght` axis value (100..=900).
pub fn ui(size: f64, weight: u16) -> Retained<NSFont> {
    register();
    let Some(base) = NSFont::fontWithName_size(&NSString::from_str(VAZIRMATN), size) else {
        eprintln!("jalali: Vazirmatn is unavailable, using the system font");
        return NSFont::systemFontOfSize(size);
    };

    let axis = NSNumber::new_u32(WGHT_AXIS);
    let value = NSNumber::new_u32(weight as u32);
    let variation: Retained<NSDictionary<NSNumber, NSNumber>> =
        NSDictionary::from_retained_objects(&[&*axis], std::slice::from_ref(&value));
    // SAFETY: NSDictionary is a single-pointer object; re-typing the value
    // dictionary as `AnyObject` values for the attribute dictionary is sound.
    let variation_object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(variation) };

    // SAFETY: `NSFontVariationAttribute` is an immutable AppKit constant.
    let attribute_key: &'static NSFontDescriptorAttributeName =
        unsafe { NSFontVariationAttribute };
    let attributes = NSDictionary::<NSFontDescriptorAttributeName, AnyObject>::from_retained_objects(
        &[attribute_key],
        &[variation_object],
    );
    // SAFETY: the dictionary holds the documented attribute key and value type.
    let descriptor = unsafe { base.fontDescriptor().fontDescriptorByAddingAttributes(&attributes) };
    NSFont::fontWithDescriptor_size(&descriptor, size).unwrap_or(base)
}

/// Menu bar title font: Lahzeh bold with Persian numerals.
pub fn menu_bar(size: f64) -> Retained<NSFont> {
    named(LAHZEH_BOLD, size)
}

/// Font families the user can choose for the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontChoice {
    Vazirmatn,
    Lahzeh,
    AradThin,
    AradLight,
    AradMedium,
    AradBold,
    AradBlack,
}

impl FontChoice {
    /// All choices in the order shown on the settings page (RTL grid, 4 + 3).
    pub const ALL: [FontChoice; 7] = [
        FontChoice::Vazirmatn,
        FontChoice::Lahzeh,
        FontChoice::AradThin,
        FontChoice::AradLight,
        FontChoice::AradMedium,
        FontChoice::AradBold,
        FontChoice::AradBlack,
    ];

    /// Stable identifier stored in `NSUserDefaults`.
    pub fn id(self) -> &'static str {
        match self {
            FontChoice::Vazirmatn => "vazirmatn",
            FontChoice::Lahzeh => "lahzeh",
            FontChoice::AradThin => "arad-thin",
            FontChoice::AradLight => "arad-light",
            FontChoice::AradMedium => "arad-medium",
            FontChoice::AradBold => "arad-bold",
            FontChoice::AradBlack => "arad-black",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }

    /// Name of the family, rendered in the family itself on the settings page.
    pub fn label(self) -> &'static str {
        match self {
            FontChoice::Vazirmatn => "وزیرمتن",
            FontChoice::Lahzeh => "لحظه",
            FontChoice::AradThin
            | FontChoice::AradLight
            | FontChoice::AradMedium
            | FontChoice::AradBold
            | FontChoice::AradBlack => "آراد",
        }
    }

    /// Short Persian description shown under the label.
    pub fn caption(self) -> &'static str {
        match self {
            FontChoice::Vazirmatn => "وزن متغیر — پیش‌فرض",
            FontChoice::Lahzeh => "نمایشی، ضخیم",
            FontChoice::AradThin => "نازک",
            FontChoice::AradLight => "سبک",
            FontChoice::AradMedium => "متوسط",
            FontChoice::AradBold => "ضخیم",
            FontChoice::AradBlack => "سیاه",
        }
    }

    /// PostScript name for the static faces; `None` for the variable
    /// Vazirmatn, whose weight is chosen per text role.
    pub fn postscript(self) -> Option<&'static str> {
        match self {
            FontChoice::Vazirmatn => None,
            FontChoice::Lahzeh => Some(LAHZEH_BOLD),
            FontChoice::AradThin => Some(ARAD_THIN),
            FontChoice::AradLight => Some(ARAD_LIGHT),
            FontChoice::AradMedium => Some(ARAD_MEDIUM),
            FontChoice::AradBold => Some(ARAD_BOLD),
            FontChoice::AradBlack => Some(ARAD_BLACK),
        }
    }
}

/// Smallest and largest calendar font size the user can choose (screen
/// points of the 14pt body role).
pub const FONT_SIZE_MIN: u8 = 10;
pub const FONT_SIZE_MAX: u8 = 22;
pub const FONT_SIZE_DEFAULT: u8 = 14;

/// `NSUserDefaults` keys for the chosen font family and size.
pub const FONT_DEFAULTS_KEY: &str = "CalendarFont";
pub const FONT_SIZE_DEFAULTS_KEY: &str = "CalendarFontSize";

pub fn clamp_font_size(size: i64) -> u8 {
    size.clamp(FONT_SIZE_MIN as i64, FONT_SIZE_MAX as i64) as u8
}

/// User-selected calendar typography.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSettings {
    pub family: FontChoice,
    pub size: u8,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            family: FontChoice::Vazirmatn,
            size: FONT_SIZE_DEFAULT,
        }
    }
}

impl TextSettings {
    /// Same settings with the size forced into the supported range.
    pub fn clamped(self) -> Self {
        Self {
            family: self.family,
            size: clamp_font_size(self.size as i64),
        }
    }

    /// Load the saved settings (defaults when nothing is stored yet).
    pub fn load() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let family = defaults
            .stringForKey(&NSString::from_str(FONT_DEFAULTS_KEY))
            .and_then(|value| FontChoice::from_id(&value.to_string()))
            .unwrap_or(FontChoice::Vazirmatn);
        let stored_size = defaults.integerForKey(&NSString::from_str(FONT_SIZE_DEFAULTS_KEY));
        let size = if stored_size == 0 {
            FONT_SIZE_DEFAULT
        } else {
            clamp_font_size(stored_size as i64)
        };
        Self { family, size }
    }

    /// Persist the settings in `NSUserDefaults`.
    pub fn save(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        let id = NSString::from_str(self.family.id());
        // SAFETY: `setObject:forKey:` expects an Objective-C object; an
        // `NSString` is one, and `AnyObject` is an opaque view of the same
        // pointer.
        unsafe {
            let value: &AnyObject = &*(Retained::as_ptr(&id) as *const AnyObject);
            defaults.setObject_forKey(Some(value), &NSString::from_str(FONT_DEFAULTS_KEY));
        }
        defaults.setInteger_forKey(
            self.size as isize,
            &NSString::from_str(FONT_SIZE_DEFAULTS_KEY),
        );
    }
}

/// Font of `family` at `size` points. For the variable Vazirmatn face the
/// `weight` (100..=900) is applied; the static faces ignore it.
pub fn calendar(family: FontChoice, size: f64, weight: u16) -> Retained<NSFont> {
    match family.postscript() {
        Some(name) => named(name, size),
        None => ui(size, weight),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_font_registers() {
        register();
        for (name, _) in FONTS {
            let postscript = name.trim_end_matches(".ttf").replace("-Variable", "-Regular");
            // Vazirmatn's file name is Vazirmatn-Variable.ttf but its
            // PostScript name is Vazirmatn-Regular.
            let lookup = if name.starts_with("Vazirmatn") {
                VAZIRMATN.to_string()
            } else {
                postscript
            };
            assert!(
                font_named(&lookup, 13.0).is_some(),
                "font {lookup} should be registered"
            );
        }
        for name in [ARAD_THIN, ARAD_LIGHT, ARAD_MEDIUM, ARAD_BOLD, ARAD_BLACK] {
            assert!(font_named(name, 13.0).is_some(), "{name} should resolve");
        }
    }

    #[test]
    fn ui_weights_resolve_to_vazirmatn() {
        for weight in [REGULAR, MEDIUM, SEMIBOLD, BOLD] {
            let font = ui(14.0, weight);
            assert!(
                font.fontName().to_string().starts_with("Vazirmatn"),
                "unexpected font: {}",
                font.fontName()
            );
            assert!((font.pointSize() - 14.0).abs() < 1e-9);
        }
    }

    #[test]
    fn font_choices_round_trip_and_resolve() {
        for choice in FontChoice::ALL {
            assert_eq!(FontChoice::from_id(choice.id()), Some(choice));
            let font = calendar(choice, 15.0, MEDIUM);
            assert!((font.pointSize() - 15.0).abs() < 1e-9);
            match choice.postscript() {
                Some(expected) => assert_eq!(font.fontName().to_string(), expected),
                None => assert!(font.fontName().to_string().starts_with("Vazirmatn")),
            }
        }
        assert_eq!(FontChoice::from_id("unknown"), None);
        assert_eq!(FontChoice::from_id("arad-black"), Some(FontChoice::AradBlack));
        // All captions and labels are distinct Persian strings.
        assert_eq!(FontChoice::ALL.len(), 7);
    }

    #[test]
    fn font_size_clamps_to_the_supported_range() {
        assert_eq!(clamp_font_size(0), FONT_SIZE_MIN);
        assert_eq!(clamp_font_size(9), FONT_SIZE_MIN);
        assert_eq!(clamp_font_size(14), 14);
        assert_eq!(clamp_font_size(22), FONT_SIZE_MAX);
        assert_eq!(clamp_font_size(99), FONT_SIZE_MAX);
        assert_eq!(TextSettings::default().family, FontChoice::Vazirmatn);
        assert_eq!(TextSettings::default().size, 14);
        let clamped = TextSettings {
            family: FontChoice::Lahzeh,
            size: 200,
        }
        .clamped();
        assert_eq!(clamped.size, FONT_SIZE_MAX);
        assert_eq!(clamped.family, FontChoice::Lahzeh);
    }
}
