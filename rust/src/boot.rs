// SPDX-License-Identifier: MIT
//! Stage 1: start-up decisions and the menu (docs/SPEC.md §7 and §9).
//!
//! Its data is a set of globals, as in C, and for one reason: MIDI mode calls back in (the `mu_` hooks below) while
//! the menu that started it is still running. So nothing here keeps a reference to a global across a call that can
//! reach a hook: each use takes it afresh. The work buffer is not one of them: `boot_main` takes it once and passes it
//! down, and no hook has a way to it. MIDI mode has it while a RAM app runs: the app is loaded, whole, into its own
//! RAM, from 0x01C30000 up to the retained area (`midi_update`), and is given nothing of the bootloader's.
use crate::board::{
    KEY_NEXT, KEY_PREV, KEY_SELECT, board_hold, board_init, board_keys, board_restore, board_wait,
};
use crate::display::{GREEN, GREY, RED, WHITE, YELLOW};
use crate::formats::{
    self, App, AppState, Config, Flash, Guard, Header, Request, Updater, Work, crc16, le16,
};
use crate::hw::{Retained, Text, irq_off, sync_cpu};
use crate::platform::{
    Chip, flash_capacity, flash_init, flash_jedec, flash_read_width, flash_release, hal_delay_us,
    hal_efuse, hal_fault_clear, hal_reset, hal_xip,
};
#[cfg(not(tugboat))]
use crate::sdboot::sd_stage2;
use crate::stage0::rom_download;
use crate::{Aligned, Global, contract, display, text};

/// A text of the original's, and the plain words Tugboat's build has for it.
macro_rules! say {
    ($original:literal, $tugboat:literal) => {
        if cfg!(tugboat) {
            text!($tugboat)
        } else {
            text!($original)
        }
    };
}
const SMK: bool = cfg!(smk);
const BOARD: u32 = if SMK { 2 } else { 1 };
const TITLE: Text = if SMK {
    text!("SMK-37 M-BOOTLOADER")
} else if cfg!(tugboat) {
    text!("Tugboat")
} else {
    text!("FM-1 M-BOOTLOADER")
};
const CONTROLS: Text = if SMK {
    text!("< > move SEQ PLAY OK")
} else {
    say!("OCT-/+ MOVE PLAY OK", "[OCT-/+] move  [PLAY] OK")
};
const HOLD: Text = if SMK {
    text!("Hold SEQ PLAY 3 s")
} else {
    say!("HOLD PLAY 3 S", "Hold [PLAY] for 3 s")
};
const RELEASE: Text = if SMK {
    text!("Release SEQ PLAY")
} else {
    say!("RELEASE PLAY", "Release [PLAY]")
};
const NONE: Text = text!("");
/// (Tugboat's green is for what is all right.)
const HEADING: u16 = if cfg!(tugboat) { YELLOW } else { GREEN };
/// The version, in stage 0's header.
fn version() -> Text {
    // Safety: src/startup.S has it there, NUL-terminated.
    unsafe { Text::at(0x01c0_2050) }
}
const STATES: [Text; 4] = [
    say!("APP NOT FOUND", "No firmware"),
    say!("APP OK", "Firmware OK"),
    say!("APP BAD CRC", "Firmware damaged"),
    say!("APP INCOMPLETE", "Firmware unfinished"),
];
/// What survives a reset: docs/SPEC.md §6.1.
const RETAINED: usize = 0x01c7_fd80;
/// What the app is handed.
const APP_CONTEXT: usize = 0x01c7_fe08;

// M-VAVE's updater reads what it's given in words, and crashes if these aren't aligned (§6.4).
static WORK: Global<Aligned<{ formats::WORK_SIZE }>> =
    Global::new(Aligned([0; formats::WORK_SIZE]));
// These four keep their C names, by which tests/updater_context_test.py finds them in the linked image.
#[cfg_attr(target_arch = "pi32v2", unsafe(export_name = "request"))]
static REQUEST: Global<Aligned<80>> = Global::new(Aligned([0; 80]));
#[cfg_attr(target_arch = "pi32v2", unsafe(export_name = "clock_meta"))]
static CLOCK_META: Global<Aligned<52>> = Global::new(Aligned([0; 52]));
#[cfg_attr(target_arch = "pi32v2", unsafe(export_name = "memory_meta"))]
static MEMORY_META: Global<Aligned<60>> = Global::new(Aligned([0; 60]));
#[cfg_attr(target_arch = "pi32v2", unsafe(export_name = "update_meta"))]
static UPDATE_META: Global<Aligned<24>> = Global::new(Aligned([0; 24]));
static APP: Global<App> = Global::new(App::EMPTY);
static HEADER: Global<Header> = Global::new(Header::EMPTY);
static JEDEC: Global<u32> = Global::new(0);
static UNIT_KEY: Global<u16> = Global::new(0);
static TRIM: Global<u16> = Global::new(0);
static MAC: Global<[u8; 8]> = Global::new([0; 8]);
static EFFECTIVE_WIDTH: Global<u32> = Global::new(0);
static MOUNTED: Global<bool> = Global::new(false);
static XIP_ATTEMPTED: Global<bool> = Global::new(false);
static SCREEN_READY: Global<bool> = Global::new(false);
static REASON: Global<Option<Text>> = Global::new(None);

