// SPDX-License-Identifier: MIT
//! The screen: docs/SPEC.md §8.4. 240 by 240 pixels on SPI1, written in 15 rows of 20 characters.
use crate::Global;
use crate::hw::{Reg, Text, bit, dma_address, sync_cpu};
use crate::platform::{gpio_level, gpio_output, hal_delay_us, hal_fault, hal_fault_clear};

const SPI1_CON: Reg = Reg::at::<0x11d00>();
const SPI1_BAUD: Reg = SPI1_CON.add(4);
const SPI1_BUF: Reg = SPI1_CON.add(8);
const SPI1_ADR: Reg = SPI1_CON.add(12);
const SPI1_CNT: Reg = SPI1_CON.add(16);
const IO_MUX1: Reg = Reg::at::<0x51020>();
/// Tugboat's build (docs/TUGBOAT.md) has the colours of its logo: the silicone's yellow, the funnel and the sea.
pub const YELLOW: u16 = if cfg!(tugboat) { 0xfe23 } else { 0xffe0 };
#[cfg(tugboat)]
const ORANGE: u16 = 0xfb03;
#[cfg(tugboat)]
const BLUE: u16 = 0x2bff;
#[cfg(tugboat)]
const DEEP: u16 = 0x1172;
/// What is left of a progress bar.
#[cfg(tugboat)]
const TRACK: u16 = 0x3186;
pub const WHITE: u16 = 0xffff;
pub const GREEN: u16 = if cfg!(tugboat) { 0x4ecd } else { 0x07e0 };
pub const RED: u16 = if cfg!(tugboat) { 0xfa8a } else { 0xf800 };
pub const GREY: u16 = 0x8410;
/// A character's cell: 12 by 16 pixels of two bytes.
const CELL: usize = 384;
#[cfg(tugboat)]
#[path = "font.rs"]
pub mod font;
/// The bootloader's own screens have a layout; other images' (the installer's, and what M-Flasher writes) keep to 15
/// rows of 16 pixels.
#[cfg(tugboat)]
const LAYOUT: bool = cfg!(any(stage1, boot_sim));

/// Where a row is, and its height: none for those that the layout has no place for.
#[cfg(tugboat)]
pub fn place(row: u32) -> Option<(u32, u32)> {
    if !LAYOUT {
        return (row < 15).then_some((row * 16, 16));
    }
    Some(match row {
        0 => (4, 32),
        1 => (34, 16),
        2..=6 => (66 + (row - 2) * 16, 16),
        8..=10 => (148 + (row - 8) * 18, 18),
        13 => (204, 16),
        14 => (222, 16),
        _ => return None,
    })
}

/// Characters 1 to 4: a dot, a tick, a cross and the menu's pointer.
#[cfg(tugboat)]
static ICONS: [[u8; 16]; 4] = [
    [0, 0, 0, 0, 0, 0, 0x18, 0x3c, 0x3c, 0x18, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 1, 3, 0x86, 0xcc, 0x78, 0x30, 0, 0, 0, 0, 0, 0],
    [
        0, 0, 0, 0, 0xc6, 0xee, 0x7c, 0x38, 0x7c, 0xee, 0xc6, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0x40, 0x60, 0x70, 0x78, 0x70, 0x60, 0x40, 0, 0, 0, 0, 0,
    ],
];

