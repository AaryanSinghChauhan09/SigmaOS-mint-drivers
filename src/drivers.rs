//! Mint driver-tools model: driver registry entries (package,
//! device IDs, backend command), PCI/USB/modalias matching,
//! and install planning (Debian dkms/firmware-inspired).
#![forbid(unsafe_code)]

/// A driver entry in the registry.
#[derive(Debug, Clone)]
pub struct Driver {
    /// Driver name (e.g. "nvidia", "iwlwifi", "hplip").
    pub name: String,
    /// Debian package that provides it.
    pub package: String,
    /// Device match patterns: pci vendor:device, usb vid:pid,
    /// modalias glob.
    pub matches: Vec<MatchRule>,
    /// Backend command the dispatch layer would run.
    pub command: String,
    /// Whether it's a userspace driver needing firmware.
    pub needs_firmware: bool,
    /// DKMS-built out-of-tree module.
    pub dkms: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchRule {
    /// PCI vendor:device hex ids ("8086:1234").
    Pci { vendor: u16, device: u16 },
    /// USB idVendor:idProduct hex.
    Usb { vendor: u16, product: u16 },
    /// Modalias glob like "pci:v00008086d0000A0ED*".
    Modalias(String),
    /// Broad class match (e.g. "display", "net", "printer").
    Class(String),
}

impl MatchRule {
    /// Parse "pci:8086:1234" style rule strings.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some(rest) = s.strip_prefix("pci:") {
            let mut it = rest.split(':');
            let v = u16::from_str_radix(it.next()?.trim(), 16).ok()?;
            let d = u16::from_str_radix(it.next()?.trim(), 16).ok()?;
            return Some(Self::Pci {
                vendor: v,
                device: d,
            });
        }
        if let Some(rest) = s.strip_prefix("usb:") {
            let mut it = rest.split(':');
            let v = u16::from_str_radix(it.next()?.trim(), 16).ok()?;
            let p = u16::from_str_radix(it.next()?.trim(), 16).ok()?;
            return Some(Self::Usb {
                vendor: v,
                product: p,
            });
        }
        if s.contains('*') || s.starts_with("pci:v") || s.starts_with("usb:v") {
            return Some(Self::Modalias(s.to_string()));
        }
        if !s.is_empty() && !s.contains(':') {
            return Some(Self::Class(s.to_lowercase()));
        }
        None
    }
}

/// A detected hardware device.
#[derive(Debug, Clone)]
pub struct Device {
    pub name: String,
    pub class: String, // "display", "net", "printer", ...
    pub pci: Option<(u16, u16)>,
    pub usb: Option<(u16, u16)>,
    pub modalias: Option<String>,
    /// Currently bound driver name.
    pub bound_driver: Option<String>,
}

impl Device {
    /// Does this device match a rule?
    pub fn matches(&self, rule: &MatchRule) -> bool {
        match rule {
            MatchRule::Pci { vendor, device } => self
                .pci
                .map(|(v, d)| v == *vendor && d == *device)
                .unwrap_or(false),
            MatchRule::Usb { vendor, product } => self
                .usb
                .map(|(v, p)| v == *vendor && p == *product)
                .unwrap_or(false),
            MatchRule::Modalias(glob) => self
                .modalias
                .as_ref()
                .map(|m| glob_match(glob, m))
                .unwrap_or(false),
            MatchRule::Class(c) => self.class.eq_ignore_ascii_case(c),
        }
    }

    /// All drivers that match this device.
    pub fn matching_drivers<'a>(&self, drivers: &'a [Driver]) -> Vec<&'a Driver> {
        drivers
            .iter()
            .filter(|d| d.matches.iter().any(|r| self.matches(r)))
            .collect()
    }
}

/// Minimal glob matcher supporting `*` and `?`.
pub fn glob_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = pi;
            star_t = ti;
            pi += 1;
        } else if star_p != usize::MAX {
            pi = star_p + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

impl Driver {
    /// Does this driver match a device?
    pub fn matches_device(&self, dev: &Device) -> bool {
        self.matches.iter().any(|r| dev.matches(r))
    }
}

/// The driver registry.
#[derive(Debug, Default)]
pub struct Registry {
    pub drivers: Vec<Driver>,
}

impl Registry {
    pub fn add(&mut self, d: Driver) {
        self.drivers.push(d);
    }
    /// Find drivers for a device.
    pub fn for_device<'a>(&'a self, dev: &Device) -> Vec<&'a Driver> {
        dev.matching_drivers(&self.drivers)
    }
    /// Plan packages needed for all devices (dedup, firmware-aware).
    pub fn install_plan(&self, devices: &[Device]) -> Vec<String> {
        let mut pkgs = std::collections::BTreeSet::new();
        for dev in devices {
            for d in self.for_device(dev) {
                pkgs.insert(d.package.clone());
                if d.needs_firmware {
                    pkgs.insert(format!("{}-firmware", d.package));
                }
            }
        }
        pkgs.into_iter().collect()
    }
    /// Drivers currently bound vs available.
    pub fn status<'a>(&'a self, dev: &'a Device) -> (Option<&'a Driver>, Vec<&'a Driver>) {
        let available = self.for_device(dev);
        let bound = dev
            .bound_driver
            .as_deref()
            .and_then(|n| self.drivers.iter().find(|d| d.name == n));
        (bound, available)
    }
}