// Safety, for these: see the top of the file.
fn request() -> &'static mut Request {
    unsafe { &mut REQUEST.get().0 }
}

/// The values every known configuration has: §5.3.
const CONFIG: Config = Config::DEFAULTS;
const WIDTH: u32 = CONFIG.width as u32;
const BAUD: u32 = CONFIG.spi_divider as u32;

fn app() -> &'static mut App {
    unsafe { APP.get() }
}

fn header() -> &'static mut Header {
    unsafe { HEADER.get() }
}

fn screen() -> bool {
    if !SCREEN_READY.read() {
        SCREEN_READY.set(display::init(BOARD));
    }
    SCREEN_READY.read()
}

fn clear_rows(first: u32, last: u32) {
    for row in first..=last {
        display::text(row, WHITE, NONE);
    }
}

/// Whether there is a usable app, and what is wrong with it.
fn show_state(row: u32) {
    let state = app().state;
    let ok = state == AppState::Ok;
    let mut line = Line::new(NONE);
    if cfg!(tugboat) {
        line.push(if ok { TICK } else { CROSS });
        line.push(b' ');
    }
    line.append(STATES[state as usize]);
    line.show(row, if ok { GREEN } else { RED });
}

/// Two of Tugboat's icons (`display::glyph`).
const TICK: u8 = 2;
const CROSS: u8 = 3;

/// A row of the screen, being put together.
struct Line {
    text: [u8; 28],
    len: usize,
}

impl Line {
    fn new(start: Text) -> Line {
        let mut line = Line {
            text: [0; 28],
            len: 0,
        };
        line.append(start);
        line
    }

    fn append(&mut self, text: Text) {
        for &b in text.as_bytes() {
            self.push(b);
        }
    }

    fn push(&mut self, b: u8) {
        if let Some(slot) = self.text.get_mut(self.len) {
            *slot = b;
            self.len += 1;
        }
    }

    fn number(&mut self, mut v: u32, base: u32, digits: usize) {
        let mut temp = [b'0'; 10];
        let mut n = 0;
        loop {
            temp[n] = b"0123456789ABCDEF"[(v % base) as usize];
            n += 1;
            v /= base;
            if v == 0 || n == temp.len() {
                break;
            }
        }
        for &b in temp[..n.max(digits).min(temp.len())].iter().rev() {
            self.push(b);
        }
    }

    fn show(&self, row: u32, color: u16) {
        display::line(row, color, &self.text[..self.len]);
    }
}

#[inline(never)]
fn identify(work: &mut Work) {
    JEDEC.set(flash_jedec());
    let capacity = flash_capacity();
    let mut mac = [255; 8];
    UNIT_KEY.set((hal_efuse(1, 3) >> 8) as u16);
    let (r2, r3) = (hal_efuse(0, 2), hal_efuse(0, 3));
    TRIM.set((r2 | r3 & 0xfff2_38fc) as u16);
    let (page, _) = work.split_first_chunk_mut::<256>().unwrap();
    if capacity >= 256 && Chip.read(capacity - 256, page) {
        mac = *page[64..].first_chunk().unwrap();
        let nonzero = page[..8].iter().any(|&b| b != 0);
        if UNIT_KEY.read() == 0xffff && nonzero && crc16(0, &page[..8]) == le16(page, 8) {
            UNIT_KEY.set(le16(page, 5));
        }
    }
    MAC.set(mac);
}

fn download_screen() -> ! {
    clear_rows(3, 14);
    display::text(3, HEADING, text!("Download mode"));
    display::text(5, WHITE, text!("Connect USB to PC"));
    display::text(6, WHITE, text!("to write flash."));
    display::text(8, WHITE, text!("Power off and on"));
    display::text(9, WHITE, text!("to exit."));
    rom_download()
}

fn release_select() {
    while board_keys() & KEY_SELECT != 0 {
        board_wait(20, true);
    }
}

/// MIDI mode: the hooks of `midi_update`, and the menu's item.
#[cfg(any(not(boot_sim), midi_mode))]
pub(crate) mod midi {
    use super::*;
    use crate::board::board_keys;
    use crate::midi_update::{self, Host, Outcome, Unit};
    use crate::platform::{self, flash_uid};
    use crate::usb_midi::{self, usb_midi_poll, usb_midi_start, usb_midi_stop};

