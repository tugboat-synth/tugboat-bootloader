# Tugboat's m-bootloader

A soft fork of [m-bootloader](https://github.com/jvitkauskas/m-bootloader) (MIT, Julius Vitkauskas) for
[Tugboat](https://github.com/MysteriousWolf/tugboat-fm1) on the M-VAVE FM-1. Everything of ours is behind one build
option, `--cfg tugboat`, on by default for the FM-1; `make TUGBOAT=` builds the original.

| | Original | Tugboat |
| --- | --- | --- |
| Payload in flash (limit 16,112 B) | 13,979 B | 13,116 B |
| RAM while it runs | 26,560 B | 24,744 B |

- **Look:** Tugboat's yellow, the boat, a square-wave sea, the selected item on a bar. The version ends in `-tug`.
- **Left out:** the SD CARD item and its FAT reader (Tugboat has no use for it).
- **The same:** the checks before a start, MIDI mode and its protocol, download mode (hold REC at power-on), the unit's
  identity block, the flash loader. So M-Flasher and the browser installers should work as with the original.

The boot area is 16 KB whatever the bootloader's size: a smaller one leaves no more room for the firmware.

**Not yet run on an FM-1.** Tested on the simulated chip only, with Tugboat 26.1-beta3 in its flash. Don't install it
without a way to rescue the unit over USB_KEY.

## Tests

`make test` needs Linux (the simulated chip's memory is mapped at the chip's addresses). `MBOOT_SCREENS=<directory>`
saves every screen the boot tests look at. A firmware's 1 MB flash image as `testdata/fm1-stock.bin` adds the tests
that start a real one.
