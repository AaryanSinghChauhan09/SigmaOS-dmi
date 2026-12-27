//! CLI-level tests for sigmaos-dmi (AAA).

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_sigmaos-dmi")
}

/// Build a minimal valid SMBIOS table in a temp file.
fn write_table(dir: &std::path::Path) -> std::path::PathBuf {
    // type-0 BIOS structure + end marker
    let mut d = vec![0u8; 4 + 15];
    d[0] = 0;
    d[1] = 19;
    d[3] = 1;
    d[4] = 1;
    d[5] = 2;
    d[8] = 2;
    d[9] = 0x01;
    d[10] = 0x00; // characteristics = PCI
    d[11] = 0x01; // ext1 ACPI
    d[15] = 1;
    d[16] = 2; // release 1.2
    d.extend_from_slice(b"VendorX\0BIOS 9.9\x002024-06-01\0\0");
    d.extend_from_slice(&[127, 4, 0, 0]);
    let p = dir.join("DMI");
    std::fs::write(&p, &d).unwrap();
    p
}

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dmi-cli-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn help_exits_zero() {
    let out = Command::new(bin()).arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("SMBIOS"));
}

#[test]
fn version_exits_zero() {
    let out = Command::new(bin()).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("sigmaos-dmi"));
}

#[test]
fn unknown_option_fails() {
    let out = Command::new(bin()).arg("--bogus").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn unknown_section_fails() {
    let out = Command::new(bin()).arg("bogus").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn table_fixture_bios_section() {
    let dir = tmpdir("bios");
    let t = write_table(&dir);
    let empty_sysfs = dir.join("empty");
    std::fs::create_dir_all(&empty_sysfs).unwrap();
    let out = Command::new(bin())
        .args([
            "bios",
            "-t",
            t.to_str().unwrap(),
            "-s",
            empty_sysfs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("BIOS Information"));
    assert!(s.contains("VendorX"));
    assert!(s.contains("BIOS 9.9"));
    assert!(s.contains("128 KiB"));
    assert!(s.contains("PCI supported"));
    assert!(s.contains("1.2"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn table_fixture_json() {
    let dir = tmpdir("json");
    let t = write_table(&dir);
    let empty_sysfs = dir.join("empty");
    std::fs::create_dir_all(&empty_sysfs).unwrap();
    let out = Command::new(bin())
        .args([
            "--json",
            "-t",
            t.to_str().unwrap(),
            "-s",
            empty_sysfs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("\"sections\""));
    assert!(s.contains("\"Vendor\": \"VendorX\""));
    assert!(s.contains("\"sysfs\""));
    // validate JSON parses
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert!(v["sections"].is_array());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sysfs_only_fallback() {
    let dir = tmpdir("sysfs");
    let id = dir.join("id");
    std::fs::create_dir_all(&id).unwrap();
    std::fs::write(id.join("sys_vendor"), "ACME\n").unwrap();
    std::fs::write(id.join("product_name"), "Widget\n").unwrap();
    let missing_table = dir.join("NOPE");
    let out = Command::new(bin())
        .args([
            "-t",
            missing_table.to_str().unwrap(),
            "-s",
            id.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("ACME"));
    assert!(s.contains("Widget"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn no_data_fails() {
    let dir = tmpdir("none");
    let missing = dir.join("NOPE");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let out = Command::new(bin())
        .args([
            "-t",
            missing.to_str().unwrap(),
            "-s",
            empty.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn section_filter_hides_others() {
    let dir = tmpdir("filter");
    let t = write_table(&dir);
    let empty_sysfs = dir.join("empty");
    std::fs::create_dir_all(&empty_sysfs).unwrap();
    let out = Command::new(bin())
        .args([
            "system",
            "-t",
            t.to_str().unwrap(),
            "-s",
            empty_sysfs.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    // table has only a type-0 structure; "system" section → no
    // sections printed but sysfs empty → check output lacks BIOS
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(!s.contains("BIOS Information"));
    std::fs::remove_dir_all(&dir).ok();
}
