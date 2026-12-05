//! MOOSE30 adapter mode.
//!
//! A MOOSE30 is an M5Stack Atom Lite plugged into the Car Thing's USB-C port in
//! place of the USB Wi-Fi adapter and the powered OTG dongle. It powers the Car
//! Thing, hosts the Wi-Fi network itself, passes every Wi-Fi frame to the Car
//! Thing over its USB serial link, and plays music out of an aux jack.
//!
//! This crate finds the adapter, proves it is one (HELLO -> IDENT), and while it
//! stays linked provides:
//! - a virtual network port (default `moose30`) carrying the adapter's hotspot
//!   MAC, which the access point code uses in place of a Wi-Fi interface;
//! - the hotspot SSID, passphrase and channel from IDENT;
//! - an ALSA loopback device for CarPlay audio, pumped to the adapter's aux out.
//!
//! With no adapter attached nothing here runs beyond a once-a-second scan, and
//! [`active`] returns `None`, so Prelude behaves exactly as upstream.

pub mod adpcm;
pub mod config;
pub mod detect;
pub mod ident;
pub mod protocol;
pub mod tx_queue;

#[cfg(target_os = "linux")]
mod runtime;

use std::path::PathBuf;

pub use config::Moose30Config;
pub use ident::Ident;

/// A linked adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInfo {
    /// The virtual network port standing in for the Wi-Fi interface.
    pub interface: String,
    /// The serial port the adapter is on.
    pub tty: PathBuf,
    pub ident: Ident,
    /// Increases every time an adapter links. Code that set something up for
    /// one link (such as the access point) compares it to notice a relink.
    pub generation: u64,
}

impl LinkInfo {
    /// True while this exact link is still the active one.
    pub fn is_current(&self) -> bool {
        active().is_some_and(|now| now.generation == self.generation)
    }
}

/// Starts looking for a MOOSE30 adapter in the background. Does nothing when
/// `config.enabled` is false. Call once at daemon start.
pub fn start(config: &Moose30Config) -> Result<(), String> {
    config.validate()?;
    #[cfg(target_os = "linux")]
    {
        runtime::start(config)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

/// The linked adapter, if any.
pub fn active() -> Option<LinkInfo> {
    #[cfg(target_os = "linux")]
    {
        runtime::active()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The ALSA device CarPlay audio should play into while an adapter with aux
/// output is linked, or `None` to keep the normal USB DAC route.
pub fn audio_output_device() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        runtime::audio_output_device()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
