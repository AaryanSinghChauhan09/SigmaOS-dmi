# SigmaOS-dmi

SMBIOS/DMI hardware info — raw table parser (types 0-4) + sysfs fallback, dmidecode-style

**Status:** Beta · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `sigmaos-dmi`, `smbios-decoder`, `hardware-inventory`
- **Depends on:** none declared
- **Test evidence:** `17 tests green; live-verified on real hardware`
- **Next milestone:** GitHub publication

## Overview

SMBIOS/DMI hardware information for SigmaOS — a `dmidecode(8)`-style
reader that needs no root for the common case.

Inspired by `dmidecode(8)`; clean-room Rust, read-only.

## Usage

```sh
sigmaos-dmi              # all decoded sections + sysfs supplement
sigmaos-dmi bios         # BIOS Information only
sigmaos-dmi system       # System Information (manufacturer, product,
                         # serial, UUID, wake-up, SKU, family)
sigmaos-dmi board        # Baseboard Information
sigmaos-dmi chassis      # Chassis Information
sigmaos-dmi cpu          # Processor Information
sigmaos-dmi --json       # machine-readable output
sigmaos-dmi -t FILE -s DIR   # fixture/override paths
```

## Data sources

1. **Raw SMBIOS structure table** — `/sys/firmware/dmi/tables/DMI`
   (root-readable only on most systems). Parsed per the DMI spec:
   `type | length | handle | formatted | string-set`, string-set
   terminated by `00 00`. Structure types 0–4 decoded.
2. **`/sys/class/dmi/id/*`** — kernel-exported key files, world-
   readable for most fields. Always supplements the table and is the
   sole source when the table can't be read (unprivileged users).
   Root-only fields (serial numbers, UUID, asset tags) degrade
   gracefully.

## Decoded fields

- **Type 0 BIOS**: vendor, version, start segment, ROM size,
  characteristics bitfields (incl. Ext 1/Ext 2: ACPI/USB/UEFI/Secure
  Boot), BIOS revision.
- **Type 1 System**: manufacturer, product, version, serial, UUID
  (SMBIOS byte order), wake-up type, SKU, family.
- **Type 2 Baseboard**: manufacturer, product, version, serial,
  asset tag, location in chassis, chassis handle.
- **Type 3 Chassis**: manufacturer, type (full enum), lock, version,
  serial, asset, boot-up state.
- **Type 4 Processor**: socket, type, family, manufacturer, processor
  ID, version.

## Honest limits

- Types 0–4 only; memory devices (17), slots (9/41), OEM strings
  (11), etc. are parsed but not decoded (skipped silently).
- Type-4 voltage/speed/status/core-count fields are
  spec-version-dependent and intentionally not decoded.
- No `/dev/mem` access — relies on the kernel's table export or
  sysfs fallback.
- `--json` sections carry decoded fields; sysfs keys are emitted
  separately under `"sysfs"`.

## Build & Test

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## License

GPL-3.0-or-later

## See Also

- `man dmidecode(8)`, DMTF SMBIOS specification
- `/sys/class/dmi/id/`, `/sys/firmware/dmi/tables/`

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-dmi)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
