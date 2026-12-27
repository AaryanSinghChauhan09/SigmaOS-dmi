//! sigmaos-dmi — SMBIOS/DMI hardware information CLI.

#![forbid(unsafe_code)]

use sigmaos_dmi_lib as dmi;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
sigmaos-dmi — SMBIOS/DMI hardware information

Usage: sigmaos-dmi [SECTION] [OPTIONS]

Sections: bios | system | board | chassis | cpu | all (default: all)

Options:
  -h, --help            show this help
  -t FILE, --table FILE raw SMBIOS table file
                        (default /sys/firmware/dmi/tables/DMI)
  -s DIR, --sysfs DIR   /sys/class/dmi/id directory
                        (default /sys/class/dmi/id)
      --json            JSON output
      --version         print version

Data sources: the raw SMBIOS structure table is preferred; the
/sys/class/dmi/id key files always supplement it (and are the sole
source when the table is unreadable, e.g. unprivileged users).
";

fn section_for(arg: &str) -> Option<u8> {
    match arg {
        "bios" => Some(0),
        "system" => Some(1),
        "board" => Some(2),
        "chassis" => Some(3),
        "cpu" | "processor" => Some(4),
        _ => None,
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

const TYPE_NAMES: &[(&str, u8)] = &[
    ("BIOS Information", 0),
    ("System Information", 1),
    ("Baseboard Information", 2),
    ("Chassis Information", 3),
    ("Processor Information", 4),
];

fn type_name(t: u8) -> String {
    TYPE_NAMES
        .iter()
        .find(|(_, ty)| *ty == t)
        .map(|(n, _)| (*n).to_string())
        .unwrap_or_else(|| format!("Type {t} (not decoded)"))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut section: Option<u8> = None;
    let mut table: Option<PathBuf> = None;
    let mut sysfs: Option<PathBuf> = None;
    let mut json = false;
    let mut positional = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" => {
                println!("sigmaos-dmi {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-t" | "--table" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sigmaos-dmi: --table requires a file");
                    return ExitCode::from(2);
                }
                table = Some(PathBuf::from(&args[i]));
            }
            "-s" | "--sysfs" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sigmaos-dmi: --sysfs requires a directory");
                    return ExitCode::from(2);
                }
                sysfs = Some(PathBuf::from(&args[i]));
            }
            "--json" => json = true,
            other if !other.starts_with('-') => positional.push(other.to_string()),
            other => {
                eprintln!("sigmaos-dmi: unknown option: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    if positional.len() > 1 {
        eprintln!("sigmaos-dmi: at most one section argument");
        return ExitCode::from(2);
    }
    if let Some(p) = positional.first() {
        if p == "all" {
            section = None;
        } else if let Some(t) = section_for(p) {
            section = Some(t);
        } else {
            eprintln!("sigmaos-dmi: unknown section '{p}' (bios|system|board|chassis|cpu|all)");
            return ExitCode::from(2);
        }
    }

    let rep = dmi::collect(table.as_deref(), sysfs.as_deref());

    if rep.sections.is_empty() && rep.sysfs.is_empty() {
        eprintln!(
            "sigmaos-dmi: no DMI data (tried {} and {})",
            table
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "/sys/firmware/dmi/tables/DMI".into()),
            sysfs
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "/sys/class/dmi/id".into()),
        );
        return ExitCode::from(1);
    }

    if json {
        println!("{{");
        println!("  \"source\": \"{}\",", json_escape(&rep.source));
        println!("  \"sections\": [");
        let mut first_sec = true;
        for (t, fields) in &rep.sections {
            if let Some(want) = section {
                if *t != want {
                    continue;
                }
            }
            if !first_sec {
                println!(",");
            }
            first_sec = false;
            println!(
                "    {{\"type\": {t}, \"name\": \"{}\", \"fields\": {{",
                json_escape(&type_name(*t))
            );
            for (idx, (k, val)) in fields.iter().enumerate() {
                let comma = if idx + 1 == fields.len() { "" } else { "," };
                println!(
                    "      \"{}\": \"{}\"{}",
                    json_escape(k),
                    json_escape(val),
                    comma
                );
            }
            println!("    }}}}");
        }
        println!("\n  ],");
        println!("  \"sysfs\": {{");
        let n = rep.sysfs.len();
        for (idx, (k, v)) in rep.sysfs.iter().enumerate() {
            let comma = if idx + 1 == n { "" } else { "," };
            println!(
                "    \"{}\": \"{}\"{}",
                json_escape(k),
                json_escape(v),
                comma
            );
        }
        println!("  }}");
        println!("}}");
        return ExitCode::SUCCESS;
    }

    let mut printed_header = false;
    for (t, fields) in &rep.sections {
        if let Some(want) = section {
            if *t != want {
                continue;
            }
        }
        if !printed_header {
            eprintln!("# source: {}", rep.source);
            printed_header = true;
        }
        println!("\n== {} ==", type_name(*t));
        for (k, val) in fields {
            println!("  {k:<28} {val}");
        }
    }

    // sysfs supplement: keys not already covered by decoded sections.
    // Shown whenever a section filter is absent (per-section filtering
    // can't map sysfs keys to SMBIOS types reliably).
    if section.is_none() {
        let decoded_keys: std::collections::HashSet<&str> = rep
            .sections
            .iter()
            .flat_map(|(_, f)| f.iter().map(|(k, _)| k.as_str()))
            .collect();
        let extras: Vec<_> = rep
            .sysfs
            .iter()
            .filter(|(k, _)| !decoded_keys.contains(k.as_str()))
            .collect();
        if !extras.is_empty() {
            println!("\n== Sysfs (/sys/class/dmi/id) ==");
            for (k, v) in extras {
                println!("  {k:<28} {v}");
            }
        }
    }

    ExitCode::SUCCESS
}
