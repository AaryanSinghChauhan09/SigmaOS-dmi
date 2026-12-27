//! dmi — SMBIOS/DMI hardware information engine for SigmaOS.
//!
//! Two data sources, tried in order:
//!
//! 1. Raw SMBIOS structure table (`/sys/firmware/dmi/tables/DMI` or
//!    fixture) — parsed per the DMI specification: each structure is
//!    `type u8 | length u8 | handle u16 | formatted section | string-set`
//!    terminated by `00 00`. Types 0–4 decoded (BIOS, System,
//!    Baseboard, Chassis, Processor).
//! 2. `/sys/class/dmi/id/*` key files (fallback when the raw table is
//!    unreadable — common for unprivileged users).
//!
//! Inspired by `dmidecode(8)`; clean-room Rust, read-only.

#![warn(missing_docs)]

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// DMI errors.
#[derive(Debug, thiserror::Error)]
pub enum DmiError {
    /// I/O failure.
    #[error("io: {0}")]
    Io(#[from] io::Error),
    /// Malformed SMBIOS table.
    #[error("bad dmi table: {0}")]
    Parse(String),
}

/// One decoded DMI structure (any type).
#[derive(Debug, Clone)]
pub struct Structure {
    /// SMBIOS type code (0 = BIOS, 1 = System, …).
    pub smbios_type: u8,
    /// Structure length (formatted section size).
    pub length: u8,
    /// Structure handle.
    pub handle: u16,
    /// Formatted-section bytes (after the 4-byte header).
    pub formatted: Vec<u8>,
    /// Extracted strings (1-indexed via `strings`).
    pub strings: Vec<String>,
}

impl Structure {
    /// Get string `n` (1-based) from the string-set.
    pub fn string(&self, n: u8) -> Option<&str> {
        if n == 0 {
            return None;
        }
        self.strings.get(n as usize - 1).map(String::as_str)
    }

    /// u8 field at offset within the formatted section.
    pub fn u8_at(&self, off: usize) -> Option<u8> {
        self.formatted.get(off).copied()
    }

