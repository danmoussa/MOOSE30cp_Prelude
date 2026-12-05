//! Finds MOOSE30 adapters among the serial ports.
//!
//! A MOOSE30 is recognised in order of confidence:
//! 1. `/dev/moose30`, the symlink the image's udev rule makes for an FTDI
//!    device whose USB product string is "MOOSE30";
//! 2. any `ttyUSB*` whose USB device reports product "MOOSE30";
//! 3. when `probe_any_ftdi` is on, any FTDI (`0403`) `ttyUSB*`, for adapters
//!    whose FTDI chip could not be renamed.
//!
//! Every candidate still has to answer HELLO with a valid IDENT before
//! adapter mode turns on, so a random FTDI cable can never trigger it.

use std::{
    fs,
    path::{Path, PathBuf},
};

pub const PRODUCT_NAME: &str = "MOOSE30";
pub const FTDI_VENDOR_ID: &str = "0403";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Device node to open, for example `/dev/ttyUSB0`.
    pub tty: PathBuf,
    /// True when the USB product string says MOOSE30.
    pub named: bool,
}

pub fn find_candidates(sysfs_root: &Path, dev_root: &Path, probe_any_ftdi: bool) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    let mut push = |candidate: Candidate| {
        let key = fs::canonicalize(&candidate.tty).unwrap_or_else(|_| candidate.tty.clone());
        if !found
            .iter()
            .any(|seen| fs::canonicalize(&seen.tty).unwrap_or_else(|_| seen.tty.clone()) == key)
        {
            found.push(candidate);
        }
    };

    let symlink = dev_root.join("moose30");
    if symlink.exists() {
        push(Candidate {
            tty: symlink,
            named: true,
        });
    }

    let mut ttys: Vec<String> = fs::read_dir(sysfs_root.join("class/tty"))
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.starts_with("ttyUSB") || name.starts_with("ttyACM"))
                .collect()
        })
        .unwrap_or_default();
    ttys.sort();

    let mut unnamed = Vec::new();
    for tty in ttys {
        let Some(usb_device) = usb_device_of(&sysfs_root.join("class/tty").join(&tty)) else {
            continue;
        };
        let product = read_trimmed(&usb_device.join("product"));
        let vendor = read_trimmed(&usb_device.join("idVendor"));
        let tty_path = dev_root.join(&tty);
        if product.as_deref() == Some(PRODUCT_NAME) {
            push(Candidate {
                tty: tty_path,
                named: true,
            });
        } else if probe_any_ftdi && vendor.as_deref() == Some(FTDI_VENDOR_ID) {
            unnamed.push(Candidate {
                tty: tty_path,
                named: false,
            });
        }
    }
    for candidate in unnamed {
        push(candidate);
    }
    found
}

/// Walks up from `/sys/class/tty/ttyUSBn/device` to the USB device directory
/// (the first ancestor that has an `idVendor` file).
fn usb_device_of(class_entry: &Path) -> Option<PathBuf> {
    let mut path = fs::canonicalize(class_entry.join("device")).ok()?;
    for _ in 0..6 {
        if path.join("idVendor").is_file() {
            return Some(path);
        }
        path = path.parent()?.to_path_buf();
    }
    None
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Root(PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fake_tty(root: &Path, tty: &str, usb: &str, vendor: &str, product: &str) {
        let device = root.join("sys/devices/usb1").join(usb);
        let port = device.join(format!("{usb}:1.0")).join(tty);
        fs::create_dir_all(&port).expect("port dir");
        fs::write(device.join("idVendor"), format!("{vendor}\n")).expect("vendor");
        fs::write(device.join("product"), format!("{product}\n")).expect("product");
        let class = root.join("sys/class/tty").join(tty);
        fs::create_dir_all(&class).expect("class dir");
        symlink(&port, class.join("device")).expect("device link");
        fs::create_dir_all(root.join("dev")).expect("dev");
        fs::write(root.join("dev").join(tty), b"").expect("node");
    }

    fn root(name: &str) -> Root {
        let path =
            std::env::temp_dir().join(format!("moose30-detect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("root");
        Root(path)
    }

    #[test]
    fn prefers_named_adapters_and_probes_ftdi_only_when_allowed() {
        let root = root("order");
        let base = &root.0;
        fake_tty(base, "ttyUSB0", "1-1", "0403", "FT231X USB UART");
        fake_tty(base, "ttyUSB1", "1-2", "0403", "MOOSE30");
        fake_tty(base, "ttyUSB2", "1-3", "10c4", "CP2102 USB to UART");

        let all = find_candidates(&base.join("sys"), &base.join("dev"), true);
        assert_eq!(
            all,
            vec![
                Candidate {
                    tty: base.join("dev/ttyUSB1"),
                    named: true
                },
                Candidate {
                    tty: base.join("dev/ttyUSB0"),
                    named: false
                },
            ]
        );
        let named_only = find_candidates(&base.join("sys"), &base.join("dev"), false);
        assert_eq!(
            named_only,
            vec![Candidate {
                tty: base.join("dev/ttyUSB1"),
                named: true
            }]
        );
    }

    #[test]
    fn udev_symlink_is_not_listed_twice() {
        let root = root("symlink");
        let base = &root.0;
        fake_tty(base, "ttyUSB0", "1-1", "0403", "MOOSE30");
        symlink(base.join("dev/ttyUSB0"), base.join("dev/moose30")).expect("udev link");
        let found = find_candidates(&base.join("sys"), &base.join("dev"), true);
        assert_eq!(
            found,
            vec![Candidate {
                tty: base.join("dev/moose30"),
                named: true
            }]
        );
    }

    #[test]
    fn nothing_attached_means_no_candidates() {
        let root = root("empty");
        assert!(find_candidates(&root.0.join("sys"), &root.0.join("dev"), true).is_empty());
    }
}