#[cfg(tugboat)]
pub fn glyph(ch: u8) -> &'static [u8; 16] {
    ICONS
        .get(ch.wrapping_sub(1) as usize)
        .or_else(|| font::GLYPHS.get(ch.wrapping_sub(font::FIRST) as usize))
        .unwrap_or(&font::GLYPHS[0])
}
/// docs/SPEC.md Appendix A, author-provided MIT glyphs; see NOTICE.md.
#[cfg(not(tugboat))]
const CHARACTERS: &[u8; 45] = b" -./:<>+?0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
#[cfg(not(tugboat))]
static GLYPHS: [[u8; 5]; 45] = [
    [0, 0, 0, 0, 0],
    [8, 8, 8, 8, 8],
    [0, 0x60, 0x60, 0, 0],
    [0x60, 0x10, 8, 4, 3],
    [0, 0x36, 0x36, 0, 0],
    [0, 8, 0x14, 0x22, 0x41],
    [0x41, 0x22, 0x14, 8, 0],
    [8, 8, 0x3e, 8, 8],
    [2, 1, 0x51, 9, 6],
    [0x3e, 0x51, 0x49, 0x45, 0x3e],
    [0, 0x42, 0x7f, 0x40, 0],
    [0x42, 0x61, 0x51, 0x49, 0x46],
    [0x21, 0x41, 0x45, 0x4b, 0x31],
    [0x18, 0x14, 0x12, 0x7f, 0x10],
    [0x27, 0x45, 0x45, 0x45, 0x39],
    [0x3c, 0x4a, 0x49, 0x49, 0x30],
    [1, 0x71, 9, 5, 3],
    [0x36, 0x49, 0x49, 0x49, 0x36],
    [6, 0x49, 0x49, 0x29, 0x1e],
    [0x7e, 9, 9, 9, 0x7e],
    [0x7f, 0x49, 0x49, 0x49, 0x36],
    [0x3e, 0x41, 0x41, 0x41, 0x22],
    [0x7f, 0x41, 0x41, 0x41, 0x3e],
    [0x7f, 0x49, 0x49, 0x49, 0x41],
    [0x7f, 9, 9, 9, 1],
    [0x3e, 0x41, 0x49, 0x49, 0x7a],
    [0x7f, 8, 8, 8, 0x7f],
    [0, 0x41, 0x7f, 0x41, 0],
    [0x20, 0x40, 0x41, 0x3f, 1],
    [0x7f, 8, 0x14, 0x22, 0x41],
    [0x7f, 0x40, 0x40, 0x40, 0x40],
    [0x7f, 2, 0x0c, 2, 0x7f],
    [0x7f, 4, 8, 0x10, 0x7f],
    [0x3e, 0x41, 0x41, 0x41, 0x3e],
    [0x7f, 9, 9, 9, 6],
    [0x3e, 0x41, 0x51, 0x21, 0x5e],
    [0x7f, 9, 0x19, 0x29, 0x46],
    [0x46, 0x49, 0x49, 0x49, 0x31],
    [1, 1, 0x7f, 1, 1],
    [0x3f, 0x40, 0x40, 0x40, 0x3f],
    [0x1f, 0x20, 0x40, 0x20, 0x1f],
    [0x3f, 0x40, 0x38, 0x40, 0x3f],
    [0x63, 0x14, 8, 0x14, 0x63],
    [3, 4, 0x78, 4, 3],
    [0x61, 0x51, 0x49, 0x45, 0x43],
];

/// What the DMA sends: aligned for it.
#[repr(align(4))]
struct Pixels([u8; CELL]);

struct Display {
    cs: (u32, u32),
    dc: (u32, u32),
    active: bool,
    pixels: Pixels,
}

/// The SD card on the panel's lines (docs/SPEC.md §11.5): stage 1's only, and the simulated chip's, which runs stage 1.
#[cfg(all(any(stage1, boot_sim), not(tugboat)))]
mod card {
    use crate::Global;
    use crate::platform::{hal_fault, hal_fault_clear};

    /// Whether the card answered when the screen was last set up, for the menu to take.
    static FOUND: Global<Option<bool>> = Global::new(None);

    /// Starts the card, and says whether it answered. A timeout in it is not the panel's or the flash's: a fault it
    /// raises is cleared, unless one was latched before, as in `Display::delay`, so later flash DMA still runs.
    fn probe() -> bool {
        let prior = hal_fault();
        let found = crate::sdboot::sd_probe(60);
        if !prior {
            hal_fault_clear();
        }
        found
    }

    /// For the screen's set-up, before the panel's own.
    #[cfg_attr(lifecycle_test, allow(dead_code))]
    pub(super) fn start() {
        FOUND.set(Some(probe()));
    }