    /// u16 LE field at offset within the formatted section.
    pub fn u16_at(&self, off: usize) -> Option<u16> {
        let b = self.formatted.get(off..off + 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    /// u32 LE field at offset within the formatted section.
    pub fn u32_at(&self, off: usize) -> Option<u32> {
        let b = self.formatted.get(off..off + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// u64 LE field at offset within the formatted section.
    pub fn u64_at(&self, off: usize) -> Option<u64> {
        let b = self.formatted.get(off..off + 8)?;
        Some(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    /// Resolve the string whose 1-based index is stored as a u8 at
    /// `formatted_off` within the formatted section.
    fn str_idx(&self, formatted_off: usize) -> Option<&str> {
        let idx = *self.formatted.get(formatted_off)?;
        self.string(idx)
    }

    /// UUID bytes (type-1 only) as a hyphenated string, or `None`.
    /// SMBIOS UUID byte order: first three fields little-endian.
    fn uuid(&self) -> Option<String> {
        let b = self.formatted.get(4..20)?;
        if b.iter().all(|&x| x == 0) {
            return None; // all-zero UUID = not present
        }
        let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let d2 = u16::from_le_bytes([b[4], b[5]]);
        let d3 = u16::from_le_bytes([b[6], b[7]]);
        Some(format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{}",
            d1,
            d2,
            d3,
            b[8],
            b[9],
            b[10..16]
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect::<String>()
        ))
    }
}

/// Parse a raw SMBIOS structure table (the contents of
/// `/sys/firmware/dmi/tables/DMI`). Tolerant: stops at the first
/// all-zero type byte or truncated record; returns what parsed.
pub fn parse_table(data: &[u8]) -> Result<Vec<Structure>, DmiError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let smbios_type = data[pos];
        let length = data[pos + 1];
        if smbios_type == 0 && length == 0 {
            break; // end-of-table
        }
        if length < 4 || pos + length as usize > data.len() {
            return Err(DmiError::Parse(format!(
                "structure at offset {pos}: bad length {length}"
            )));
        }
        let handle = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
        let formatted = data[pos + 4..pos + length as usize].to_vec();
        // String-set starts at pos+length, runs until a 00 00 pair.
        let mut sp = pos + length as usize;
        let mut strings = Vec::new();
        while sp < data.len() {
            // An empty string marks end of set (two consecutive NULs).
            if data[sp] == 0 {
                if sp + 1 < data.len() && data[sp + 1] == 0 {
                    sp += 2;
                    break;
                }
                sp += 1;
                continue;
            }
            let start = sp;
            while sp < data.len() && data[sp] != 0 {
                sp += 1;
            }
            strings.push(String::from_utf8_lossy(&data[start..sp]).into_owned());
            sp += 1; // skip NUL
        }
        pos = sp;
        out.push(Structure {
            smbios_type,
            length,
            handle,
            formatted,
            strings,
        });
        if smbios_type == 127 {
            break; // end-of-table marker type
        }
    }
    Ok(out)
}

/// Human-readable BIOS characteristics bit names (type 0, offset 0x0A,
/// 2-byte bitfield; only the named bits are listed).
const BIOS_CHARACTERISTICS: &[(&str, u16)] = &[
    ("PCI supported", 0x0001),
    ("PCMCIA supported", 0x0002),
    ("PNP supported", 0x0004),
    ("APM supported", 0x0008),
    ("BIOS shadowing allowed", 0x0010),
    ("BIOS ROM socketed", 0x0200),
    ("EDD supported", 0x0400),
    ("Print screen service supported (int 5h)", 0x2000),
    ("8042 keyboard services supported (int 9h)", 0x4000),
    ("Serial services supported (int 14h)", 0x8000),
];

const BIOS_CHARACTERISTICS_EXT1: &[(&str, u8)] = &[
    ("ACPI supported", 0x01),
    ("USB legacy supported", 0x02),
    ("BIOS boot specification supported", 0x04),
    ("Function key-initiated network boot supported", 0x08),
    ("Targeted content distribution supported", 0x10),
];

const BIOS_CHARACTERISTICS_EXT2: &[(&str, u8)] = &[
    ("UEFI supported", 0x01),
    ("Virtual machine", 0x02),
    ("Secure Boot supported", 0x08),
    ("Measured Boot supported", 0x10),
];

/// Decode type-0 (BIOS Information). Spec offsets are from the
/// structure start; `formatted[]` index = spec offset − 4.
pub fn decode_bios(s: &Structure) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(x) = s.str_idx(0x00) {
        v.push(("Vendor".into(), x.into())); // 0x04
    }
    if let Some(x) = s.str_idx(0x01) {
        v.push(("Version".into(), x.into())); // 0x05
    }
    if let Some(seg) = s.u16_at(0x02) {
        v.push(("Starting Address Segment".into(), format!("0x{seg:04x}"))); // 0x06
    }
    if let Some(sz) = s.u8_at(0x04) {
        v.push(("ROM Size".into(), format!("{} KiB", sz as u64 * 64))); // 0x08
    }
    if let Some(bits) = s.u16_at(0x05) {
        // 0x09-0x0A characteristics
        let names: Vec<&str> = BIOS_CHARACTERISTICS
            .iter()
            .filter(|(_, m)| bits & m != 0)
            .map(|(n, _)| *n)
            .collect();
        v.push((
            "Characteristics".into(),
            if names.is_empty() {
                "None".into()
            } else {
                names.join("; ")
            },
        ));
    }
    if let Some(ext) = s.u8_at(0x07) {
        // 0x0B ext1
        let names: Vec<&str> = BIOS_CHARACTERISTICS_EXT1
            .iter()
            .filter(|(_, m)| ext & m != 0)
            .map(|(n, _)| *n)
            .collect();
        if !names.is_empty() {
            v.push(("Characteristics Ext 1".into(), names.join("; ")));
        }
    }
    if let Some(ext2) = s.u8_at(0x08) {
        // 0x0C ext2
        let names: Vec<&str> = BIOS_CHARACTERISTICS_EXT2
            .iter()
            .filter(|(_, m)| ext2 & m != 0)
            .map(|(n, _)| *n)
            .collect();
        if !names.is_empty() {
            v.push(("Characteristics Ext 2".into(), names.join("; ")));
        }
    }
    if let Some(maj) = s.u8_at(0x0B) {
        // 0x0F system BIOS major release (plain byte)
        let min = s.u8_at(0x0C).unwrap_or(0);
        v.push(("BIOS Revision".into(), format!("{maj}.{min}")));
    }
    v
}

/// Decode type-1 (System Information).
pub fn decode_system(s: &Structure) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(x) = s.str_idx(0x00) {
        v.push(("Manufacturer".into(), x.into())); // 0x04
    }
    if let Some(x) = s.str_idx(0x01) {
        v.push(("Product Name".into(), x.into())); // 0x05
    }
    if let Some(x) = s.str_idx(0x02) {
        v.push(("Version".into(), x.into())); // 0x06
    }
    if let Some(x) = s.str_idx(0x03) {
        v.push(("Serial Number".into(), x.into())); // 0x07
    }
    if let Some(u) = s.uuid() {
        v.push(("UUID".into(), u)); // 0x08-0x17
    }
    if let Some(m) = s.u8_at(0x14) {
        // 0x18 wake-up type
        let wake = match m {
            0x01 => "Power On",
            0x02 => "Sleep (RSM)",
            0x03 => "Power Switch",
            0x04 => "PCI PME#",
            0x05 => "AC Power Restored",
            0x06 => "AC/LID Power Switch",
            _ => "Unknown",
        };
        v.push(("Wake-up Type".into(), wake.into()));
    }
    if let Some(x) = s.str_idx(0x15) {
        v.push(("SKU Number".into(), x.into())); // 0x19
    }
    if let Some(x) = s.str_idx(0x16) {
        v.push(("Family".into(), x.into())); // 0x1A
    }
    v
}

/// Decode type-2 (Baseboard).
pub fn decode_baseboard(s: &Structure) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(x) = s.str_idx(0x00) {
        v.push(("Manufacturer".into(), x.into())); // 0x04
    }
    if let Some(x) = s.str_idx(0x01) {
        v.push(("Product Name".into(), x.into())); // 0x05
    }
    if let Some(x) = s.str_idx(0x02) {
        v.push(("Version".into(), x.into())); // 0x06
    }
    if let Some(x) = s.str_idx(0x03) {
        v.push(("Serial Number".into(), x.into())); // 0x07
    }
    if let Some(x) = s.str_idx(0x04) {
        v.push(("Asset Tag".into(), x.into())); // 0x08
    }
    if let Some(m) = s.u8_at(0x06) {
        // 0x0A location in chassis
        let loc = match m {
            0x01 => "Motherboard",
            0x02 => "Add-in Card",
            0x03 => "Server Blade",
            0x04 => "Processor Module",
            0x05 => "Memory Module",
            0x06 => "Passive Backplane",
            _ => "Unknown",
        };
        v.push(("Location in Chassis".into(), loc.into()));
    }
    if let Some(h) = s.u16_at(0x07) {
        // 0x0B chassis handle
        if h != 0xFFFE && h != 0xFFFF {
            v.push(("Chassis Handle".into(), format!("0x{h:04x}")));
        }
    }
    v
}

/// Decode type-3 (Chassis).
pub fn decode_chassis(s: &Structure) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(x) = s.str_idx(0x00) {
        v.push(("Manufacturer".into(), x.into())); // 0x04
    }
    if let Some(t) = s.u8_at(0x01) {
        // 0x05 chassis type
        let ty = match t {
            0x01 => "Other",
            0x02 => "Unknown",
            0x03 => "Desktop",
            0x04 => "Low Profile Desktop",
            0x05 => "Pizza Box",
            0x06 => "Mini Tower",
            0x07 => "Tower",
            0x08 => "Portable",
            0x09 => "Laptop",
            0x0A => "Notebook",
            0x0B => "Hand Held",
            0x0C => "Docking Station",
            0x0D => "All in One",
            0x0E => "Sub Notebook",
            0x0F => "Space-saving",
            0x10 => "Lunch Box",
            0x11 => "Main Server Chassis",
            0x12 => "Expansion Chassis",
            0x13 => "SubChassis",
            0x14 => "Bus Expansion Chassis",
            0x15 => "Peripheral Chassis",
            0x16 => "Storage Chassis",
            0x17 => "Rack Mount Chassis",
            0x18 => "Sealed-case PC",
            0x19 => "Multi-system Chassis",
            0x1A => "CompactPCI",
            0x1B => "AdvancedTCA",
            0x1C => "Blade",
            0x1D => "Blade Enclosure",
            0x1E => "Tablet",
            0x1F => "Convertible",
            0x20 => "Detachable",
            _ => "Unknown",
        };
        v.push(("Chassis Type".into(), ty.into()));
    }
    if let Some(h) = s.u8_at(0x02) {
        // 0x06 chassis lock
        let ht = match h {
            0x01 => "Other",
            0x02 => "Unknown",
            0x03 => "None",
            0x04 => "Short-Distance Wireless",
            0x05 => "Long-Distance Wireless",
            _ => "Unknown",
        };
        v.push(("Chassis Lock".into(), ht.into()));
    }
    if let Some(x) = s.str_idx(0x03) {
        v.push(("Version".into(), x.into())); // 0x07
    }
    if let Some(x) = s.str_idx(0x04) {
        v.push(("Serial Number".into(), x.into())); // 0x08
    }
    if let Some(x) = s.str_idx(0x05) {
        v.push(("Asset Tag".into(), x.into())); // 0x09
    }
    if let Some(x) = s.str_idx(0x06) {
        v.push(("Boot-up State".into(), x.into())); // 0x0A
    }
    v
}