    const BACK: Text = if SMK {
        text!("SEQ PLAY: back")
    } else {
        say!("PLAY: BACK", "[PLAY] back")
    };
    const MENU_KEYS: Text = if SMK {
        text!("< > SEQ PLAY SEQ REC")
    } else {
        say!("OCT- OCT+ PLAY REC", "[OCT-][OCT+][PLAY][REC]")
    };
    // (Not used on the simulated chip, whose tests have a protocol of their own: `run`, below.)
    #[cfg_attr(boot_sim, allow(dead_code))]
    const BOOTLOADER: u8 = 1;
    // The menu came up by itself (no PLAY held at power-on: the app did not boot): it opens in MIDI mode, so a computer
    // can install or restart the unit with nobody at it (ALONE, for as long as it lasts). Only a key leaves it, any of
    // the four the menu reads, back to the whole menu with every action as before. STUCK: the keys down when it opened,
    // which count once they have come up.
    pub static AUTO: Global<bool> = Global::new(false);
    pub static ALONE: Global<bool> = Global::new(false);
    pub static STUCK: Global<u32> = Global::new(0);

    /// The hooks of `midi_update`: what it needs of the unit, from the menu.
    #[cfg_attr(boot_sim, allow(dead_code))]
    pub struct Menu;

    impl Host for Menu {
        fn send(message: &[u8]) {
            usb_midi::send(message)
        }

        fn idle() {
            mu_idle()
        }

        fn cancel() -> bool {
            mu_cancel()
        }

        fn read(address: u32, out: &mut [u8]) -> bool {
            platform::read(address, out)
        }

        fn erase(address: u32) -> bool {
            platform::flash_erase(core::ptr::null_mut(), address, midi_update::SECTOR as u32)
        }

        fn program(address: u32, data: &[u8]) -> bool {
            platform::program(address, data)
        }

        fn progress(writing: bool, percent: u32) {
            mu_progress(writing, percent)
        }

        fn unit_info() -> Unit {
            let mut uid = [0; 8];
            flash_uid(&mut uid);
            Unit {
                jedec: JEDEC.read(),
                capacity: flash_capacity(),
                uid,
                kind: BOOTLOADER,
                version: version(),
            }
        }

        fn start_app() {
            mu_start_app()
        }
    }

    /// MIDI mode's protocol, until it ends. The simulated chip's tests have their own.
    fn run(work: &mut Work, written: &mut bool) -> Outcome {
        #[cfg(any(not(boot_sim), web))]
        // Safety: no hook of `Menu` comes back here.
        return unsafe { midi_update::run::<Menu>(UNIT_KEY.read(), work, written) };
        #[cfg(all(boot_sim, not(web)))]
        return crate::tests::mu_run(UNIT_KEY.read(), work, written);
    }

    pub fn mu_idle() {
        for _ in 0..2 {
            usb_midi_poll();
            hal_delay_us(500);
        }
    }

    /// Called about once a millisecond: one odd scan mustn't stop an install. A key that was down when MIDI mode opened
    /// by itself counts once it has read as up for 50 scans in a row: past a release's bounce, and more than twice the
    /// 20 that leave, so a stuck key that reads up now and then doesn't make MIDI mode leave by itself.
    pub fn mu_cancel() -> bool {
        static HELD: Global<u32> = Global::new(0);
        static UP: Global<[u8; 4]> = Global::new([0; 4]);
        let keys = board_keys();
        let mut up = UP.read();
        for (k, up) in up.iter_mut().enumerate() {
            *up = if keys & 1 << k != 0 {
                0
            } else {
                (*up + 1).min(50)
            };
            if *up == 50 {
                STUCK.set(STUCK.read() & !(1 << k));
            }
        }
        UP.set(up);
        let counted = if ALONE.read() {
            !STUCK.read()
        } else {
            KEY_SELECT
        };
        let held = if keys & counted != 0 {
            HELD.read() + 1
        } else {
            0
        };
        HELD.set(held);
        held >= 20
    }

    /// Where an install's two bars are, and the row under them.
    #[cfg_attr(boot_sim, allow(dead_code))]
    const FRAMES: [u32; 2] = if cfg!(tugboat) { [132, 170] } else { [96, 144] };
    #[cfg_attr(boot_sim, allow(dead_code))]
    const LAST: u32 = if cfg!(tugboat) { 10 } else { 11 };

    // (These two are the protocol's, so not used on the simulated chip either.)
    #[cfg_attr(boot_sim, allow(dead_code))]
    fn frame(y: u32) {
        #[cfg(tugboat)]
        display::bar(y, 12, 0, GREEN);
        #[cfg(not(tugboat))]
        {
            display::rect(10, y, 220, 12, WHITE);
            display::rect(12, y + 2, 216, 8, 0);
        }
    }

    #[cfg_attr(boot_sim, allow(dead_code))]
    pub fn mu_progress(writing: bool, percent: u32) {
        static SHOWN: Global<u32> = Global::new(0);
        // A pass's start draws the screen for it.
        if percent == 0 {
            if !writing {
                clear_rows(5, 14);
                display::text(5, WHITE, text!("Checking package"));
                frame(FRAMES[0]);
                display::text(8, WHITE, text!("Writing firmware"));
                frame(FRAMES[1]);
                display::text(LAST, WHITE, BACK);
            } else {
                display::text(LAST, YELLOW, text!("Do not unplug"));
            }
            SHOWN.set(0);
        }
        if percent != SHOWN.read() || percent == 100 {
            #[cfg(tugboat)]
            display::bar(FRAMES[writing as usize], 12, percent, GREEN);
            #[cfg(not(tugboat))]
            display::rect(
                12,
                if writing { 146 } else { 98 },
                216 * percent / 100,
                8,
                GREEN,
            );
        }
        SHOWN.set(percent);
    }

