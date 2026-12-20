//! Battery and user-idle awareness for disk-friendly background indexing scheduling.

use serde::Serialize;

/// Threshold (4 MiB) above which a file is considered "heavy" when running on laptop battery.
pub const HEAVY_FILE_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;

/// Snapshot of the host power and user-idle state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PowerState {
    /// `true` when the machine is running on battery power (`ACLineStatus == 0`).
    pub on_battery: bool,
    /// Battery charge percentage (`0..=100`), or `None` for desktops / unknown status.
    pub battery_percent: Option<u8>,
    /// Seconds since last keyboard/mouse input (`None` if unavailable).
    pub idle_seconds: Option<u64>,
}

impl PowerState {
    /// Reports whether heavy background work (image OCR, >4 MiB files) should be deferred.
    pub fn should_defer_heavy(&self, defer_on_battery: bool) -> bool {
        defer_on_battery && self.on_battery
    }
}

/// Queries the current host power and user-idle state (zero allocations, sub-millisecond).
#[cfg(windows)]
pub fn query_power_state() -> PowerState {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut sps: SYSTEM_POWER_STATUS = unsafe { zeroed() };
    let (on_battery, battery_percent) = if unsafe { GetSystemPowerStatus(&mut sps) } != 0 {
        let batt = sps.ACLineStatus == 0;
        let pct = if sps.BatteryLifePercent <= 100 {
            Some(sps.BatteryLifePercent)
        } else {
            None
        };
        (batt, pct)
    } else {
        (false, None)
    };

    let idle_seconds = {
        let mut lii: LASTINPUTINFO = unsafe { zeroed() };
        lii.cbSize = size_of::<LASTINPUTINFO>() as u32;
        if unsafe { GetLastInputInfo(&mut lii) } != 0 {
            let now_ms = unsafe { GetTickCount() };
            let elapsed_ms = now_ms.wrapping_sub(lii.dwTime);
            Some(u64::from(elapsed_ms / 1000))
        } else {
            None
        }
    };

    PowerState {
        on_battery,
        battery_percent,
        idle_seconds,
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

/// Queries the current host power and user-idle state (non-Windows fallback assumes AC power).
#[cfg(not(windows))]
pub fn query_power_state() -> PowerState {
    PowerState::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defer_heavy_policy_respects_battery_and_toggle() {
        let ac = PowerState {
            on_battery: false,
            battery_percent: Some(100),
            idle_seconds: Some(0),
        };
        assert!(!ac.should_defer_heavy(true));

        let batt = PowerState {
            on_battery: true,
            battery_percent: Some(65),
            idle_seconds: Some(5),
        };
        assert!(batt.should_defer_heavy(true));
        assert!(!batt.should_defer_heavy(false));
    }

    #[test]
    fn host_power_query_succeeds_without_panicking() {
        let st = query_power_state();
        if let Some(pct) = st.battery_percent {
            assert!(pct <= 100);
        }
    }
}