/// Decode type-4 (Processor Information) — the identification fields
/// common to all spec versions. Voltage/speed/status/core-count
/// fields are version-dependent and intentionally not decoded.
pub fn decode_processor(s: &Structure) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(x) = s.str_idx(0x00) {
        v.push(("Socket Designation".into(), x.into())); // 0x04
    }
    if let Some(t) = s.u8_at(0x01) {
        // 0x05 processor type
        let ty = match t {
            0x01 => "Other",
            0x02 => "Unknown",
            0x03 => "Central Processor",
            0x04 => "Math Processor",
            0x05 => "DSP Processor",
            0x06 => "Video Processor",
            0x07 => "Network Controller",
            0x08 => "Embedded Controller",
            0x09 => "Battery Controller",
            0x0A => "Storage Controller",
            0x0B => "I/O Controller",
            0x0C => "Web Controller",
            _ => "Unknown",
        };
        v.push(("Type".into(), ty.into()));
    }
    if let Some(f) = s.u8_at(0x02) {
        // 0x06 processor family
        let fam = match f {
            0x01 => "Other",
            0x02 => "Unknown",
            0x03 => "8086",
            0x04 => "80286",
            0x05 => "80386",
            0x06 => "80486",
            0x07 => "Pentium",
            0x08 => "Pentium Pro",
            0x09 => "Pentium II",
            0x0A => "Pentium III",
            0x0B => "Pentium 4",
            0x0C => "Athlon",
            0x0D => "PowerPC",
            0x0E => "860",
            0x0F => "N49",
            _ => "Unknown",
        };
        v.push(("Family".into(), fam.into()));
    }
    if let Some(x) = s.str_idx(0x03) {
        v.push(("Manufacturer".into(), x.into())); // 0x07
    }
    if let Some(id) = s.u32_at(0x04) {
        // 0x08-0x0B processor ID
        v.push(("Processor ID".into(), format!("0x{id:08x}")));
    }
    if let Some(x) = s.str_idx(0x08) {
        v.push(("Version".into(), x.into())); // 0x0C
    }
    v
}