    fn screen() {
        clear_rows(3, 14);
        display::text(3, HEADING, text!("MIDI mode"));
        // With the reason above it, why the app didn't start stays in view (§9.1).
        show_state(4);
        display::text(5, WHITE, text!("Connect USB and"));
        display::text(6, WHITE, text!("open an installer."));
        if ALONE.read() {
            display::text(8, WHITE, text!("To open the menu:"));
            display::text(9, WHITE, MENU_KEYS);
        } else {
            display::text(8, WHITE, BACK);
        }
    }

    pub fn mu_start_app() {
        hal_delay_us(200_000);
        usb_midi_stop();
        sync_cpu();
        // Safety: mu_run() has loaded and checked an app there, which takes the LSB clock in MHz.
        unsafe { core::mem::transmute::<*mut u8, extern "C" fn(u32)>(midi_update::app_ram())(60) };
        flash_init(EFFECTIVE_WIDTH.read(), BAUD);
        // The app can leave the panel in any state, and drawing it clears the menu's first rows.
        SCREEN_READY.set(display::init(BOARD));
        heading();
        screen();
        board_restore();
        board_init(SMK);
        usb_midi_start();
    }

    fn failure(r: Outcome) -> Text {
        match r {
            Outcome::BadPackage => text!("Bad package"),
            Outcome::WrongKey => text!("Wrong chip key"),
            Outcome::Lost => text!("Installer stopped"),
            _ => text!("Flash error"),
        }
    }

    /// Only returns if nothing was written.
    pub fn mode(work: &mut Work) {
        let mut written = false;
        screen();
        // (With nobody there, PLAY may be stuck: nothing waits for it.)
        while !ALONE.read() && board_keys() & KEY_SELECT != 0 {
            board_wait(20, false);
        }
        // The menu's LEDs drive the SMK-37's high-speed PHY: give it back first.
        board_restore();
        board_init(SMK);
        usb_midi_start();
        let r = loop {
            let r = run(work, &mut written);
            if r == Outcome::Download {
                download_screen();
            }
            let quiet = matches!(r, Outcome::Cancelled | Outcome::Done | Outcome::Restart);
            if !quiet {
                display::text(13, RED, failure(r));
                if written {
                    display::text(14, RED, text!("Restarts: try again"));
                }
                hal_delay_us(2_000_000);
            }
            if r == Outcome::Done {
                hal_delay_us(200_000);
            }
            // Opened by itself, only a key leaves: after a failed install that wrote nothing (a closed tab, a cable, a
            // wrong file), it answers again, with what went wrong in view.
            if !ALONE.read() || written || quiet {
                break r;
            }
            screen();
            display::text(13, RED, failure(r));
        };
        usb_midi_stop();
        if written || r == Outcome::Done || r == Outcome::Restart {
            hal_reset();
        }
        clear_rows(3, 14);
        if !ALONE.read() {
            release_select();
        }
    }
}

/// The screen's first rows: what this is, and why it is showing.
fn heading() {
    display::text(0, YELLOW, TITLE);
    #[cfg(tugboat)]
    {
        display::text(1, GREY, text!("Bootloader"));
        let mut line = Line::new(NONE);
        if let Some(reason) = REASON.read() {
            line.push(CROSS);
            line.push(b' ');
            line.append(reason);
        }
        line.show(2, RED);
        display::boat();
        display::sea(true);
    }
    #[cfg(not(tugboat))]
    {
        display::text(1, GREY, version());
        display::text(2, RED, REASON.read().unwrap_or(NONE));
    }
}

fn confirm() -> bool {
    clear_rows(8, 14);
    display::text(8, RED, say!("BOOT ANYWAY", "Start anyway"));
    #[cfg(tugboat)]
    {
        display::text(9, WHITE, text!("It may crash or misbehave."));
        display::text(10, WHITE, text!("Asks again next time."));
    }
    #[cfg(not(tugboat))]
    {
        display::text(9, WHITE, text!("APP MAY CRASH"));
        display::text(10, WHITE, text!("OR MISBEHAVE"));
        display::text(11, WHITE, text!("CRC AT NEXT BOOT"));
    }
    release_select();
    display::text(13, GREY, text!("Other keys: cancel"));
    display::text(14, YELLOW, HOLD);
    // Clear both margins of the text row before its 12-pixel progress bar.
    #[cfg(tugboat)]
    display::text(13, WHITE, NONE);
    #[cfg(not(tugboat))]
    display::rect(0, 208, 240, 16, 0);
    let mut held = 0;
    loop {
        let keys = board_keys();
        if keys & !KEY_SELECT != 0 {
            return false;
        }
        held = if keys == KEY_SELECT { held + 20 } else { 0 };
        #[cfg(tugboat)]
        display::bar(206, 12, held.min(3000) / 30, GREEN);
        #[cfg(not(tugboat))]
        {
            display::rect(0, 210, 240, 12, GREY);
            display::rect(0, 210, 240 * held.min(3000) / 3000, 12, GREEN);
        }
        if held >= 3000 {
            display::text(14, GREEN, RELEASE);
            release_select();
            return true;
        }
        board_wait(20, true);
    }
}

