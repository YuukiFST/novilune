//! How much the interface may move.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motion {
    /// Whatever Windows is set to.
    #[default]
    System,
    Full,
    Reduced,
}

impl Motion {
    pub fn is_reduced(self) -> bool {
        match self {
            Self::System => !animations_enabled(),
            Self::Full => false,
            Self::Reduced => true,
        }
    }
}

/// "Animation effects" in Settings > Accessibility > Visual effects.
#[cfg(windows)]
fn animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: this query writes one BOOL through the pointer, which outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}

#[cfg(not(windows))]
fn animations_enabled() -> bool {
    true
}