    /// Whether a card answers, for the menu: what the screen's last set-up found, once, so that the card is not
    /// started twice in a row; else a start of its own.
    pub fn card() -> bool {
        let found = FOUND.read();
        FOUND.set(None);
        found.unwrap_or_else(probe)
    }
}
#[cfg(all(any(stage1, boot_sim), not(tugboat)))]
pub use card::card;

static DISPLAY: Global<Display> = Global::new(Display {
    cs: (0, 0),
    dc: (0, 0),
    active: false,
    pixels: Pixels([0; CELL]),
});

/// Safety, for every use: these entries call nothing that comes back into this module.
fn display() -> &'static mut Display {
    unsafe { DISPLAY.get() }
}

impl Display {
    fn wait_panel(&mut self) -> bool {
        sync_cpu();
        let mut n = 1_000_000;
        while n != 0 {
            if SPI1_CON.read() & bit(15) != 0 {
                SPI1_CON.set(bit(14));
                return true;
            }
            n -= 1;
        }
        self.active = false;
        false
    }

    fn byte(&mut self, b: u8) {
        if self.active {
            SPI1_BUF.write(b as u32);
            self.wait_panel();
        }
    }

    fn select(&self, on: bool) {
        gpio_level(self.cs.0, self.cs.1, !on);
    }

    fn command(&mut self, command: u8) {
        self.select(true);
        gpio_level(self.dc.0, self.dc.1, false);
        self.byte(command);
        gpio_level(self.dc.0, self.dc.1, true);
    }

    fn burst(&mut self, command: u8, data: &[u8]) {
        if !self.active {
            return;
        }
        self.command(command);
        for &b in data {
            self.byte(b);
        }
        self.select(false);
    }

    fn delay(&mut self, ms: u32) -> bool {
        let prior = hal_fault();
        let ok = hal_delay_us(ms * 1000);
        if !prior && !ok {
            hal_fault_clear();
        }
        if !ok {
            self.active = false;
        }
        ok
    }

    /// Opens the area that the pixels sent next fill. The panel stays selected.
    fn window(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let span = |from: u32, size: u32| {
            let to = from + size - 1;
            [(from >> 8) as u8, from as u8, (to >> 8) as u8, to as u8]
        };
        self.burst(0x2a, &span(x, w));
        self.burst(0x2b, &span(y, h));
        self.command(0x2c);
    }

    fn dma(&mut self, n: u32) {
        if !self.active || n == 0 {
            return;
        }
        SPI1_CON.set(bit(14));
        SPI1_ADR.write(dma_address(self.pixels.0.as_mut_ptr()));
        sync_cpu();
        SPI1_CNT.write(n);
        self.wait_panel();
    }

    fn visible(&self, x: u32, y: u32, w: u32, h: u32) -> bool {
        self.active && w != 0 && h != 0 && x < 240 && y < 240 && w <= 240 - x && h <= 240 - y
    }

    fn rect(&mut self, x: u32, y: u32, w: u32, h: u32, color: u16) {
        if !self.visible(x, y, w, h) {
            return;
        }
        for pixel in self.pixels.0.as_chunks_mut().0 {
            *pixel = color.to_be_bytes();
        }
        self.window(x, y, w, h);
        let mut n = w * h * 2;
        while n != 0 && self.active {
            let k = n.min(CELL as u32);
            self.dma(k);
            n -= k;
        }
        self.select(false);
    }

    /// `data` holds two bytes for each pixel. No image has this: RAM apps had it from the C, and the panel's test
    /// still checks it.
    #[cfg(panel_test)]
    fn pixels(&mut self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        if !self.visible(x, y, w, h) {
            return;
        }
        self.window(x, y, w, h);
        for part in data.chunks(CELL) {
            if !self.active {
                break;
            }
            self.pixels.0[..part.len()].copy_from_slice(part);
            self.dma(part.len() as u32);
        }
        self.select(false);
    }