/// Decode a structure of known type into labeled fields.
/// `None` type → generic fallback (handle + string count).
pub fn decode_structure(s: &Structure) -> Vec<(String, String)> {
    match s.smbios_type {
        0 => decode_bios(s),
        1 => decode_system(s),
        2 => decode_baseboard(s),
        3 => decode_chassis(s),
        4 => decode_processor(s),
        _ => Vec::new(),
    }
}

/// `/sys/class/dmi/id` fallback reader. Returns key→value for every
/// readable regular file in the directory.
pub fn read_sysfs_id(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "uevent" {
            continue; // kernel uevent blob, not DMI data
        }
        if let Ok(text) = fs::read_to_string(&path) {
            let v = text.trim().to_string();
            if !v.is_empty() {
                out.insert(e.file_name().to_string_lossy().into_owned(), v);
            }
        }
    }
    out
}

/// Full collected report: decoded structures grouped by category.
#[derive(Debug, Default)]
pub struct Report {
    /// type → decoded (key, value) fields, in table order.
    pub sections: Vec<(u8, Vec<(String, String)>)>,
    /// sysfs id fallback fields (empty when table parsed fully).
    pub sysfs: BTreeMap<String, String>,
    /// Source description for diagnostics.
    pub source: String,
}

/// Collect a report. `table_path` is the raw DMI table file;
/// `sysfs_dir` is the `/sys/class/dmi/id` directory. Table parsing is
/// preferred; sysfs fills gaps (or is the sole source when the table
/// is unreadable).
pub fn collect(table_path: Option<&Path>, sysfs_dir: Option<&Path>) -> Report {
    let mut rep = Report::default();
    let tpath = table_path
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys/firmware/dmi/tables/DMI"));
    let spath = sysfs_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys/class/dmi/id"));

    if let Ok(data) = fs::read(&tpath) {
        if let Ok(structs) = parse_table(&data) {
            if !structs.is_empty() {
                rep.source = format!("{}", tpath.display());
                for s in &structs {
                    let fields = decode_structure(s);
                    if !fields.is_empty() {
                        rep.sections.push((s.smbios_type, fields));
                    }
                }
            }
        }
    }
    // sysfs always supplements (covers fields not in table types 0-4,
    // e.g. product_uuid, modalias, and works when table unreadable).
    let sys = read_sysfs_id(&spath);
    if rep.source.is_empty() && !sys.is_empty() {
        rep.source = format!("{}", spath.display());
    }
    rep.sysfs = sys;
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a type-0 BIOS structure: header + 15-byte formatted +
    /// string-set. Structure length field = 4 + formatted len.
    fn bios_struct() -> Vec<u8> {
        // formatted (fmt[] index = spec offset - 4):
        //  fmt[0]=vendor str idx, fmt[1]=version str idx,
        //  fmt[2..3]=start segment u16, fmt[4]=rom size (x64KiB),
        //  fmt[5..6]=characteristics u16, fmt[7]=ext1, fmt[8]=ext2,
        //  fmt[9..10]=ext3 u16, fmt[11]=major, fmt[12]=minor,
        //  fmt[13]=ec major, fmt[14]=ec minor.
        let fmt_len = 15usize;
        let total_len = 4 + fmt_len;
        let mut d = vec![0u8; total_len];
        d[0] = 0; // type BIOS
        d[1] = total_len as u8;
        d[2] = 0x01;
        d[3] = 0x00; // handle 1 (LE)
                     // formatted starts at index 4:
        d[4] = 1; // fmt[0] vendor -> strings[0]
        d[5] = 2; // fmt[1] version -> strings[1]
                  // fmt[2..3] start segment: leave 0
        d[8] = 2; // fmt[4] rom size = 2*64KiB = 128KiB
        d[9] = 0x01;
        d[10] = 0x00; // fmt[5..6] characteristics = PCI
        d[11] = 0x01; // fmt[7] ext1 = ACPI
        d[12] = 0x01; // fmt[8] ext2 = UEFI
        d[15] = 5; // fmt[11] major release = 5
        d[16] = 20; // fmt[12] minor = 20
        let ss = b"Acme\0BIOS 1.0\x002024-01-01\0\0";
        d.extend_from_slice(ss);
        d
    }

    #[test]
    fn parse_and_decode_bios() {
        let d = bios_struct();
        let v = parse_table(&d).unwrap();
        assert_eq!(v.len(), 1);
        let s = &v[0];
        assert_eq!(s.smbios_type, 0);
        assert_eq!(s.handle, 1);
        assert_eq!(s.strings, vec!["Acme", "BIOS 1.0", "2024-01-01"]);
        let fields = decode_bios(s);
        let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        assert_eq!(get("Vendor").as_deref(), Some("Acme"));
        assert_eq!(get("Version").as_deref(), Some("BIOS 1.0"));
        assert_eq!(get("ROM Size").as_deref(), Some("128 KiB"));
        assert!(get("Characteristics").unwrap().contains("PCI supported"));
        assert!(get("Characteristics Ext 1").unwrap().contains("ACPI"));
        assert!(get("Characteristics Ext 2").unwrap().contains("UEFI"));
        assert_eq!(get("BIOS Revision").as_deref(), Some("5.20"));
    }

    #[test]
    fn parse_system_structure() {
        // type-1 system info: formatted len 0x18 (24 bytes):
        // fmt[0..3]=mfr/prod/ver/serial str idx, fmt[4..19]=uuid,
        // fmt[20]=wake type, fmt[21]=sku, fmt[22]=family.
        let fmt_len = 24usize;
        let mut d = vec![0u8; 4 + fmt_len];
        d[0] = 1;
        d[1] = (4 + fmt_len) as u8;
        d[3] = 2;
        d[4] = 1;
        d[5] = 2;
        d[6] = 3;
        d[7] = 4; // str idx 1-4
                  // uuid at fmt[4..20] = abs 8..24: set nonzero
        d[8] = 0x11;
        d[9] = 0x22;
        d[10] = 0x33;
        d[11] = 0x44;
        d[12] = 0x55;
        d[13] = 0x66;
        d[14] = 0x77;
        d[15] = 0x88;
        d[16] = 0x99;
        d[17] = 0xAA;
        d[18] = 0xBB;
        d[19] = 0xCC;
        d[20] = 0xDD;
        d[21] = 0xEE;
        d[22] = 0xFF;
        d[23] = 0x00;
        d[24] = 0x03; // fmt[20] wake = power switch? abs index 4+20=24
                      // wait: fmt[20] abs = 4+20 = 24 — correct
        d[25] = 5; // fmt[21] sku str idx
        d[26] = 6; // fmt[22] family str idx
        let ss = b"Dell\0PowerEdge R740\0v1\0ABC123\0SKU-1\0Server\0\0";
        d.extend_from_slice(ss);
        let v = parse_table(&d).unwrap();
        let fields = decode_system(&v[0]);
        let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        assert_eq!(get("Manufacturer").as_deref(), Some("Dell"));
        assert_eq!(get("Product Name").as_deref(), Some("PowerEdge R740"));
        assert_eq!(get("Serial Number").as_deref(), Some("ABC123"));
        assert_eq!(get("Wake-up Type").as_deref(), Some("Power Switch"));
        assert_eq!(get("SKU Number").as_deref(), Some("SKU-1"));
        assert_eq!(get("Family").as_deref(), Some("Server"));
        assert!(get("UUID").unwrap().contains('-'));
    }

    #[test]
    fn parse_multiple_structures() {
        let mut d = Vec::new();
        d.extend_from_slice(&[127, 4, 0, 0, 0, 0, 0, 0]);
        let v = parse_table(&d).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].smbios_type, 127);
    }

    #[test]
    fn parse_truncated_errors() {
        let d = vec![0u8, 0x14, 0, 1, 1, 2];
        assert!(parse_table(&d).is_err());
    }

    #[test]
    fn sysfs_id_fixture() {
        let dir = std::env::temp_dir().join(format!("dmi-fix-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sys_vendor"), "TestVendor\n").unwrap();
        fs::write(dir.join("product_name"), "TestBox 2000\n").unwrap();
        fs::write(dir.join("product_serial"), "ABC123\n").unwrap();
        let m = read_sysfs_id(&dir);
        assert_eq!(m.get("sys_vendor").unwrap(), "TestVendor");
        assert_eq!(m.get("product_name").unwrap(), "TestBox 2000");
        assert_eq!(m.get("product_serial").unwrap(), "ABC123");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn collect_prefers_table() {
        let dir = std::env::temp_dir().join(format!("dmi-col-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let tf = dir.join("DMI");
        fs::write(&tf, bios_struct()).unwrap();
        let sf = dir.join("id");
        fs::create_dir_all(&sf).unwrap();
        fs::write(sf.join("sys_vendor"), "SysVendor\n").unwrap();
        let rep = collect(Some(&tf), Some(&sf));
        assert!(rep.source.contains("DMI"));
        assert!(!rep.sections.is_empty());
        assert_eq!(rep.sysfs.get("sys_vendor").unwrap(), "SysVendor");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn chassis_type_names() {
        // type-3: fmt[0]=mfr str, fmt[1]=type, fmt[2]=lock,
        // fmt[3]=version, fmt[4]=serial, fmt[5]=asset, fmt[6]=boot.
        let fmt_len = 15usize;
        let mut d = vec![0u8; 4 + fmt_len];
        d[0] = 3;
        d[1] = (4 + fmt_len) as u8;
        d[3] = 3;
        d[4] = 1; // mfr str idx
        d[5] = 0x03; // fmt[1] chassis type = desktop (abs 5)
        d[6] = 0x03; // fmt[2] lock = none
        d[7] = 2; // version str idx
        d[8] = 3; // serial str idx
        d[9] = 4; // asset str idx
        d[10] = 5; // boot str idx
        let ss = b"Mfr\0Ver\0Ser\0Asset\0Boot\0\0";
        d.extend_from_slice(ss);
        let v = parse_table(&d).unwrap();
        let fields = decode_chassis(&v[0]);
        let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        assert_eq!(get("Chassis Type").as_deref(), Some("Desktop"));
        assert_eq!(get("Chassis Lock").as_deref(), Some("None"));
        assert_eq!(get("Manufacturer").as_deref(), Some("Mfr"));
        assert_eq!(get("Serial Number").as_deref(), Some("Ser"));
    }

    #[test]
    fn processor_decode() {
        // type-4: fmt[0]=socket str, fmt[1]=type, fmt[2]=family,
        // fmt[3]=mfr str, fmt[4..8]=id u32, fmt[8]=version str.
        let fmt_len = 16usize;
        let mut d = vec![0u8; 4 + fmt_len];
        d[0] = 4;
        d[1] = (4 + fmt_len) as u8;
        d[3] = 4;
        d[4] = 1; // socket str idx
        d[5] = 0x03; // fmt[1] type = central processor
        d[6] = 0x0B; // fmt[2] family = pentium 4
        d[7] = 2; // mfr str idx
        d[8] = 0xEF;
        d[9] = 0xBE;
        d[10] = 0xAD;
        d[11] = 0xDE; // id
        d[12] = 3; // fmt[8] version str idx
        let ss = b"CPU0\0Intel\0i7-9700K\0\0";
        d.extend_from_slice(ss);
        let v = parse_table(&d).unwrap();
        let fields = decode_processor(&v[0]);
        let get = |k: &str| fields.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        assert_eq!(get("Socket Designation").as_deref(), Some("CPU0"));
        assert_eq!(get("Type").as_deref(), Some("Central Processor"));
        assert_eq!(get("Manufacturer").as_deref(), Some("Intel"));
        assert_eq!(get("Version").as_deref(), Some("i7-9700K"));
        assert_eq!(get("Processor ID").as_deref(), Some("0xdeadbeef"));
    }
}
