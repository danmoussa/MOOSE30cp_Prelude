use serde::{Deserialize, Serialize};

/// `[moose30]` in the daemon configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Moose30Config {
    /// Look for a MOOSE30 adapter and switch to adapter mode when one answers.
    pub enabled: bool,
    /// Name of the virtual network port that stands in for the Wi-Fi adapter.
    pub interface: String,
    /// Serial link speed; must match the adapter firmware.
    pub baud: u32,
    /// Also probe FTDI serial ports whose USB product string is not "MOOSE30".
    pub probe_any_ftdi: bool,
    /// Send CarPlay audio to the adapter's aux output.
    pub audio: bool,
    /// ALSA loopback device CarPlay audio is played into.
    pub playback_device: String,
    /// The other end of the loopback, read and sent to the adapter.
    pub capture_device: String,
}

impl Default for Moose30Config {
    fn default() -> Self {
        Self {
            enabled: true,
            interface: "moose30".to_owned(),
            baud: 1_500_000,
            probe_any_ftdi: true,
            audio: true,
            playback_device: "hw:Loopback,0,0".to_owned(),
            capture_device: "hw:Loopback,1,0".to_owned(),
        }
    }
}

pub const SUPPORTED_BAUDS: [u32; 8] = [
    115_200, 230_400, 460_800, 921_600, 1_000_000, 1_500_000, 2_000_000, 3_000_000,
];

impl Moose30Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.interface.is_empty()
            || self.interface.len() > 15
            || !self
                .interface
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("moose30.interface must be 1-15 letters, digits, '_' or '-'".to_owned());
        }
        if !SUPPORTED_BAUDS.contains(&self.baud) {
            return Err(format!("moose30.baud must be one of {SUPPORTED_BAUDS:?}"));
        }
        for (name, device) in [
            ("playback_device", &self.playback_device),
            ("capture_device", &self.capture_device),
        ] {
            if device.is_empty() || device.contains(char::is_whitespace) {
                return Err(format!("moose30.{name} must be an ALSA device name"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_bad_values_are_refused() {
        assert_eq!(Moose30Config::default().validate(), Ok(()));
        let with = |change: fn(&mut Moose30Config)| {
            let mut config = Moose30Config::default();
            change(&mut config);
            config.validate()
        };
        assert!(with(|c| c.interface = "this-name-is-way-too-long".to_owned()).is_err());
        assert!(with(|c| c.interface = "wlan 0".to_owned()).is_err());
        assert!(with(|c| c.baud = 1_234_567).is_err());
        assert!(with(|c| c.capture_device = String::new()).is_err());
    }
}
