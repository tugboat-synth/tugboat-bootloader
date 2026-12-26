# Tugboat's m-bootloader

A soft fork of [m-bootloader](https://github.com/jvitkauskas/m-bootloader) (MIT, Julius Vitkauskas) for
[Tugboat](https://github.com/tugboat-synth/tugboat-fm1) on the M-VAVE FM-1. Everything of ours is behind one build
option, `--cfg tugboat`, on by default for the FM-1; `make TUGBOAT=` builds the original.

| | Original | Tugboat |
| --- | --- | --- |
| Payload in flash (limit 16,112 B) | 13,979 B | 14,303 B |
| RAM while it runs | 26,560 B | 27,248 B |

- **Look:** Tugboat's font (Terminus, SIL Open Font License) and colours, the boat on a square-wave sea that moves while the menu
  waits, icons, key caps,
  rounded bars. The version ends in `-tug`.
- **Plain words:** "Firmware damaged", "Update waiting", "Start", instead of APP BAD CRC and the like.
- **Knows Tugboat's flash layout** (26.1-beta4 and on): the menu checks the wavetables against Tugboat's list of them and
  says how many are damaged. It only tells: the firmware starts all the same, and the editor restores a table. The
  shipped tables are checked from the beta after 26.1-beta4, which puts their CRCs in the list.
- **Left out:** the SD CARD item and its FAT reader (Tugboat has no use for it).
- **The same:** the checks before a start, MIDI mode and its protocol, download mode (hold REC at power-on), the unit's
  identity block, the flash loader. So M-Flasher and the browser installers should work as with the original.

The boot area is 16 KB whatever the bootloader's size: a smaller one leaves no more room for the firmware.

**On hardware.** On 2026-12-22 `3.1-8bf21e1-tug` ran on one FM-1 (flash chip `0x856014`) with
the test bench of [Tugboat Flasher](https://github.com/tugboat-synth/tugboat-flasher), then on M-Flasher 0.13.0: its RAM stage (13 checks: the whole flash and 2,048 reads against a
backup, the refusals), then installed over m-bootloader 2.4: read back right, nothing else changed, and the firmware
(SHRUB 2.18) started after a restart from download mode. Starts from power-off, the menu and REC work
too. Not tried yet: MIDI mode from flash.

**Build it with the compilers of m-bootloader's last tested release** (3.1: pi32v2 LLVM 23.1.7-2 and Rust 1.100.0-1). Then
its first stage, with the REC key's check, is byte for byte the release's but for the version text. Newer ones gave
other code. Even so, have a way to rescue the unit over USB_KEY: a power cut while the boot area is written leaves none other.

## In a browser

`tools/web.sh` builds the bootloader as WebAssembly on the tests' simulated chip (`rust/web.rs`), MIDI mode's installs
included: Tugboat's website lets you try it. It needs only a stock Rust with the `wasm32-unknown-unknown` target.

## Tests

`make test` needs Linux (the simulated chip's memory is mapped at the chip's addresses). `MBOOT_SCREENS=<directory>`
saves every screen the boot tests look at. A firmware's 1 MB flash image as `testdata/fm1-stock.bin` adds the tests
that start a real one.
