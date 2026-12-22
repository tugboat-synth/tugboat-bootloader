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

**Not yet run on an FM-1.** Tested on the simulated chip only, with a Tugboat flash image after 26.1-beta4. Don't install it
without a way to rescue the unit over USB_KEY.

## In a browser

`tools/web.sh` builds the bootloader as WebAssembly on the tests' simulated chip (`rust/web.rs`), MIDI mode's installs
included: Tugboat's website lets you try it. It needs only a stock Rust with the `wasm32-unknown-unknown` target.

## Tests

`make test` needs Linux (the simulated chip's memory is mapped at the chip's addresses). `MBOOT_SCREENS=<directory>`
saves every screen the boot tests look at. A firmware's 1 MB flash image as `testdata/fm1-stock.bin` adds the tests
that start a real one.