    fn init(&mut self, board: u32) -> bool {
        let fm1 = match board {
            1 => true,
            2 => false,
            _ => return false,
        };
        self.active = true;
        if fm1 {
            IO_MUX1.set(bit(4));
            (self.cs, self.dc) = ((2, 7), (2, 8));
            gpio_output(2, 9, false);
            gpio_output(2, 10, false);
            gpio_output(0, 2, true);
        } else {
            IO_MUX1.clear(bit(4));
            (self.cs, self.dc) = ((2, 8), (1, 5));
            gpio_output(1, 6, false);
            gpio_output(1, 7, false);
        }
        gpio_output(self.cs.0, self.cs.1, true);
        gpio_output(self.dc.0, self.dc.1, false);
        SPI1_CON.write(0x4021);
        SPI1_BAUD.write(4);
        // A card still in SD mode from power-on reads its CMD line, the panel's data, whatever its CS says, so the
        // panel's traffic reaches it as commands and can leave it refusing ACMD41 (0x05, illegal) until it loses
        // power. Put it in SPI mode first, where it hears only what it's selected for (docs/SPEC.md §11.5).
        // (Not the flash loader's set-up, which the simulated chip also runs.)
        #[cfg(all(any(stage1, all(boot_sim, not(lifecycle_test))), not(tugboat)))]
        card::start();
        if fm1 {
            self.burst(1, &[]);
            self.delay(150);
            self.burst(0x11, &[]);
            self.delay(120);
            self.burst(0x3a, &[0x55]);
            self.burst(0x36, &[0]);
            self.burst(0x21, &[]);
            self.burst(0x13, &[]);
        } else {
            self.delay(100);
            self.burst(0x11, &[]);
            self.delay(120);
            self.burst(0x36, &[0]);
            self.burst(0x3a, &[5]);
            self.burst(0xb2, &[12, 12, 0, 0x33, 0x33]);
            for (command, value) in [
                (0xb7, 0x35),
                (0xbb, 0x32),
                (0xc2, 1),
                (0xc3, 0x15),
                (0xc4, 0x20),
                (0xc6, 0xf),
            ] {
                self.burst(command, &[value]);
            }
            const GAMMA: [u8; 14] = [
                0xd0, 8, 14, 9, 9, 5, 0x31, 0x33, 0x48, 0x17, 0x14, 0x15, 0x31, 0x34,
            ];
            self.burst(0xd0, &[0xa4, 0xa1]);
            self.burst(0xe0, &GAMMA);
            self.burst(0xe1, &GAMMA);
            self.burst(0x21, &[]);
        }
        self.rect(0, 0, 240, 240, 0);
        self.burst(0x29, &[]);
        if fm1 {
            gpio_level(0, 2, false);
        }
        self.active
    }

    /// 30 cells of 8 by 16, or a little more: the outer two are the margins. On a colour the row is a bar, its corners a
    /// pixel round. What is in square brackets is a key, on a cap of its own. An icon has the colour, and what follows
    /// it is white, but for an error's.
    #[cfg(tugboat)]
    fn row(&mut self, row: u32, fg: u16, bg: u16, text: &[u8]) {
        let Some((top, height)) = place(row) else {
            return;
        };
        if LAYOUT && row == 0 {
            return self.title(fg, text);
        }
        let plain = if matches!(text.first(), Some(1 | 2)) {
            WHITE
        } else {
            fg
        };
        let pad = (height - 16) / 2;
        let mut key = false;
        // (the boat keeps the right of the first two rows: redrawn over, it would flicker)
        for c in 0..if row < 2 { 20 } else { 30 } {
            if !self.active {
                break;
            }
            let ch = (c as usize)
                .checked_sub(1)
                .and_then(|i| text.get(i))
                .map_or(b' ', |&ch| ch);
            let glyph = glyph(ch);
            key |= ch == b'[';
            let (ink, paper) = if key {
                (WHITE, TRACK)
            } else if c == 1 {
                (fg, bg)
            } else {
                (plain, bg)
            };
            let mut pixels = self.pixels.0.as_chunks_mut().0.iter_mut();
            for y in 0..height {
                let edge = (y == 0 || y == height - 1) as u32;
                let bits = glyph.get(y.wrapping_sub(pad) as usize).map_or(0, |&b| b);
                for x in 0..8 {
                    let across = c * 8 + x;
                    let outside = match ch {
                        b'[' => x < 1 + edge,
                        b']' => x >= 6 - edge,
                        _ => across < 4 + edge || across >= 236 - edge,
                    };
                    let color = if bits & 0x80 >> x != 0 {
                        ink
                    } else if outside {
                        0
                    } else {
                        paper
                    };
                    if let Some(pixel) = pixels.next() {
                        *pixel = color.to_be_bytes();
                    }
                }
            }
            key &= ch != b']';
            self.window(c * 8, top, 8, height);
            self.dma(height * 16);
            self.select(false);
        }
    }

