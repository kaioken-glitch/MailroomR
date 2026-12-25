/// Spacing built from a base unit x, as in the cheat sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    x: f32,
}

impl Spacing {
    pub const COMPACT: Self = Self { x: 12.0 };
    pub const DEFAULT: Self = Self { x: 16.0 };
    pub const ROOMY: Self = Self { x: 20.0 };

    pub fn best_friends(self) -> f32 { self.x * 0.5 }
    pub fn friends(self) -> f32 { self.x }
    pub fn casual_friends(self) -> f32 { self.x * 1.5 }
}

/// Type sizes. Matches the Support screen.
pub const BODY: f32 = 14.0;
pub const TITLE: f32 = 20.0;
