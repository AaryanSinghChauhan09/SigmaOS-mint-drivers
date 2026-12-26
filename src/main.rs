//! sigmaos-mint-drivers — hardware driver matcher & install planner CLI.
#![forbid(unsafe_code)]
#![deny(clippy::all)]

use std::env;
use std::ffi::OsString;
use std::fs;
use std::process::ExitCode;

use mint_drivers::drivers::{parse_registry, Device, MatchRule, Registry};

const BUILTIN_REGISTRY: &str = "\
nvidia|nvidia-dkms|pci:10de:*|nvidia-smi|dkms
amdgpu|mesa|pci:1002:*||
iwlwifi|linux-firmware|net|iw|firmware
realtek-nic|firmware-realtek|net||firmware
sof-audio|firmware-sof-signed|audio||firmware
broadcom-wl|broadcom-wl-dkms|pci:14e4:*||dkms
hplip|hplip|printer|hp-setup|firmware
";

const B0: &[&str] = &[
    "mintdrivers",
    "mint-drivers",
    "mintdrivers-add-live-media",
    "mintdrivers-remove-live-media",
    "mintdrivers-load-broadcom-modules",
];

fn print_usage() {
    println!(
        "sigmaos-mint-drivers — SigmaOS hardware driver matcher & install planner\n\n\
         USAGE:\n\
           sigmaos-mint-drivers list-drivers [--registry <file>] [--json]\n\
           sigmaos-mint-drivers match --class <cls> [--pci <vvvv:dddd>] [--usb <vvvv:pppp>] [--modalias <m>] [--registry <file>] [--json]\n\
           sigmaos-mint-drivers plan --class <cls> [--pci <vvvv:dddd>] [--usb <vvvv:pppp>] [--modalias <m>] [--registry <file>] [--json] [--dry-run]\n\
           sigmaos-mint-drivers --help | --version"
    );
}

fn load_registry(path: Option<&str>) -> Result<Registry, String> {
    let raw = match path {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("failed to read '{p}': {e}"))?,
        None => BUILTIN_REGISTRY.to_string(),
    };
    Ok(Registry {
        drivers: parse_registry(&raw),
    })
}

fn parse_hex_pair(raw: &str, label: &str) -> Result<(u16, u16), String> {
    let (a, b) = raw
        .split_once(':')
        .ok_or_else(|| format!("invalid {label} '{raw}': expected xxxx:yyyy"))?;
    let v1 = u16::from_str_radix(a.trim(), 16).map_err(|_| format!("invalid {label} hex '{a}'"))?;
    let v2 = u16::from_str_radix(b.trim(), 16).map_err(|_| format!("invalid {label} hex '{b}'"))?;
    Ok((v1, v2))
}

fn json_escape(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

struct QueryOpts {
    class: Option<String>,
    pci: Option<(u16, u16)>,
    usb: Option<(u16, u16)>,
    modalias: Option<String>,
    registry: Option<String>,
    json: bool,
    dry_run: bool,
}

fn parse_query_opts(args: &[String]) -> Result<QueryOpts, String> {
    let mut opts = QueryOpts {
        class: None,
        pci: None,
        usb: None,
        modalias: None,
        registry: None,
        json: false,
        dry_run: false,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--class" => {
                i += 1;
                opts.class = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --class".to_string())?
                        .clone(),
                );
            }
            "--pci" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "missing value for --pci".to_string())?;
                opts.pci = Some(parse_hex_pair(v, "--pci")?);
            }
            "--usb" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "missing value for --usb".to_string())?;
                opts.usb = Some(parse_hex_pair(v, "--usb")?);
            }
            "--modalias" => {
                i += 1;
                opts.modalias = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --modalias".to_string())?
                        .clone(),
                );
            }
            "--registry" => {
                i += 1;
                opts.registry = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --registry".to_string())?
                        .clone(),
                );
            }
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
        i += 1;
    }
    Ok(opts)
}

fn run_native(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        return Ok(());
    }
    if args[0] == "-V" || args[0] == "--version" {
        println!("sigmaos-mint-drivers {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    match args[0].as_str() {
        "list-drivers" => {
            let opts = parse_query_opts(&args[1..])?;
            let reg = load_registry(opts.registry.as_deref())?;
            if opts.json {
                let items: Vec<String> = reg
                    .drivers
                    .iter()
                    .map(|d| {
                        format!(
                            "{{\"name\":{},\"package\":{},\"needs_firmware\":{},\"dkms\":{}}}",
                            json_escape(&d.name),
                            json_escape(&d.package),
                            d.needs_firmware,
                            d.dkms
                        )
                    })
                    .collect();
                println!("[{}]", items.join(","));
            } else {
                for d in &reg.drivers {
                    println!(
                        "{} (pkg={}, firmware={}, dkms={})",
                        d.name, d.package, d.needs_firmware, d.dkms
                    );
                }
            }
            Ok(())
        }
        "match" | "plan" => {
            let mode = args[0].as_str();
            let opts = parse_query_opts(&args[1..])?;
            let class = opts
                .class
                .ok_or_else(|| "missing required --class <cls>".to_string())?;
            let reg = load_registry(opts.registry.as_deref())?;
            let dev = Device {
                name: format!("{class}-device"),
                class,
                pci: opts.pci,
                usb: opts.usb,
                modalias: opts.modalias,
                bound_driver: None,
            };
            let _ = MatchRule::Class(dev.class.clone());
            if mode == "match" {
                let matched = reg.for_device(&dev);
                if opts.json {
                    let names: Vec<String> = matched.iter().map(|d| json_escape(&d.name)).collect();
                    println!("{{\"matched\":[{}]}}", names.join(","));
                } else {
                    for d in matched {
                        println!("{} -> {}", d.name, d.package);
                    }
                }
            } else {
                let plan = reg.install_plan(&[dev]);
                if opts.json {
                    let pkgs: Vec<String> = plan.iter().map(|p| json_escape(p)).collect();
                    if opts.dry_run {
                        println!("{{\"dry_run\":true,\"packages\":[{}]}}", pkgs.join(","));
                    } else {
                        println!("{{\"packages\":[{}]}}", pkgs.join(","));
                    }
                } else {
                    if opts.dry_run {
                        println!("# dry-run: would install {}", plan.join(" "));
                    }
                    for p in plan {
                        println!("{p}");
                    }
                }
            }
            Ok(())
        }
        other => Err(format!("unknown subcommand '{other}'")),
    }
}

fn try_run(backends: &[&str], args: &[OsString]) -> ExitCode {
    for b in backends {
        match mint_drivers::run_backend(b, args) {
            Ok(Some(st)) => return ExitCode::from(if st.success() { 0 } else { 1 }),
            Ok(None) => continue,
            Err(e) => {
                eprintln!("mint-drivers: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    eprintln!(
        "mint-drivers: no backend found (tried: {})",
        backends.join(", ")
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let argv0 = env::args().next().unwrap_or_default();
    let base = std::path::Path::new(&argv0)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if B0.contains(&base) {
        let args: Vec<OsString> = env::args_os().skip(1).collect();
        return try_run(B0, &args);
    }

    let args: Vec<String> = env::args().skip(1).collect();
    match run_native(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