    /// The first row, twice the size.
    #[cfg(tugboat)]
    fn title(&mut self, color: u16, text: &[u8]) {
        for (c, &ch) in text.iter().enumerate() {
            self.window(8 + c as u32 * 16, place(0).map_or(0, |p| p.0), 16, 32);
            for bits in glyph(ch) {
                for (i, pixel) in self.pixels.0[..64].as_chunks_mut().0.iter_mut().enumerate() {
                    let lit = bits & 0x80 >> (i % 16 / 2) != 0;
                    *pixel = (if lit { color } else { 0 }).to_be_bytes();
                }
                self.dma(64);
            }
            self.select(false);
        }
    }

    #[cfg(tugboat)]
    fn sea(&mut self, x: u32, shift: u32) {
        self.window(x, 56, 60, 10);
        for y in 0..10u32 {
            let row = self.pixels.0[..120].as_chunks_mut().0;
            for (at, pixel) in (x..).zip(row) {
                // (each square is 8 wide and 2 high)
                let near = y.wrapping_sub(at.wrapping_add(shift) / 8 % 2 * 2);
                let far = y.wrapping_sub(5 + at.wrapping_sub(shift) / 8 % 2 * 2);
                *pixel = (if near < 3 {
                    BLUE
                } else if far < 2 {
                    DEEP
                } else {
                    0
                })
                .to_be_bytes();
            }
            self.dma(120);
        }
        self.select(false);
    }

    /// A bar, `done` of its `w` pixels in `color`, the rest in `rest`, its corners a pixel round.
    #[cfg(tugboat)]
    #[allow(clippy::too_many_arguments)]
    fn bar(&mut self, x: u32, y: u32, w: u32, h: u32, done: u32, color: u16, rest: u16) {
        for (inset, y, h) in [(0, y + 1, h - 2), (1, y, 1), (1, y + h - 1, 1)] {
            let split = done.clamp(inset, w - inset);
            self.rect(x + inset, y, split - inset, h, color);
            self.rect(x + split, y, w - inset - split, h, rest);
        }
    }

    #[cfg(not(tugboat))]
    fn row(&mut self, row: u32, fg: u16, bg: u16, text: &[u8]) {
        if !self.active || row >= 15 {
            return;
        }
        for c in 0..20 {
            if !self.active {
                break;
            }
            let ch = text.get(c).map_or(b' ', |b| b.to_ascii_uppercase());
            let glyph = &GLYPHS[CHARACTERS
                .iter()
                .position(|&known| known == ch)
                .unwrap_or(0)];
            let mut pixels = self.pixels.0.as_chunks_mut().0.iter_mut();
            for y in 0..16 {
                for x in 0..12 {
                    let lit = x < 10 && y < 14 && glyph[x / 2] & 1 << (y / 2) != 0;
                    if let Some(pixel) = pixels.next() {
                        *pixel = (if lit { fg } else { bg }).to_be_bytes();
                    }
                }
            }
            self.window(c as u32 * 12, row * 16, 12, 16);
            self.dma(CELL as u32);
            self.select(false);
        }
    }

    #[cfg(tugboat)]
    fn progress(&mut self, percent: u32, color: u16) {
        self.bar(10, 150, 220, 16, 220 * percent.min(100) / 100, color, TRACK);
    }

