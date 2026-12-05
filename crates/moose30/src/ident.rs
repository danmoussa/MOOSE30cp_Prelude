//! The IDENT reply a MOOSE30 adapter sends in answer to HELLO.

use std::fmt;

use crate::protocol::PROTO_VERSION;

pub const MAGIC: &str = "MOOSE30";

#[derive(Clone, PartialEq, Eq)]
pub struct Ident {
    pub protocol: u32,
    pub firmware: String,
    pub ssid: String,
    pub passphrase: String,
    pub channel: u8,
    /// Hotspot MAC, lowercase `aa:bb:cc:dd:ee:ff`.
    pub mac: String,
}

impl fmt::Debug for Ident {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Ident")
            .field("protocol", &self.protocol)
            .field("firmware", &self.firmware)
            .field("ssid", &self.ssid)
            .field("passphrase", &"[redacted]")
            .field("channel", &self.channel)
            .field("mac", &self.mac)
            .finish()
    }
}

/// Parses an IDENT body (the CTRL payload after the command byte).
pub fn parse(body: &[u8]) -> Result<Ident, String> {
    let text = std::str::from_utf8(body).map_err(|_| "IDENT is not UTF-8".to_owned())?;
    let mut lines = text.trim_end_matches('\0').lines();
    if lines.next() != Some(MAGIC) {
        return Err("not a MOOSE30 adapter".to_owned());
    }
    let (mut protocol, mut firmware, mut ssid, mut passphrase, mut channel, mut mac) =
        (None, None, None, None, None, None);
    for line in lines {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "proto" => protocol = value.parse::<u32>().ok(),
            "fw" => firmware = Some(value.to_owned()),
            "ssid" => ssid = Some(value.to_owned()),
            "passphrase" => passphrase = Some(value.to_owned()),
            "channel" => channel = value.parse::<u8>().ok(),
            "mac" => mac = Some(value.to_ascii_lowercase()),
            _ => {}
        }
    }
    let ident = Ident {
        protocol: protocol.ok_or("IDENT has no protocol version")?,
        firmware: firmware.unwrap_or_default(),
        ssid: ssid.ok_or("IDENT has no SSID")?,
        passphrase: passphrase.ok_or("IDENT has no passphrase")?,
        channel: channel.ok_or("IDENT has no channel")?,
        mac: mac.ok_or("IDENT has no MAC")?,
    };
    if ident.protocol != PROTO_VERSION {
        return Err(format!(
            "adapter speaks protocol {}, this build speaks {PROTO_VERSION}",
            ident.protocol
        ));
    }
    if ident.ssid.is_empty() || ident.ssid.len() > 32 || ident.ssid.contains(['\n', '\r']) {
        return Err("IDENT SSID must be 1-32 bytes".to_owned());
    }
    if !(8..=63).contains(&ident.passphrase.len())
        || !ident.passphrase.bytes().all(|b| (0x20..=0x7E).contains(&b))
    {
        return Err("IDENT passphrase must be 8-63 printable characters".to_owned());
    }
    if !(1..=13).contains(&ident.channel) {
        return Err("IDENT channel must be 1-13".to_owned());
    }
    if !valid_mac(&ident.mac) {
        return Err("IDENT MAC is malformed".to_owned());
    }
    Ok(ident)
}

fn valid_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
        // a unicast address: the low bit of the first octet must be clear
        && u8::from_str_radix(parts[0], 16).is_ok_and(|first| first & 1 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRMWARE_IDENT: &[u8] = b"MOOSE30\nproto=1\nfw=0.1.0\nssid=MOOSE30\npassphrase=moose30-carplay\nchannel=6\nmac=24:0A:C4:12:34:56\n";

    #[test]
    fn parses_the_firmware_reply() {
        let ident = parse(FIRMWARE_IDENT).expect("valid");
        assert_eq!(ident.ssid, "MOOSE30");
        assert_eq!(ident.passphrase, "moose30-carplay");
        assert_eq!(ident.channel, 6);
        assert_eq!(ident.mac, "24:0a:c4:12:34:56");
        assert_eq!(ident.firmware, "0.1.0");
        assert!(!format!("{ident:?}").contains("moose30-carplay"));
    }

    #[test]
    fn rejects_other_devices_and_bad_values() {
        assert!(parse(b"ESP32 hello\n").is_err());
        let bad = |from: &str, to: &str| {
            let text = String::from_utf8_lossy(FIRMWARE_IDENT).replace(from, to);
            parse(text.as_bytes()).is_err()
        };
        assert!(bad("proto=1", "proto=2"));
        assert!(bad("channel=6", "channel=36"));
        assert!(bad("passphrase=moose30-carplay", "passphrase=short"));
        assert!(bad("mac=24:0A:C4:12:34:56", "mac=25:0A:C4:12:34:56"));
        assert!(bad("mac=24:0A:C4:12:34:56", "mac=nonsense"));
        assert!(bad("ssid=MOOSE30\n", ""));
    }
}