/// A test build's one-shot request, so automated tests can reach menu items with nobody at the keys (docs/SPEC.md
/// §11.9). It's in RAM, not flash, so a test that dies can't leave the unit stuck on it.
#[cfg(test_requests)]
mod asked {
    use crate::Global;

    pub const SD: u8 = 4;
    pub const MIDI: u8 = 5;
    pub static REQUEST: Global<u8> = Global::new(0);
    pub static SD_RUN: Global<bool> = Global::new(false);

    pub fn consume(retained: &mut [u8; 8]) -> u8 {
        if retained[..6] != *b"MBTEST" {
            return 0;
        }
        let asked = retained[6];
        *retained = [0; 8];
        if asked == SD || asked == MIDI {
            asked
        } else {
            0
        }
    }
}

// The menu's actions.
const BOOT_APP: u8 = 0;
const DOWNLOAD: u8 = 1;
const BOOT_ANYWAY: u8 = 2;
#[cfg(not(tugboat))]
const SD_CARD: u8 = 4;
#[cfg(any(not(boot_sim), midi_mode))]
const MIDI_MODE: u8 = 5;

/// Whether to start the app without checking it.
#[inline(never)]
fn menu(work: &mut Work, retained: &mut Retained) -> bool {
    board_init(SMK);
    if !screen() {
        rom_download();
    }
    display::text(13, YELLOW, text!("Checking"));
    if MOUNTED.read() {
        formats::app_check(&Chip, app(), work);
    }
    let mut updates = 0;
    formats::request_scan(
        &Chip,
        header().alignment,
        work.first_chunk_mut().unwrap(),
        Some(&mut updates),
    );
    #[cfg(tugboat)]
    let waves = formats::waves_check(&Chip, work);
    #[cfg(not(tugboat))]
    let card = display::card();
    let (mut selection, mut last, mut previous, mut stable) = (0, 0, 0, 0);
    let mut first_draw = true;
    loop {
        let state = app().state;
        let mut actions = [(NONE, 0); 5];
        let mut count = 0;
        let mut add = |name, action| {
            actions[count] = (name, action);
            count += 1;
        };
        #[cfg(not(tugboat))]
        if card {
            add(text!("SD card"), SD_CARD);
        }
        if state == AppState::Ok {
            add(say!("BOOT APP", "Start"), BOOT_APP);
        }
        add(text!("Download mode"), DOWNLOAD);
        #[cfg(any(not(boot_sim), midi_mode))]
        add(text!("MIDI mode"), MIDI_MODE);
        if EFFECTIVE_WIDTH.read() == WIDTH
            && app().base != 0
            && matches!(state, AppState::BadCrc | AppState::Incomplete)
        {
            add(say!("BOOT ANYWAY", "Start anyway"), BOOT_ANYWAY);
        }
        if selection >= count {
            selection = 0;
        }
        heading();
        show_state(3);
        let mut line = Line::new(NONE);
        #[cfg(tugboat)]
        if let Some(bad) = waves {
            if bad == 0 {
                line.append(text!("\x02 Wavetables OK"));
            } else {
                line.append(text!("\x03 Bad wavetables: "));
                line.number(bad, 10, 0);
            }
        }
        if line.len == 0 && app().app_length != 0 {
            if cfg!(tugboat) {
                line.append(text!("\x01 Size "));
                line.number(app().app_length.div_ceil(1024), 10, 0);
                line.append(text!(" KB"));
            } else {
                line.number(app().app_length, 10, 0);
                line.append(text!(" B"));
            }
        }
        #[cfg(tugboat)]
        line.show(
            4,
            match waves {
                Some(0) => GREEN,
                Some(_) => RED,
                None => GREY,
            },
        );
        #[cfg(not(tugboat))]
        line.show(4, WHITE);
        let ram = formats::request_valid(retained.bytes::<8, _>());
        #[cfg(tugboat)]
        {
            line = Line::new(if updates != 0 || ram {
                text!("\x01 Update waiting")
            } else {
                text!("\x01 No update waiting")
            });
        }
        #[cfg(not(tugboat))]
        {
            line = Line::new(if ram {
                text!("Update RAM ")
            } else {
                text!("Update ")
            });
            if updates != 0 {
                line.number(updates, 10, 0);
                line.append(text!(" flash"));
            } else if !ram {
                line.append(text!("none"));
            }
        }
        line.show(
            5,
            if updates != 0 || ram {
                YELLOW
            } else if cfg!(tugboat) {
                GREY
            } else {
                WHITE
            },
        );
        #[cfg(tugboat)]
        {
            // The version and the flash chip, for whoever is asked about them.
            line = Line::new(text!("  "));
            line.append(version());
            line.push(b' ');
            line.number(JEDEC.read(), 16, 6);
            line.show(6, GREY);
        }
        #[cfg(not(tugboat))]
        {
            line = Line::new(text!("Flash "));
            line.number(JEDEC.read(), 16, 6);
            line.push(b' ');
            line.number(flash_capacity() / 1024, 10, 0);
            line.push(b'K');
            line.show(6, WHITE);
            display::text(7, GREY, text!("--------------------"));
        }
        for (i, &(name, _)) in actions.iter().enumerate() {
            line = Line::new(NONE);
            if i < count {
                line.append(if i == selection {
                    say!("> ", "\x04 ")
                } else {
                    text!("  ")
                });
                line.append(name);
            }
            #[cfg(tugboat)]
            if i == selection {
                display::selected(8 + i as u32, &line.text[..line.len]);
                continue;
            }
            line.show(8 + i as u32, if i == selection { YELLOW } else { WHITE });
        }
        display::text(
            13,
            YELLOW,
            if EFFECTIVE_WIDTH.read() < WIDTH {
                text!("SPI width fallback")
            } else {
                NONE
            },
        );
        display::text(14, GREY, CONTROLS);
        if first_draw {
            first_draw = false;
            #[cfg(any(not(boot_sim), midi_mode))]
            if midi::AUTO.read() {
                // (once a start: back in the menu, it stays the menu)
                midi::AUTO.set(false);
                midi::ALONE.set(true);
                midi::STUCK.set(board_keys());
                midi::mode(work);
                midi::ALONE.set(false);
                // Every key down now is taken as held, not pressed: the one that left, or a stuck one. Nothing waits
                // for them to come up, so a key that stays down can't keep the menu away.
                (last, previous, stable) = (!0, 0, 0);
                continue;
            }
            // Show status before waiting; entry-held PLAY is not a selection.
            release_select();
        }
        // Redraw only on an action; polling keeps the multiplexed LEDs alive.
        let mut edge = 0;
        // With no card there's no such item. Nobody is there to leave the menu, so download mode:
        #[cfg(test_requests)]
        if asked::REQUEST.read() != 0 {
            for (i, &(_, action)) in actions[..count].iter().enumerate() {
                if action == asked::REQUEST.read() {
                    selection = i;
                    edge = KEY_SELECT;
                }
            }
            if edge == 0 {
                rom_download();
            }
            asked::SD_RUN.set(asked::REQUEST.read() == asked::SD);
            asked::REQUEST.set(0);
        }
        while edge == 0 {
            board_wait(20, true);
            #[cfg(tugboat)]
            display::sea(false);
            let keys = board_keys();
            if keys == previous {
                stable += 1;
            } else {
                previous = keys;
                stable = 1;
            }
            if stable >= 2 {
                edge = keys & !last;
                last = keys;
            }
        }
        if edge & KEY_PREV != 0 {
            selection = (selection + count - 1) % count;
            continue;
        }
        if edge & KEY_NEXT != 0 {
            selection = (selection + 1) % count;
            continue;
        }
        if edge & KEY_SELECT == 0 {
            continue;
        }
        let action = actions[selection].1;
        if action == DOWNLOAD {
            download_screen();
        }
        #[cfg(any(not(boot_sim), midi_mode))]
        if action == MIDI_MODE {
            midi::mode(work);
            (last, previous, stable) = (0, 0, 0);
            first_draw = true;
            continue;
        }
        #[cfg(not(tugboat))]
        if action == SD_CARD {
            // The menu's LEDs drive the SMK-37's high-speed PHY, and stage 2 may want USB: give it back first.
            if SMK {
                board_restore();
            }
            // Stage 2 (/MBOOT/MENU.BIN) does what it likes, and resets or returns here.
            REASON.set(sd_stage2(60));
            // And after this run, for the same reason.
            #[cfg(test_requests)]
            if asked::SD_RUN.read() {
                rom_download();
            }
            // stage 2 reprograms the flash interface
            flash_init(EFFECTIVE_WIDTH.read(), BAUD);
            if SMK {
                board_init(SMK);
            }
            // The image can leave the panel in any state, and setting it up again clears it.
            SCREEN_READY.set(display::init(BOARD));
        }
        #[cfg(not(tugboat))]
        let card_ran = action == SD_CARD;
        #[cfg(tugboat)]
        let card_ran = false;
        if card_ran || (action == BOOT_ANYWAY && !confirm()) {
            release_select();
            (last, previous, stable) = (0, 0, 0);
            continue;
        }
        if XIP_ATTEMPTED.read() {
            if action == BOOT_ANYWAY {
                *retained.bytes::<0, _>() = *b"BOOTANY\0";
            }
            hal_reset();
        }
        board_restore();
        return action == BOOT_ANYWAY;
    }
}

