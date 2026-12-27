# STATUS — SigmaOS-dmi

## Status: Beta (implemented)

SMBIOS/DMI hardware info reader. Parses the raw SMBIOS structure
table (`/sys/firmware/dmi/tables/DMI`) for types 0–4 and supplements
with `/sys/class/dmi/id` key files — works unprivileged via the
sysfs fallback.

## Verified

- 17 tests green (8 unit + 9 CLI), clippy `-D warnings` + fmt clean.
- Live-verified on real hardware (Acer Aspire A515-57G): sysfs
  fallback reports vendor/product/board/chassis/modalisa correctly;
  root-only fields (serial, UUID) skipped gracefully.
- Fixture-tested: crafted SMBIOS tables decode BIOS/System/Chassis/
  Processor sections with correct string-set resolution and spec
  offsets.

## Honest limits

- SMBIOS types 0–4 decoded only; other types skipped.
- Type-4 limited to identification fields (no voltage/speed/cores).
- Raw table requires root on most systems; sysfs fallback covers
  unprivileged use.
- No writes, no /dev/mem — read-only by design.

## Next

- Publish to GitHub (backlog pending rate limit).
