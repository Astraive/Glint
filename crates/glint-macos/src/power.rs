//! Battery and power source as `pmset`, the documented tool for it, reports
//! them.

use glint_events::Battery;
use glint_platform::{CapabilityError, CapabilityErrorCode};

/// What `pmset -g batt` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerStatus {
    /// The Mac runs on mains power.
    pub on_mains: bool,
    /// The built-in battery; `None` for a Mac without one.
    pub battery: Option<Battery>,
}

/// Reads for example:
///
/// ```text
/// Now drawing from 'Battery Power'
///  -InternalBattery-0 (id=4653155)  85%; discharging; 4:12 remaining present: true
/// ```
///
/// # Errors
///
/// `adapter-failure` when the text is something else.
pub fn parse(text: &str) -> Result<PowerStatus, CapabilityError> {
    let unknown = || {
        CapabilityError::new(
            CapabilityErrorCode::AdapterFailure,
            None,
            "pmset reports no power source",
        )
    };
    let source = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Now drawing from '"))
        .and_then(|rest| rest.split('\'').next())
        .ok_or_else(unknown)?;
    // A battery backup for the desk is another source, not the Mac's.
    let battery = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("-InternalBattery"));
    let battery = match battery {
        None => None,
        Some(line) => {
            let mut fields = line.split(';').map(str::trim);
            let percent = fields
                .next()
                .and_then(|field| field.split_whitespace().last())
                .and_then(|percent| percent.strip_suffix('%'))
                .and_then(|percent| percent.parse().ok())
                .ok_or_else(unknown)?;
            let charging = fields.next() == Some("charging");
            Some(Battery::new(percent, charging).ok_or_else(unknown)?)
        }
    };
    Ok(PowerStatus {
        on_mains: source == "AC Power",
        battery,
    })
}