/// The address a pointer is given as in what the updater is handed.
fn pointer<T>(p: &T) -> u32 {
    p as *const T as usize as u32
}

#[inline(never)]
fn update(work: &mut Work, retained: &mut Retained, ram: bool) {
    let mut updater = Updater {
        load: 0,
        size: 0,
        stream_end: 0,
        crc: 0,
    };
    // Safety: the updater's context, which nothing else here uses.
    let (clock, memory, meta) = unsafe {
        (
            &mut CLOCK_META.get().0,
            &mut MEMORY_META.get().0,
            &mut UPDATE_META.get().0,
        )
    };
    contract::config(clock, memory, &CONFIG);
    contract::updater(
        meta,
        app(),
        UNIT_KEY.read(),
        pointer(clock),
        if ram { 0x01c7_fdb0 } else { pointer(memory) },
    );
    *retained.bytes::<2, 2>() = [0; 2];
    // Safety: where a staged updater is loaded and runs (§6.3), which is free until then.
    let load = unsafe {
        core::slice::from_raw_parts_mut(
            formats::UPDATE_LOAD as usize as *mut u8,
            formats::UPDATE_MAX as usize,
        )
    };
    if formats::updater_decode(&Chip, request(), load, work, &mut updater) {
        #[cfg(boot_sim)]
        // Safety: the tests' own, which is given what the updater would be.
        unsafe {
            crate::tests::boot_sim_call_updater(updater.load, meta.as_mut_ptr(), updater.stream_end)
        };
        // Safety: the updater that was just decoded and checked there.
        #[cfg(not(boot_sim))]
        unsafe {
            core::mem::transmute::<usize, extern "C" fn(*mut u8, u32)>(updater.load as usize)(
                meta.as_mut_ptr(),
                updater.stream_end,
            )
        };
        REASON.set(Some(say!("UPDATE RETURNED", "Update stopped")));
    } else {
        REASON.set(Some(say!("UPDATER REFUSED", "Update is damaged")));
    }
    if ram {
        *retained.bytes::<8, 2>() = [0; 2];
    }
    sync_cpu();
    // §6.2: the updater may have changed both the SPI path and the contents.
    hal_fault_clear();
    let flash_ok = flash_init(WIDTH, BAUD);
    EFFECTIVE_WIDTH.set(flash_read_width());
    *header() = Header::EMPTY;
    // (Mounting clears what it knew of the app first.)
    MOUNTED.set(false);
    if flash_ok && flash_capacity() == 0x10_0000 {
        MOUNTED.set(formats::app_mount(&Chip, UNIT_KEY.read(), app(), header()));
    } else {
        *app() = App::EMPTY;
    }
    if MOUNTED.read() {
        formats::app_check(&Chip, app(), work);
    }
    if screen() {
        clear_rows(2, 14);
        display::text(3, RED, REASON.read().unwrap_or(NONE));
        hal_delay_us(1_000_000);
    }
}

