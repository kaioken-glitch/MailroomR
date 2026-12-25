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

pub fn theme() -> Theme {
    Theme::custom("Mailroom", Palette {
        background: bg(),
        text: ink(),
        primary: TEAL,
        success: color!(0x16A34A),
        warning: color!(0xD97706),
        danger: color!(0xDC2626),
    })
}
