# prelude-moose30: MOOSE30 adapter mode

A MOOSE30 is an M5Stack Atom Lite running the MOOSE30 firmware, plugged into the Car Thing's USB-C port. It replaces the two parts upstream Prelude needs for wireless projection, the USB Wi-Fi adapter and the powered USB-C OTG dongle, and adds a music-out aux jack.

| Job | How |
| --- | --- |
| Power | The Atom Lite passes car 5V through its USB-C to the Car Thing |
| Wi-Fi | The Atom Lite hosts the 2.4 GHz network and passes every frame to the Car Thing over its USB serial link |
| Music out | CarPlay audio is played into an ALSA loopback, read back, compressed (IMA-ADPCM) and sent to the Atom Lite, which plays it through a PCM5102A to the aux jack |

## How Prelude switches to it

Nothing changes until an adapter proves itself:

1. Once a second, preluded looks for `/dev/moose30` (made by the udev rule for an FTDI device whose USB product string is "MOOSE30"), any `ttyUSB*` with that product string, and, if `probe_any_ftdi` is on, other FTDI ports.
2. It opens the port at 1.5 Mbaud and sends HELLO every 0.5 s for up to 4 s. A MOOSE30 answers IDENT with its hotspot SSID, passphrase, channel and MAC.
3. preluded creates a virtual network port (`moose30`) carrying that MAC and starts passing frames, heartbeats every 0.5 s both ways, and (if `audio` is on) the audio pump.
4. The access point code sees the linked adapter and serves the network on `moose30` with `AccessPoint::start_external`: same addressing and dnsmasq as upstream, no `iw` and no hostapd. The iPhone is handed the adapter's SSID, passphrase and channel.
5. The media preflight routes CarPlay audio to `hw:Loopback,0,0` instead of a USB DAC.

Three missed heartbeats, a serial error or the port disappearing ends the link. The virtual port goes away, the access point stops, and Prelude goes back to waiting for an adapter.

With no adapter attached, `prelude_moose30::active()` is `None` and every hook takes the upstream path, so a TP-Link + OTG dongle setup keeps working on the same image.

## Configuration

All keys are optional; these are the defaults.

```toml
[moose30]
enabled = true
interface = "moose30"
baud = 1500000
probe_any_ftdi = true
audio = true
playback_device = "hw:Loopback,0,0"
capture_device = "hw:Loopback,1,0"
```

Do not put a `[moose30]` section at the end of `config-dev.toml`: the image recipe appends wireless settings to the end of that file at build time.

## Changes outside this crate

| File | Change |
| --- | --- |
| `crates/wireless/src/access_point.rs` | `AccessPoint::start_external`; hostapd is optional; station control is a no-op without hostapd; `check()` notices when the external port disappears |
| `crates/daemon/src/wireless_runtime.rs` | Uses the linked adapter's port, SSID, passphrase and channel |
| `crates/carplay-media/src/linux_backend.rs` | `AudioOutputRoute::Alsa(device)` for a fixed ALSA playback device |
| `crates/daemon/src/media_runtime.rs` | Picks the loopback route while an adapter with audio is linked |
| `crates/daemon/src/config.rs`, `main.rs` | `[moose30]` section; starts the adapter scan |
| `image/.../prelude-usb.cfg` | `CONFIG_USB_SERIAL`, `CONFIG_USB_SERIAL_FTDI_SIO`, `CONFIG_SND_ALOOP` as modules |
| `image/.../packagegroup-prelude-core.bb` | Installs `usbserial`, `ftdi_sio`, `snd-aloop` |
| `image/.../prelude-runtime_0.1.0.bb` | udev rule, `snd-aloop` load at boot and its options |
| `Cargo.lock` | The new crate (no new third-party crates: `nix`, `serde`, `tracing` and `tun` are already used by Prelude) |

## Protocol

Must match the MOOSE30 firmware's `protocol.h`. `src/protocol.rs` and `src/adpcm.rs` carry tests that pin their output to bytes produced by the firmware's own C encoder and decoder.