/// Every file's checksum, as the cache serves it.
fn xip_crc() -> bool {
    let app = app();
    app.files[..app.file_count as usize].iter().all(|r| {
        // Safety: mounting checked that the file is inside the flash, which is mapped from here.
        let file = unsafe {
            core::slice::from_raw_parts(
                (0x0200_0000 + r.address as usize) as *const u8,
                r.length as usize,
            )
        };
        crc16(0, file) == r.data_crc
    })
}

/// Stage 1's entry, from stage 0, with the ROM's boot-device descriptor.
///
/// # Safety
/// Entered once, from stage 0 (or a test's stand-in for it), and not again while it runs: stage 1's data and the
/// retained area are its own from here.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".entry")]
pub unsafe extern "C" fn boot_main(_device: *const u32) {
    // Safety: as above. Every reference into the retained area ends before another image is called.
    let mut retained = unsafe { Retained::claim() };
    let mut bypass = contract::consume_bypass(retained.bytes::<0, _>());
    #[cfg(test_requests)]
    let asked = asked::consume(retained.bytes::<0, _>());
    #[cfg(not(boot_sim))]
    {
        unsafe extern "C" {
            static mut __bss_start: u8;
            static __bss_end: u8;
        }
        // Safety: stage 1's own data, which nothing has used yet.
        unsafe {
            core::ptr::write_bytes(
                &raw mut __bss_start,
                0,
                crate::hw::distance(&raw const __bss_start, &raw const __bss_end),
            )
        };
    }
    #[cfg(test_requests)]
    asked::REQUEST.set(asked);
    let want_menu = board_hold(KEY_SELECT, 1000);
    #[cfg(test_requests)]
    let want_menu = want_menu || asked != 0;
    #[cfg(any(not(boot_sim), midi_mode))]
    midi::AUTO.set(!want_menu);
    board_restore();
    let mut flash_ok = flash_init(1, 1);
    // Safety: as above. Nothing else reaches the buffer: MIDI mode's hooks have no way to it.
    let work = unsafe { &mut WORK.get().0 };
    identify(work);
    flash_ok = flash_ok && flash_capacity() == 0x10_0000 && flash_init(WIDTH, BAUD);
    EFFECTIVE_WIDTH.set(flash_read_width());
    MOUNTED.set(flash_ok && formats::app_mount(&Chip, UNIT_KEY.read(), app(), header()));
    let guarded = formats::guard(&Chip, SMK, work);
    if !flash_ok {
        REASON.set(Some(text!("Flash error")));
    } else if guarded == Guard::Error {
        REASON.set(Some(text!("Trim error")));
    }
    let mut need_menu = want_menu || !flash_ok || guarded == Guard::Error;
    let mut updates_done = false;
    loop {
        if core::mem::take(&mut need_menu) {
            bypass = menu(work, &mut retained) || bypass;
        }
        if !updates_done {
            updates_done = true;
            let choice = contract::update_choice(retained.bytes::<8, _>(), MOUNTED.read());
            let mut found = choice == 1;
            if found {
                *request() = *retained.bytes::<8, _>();
            } else if choice == 2 {
                found = formats::request_scan(&Chip, header().alignment, request(), None);
            }
            if found {
                update(work, &mut retained, choice == 1);
                if app().state != AppState::Ok {
                    need_menu = true;
                    continue;
                }
            } else if MOUNTED.read() && formats::uart_request(retained.bytes::<0, _>()) {
                *retained.bytes::<0, 4>() = [0; 4];
                hal_reset();
            }
        }
        if !MOUNTED.read() {
            need_menu = true;
            continue;
        }
        XIP_ATTEMPTED.set(true);
        let ok = hal_xip(app().base, UNIT_KEY.read(), EFFECTIVE_WIDTH.read(), BAUD);
        if ok && ((bypass && EFFECTIVE_WIDTH.read() == WIDTH) || xip_crc()) {
            // What the app is handed: §6.5.
            *retained.bytes::<0xa0, _>() = header().bytes;
            contract::app(
                retained.bytes::<{ APP_CONTEXT - RETAINED }, _>(),
                app().base,
                UNIT_KEY.read(),
                TRIM.read(),
                &MAC.read(),
            );
            *retained.bytes::<0xd8, 12>() = [0; 12];
            board_restore();
            display::release();
            SCREEN_READY.set(false);
            irq_off();
            sync_cpu();
            #[cfg(boot_sim)]
            // Safety: the tests' own, which is given what the app would be.
            unsafe {
                crate::tests::boot_sim_call_app(app().entry, APP_CONTEXT as *mut u8)
            };
            // Safety: the app that was mounted and checked, at its entry.
            #[cfg(not(boot_sim))]
            unsafe {
                core::mem::transmute::<usize, extern "C" fn(usize)>(app().entry as usize)(
                    APP_CONTEXT,
                )
            };
            REASON.set(Some(say!("APP EXITED", "Firmware stopped")));
        } else if !ok {
            REASON.set(Some(say!("XIP ERROR", "Flash read error")));
        }
        bypass = false;
        flash_release();
        hal_fault_clear();
        flash_init(EFFECTIVE_WIDTH.read(), BAUD);
        EFFECTIVE_WIDTH.set(flash_read_width());
        if MOUNTED.read() {
            formats::app_check(&Chip, app(), work);
        }
        need_menu = true;
    }
}