/// Parse a drivers registry file: lines `name|package|rule1,rule2|cmd|flags`
/// flags: `firmware`, `dkms`.
pub fn parse_registry(text: &str) -> Vec<Driver> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 3 {
            continue;
        }
        let matches: Vec<MatchRule> = parts[2].split(',').filter_map(MatchRule::parse).collect();
        let flags = parts.get(4).copied().unwrap_or("");
        out.push(Driver {
            name: parts[0].to_string(),
            package: parts[1].to_string(),
            matches,
            command: parts.get(3).unwrap_or(&"").to_string(),
            needs_firmware: flags.split(',').any(|f| f.trim() == "firmware"),
            dkms: flags.split(',').any(|f| f.trim() == "dkms"),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_match_rules() {
        assert_eq!(
            MatchRule::parse("pci:8086:1234"),
            Some(MatchRule::Pci {
                vendor: 0x8086,
                device: 0x1234
            })
        );
        assert_eq!(
            MatchRule::parse("usb:0a12:0001"),
            Some(MatchRule::Usb {
                vendor: 0x0a12,
                product: 0x0001
            })
        );
        assert!(matches!(
            MatchRule::parse("display"),
            Some(MatchRule::Class(_))
        ));
    }

    #[test]
    fn glob_matching() {
        assert!(glob_match("pci:v00008086d*", "pci:v00008086d00001234"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "abbc"));
        assert!(glob_match("*", "anything"));
    }

    #[test]
    fn device_driver_matching() {
        let mut reg = Registry::default();
        reg.add(Driver {
            name: "nvidia".into(),
            package: "nvidia".into(),
            matches: vec![MatchRule::Pci {
                vendor: 0x10de,
                device: 0x2204,
            }],
            command: "nvidia-smi".into(),
            needs_firmware: false,
            dkms: false,
        });
        reg.add(Driver {
            name: "iwlwifi".into(),
            package: "firmware-iwlwifi".into(),
            matches: vec![MatchRule::Class("net".into())],
            command: "iw".into(),
            needs_firmware: true,
            dkms: false,
        });
        let gpu = Device {
            name: "RTX".into(),
            class: "display".into(),
            pci: Some((0x10de, 0x2204)),
            usb: None,
            modalias: None,
            bound_driver: Some("nvidia".into()),
        };
        let matches = reg.for_device(&gpu);
        assert_eq!(matches.len(), 1);
        let (bound, avail) = reg.status(&gpu);
        assert_eq!(bound.unwrap().name, "nvidia");
        assert_eq!(avail.len(), 1);
    }

    #[test]
    fn install_plan_dedupes() {
        let reg = Registry {
            drivers: vec![
                Driver {
                    name: "a".into(),
                    package: "p1".into(),
                    matches: vec![MatchRule::Class("net".into())],
                    command: String::new(),
                    needs_firmware: true,
                    dkms: false,
                },
                Driver {
                    name: "b".into(),
                    package: "p1".into(),
                    matches: vec![MatchRule::Class("net".into())],
                    command: String::new(),
                    needs_firmware: false,
                    dkms: false,
                },
            ],
        };
        let devs = vec![Device {
            name: "d".into(),
            class: "net".into(),
            pci: None,
            usb: None,
            modalias: None,
            bound_driver: None,
        }];
        let plan = reg.install_plan(&devs);
        assert_eq!(plan, vec!["p1".to_string(), "p1-firmware".to_string()]);
    }

    #[test]
    fn parses_registry_file() {
        let text =
            "nvidia|nvidia|pci:10de:2204|nvidia-smi|\niwlwifi|firmware-iwlwifi|net|iw|firmware\n";
        let drivers = parse_registry(text);
        assert_eq!(drivers.len(), 2);
        assert!(drivers[1].needs_firmware);
        assert!(!drivers[0].dkms);
    }
}
