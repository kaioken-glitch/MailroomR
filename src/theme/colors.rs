use iced::theme::{Palette, Theme};
use iced::{Color, color};
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(true);
pub const TEAL: Color = color!(0x0D9488);

pub fn toggle() { DARK.fetch_xor(true, Ordering::Relaxed); }
pub fn dark() -> bool { DARK.load(Ordering::Relaxed) }
fn pick(light: Color, night: Color) -> Color { if dark() { night } else { light } }

pub fn bg() -> Color { pick(color!(0xF6F7F7), color!(0x161616)) }
pub fn side() -> Color { pick(color!(0xEEF1F1), color!(0x0E0E0E)) }
pub fn surface() -> Color { pick(color!(0xFFFFFF), color!(0x1D1D1D)) }
pub fn line() -> Color { pick(color!(0xE2E6E6), color!(0x292929)) }
pub fn ink() -> Color { pick(color!(0x17201F), color!(0xEAEFEE)) }
pub fn muted() -> Color { pick(color!(0x66706F), color!(0x98A3A1)) }
pub fn tint() -> Color { pick(color!(0xDCF3F0), color!(0x17302E)) }

/// Status colours, for dots and icons. Teal stays for buttons, selection, focus and links.
/// Never the only signal: pair each with a shape or a word.
pub const GREEN: Color = color!(0x22C55E);
pub const RED: Color = color!(0xEF4444);
pub const AMBER: Color = color!(0xF59E0B);
pub const GREY: Color = color!(0x8A8A8A);

/// The same meanings as text: darker in the light theme so small words stay readable.
pub fn green() -> Color { pick(color!(0x15803D), GREEN) }
pub fn red() -> Color { pick(color!(0xB91C1C), RED) }
pub fn amber() -> Color { pick(color!(0xB45309), AMBER) }

pub fn theme() -> Theme {
    Theme::custom("Mailroom", Palette {
        background: bg(),
        text: ink(),
        primary: TEAL,
        success: GREEN,
        warning: AMBER,
        danger: RED,
    })
}