/// For the simulated chip's tests, which start it many times over: its data as at power-on, and what they look at.
#[cfg(boot_sim)]
pub mod test {
    use super::*;

    /// # Safety
    /// No `boot_main` is running: the test has left it.
    pub unsafe fn boot_test_reset() {
        unsafe {
            WORK.get().0.fill(0);
            *REQUEST.get() = Aligned([0; 80]);
            *CLOCK_META.get() = Aligned([0; 52]);
            *MEMORY_META.get() = Aligned([0; 60]);
            *UPDATE_META.get() = Aligned([0; 24]);
        }
        *app() = App::EMPTY;
        *header() = Header::EMPTY;
        JEDEC.set(0);
        UNIT_KEY.set(0);
        TRIM.set(0);
        MAC.set([0; 8]);
        EFFECTIVE_WIDTH.set(0);
        MOUNTED.set(false);
        XIP_ATTEMPTED.set(false);
        SCREEN_READY.set(false);
        REASON.set(None);
        #[cfg(test_requests)]
        asked::SD_RUN.set(false);
    }

    #[cfg(midi_mode)]
    pub fn boot_test_midi_reset() {
        midi::ALONE.set(false);
        midi::STUCK.set(0);
    }

    pub fn boot_test_clock_meta() -> *const u8 {
        unsafe { CLOCK_META.get().0.as_ptr() }
    }

    pub fn boot_test_memory_meta() -> *const u8 {
        unsafe { MEMORY_META.get().0.as_ptr() }
    }

    pub fn boot_test_effective_width() -> u32 {
        EFFECTIVE_WIDTH.read()
    }
}