    #[cfg(not(tugboat))]
    fn progress(&mut self, percent: u32, color: u16) {
        self.rect(10, 148, 220, 2, 0xffff);
        self.rect(10, 172, 220, 2, 0xffff);
        self.rect(10, 150, 2, 22, 0xffff);
        self.rect(228, 150, 2, 22, 0xffff);
        self.rect(12, 150, 216, 22, 0);
        self.rect(12, 152, 216 * percent.min(100) / 100, 18, color);
    }
}

pub fn init(board: u32) -> bool {
    display().init(board)
}

pub fn rect(x: u32, y: u32, w: u32, h: u32, color: u16) {
    display().rect(x, y, w, h, color)
}

/// A row of text: 15 rows of 20 characters, on black.
pub fn text(row: u32, fg: u16, text: Text) {
    line(row, fg, text.as_bytes())
}

pub fn line(row: u32, fg: u16, text: &[u8]) {
    display().row(row, fg, 0, text)
}

/// See `Display::bar`.
#[cfg(tugboat)]
pub fn bar(y: u32, h: u32, percent: u32, color: u16) {
    display().bar(8, y, 224, h, 224 * percent / 100, color, TRACK)
}

/// The menu's selected row: dark on a bar.
#[cfg(tugboat)]
pub fn selected(row: u32, text: &[u8]) {
    display().row(row, 0, YELLOW, text)
}

/// The tugboat, 72 by 56, at the top right, on the sea: x, y, width, height and colour of each part, in order.
#[cfg(tugboat)]
pub fn boat() {
    const COLORS: [u16; 4] = [0, WHITE, YELLOW, ORANGE];
    static PARTS: [[u8; 5]; 17] = [
        [20, 1, 1, 5, 1],
        [18, 2, 5, 1, 1],
        [5, 4, 7, 5, 3],
        [6, 6, 6, 3, 1],
        [6, 9, 7, 9, 3],
        [15, 7, 11, 2, 1],
        [16, 9, 9, 6, 1],
        [17, 10, 3, 3, 0],
        [21, 10, 3, 3, 0],
        [14, 15, 14, 4, 1],
        [28, 15, 5, 3, 2],
        [2, 18, 31, 5, 2],
        [3, 23, 29, 1, 1],
        [4, 24, 27, 4, 2],
        [8, 20, 2, 2, 0],
        [14, 20, 2, 2, 0],
        [20, 20, 2, 2, 0],
    ];
    for &[x, y, w, h, color] in &PARTS {
        rect(
            160 + x as u32 * 2,
            y as u32 * 2,
            w as u32 * 2,
            h as u32 * 2,
            COLORS[color as usize],
        );
    }
}

/// The sea under the heading, two waves that pass each other: the whole of it, or its next quarter, for a menu that
/// waits. A quarter at a time, the keys' lights don't miss their turn.
#[cfg(tugboat)]
pub fn sea(whole: bool) {
    static STEP: Global<u32> = Global::new(0);
    for _ in 0..if whole { 4 } else { 1 } {
        let step = STEP.read();
        STEP.set(step.wrapping_add(1));
        display().sea(step % 4 * 60, step / 4);
    }
}

/// The bar of an operation that takes a while, in a frame.
pub fn progress(percent: u32, color: u16) {
    display().progress(percent, color)
}

pub fn release() {
    display().active = false;
    SPI1_CON.write(0);
}

/// For the panel's test: w x h pixels from `data`, which holds two bytes for each.
#[cfg(panel_test)]
pub fn pixels(x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
    display().pixels(x, y, w, h, data)
}

// As the flash loader's table of services has them (rust/src/loader.rs).
pub extern "C" fn display_init(board: u32) -> bool {
    init(board)
}

/// # Safety
/// `text` holds `n` bytes.
#[cfg(any(not(target_arch = "pi32v2"), loader_a, loader_b))]
pub unsafe extern "C" fn display_row(row: u32, fg: u16, bg: u16, text: *const u8, n: u32) {
    display().row(row, fg, bg, unsafe {
        core::slice::from_raw_parts(text, n.min(20) as usize)
    })
}

pub extern "C" fn display_progress(percent: u32, color: u16) {
    progress(percent, color)
}
