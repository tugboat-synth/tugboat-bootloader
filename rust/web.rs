// SPDX-License-Identifier: MIT
//! The bootloader as WebAssembly, for a page (docs/TUGBOAT.md): stage 0 and stage 1 as they are, on the tests' simulated
//! chip, in place of the tests (`--cfg web`, with `boot_sim platform_sim midi_mode tugboat`). A run goes from power-on
//! until the page ends it: nothing in it waits for real time. The memory has the chip's RAM and mapped flash at their
//! own addresses, so it needs 33 MB (`tools/web.sh`).
use crate::formats::{UPDATE_LOAD, UPDATE_MAX};
use crate::midi_update::mu_rx;
use crate::{Aligned, Global};

#[path = "tests/nor.rs"]
mod nor;
#[path = "tests/sim.rs"]
mod sim;
pub use sim::{boot_sim_settle, platform_dma_address, platform_register};
use sim::{sim, sim_flush, sim_p33_set, sim_reset};

// What the page gives.
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// The run's end, which does not come back (it throws): 1 the firmware starts, 2 a staged updater does, 3 a reset
    /// (`web_retained` says what for).
    fn web_end(why: u32) -> !;
    /// The keys that are down (`board::KEY_*`) at a time in milliseconds from power-on.
    safe fn web_keys(ms: u32) -> u32;
    /// Called every `FRAME` ms, with the time: the screen may have changed. It may end the run too.
    safe fn web_frame(ms: u32);
    /// USB MIDI: the unit's message, and what has come for it (how many bytes, at most `n`).
    fn web_send(data: *const u8, n: usize);
    fn web_receive(data: *mut u8, n: usize) -> usize;
}

const FRAME: u64 = 40_000;

fn end(why: u32) -> ! {
    sim_flush();
    unsafe { web_end(why) }
}

pub unsafe fn boot_sim_call_app(_entry: u32, _object: *mut u8) {
    end(1)
}

pub unsafe fn boot_sim_call_updater(_entry: u32, _object: *mut u8, _end: u32) {
    end(2)
}

pub fn boot_sim_reset() -> ! {
    end(3)
}

pub fn usb_midi_start() {}

pub fn usb_midi_stop() {}

pub fn usb_midi_poll() {
    let mut data = [0; 1024];
    let n = unsafe { web_receive(data.as_mut_ptr(), data.len()) };
    data[..n].iter().for_each(|&b| mu_rx(b));
}

pub fn usb_midi_send(message: &[u8]) {
    unsafe { web_send(message.as_ptr(), message.len()) }
}

/// The flash's megabyte, for the page to fill before a run and to read after it.
#[unsafe(no_mangle)]
pub extern "C" fn web_flash() -> *mut u8 {
    nor::sim_nor().as_mut_ptr()
}

/// The screen: 240 by 240, 16 bits a pixel (RGB565).
#[unsafe(no_mangle)]
pub extern "C" fn web_screen() -> *const u16 {
    sim().fb.as_ptr()
}

/// The lights that have been on since the last call: OCT-, OCT+ and PLAY, as `board::KEY_*`.
#[unsafe(no_mangle)]
pub extern "C" fn web_lights() -> u32 {
    static LAST: Global<[u64; 4]> = Global::new([0; 4]);
    let (now, last) = (sim().lit_us, LAST.read());
    LAST.set(now);
    (0..3).map(|i| ((now[i] != last[i]) as u32) << i).sum()
}

/// The retained RAM's 256 bytes, which a reset keeps.
#[unsafe(no_mangle)]
pub extern "C" fn web_retained() -> *mut u8 {
    core::ptr::with_exposed_provenance_mut(0x01c7_fd80)
}

/// Power on. It ends in `web_end`, or where `web_frame` throws.
#[unsafe(no_mangle)]
pub extern "C" fn web_run() {
    static ROM: Global<Aligned<16>> = Global::new(Aligned([0; 16]));
    sim_reset();
    *nor::nor_size() = nor::NOR_MAX;
    *nor::nor_budget() = -1;
    let sim = sim();
    sim.board = 1;
    sim.keyfn = Some(|now| web_keys((now / 1000) as u32));
    sim.on_timeout = Some(|| {
        sim_flush();
        let now = self::sim().now;
        self::sim().limit = now + FRAME;
        web_frame((now / 1000) as u32);
    });
    sim.limit = FRAME;
    // What the ROM leaves, as the boot tests have it.
    for (r, v) in [(0x80, 0x31), (9, 0xa5), (6, 0xf8), (5, 4)] {
        sim_p33_set(r, v);
    }
    (0xd0..0xe0).chain(0xad..0xb0).for_each(|r| sim_p33_set(r, 0xff));
    sim.fuse[0][2] = 0x1234;
    sim.fuse[0][3] = u32::MAX;
    const VERSION: &str = match option_env!("MBOOT_VERSION") {
        Some(version) => version,
        None => "web",
    };
    // Safety: the chip's RAM, which this memory has at its address and nothing else uses.
    unsafe {
        let ram = |a: usize| core::ptr::with_exposed_provenance_mut::<u8>(a);
        ram(UPDATE_LOAD as usize).write_bytes(0, UPDATE_MAX as usize);
        ram(0x01c0_2050 + VERSION.len()).write(0);
        ram(0x01c0_2050).copy_from_nonoverlapping(VERSION.as_ptr(), VERSION.len());
        crate::stage0::stage0_main(ROM.get().0.as_ptr().cast());
    }
}
