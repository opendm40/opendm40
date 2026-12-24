//! Oscilloscope: acquisition (scope_gen_v2_6.h) with the stock timebase,
//! vertical and offset maps (scope_gen_ui_v2_6.h).
//!
//! ADC 3PA1030 (10 bit) on PB0..PB9, clocked by TIM8 CH1 on PC6 at 50 MHz.
//! DMA1 stream 4 ch 6 (TIM1_CH4) GPIOB->IDR -> record at every rate, TIM1
//! starting the ADC clock (ADC_PH). The log (`log_run`) still reads as the
//! stock firmware does below 50 MS/s: stream 3 ch 7 (TIM8_CH2) latches IDR at
//! 50 MHz, stream 4 copies the latch.
//! Fast option (`FAST`, on by default): 100 MS/s up to 50 ns/div, two DMA
//! streams, a sample each in turn ("The 100 MS/s option" below).
//! Software trigger: fs > STREAM_FS: one linear record per frame (CAP
//! samples), the crossing searched over every position that leaves a full
//! screen around it; fs <= STREAM_FS: a circular record searched continuously
//! across polls (stream_poll), stopped once the post-trigger part is in.
//! The analog front end is powered by PC4 (the stock raises it on the scope /
//! generator pages and lowers PE2, the DMM side; see rails()). While PC4 is
//! off poll() returns nothing (the scope is paused, the last frame stays).

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::hwtrig::{self, HwTrig, Status};
use crate::mmio::{modify32, r32, w32};
use crate::pack10::{self, Codes};

const RCU_AHB1EN: u32 = 0x4002_3830;
const RCU_APB1EN: u32 = 0x4002_3840;
const RCU_APB2EN: u32 = 0x4002_3844;
const GPIOB: u32 = 0x4002_0400;
const GPIOC: u32 = 0x4002_0800;
const GPIOD: u32 = 0x4002_0C00;
const GPIOE: u32 = 0x4002_1000;
const GPIOB_IDR: u32 = GPIOB + 0x10;
const TIM1: u32 = 0x4001_0000;
const TIM8: u32 = 0x4001_0400;
const TIM3: u32 = 0x4000_0400;
const DMA1: u32 = 0x4002_6400;
const S2: u32 = DMA1 + 0x10 + 0x18 * 2;
const S3: u32 = DMA1 + 0x10 + 0x18 * 3;
const S4: u32 = DMA1 + 0x10 + 0x18 * 4;
const LIFCR: u32 = DMA1 + 0x08;
const HIFCR: u32 = DMA1 + 0x0C;

/// Settings record (0x080C0000, read only): the scope calibration pairs at
/// record offsets +0x08 (gain) / +0xA8 (offset), `cal_pair`.
///
/// Read through the record's RAM copy (dmm.rs `rec_u32`, `load_record`):
/// the record is in the slow flash bank, and the scope code reads it per
/// frame / measurement, also while an AD2 stream runs (a host's SCOP:MEAS? /
/// WAV:PRE? / DBG:HWTRIG? during a fast-log session: emu/fastlogtest.py
/// --poll, 2026-10-23).
pub fn rec_f32(off: u32) -> f32 {
    f32::from_bits(crate::dmm::rec_u32(off))
}

/// Screen = 400 columns, 10 divisions (graph height 280 rows, 8 x 35).
pub const COLS: usize = 400;
/// Trigger search window (samples), as the stock software refinement
/// around the comparator estimate (hwtrig path only).
const WIN: usize = 800;
/// Highest sample rate searched continuously in software (stream_poll): the
/// ring (CAP samples = 35 ms at 1.25 MS/s) must outlast the main-loop gap
/// between two polls with the pre-trigger part still in it.
const STREAM_FS: u32 = 1_250_000;
/// Longest busy-wait inside a poll for the post-trigger samples (us).
const STREAM_SPIN_US: u64 = 1000;
/// Record buffer in SRAM0 (86 KB, the SRAM budget: docs/native-boot.md
/// "Memory budget"), as CAP u16: the raw ring of the fast acquisitions
/// (fs > PK_FS), packed in place (pack10.rs) when it stops. Slow ones
/// (fs <= PK_FS) and the wave view keep a packed ring of PCAP samples in
/// its first RB bytes, filled each poll from a DMA staging ring of STG
/// raw samples at its top (`pk_drain`). Every stored record is packed.
/// 43 K next to 0.4.0's GEN / CH2 channels and the coded ring (release/0.4.0
/// alone has 44 K, PR #200): the largest 1 K step that leaves the 8 KiB
/// SRAM floor (docs/native-boot.md "SRAM audit"). Debug builds with RAM-hungry features (dbg-touch
/// 1.9 KB, acdc-trace 1.8 KB) give up 1 K samples each
/// to stay above the 8 KiB SRAM floor.
pub const CAP: usize = (43
    - cfg!(feature = "dbg-touch") as usize
    - cfg!(feature = "acdc-trace") as usize)
    * 1024;
/// The decoder's frame log (app_log.rs): its raw ring (16 K samples: 13 ms
/// at LOG_FS_MAX) at the start of BUF, the rest the log's memory.
pub const LOG_RING: usize = 16 * 1024;
/// The log stream's highest rate (10.9 samples a bit at 115200 baud).
#[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
pub const LOG_FS_MAX: u32 = 1_250_000;
/// The decoder's log stream runs (emu/decodetest.py's region C hooks gate
/// on it, as emu/regionc.py on hy3131::HANDED for the AD2 stream). Nothing
/// in the firmware reads it: `used` keeps it and its stores.
#[used]
pub static LOG_LIVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Packed ring (samples): what RB holds packed, less 15 bytes, at most
/// the stock's 65 520-sample record (65 520 from CAP 42 K up).
pub const PCAP: usize = if (RB - 15) * 8 / 10 > 65_520 { 65_520 } else { (RB - 15) * 8 / 10 };
/// Staging ring (raw samples, the top of BUF): 82 ms at PK_FS, the longest
/// main-loop gap it covers; a longer one restarts the acquisition.
const STG: usize = 2048;
const STG0: usize = CAP - STG;
/// Highest sample rate with the packed ring (from 100 ms/div).
const PK_FS: u32 = 25_000;
/// The coded ring's bytes (cring.rs; 4 more mirror its start): all of BUF
/// below the staging ring, a multiple of 5 (whole groups of 4 packed
/// codes). Packed (white noise) it holds RB * 8 / 10 samples, at least
/// PCAP.
const RB: usize = (STG0 * 2 - 4) / 5 * 5;
const _: () = assert!(PCAP * 10 / 8 <= RB && CAP % 4 == 0);
/// The part of BUF lent to the inrush capture (its ring length, as before
/// the record grew).
pub const INRUSH_LEN: usize = 26 * 1024;
const _: () = assert!(INRUSH_LEN <= CAP);
/// Records from this rate up are taken without a HY3131 exchange: its SPI2 and
/// GPIO accesses, back to back, hold up the DMA's reads of the ADC (over the
/// AHB1 bus they share, inferred), and the record has samples read late (the neighbouring
/// conversion) or, at 50 MS/s, lost. Device 2026-12-22, 5 MS/s: one register
/// read in a loop spoiled every record, 0 of 400 M samples wrong with the CPU
/// off the bus. The whole CAP takes 18 ms at the lowest of these rates.
const DMM_QUIET_FS: u32 = 2_500_000;
const DMM_WAIT_MS: u64 = 20;
const DMM_WAIT_POST_MS: u64 = 40;
/// Linear record length at sample rate `fs`: the whole CAP, but no longer
/// in time than max(26 K samples, 0.1 s), so a slow timebase's pulse / runt
/// frame (one complete linear record each) does not wait longer than
/// before the record grew.
fn lin_len(fs: u32) -> usize {
    (fs as usize / 10).clamp(INRUSH_LEN, CAP)
}
/// First samples of a comparator ring, read before the ADC's output is valid
/// (dlog::scope_stale_head): not part of a record (`Ring::head`). The linear
/// records discard theirs in DMA.pre.
const HEAD_HW: usize = 8;
/// Newest samples dropped when the CPU stops a running record (`Ring::tail`).
const TAIL: usize = 8;
/// Slots in front of the record for the samples a linear record discards
/// (dlog::scope_stale_head, at most 21 at 50 MS/s): the DMA starts at
/// pre[PRE - k], so the record's sample 0 lands at buf[0].
const PRE: usize = 24;
const _: () = assert!(crate::dlog::scope_stale_head(50_000_000) <= PRE);

/// BUF (`DMA.buf`) with the linear records' discard slots in front;
/// word-aligned (PRE * 2 = 48 bytes: `buf` too) for pack10 / cring word
/// access through `base()`.
#[repr(C, align(4))]
struct DmaBuf {
    pre: [u16; PRE],
    buf: [u16; CAP],
}

#[link_section = ".dmabuf"]
static mut DMA: DmaBuf = DmaBuf { pre: [0; PRE], buf: [0; CAP] };
fn base() -> *mut u8 {
    unsafe { core::ptr::addr_of_mut!(DMA.buf) as *mut u8 }
}

// ---- The 100 MS/s option (MF > Display > MS/s, ACQuire:FAST)
//
// The ADC clock is 200 MHz / 2 (TIM8): twice the 3PA1030's rated 50 MSPS.
// One DMA stream needs 4 HCLK cycles a sample (device 2026-12-22:
// asked every 3 it serves every 6), two streams in turn keep up: TIM1 has
// a period of 4 ticks, CC4 (stream 4) reads the even samples and CC2
// (stream 2) the odd ones. Each stream fills its own half of BUF, slot i of
// the record or ring being slot i / 2 of half A (even i) or B (odd), and
// `snapshot_mark` packs both into the usual packed record.
/// The option is on (the settings keep it: App::sp_persist).
static FAST: AtomicBool = AtomicBool::new(true);
/// Its rate, S/s (200 MHz / 2).
pub const FAST_FS: u32 = 100_000_000;
/// The slowest timebase it is used at, 50 ns/div: the stock's timebases (100
/// ns/div and slower) keep 50 MS/s, the ADC's rated clock.
const FAST_TB: usize = 2;
/// Core ticks a sample.
const FAST_T: u32 = 2;
/// TIM1 compare values of streams 4 and 2: half a period (2 ticks) apart.
const FAST_C4: u32 = 1;
const FAST_C2: u32 = 3;
/// The DMM channel is on (`Scope::set_ch2`).
static CH2: AtomicBool = AtomicBool::new(false);
/// TIM8's count when TIM1's TRGO starts it (0, 1): the ADC clock's phase
/// against the reads, exact in every record. Device 2026-12-23: 0 no wrong
/// sample at any drive of PC6, 1 up to 1.1 %. DBG:ADCPH sets it.
static FAST_PH: AtomicU32 = AtomicU32::new(0);
/// Core cycles from the start of a TIM1 period to the comparator's arming
/// write (hwtrig `arm_at`): a place where it costs the DMA no request.
const FAST_ARM: u32 = 2;
/// Comparator records in a row whose edge came too late in the silence.
static FAST_NOISY: AtomicU32 = AtomicU32::new(0);
/// The last comparator record (ms).
static FAST_EDGE: AtomicU32 = AtomicU32::new(0);
/// Comparator records dropped, a stream having lost a request (`fast_lost`).
static FAST_DROP: AtomicU32 = AtomicU32::new(0);
/// Samples of a half and of the ring / record: half A starts FAST_M / 2
/// bytes into BUF, which the packing needs (pack10::pack_halves), B after
/// A with a gap for its discarded first samples (`lin_pre` / 2).
const FAST_M: usize = ((CAP * 2 - FAST_GAP) * 2 / 9) & !7;
const FAST_GAP: usize = 48;
const FAST_CAP: usize = FAST_M * 2;
const FAST_A: usize = FAST_M / 2;
const FAST_B: usize = FAST_A + FAST_M * 2 + FAST_GAP;
const FAST_PRE: usize = (crate::dlog::scope_stale_head(FAST_FS) + 1) & !1;
const _: () = assert!(FAST_B + FAST_M * 2 <= CAP * 2 && FAST_A >= FAST_CAP / 4 && FAST_A % 4 == 0 && FAST_B % 4 == 0);
const _: () = assert!(FAST_PRE % 2 == 0 && FAST_PRE <= FAST_GAP);
// The longest screen (50 ns/div) and a comparator record's search window.
const _: () = assert!(50 + 2 * WIN < FAST_CAP);
/// Stale samples at the front of a fast comparator ring (as HEAD_HW): the
/// ADC clock starts 2 samples late (`start`), its pipeline is 4 clocks +
/// 25 ns (datasheet), so 8 samples and a margin (inferred).
const HEAD_FAST: usize = 14;
/// The GEN channel's lag is shorter by the ADC's pipeline: 4 clocks of 2
/// ticks, not 4 (inferred from the datasheet).
const FAST_LAG: i32 = 8;

/// The 100 MS/s option is on.
pub fn fast() -> bool {
    FAST.load(Relaxed)
}

/// Set the saved option at start-up (`Scope::set_fast` while running).
pub fn restore_fast(on: bool) {
    FAST.store(on, Relaxed);
}

/// DBG:ADCPH: the phase of the option on / off for the next records.
#[cfg_attr(not(feature = "dbg-dev"), allow(dead_code))]
pub fn set_fast_phase(p: u32) {
    if fast() {
        FAST_PH.store(p.min(FAST_T - 1), Relaxed);
    } else {
        ADC_PH.store(p, Relaxed);
    }
}

/// DBG:ADCPH?: the phase, records started without the TRGO, records dropped.
#[cfg_attr(not(feature = "dbg-dev"), allow(dead_code))]
pub fn fast_phase() -> (u32, u32, u32) {
    (if fast() { &FAST_PH } else { &ADC_PH }.load(Relaxed), ADC_SW.load(Relaxed), FAST_DROP.load(Relaxed))
}

/// Raw sample slot `i` of BUF (`fast`: in its half).
#[inline(never)]
#[cfg_attr(target_os = "none", link_section = ".text.a2.scope_raw_slot")]
fn raw_slot(fast: bool, i: usize) -> *mut u16 {
    let b = if !fast {
        2 * i
    } else {
        (if i & 1 == 0 { FAST_A } else { FAST_B }) + i / 2 * 2
    };
    // SAFETY: callers keep i below the ring's size.
    unsafe { base().add(b) as *mut u16 }
}

/// The sample rate of timebase `tb` (MCX), the option applied.
fn tb_fs(tb: usize) -> u32 {
    let fs = TB[tb].0;
    match fs {
        // The DMM channel's ISR cannot wait for the silence of a fast record.
        50_000_000 if fast() && tb <= FAST_TB && !CH2.load(Relaxed) => FAST_FS,
        _ => fs,
    }
}

/// Samples on the screen at timebase `tb` of a record taken at `fs`: rounded
/// at a rate other than the table's, else as the stock.
#[inline(never)]
fn tb_span(tb: usize, fs: u32) -> u64 {
    let (fs_tb, num, den, ppp) = TB[tb];
    let screen = (num * COLS as u32 / den / ppp).max(2) as u64;
    let r = if fs != fs_tb { fs_tb as u64 / 2 } else { 0 };
    (screen * fs as u64 + r) / fs_tb.max(1) as u64
}

/// The fastest timebase from `tb` whose screen has the 16 samples AUTO
/// measures on.
pub fn tb_auto(tb: usize) -> usize {
    (tb..TB_MAX).find(|&t| tb_span(t, tb_fs(t)) >= 16).unwrap_or(TB_MAX)
}

/// Timer setup for rate `fs`: TIM1 PSC, ARR, CCR4 and the core ticks a
/// sample.
#[inline(never)]
fn hw_row(fs: u32) -> (u32, u32, u32, u32) {
    if fs == FAST_FS {
        return (0, 2 * FAST_T - 1, FAST_C4, FAST_T);
    }
    let (_, psc, arr, ccr4) = *HW.iter().find(|h| h.0 == fs).unwrap_or(&HW[0]);
    (psc, arr, ccr4, (psc + 1) * (arr + 1))
}

/// TIM8's count (0..=3) when TIM1 starts it, as at 50 MS/s: the ADC clock's
/// phase against the reads (`start` keeps it at every rate). The DMA reads
/// the port itself; a read held up by the bus takes the next conversion.
/// Device 2026-12-22, 3.08 MHz sine: 0, 1 and 2 a few samples in a million,
/// 3 about 1 % (50 MS/s) to 7 % (5 MS/s). Before, TIM8 was started by a
/// register write of its own (any of the four phases), and below 50 MS/s a
/// second stream latched the port for the first: about 1 % at 5 .. 25 MS/s.
/// DBG:ADCPH sets it.
static ADC_PH: AtomicU32 = AtomicU32::new(1);
/// Below `DMM_QUIET_FS` the ADC clock stands still for the first `ADC_HOLD`
/// ticks of every TIM1 period, the read at `ADC_HOLD_RD`: records there are
/// too long to keep the DMM's exchanges out, so the port holds the conversion
/// while a read waits for the bus. The clock rests high (low = sleep,
/// datasheet). Not a slower clock instead: the input bias current follows the
/// clock (5 MHz: 5.5 codes of offset, device 2026-12-22).
const ADC_HOLD: u32 = 40;
const ADC_HOLD_RD: u32 = 16;
/// First samples of a stream record read before the ADC is awake (400 ns).
const HEAD_STREAM: usize = 2;
/// Records whose TIM8 the TRGO did not start (started by software then).
static ADC_SW: AtomicU32 = AtomicU32::new(0);

/// Ring state (SRAM, not the TCM `Scope`: the stack is at its budget).
struct Ring {
    /// The acquisition in flight / the wave view uses the packed ring.
    pk: bool,
    /// BUF holds raw DMA samples not yet packed (fast acquisitions).
    raw: bool,
    /// Coded ring: staging read index, time of the last drain.
    rd: usize,
    t: u64,
    /// The stored record's first slot and its ring's size.
    off: usize,
    cap: usize,
    /// The raw ring had wrapped when `halt` stopped it (`pos` after the
    /// stop: the disable itself sets TCIF4).
    wrap: bool,
    /// The raw samples are in two halves (100 MS/s).
    fast: bool,
    /// `fast_lost`: not a record.
    lost: bool,
    /// The last silence (100 MS/s): its begin and end (DWT), the record over.
    quiet: (u32, u32, bool),
    /// The sampling was stopped in the silence.
    cut: bool,
    /// Newest raw samples to drop: `halt` stopped a record at
    /// DMM_QUIET_FS or faster while the DMA wrote it: `halt`'s own register
    /// accesses hold the last reads up.
    tail: usize,
    /// First samples of the acquisition a record leaves out (HEAD_HW,
    /// HEAD_STREAM; 0: linear and coded records).
    head: usize,
}

#[link_section = ".sram_bss"]
static mut RING: Ring = Ring { pk: false, raw: false, rd: 0, t: 0, off: 0, cap: 0, wrap: false, tail: 0, head: 0, fast: false, lost: false, quiet: (0, 0, false), cut: false };

fn rg() -> &'static mut Ring {
    // SAFETY: main loop only, no reference kept across calls.
    unsafe { &mut *core::ptr::addr_of_mut!(RING) }
}

/// Code at ring slot `i` (raw ring) / sample `n` (coded ring) of the
/// record in flight.
#[inline(always)]
fn ring_at(i: usize, n: u64) -> u16 {
    if rg().raw { unsafe { (*core::ptr::addr_of!(DMA.buf))[i] & 0x3FF } } else { crate::cring::at(n as u32) }
}

#[link_section = ".dmabuf"]
static mut LATCH: [u32; 2] = [0; 2];

/// Hardware timer setups (flash 0x08049a54): fs, tim1 psc, tim1 arr, ccr4.
const HW: [(u32, u32, u32, u32); 31] = [
    (50_000_000, 0, 3, 2),
    (25_000_000, 0, 7, 4),
    (12_500_000, 0, 15, 8),
    (10_000_000, 0, 19, 10),
    (6_250_000, 0, 31, 16),
    (5_000_000, 0, 39, 20),
    (2_500_000, 0, 79, 40),
    (1_250_000, 0, 159, 80),
    (1_000_000, 0, 199, 100),
    (625_000, 0, 319, 160),
    (500_000, 0, 399, 200),
    (250_000, 0, 799, 400),
    (125_000, 0, 1599, 800),
    (100_000, 0, 1999, 1000),
    (62_500, 0, 3199, 1600),
    (50_000, 0, 3999, 2000),
    (25_000, 0, 7999, 4000),
    (12_500, 0, 15999, 8000),
    (10_000, 0, 19999, 10000),
    (6_250, 0, 31999, 16000),
    (5_000, 1, 19999, 10000),
    (2_500, 3, 19999, 10000),
    (1_250, 7, 19999, 10000),
    (1_000, 9, 19999, 10000),
    (625, 15, 19999, 10000),
    (500, 19, 19999, 10000),
    (250, 39, 19999, 10000),
    (125, 79, 19999, 10000),
    (100, 99, 19999, 10000),
    (50, 199, 19999, 10000),
    (25, 399, 19999, 10000),
];

/// Timebases (s/div) and the stock Auto entries {fs, num, den, ppp}: each
/// column covers num/den points of the ppp-times upsampled stream.
pub const SDIV: [f32; 30] = [
    10e-9, 20e-9, 50e-9, 100e-9, 200e-9, 500e-9, 1e-6, 2e-6, 5e-6, 10e-6, 20e-6, 50e-6, 100e-6, 200e-6, 500e-6,
    1e-3, 2e-3, 5e-3, 10e-3, 20e-3, 50e-3, 100e-3, 200e-3, 500e-3, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0,
];
const TB: [(u32, u32, u32, u32); 30] = [
    // (Stock: 200 MS/s entries, not reachable.)
    (50_000_000, 1, 1, 80),
    (50_000_000, 1, 1, 40),
    (50_000_000, 1, 1, 16),
    (50_000_000, 1, 1, 8),
    (50_000_000, 1, 1, 4),
    (50_000_000, 5, 4, 2),
    (50_000_000, 5, 4, 1),
    (50_000_000, 5, 2, 1),
    (50_000_000, 25, 4, 1),
    (50_000_000, 25, 2, 1),
    (50_000_000, 25, 1, 1),
    (50_000_000, 125, 2, 1),
    // From 100 us/div: fs halved, 2500 samples/div (stock Normal table), so
    // a screen + trigger window fits the shortest linear record (26 K,
    // `lin_len`).
    (25_000_000, 125, 2, 1),
    (12_500_000, 125, 2, 1),
    (5_000_000, 125, 2, 1),
    (2_500_000, 125, 2, 1),
    (1_250_000, 125, 2, 1),
    (500_000, 125, 2, 1),
    (250_000, 125, 2, 1),
    (125_000, 125, 2, 1),
    (50_000, 125, 2, 1),
    (25_000, 125, 2, 1),
    (12_500, 125, 2, 1),
    (5_000, 125, 2, 1),
    (2_500, 125, 2, 1),
    (1_250, 125, 2, 1),
    (500, 125, 2, 1),
    (250, 125, 2, 1),
    (125, 125, 2, 1),
    (50, 125, 2, 1),
];
/// User timebase range. Stock `SCOPE_TB_USER_MIN`/`MAX` = 3..29 (100 ns/div ..
/// 50 s/div, `scope_gen_ui_v2_6.h:522`/`523`; label list `scope_sdiv[30]`
/// `:494`). opendm40 adds 50, 20 and 10 ns/div (100 MS/s: 50, 20 and 10 samples
/// a screen, drawn through sin(x)/x): 0..29. In YT (non-roll) mode the
/// stock caps the index at 24 (1 s/div, `SCOPE_TB_YT_MAX`, `:524`); 22..29
/// (200 ms .. 50 s/div) run in roll mode when Roll is on.
pub const TB_MIN: usize = 0;
pub const TB_MAX: usize = 29;
/// Highest index usable in YT (non-roll) mode: 1 s/div (stock `SCOPE_TB_YT_MAX`).
pub const TB_YT_MAX: usize = 24;

/// Fewest samples of a stopped record a zoomed-in screen may hold
/// (`Scope::tb_floor`), below 50 MS/s. `zoom_screen` rounds the window to whole
/// samples and `sp_frame` stretches them over the 400 columns: a 2.5-sample
/// window drawn as 2 is 20 % off the s/div label and the X cursors, 12.5
/// as 12 is 4 %; from 16 the 1-2-5 timebases leave <= 0.8 % (62.5 as 62).
pub const ZOOM_MIN: u32 = 16;

/// One screen at timebase `tb` spans at least `n` samples of a record taken
/// at `fs` (exact, in integers; `Scope::zoom_screen` is the rounded window).
pub fn zoom_holds(tb: usize, fs: u32, n: u32) -> bool {
    let (fs_tb, num, den, ppp) = TB[tb.min(TB.len() - 1)];
    let screen = (num * COLS as u32 / den / ppp).max(2) as u64;
    screen * fs as u64 >= n as u64 * fs_tb.max(1) as u64
}

/// The fastest timebase from `lo` whose screen holds `ZOOM_MIN` samples of
/// a record taken at `fs` (the window grows with the timebase index).
pub fn zoom_floor(lo: usize, fs: u32) -> usize {
    // From 50 MS/s every timebase's window is whole samples.
    if fs >= 50_000_000 {
        return lo;
    }
    (lo..TB_MAX).find(|&t| zoom_holds(t, fs, ZOOM_MIN)).unwrap_or(TB_MAX)
}

/// V/div of hardware range r (x1 probe), front-end GPIO row {PC13, PB15, PD12,
/// PD13}, calibration voltage X_r and default gain point.
pub const VDIV: [f32; 10] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0];
/// The user V/div steps (x1 probe), index = `Settings::vidx`: two digital
/// zoom steps (5 / 2 mV/div, `Settings::vzoom`) below the hardware ranges.
/// The front end has no gain above range 0's (4051 code x20, the top of
/// the stock ladder, `stock/re/analysis/scope_gen_v2_6.h`), so the zoom
/// steps show range 0's codes (~108 codes per 10 mV) stretched: 54 / 21.6
/// codes per division.
pub const VSTEPS: [f32; 12] = [0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0];
/// Highest `Settings::vidx`.
pub const VIDX_MAX: usize = 11;
const GPIO_ROW: [[u8; 4]; 10] = [
    [1, 1, 1, 0],
    [1, 1, 1, 1],
    [1, 0, 1, 1],
    [1, 0, 0, 1],
    [1, 0, 1, 0],
    [0, 1, 1, 0],
    [0, 1, 1, 1],
    [0, 1, 0, 1],
    [0, 0, 0, 1],
    [0, 0, 1, 0],
];
/// Probe factors (stock `scope_probe[13]`, probe index -3..9): x0.1 .. x1000.
/// Like the stock, the factor relabels only (readouts, V/div, trigger
/// level); the hardware range stays the same.
pub const PROBES: [f32; 13] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];
/// Probe button labels (scope settings window, Settings tab).
pub const PROBE_NAMES: [&str; 13] = ["x0.1", "x0.2", "x0.5", "x1", "x2", "x5", "x10", "x20", "x50", "x100", "x200", "x500", "x1000"];
const XR: [f32; 10] = [0.04, 0.04, 0.04, 0.4, 0.4, 0.4, 4.0, 4.0, 4.0, 4.0];
const G_DEFAULT: [f32; 10] = [944.0, 727.0, 598.0, 944.0, 727.0, 598.0, 944.0, 727.0, 598.0, 556.0];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrigMode {
    Auto,
    Normal,
    Single,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub run: bool,
    pub tb: usize,
    pub range: usize,
    pub ac: bool,
    /// Trigger level and zero position in screen rows (0..280, 140 = centre).
    pub trig_row: i32,
    pub pos: i32,
    pub rising: bool,
    pub mode: TrigMode,
    /// Probe factor (one of PROBES, x0.1 .. x1000): scales readouts and V/div
    /// labels only.
    pub probe: f32,
    /// Trigger position: screen column (0..=400) of the trigger point, 200 =
    /// centre (stock: always the centre). Sets the pre-trigger part of each
    /// record; ignored in roll mode.
    pub hpos: i32,
    /// Trigger type (trigsoft.rs: 0 edge, 1 pulse width, 2 runt). Pulse /
    /// runt are searched in software in a complete linear record (no
    /// comparator, no stream search); `rising` = a positive pulse.
    pub ttype: u8,
    /// Pulse width condition (trigsoft GT / LT / EQ) and width (s).
    pub pcond: u8,
    pub pwidth: f32,
    /// Runt: the second level (row, like trig_row).
    pub runt_row: i32,
    /// Trigger source (TSRC_*): CH1, or the generator's output computed
    /// from its timers (docs/scope-gen-channel.md; edge only, MCX only).
    pub tsrc: u8,
    /// Digital vertical zoom of range 0: 0 none (10 mV/div), 1 = 5 mV/div,
    /// 2 = 2 mV/div (`VSTEPS`). Always 0 on the other ranges (`apply`).
    pub vzoom: u8,
}

/// `Settings::tsrc` values.
pub const TSRC_CH1: u8 = 0;
pub const TSRC_GEN: u8 = 1;
/// The DMM channel (CH2, scope_ch2.rs): its stored samples searched for
/// the edge, the level on CH2's scale (`ch2_level`).
pub const TSRC_CH2: u8 = 2;
pub const TSRC_NAMES: [&str; 3] = ["CH1", "GEN", "DMM"];

/// Ticks of the 200 MHz timer clock the generator's output reaches the
/// MCX samples later than its timers say (DAC settling, the output and
/// input stages, the ADC pipeline): taken off the GEN phase of every
/// sample. Default: `DBG:GENTRIG:LAG 188` (37 ticks, 185 ns), measured on
/// the PWM path with the generator looped back to CH1 (PR #64 device
/// check); the DAC path's own lag is not measured yet
/// (docs/scope-gen-channel.md "Device check").
pub const GEN_LAG_DEFAULT: i32 = 37;
static GEN_LAG: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(GEN_LAG_DEFAULT);

pub fn gen_lag() -> i32 {
    GEN_LAG.load(core::sync::atomic::Ordering::Relaxed)
}

/// `gen_lag` for a record at 100 MS/s (`fast`) or another rate.
fn lag(fast: bool) -> i32 {
    gen_lag() - if fast { FAST_LAG } else { 0 }
}

pub fn set_gen_lag(ticks: i32) {
    GEN_LAG.store(ticks.clamp(-1_000_000, 1_000_000), core::sync::atomic::Ordering::Relaxed);
}

/// Longest busy-wait (DWT cycles, 1 ms) for the generator's phase before
/// a linear record whose window is shorter than a generator period
/// (`gen_ready`).
const GEN_SPIN: u32 = 200_000;
const DWT_CYCCNT: u32 = 0xE000_1004;

/// Round to the nearest integer (f64, no std; |x| < 2^52).
fn round_f64(x: f64) -> f64 {
    let t = (x + if x < 0.0 { -0.5 } else { 0.5 }) as i64;
    t as f64
}

impl Settings {
    /// Stock defaults: 200 us/div, 1 V/div, DC, rising, Auto, level row 105.
    pub const DEFAULT: Settings =
        Settings { run: true, tb: 13, range: 6, ac: false, trig_row: 105, pos: 0, rising: true, mode: TrigMode::Auto, probe: 1.0, hpos: 200, ttype: 0, pcond: 0, pwidth: 1e-3, runt_row: 70, tsrc: TSRC_CH1, vzoom: 0 };

    /// User V/div step index into `VSTEPS` (0 = 2 mV .. 11 = 10 V/div).
    pub fn vidx(&self) -> usize {
        if self.range == 0 { 2 - self.vzoom.min(2) as usize } else { self.range.min(9) + 2 }
    }

    /// Set the V/div step (`vidx`): the hardware range and the zoom.
    pub fn set_vidx(&mut self, i: usize) {
        let i = i.min(VIDX_MAX);
        self.range = i.saturating_sub(2);
        self.vzoom = 2u8.saturating_sub(i as u8);
    }

    /// V/div at the x1 probe (the zoom applied).
    pub fn vdiv1(&self) -> f32 {
        VSTEPS[self.vidx()]
    }
}

/// A finished frame: the visible window of the record, or (roll mode, empty
/// `data`) per-column min/max codes in `cols` (u16::MAX = no data yet).
pub struct Frame<'a> {
    pub data: Codes,
    pub cols: Option<&'a [(u16, u16); COLS]>,
    pub trig: Option<usize>,
    pub fs: u32,
    /// Fewer samples than columns: column i shows the record at sample
    /// i * len / COLS + shift of `data` (-3 < shift < 2), which puts the
    /// trigger level's crossing, between two samples, on the trigger column.
    pub shift: f32,
    #[allow(dead_code)] // frame counter, not read by the firmware
    pub seq: u32,
}

fn cal_pair(off: u32, i: usize, dflt: (f32, f32)) -> (f32, f32) {
    let a = off + 8 * i as u32;
    let (p0, p1) = (rec_f32(a), rec_f32(a + 4));
    let ok = |v: f32| v.is_finite() && v > 0.0 && v < 1024.0;
    if ok(p0) && ok(p1) && (p0 - p1).abs() > 10.0 { (p0, p1) } else { dflt }
}

fn pin(port: u32, n: u32, high: bool) {
    unsafe { w32(port + 0x18, if high { 1 << n } else { 1 << (n + 16) }) };
}

/// A rail pin's real level: an output (MODER 01) driven high (OCTL).
fn rail_on(port: u32, n: u32) -> bool {
    unsafe { r32(port) >> (2 * n) & 3 == 1 && r32(port + 0x14) >> n & 1 != 0 }
}

fn out(port: u32, n: u32) {
    unsafe {
        modify32(port + 0x0C, 3 << (2 * n), 0);
        modify32(port + 0x08, 0, 3 << (2 * n));
        modify32(port, 3 << (2 * n), 1 << (2 * n));
    }
}

#[link_section = ".dmabuf"]
static mut ROLL_COLS: [(u16, u16); COLS] = [(0, 0); COLS];

/// Roll mode (stock: from 200 ms/div): continuous circular capture.
pub const TB_ROLL: usize = 22;

pub struct Scope {
    pub s: Settings,
    /// Roll display enabled (used from TB_ROLL up).
    pub roll: bool,
    /// DMM rail (PE2) on; `powered` is the scope rail (PC4).
    dmm_on: bool,
    rolling: bool,
    roll_written: u64,
    roll_last_wr: usize,
    roll_next: u64,
    busy: bool,
    deadline: u64,
    seq: u32,
    relay_until: u64,
    last_pc13: u8,
    powered: bool,
    screen: usize,
    rec: usize,
    // Stop-and-zoom: the last captured record, kept in BUF while stopped so a
    // timebase change re-renders it at the new s/div (stock §3 "Zoom", state 6).
    stored_valid: bool,
    /// Counts the stored records (`snapshot_mark`): the protocol decoder
    /// (app_decode.rs) decodes a record once.
    pub rec_gen: u32,
    /// The protocol decoder still reads the record: the next acquisition
    /// waits (a running scope's record is overwritten by the next one).
    pub hold_restart: bool,
    /// Protocol decoder frame log (app_log.rs, `log_begin`): BUF lent, the
    /// DMA fills a circular raw ring of LOG_RING samples at its start at
    /// `log_fs`, never stopped (no trigger, no frames); `log_live` while it
    /// runs, `log_gen` counts its starts, `log_wr` the samples written
    /// (`log_poll`), `log_ms` / `log_cyc` the last poll.
    log: bool,
    log_live: bool,
    log_fs: u32,
    log_gen: u32,
    log_wr: u64,
    log_last: usize,
    log_ms: u64,
    log_cyc: u32,
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    log_settle: bool,
    stored_len: usize,
    stored_trig: Option<usize>,
    /// The screen's centre less `stored_anchor`, samples (the trigger's
    /// crossing lies between two samples, a pan may end between two).
    stored_frac: f32,
    /// The stored trigger's crossing, samples before `stored_trig`.
    stored_d: f32,
    stored_anchor: usize,
    stored_fs: u32,
    /// Timebase the stored record was captured at (a stopped zoom changes
    /// `s.tb` only): the scope CSV header's.
    stored_tb: u8,
    /// Hardware range the stored codes were captured with (the code -> volts
    /// gain); the current range only sets the display scale while stopped.
    stored_range: usize,
    /// V/div (x1 probe) the stored record was shown at: its position rows
    /// are at this scale (v_centre).
    stored_vdiv: f32,
    /// Stored record came from roll mode: newest sample at the right edge.
    stored_roll: bool,
    /// The stored record is the frame on screen; false: a complete linear
    /// record poll() did not show (no trigger in it), kept for a STOP
    /// before the next acquisition starts (`finish`, `freeze`).
    stored_drawn: bool,
    /// Emit one re-render of the stored record on the next poll (set on any
    /// settings change while stopped and by `refresh`); no periodic re-render.
    zoom_pending: bool,
    /// A STOP mid-acquisition left the screen showing a frame that is not
    /// a window of the stored record (`freeze` returned false): until the
    /// next re-render (zoom / pan, `zoom_frame`), `refresh_shown` does not
    /// replace it with the untriggered snapshot.
    off_record: bool,
    /// Settings, trigger levels (volts) and the wave view's V/div the stored
    /// record was captured with: the scope CSV header's (a stopped change
    /// only re-renders the record).
    stored_s: Settings,
    stored_tv: f32,
    stored_rv: f32,
    stored_wvd: f32,
    /// Comparator trigger engine (hwtrig.rs): DAC2 level, TIM2 post count
    /// gating TIM1. `hw_mode`: the acquisition in flight uses it (circular
    /// record over CAP); `hw_t0`: its start time (health check).
    pub hw: HwTrig,
    hw_mode: bool,
    hw_t0: u64,
    /// The ring position at the last `hw_poll` (`hw_still`).
    hw_wr: usize,
    /// hy3131::exchanges at the record's start; None: a record no exchange
    /// disturbs noticeably (`DMM_QUIET_FS`).
    quiet: Option<u32>,
    /// Since when the SPI flash work waits for the record (`flash_hold`).
    flash_t: u64,
    /// Trigger level and the runt's second level in volts (wave: SI) at
    /// the probe tip: what a scale change keeps (owner 2026-10-25: a V/div
    /// / probe / position change kept the row, so the level in volts
    /// changed). The rows in `s` follow them (`sync_levels`), clamped to
    /// the screen; the hardware / software trigger uses the volts. NaN:
    /// not known yet, taken from the rows at the next `apply`.
    trig_v: f32,
    runt_v: f32,
    /// Position (rows) the stored record was captured with: the offset PWM
    /// had moved its codes by that much (volts(), see v_centre).
    stored_pos: i32,
    /// Continuous software trigger in flight (fs <= STREAM_FS): circular
    /// record over CAP; absolute sample count in roll_written / roll_last_wr.
    stream: bool,
    /// Next absolute sample to examine, its ring index, the hysteresis state
    /// (find_trigger's `armed`) carried across polls, the crossing found.
    st_scan: u64,
    st_idx: usize,
    st_armed: bool,
    st_found: Option<u64>,
    st_poll: u64,
    /// Run-state chip (stock status strings): 0 WAIT, 1 AUTO (untriggered
    /// frame), 2 T'D (triggered frame), 3 RUN (roll).
    pub status: u8,
    last_frame: u64,
    /// The stored record is being read (scope CSV, scope_csv.rs): `apply`
    /// keeps the scope stopped, so BUF is not overwritten.
    pub hold: bool,
    /// A host reads the stored record (WAV:DATA?, scope_wav.rs, streamed
    /// over USBTMC): kept stopped like `hold`; set by the main loop.
    pub host_read: bool,
    /// DIGitize (SCPI): stop after the next frame (triggered or, in Auto,
    /// the untriggered one), whatever the sweep; no roll meanwhile. Cleared
    /// by any run / stop change (`apply`).
    pub one_shot: bool,
    /// A STOP waits for the capture `one_shot` restarted (`apply`): a
    /// record of at most the screen + 1 s (`rec_split`), ended at that
    /// time with what is in (`deadline`), untriggered in any sweep
    /// (`untrig_ok`).
    stop_req: bool,
    /// Source DMM (the wave view, `wave_enter`): the record is the HY3131
    /// AD2 stream drained from the logger ring (`WaveSource`), not the MCX
    /// DMA; `wv` its state, `mcx` the MCX settings to restore on exit.
    wave: bool,
    /// BUF is lent to the inrush capture (src/inrush.rs, `lend_buf`): no
    /// acquisition, no stored record, until `return_buf`.
    lent: bool,
    /// Code -> SI of the stored record (wave: `stored_ab`, the scale it
    /// was captured with).
    stored_ab: (f32, f32),
    /// The generator against the acquisition in flight (its sample 0;
    /// None: the generator was off, the reading failed, a comparator
    /// record or the wave view) and the generator epoch it was read in;
    /// `rec_base`: the absolute sample index of BUF[0] for the next
    /// `snapshot_mark` (a linearised ring); `stored_gen`: against the
    /// stored record's BUF[0].
    gsync: Option<(crate::gen::Sync, u32)>,
    rec_base: u64,
    /// Leading samples the linear record in flight discards (written to
    /// DMA.pre, dlog::scope_stale_head); 0 for the ring paths.
    lin_pre: usize,
    stored_gen: Option<crate::gen::Sync>,
    /// The GEN trace is shown: every MCX record needs the generator's
    /// phase, so the comparator (whose stop time is not known) is off.
    pub gen_trace: bool,
    /// The GEN trace's V/div: a scope_ui::VDIV_VAL index; 255 = not set
    /// yet (CH1's; set to CH1's when the trace is turned on).
    pub gen_vdiv: u8,
    /// The DMM CH2 is shown (docs/scope-gen-channel.md section 2): every
    /// record needs its time (`rec_time`), the comparator is off.
    pub ch2_on: bool,
    /// CH2's position (app_ch2 `Ch2::pos`): its trigger level's zero row.
    pub ch2_pos: i16,
    /// The acquisition in flight: DWT count of its sample 0 (None: a
    /// comparator record, the wave view) and DWT cycles per sample; the
    /// stored record's (BUF[0]).
    t_s0: Option<u32>,
    t_step: f32,
    stored_t0: Option<u32>,
}

/// The DMM-input source of the scope page (docs/dmm-input-scope-
/// feasibility.md 5.2 point 3): what the record needs from the AD2 stream.
/// Implemented over src/logger.rs `wave` (the ring the stream ISR fills
/// and the ISR's trigger, trigsoft::Stream on every sample) in app.rs; a
/// host test can feed synthetic samples.
pub trait WaveSource {
    /// Pop every buffered AD2 sample (19-bit signed, oldest first).
    fn drain(&mut self, f: &mut dyn FnMut(i32)) -> u32;
    /// Holes in the stream so far (ring full, conversions the ISR missed):
    /// a change restarts the record after the hole.
    fn dropped(&self) -> u32;
    /// Trigger configuration for the ISR (`min`: the first sample index
    /// `first` reports); its generation.
    fn set_trigger(&mut self, c: &crate::trigsoft::StreamCfg, min: u32) -> u32;
    fn trigger_off(&mut self);
    /// Events (sample indices) since `*seen`, oldest first.
    fn events(&mut self, seen: &mut u32, f: &mut dyn FnMut(u32));
    fn event_count(&self) -> u32;
    /// The first event at or after the minimum of generation `gen`.
    fn first(&self, gen: u32) -> Option<u32>;
}

/// The DMM wave view's timebases: 1 ms/div (index 15) .. 50 s/div, roll
/// from 200 ms/div as the MCX scope (docs/dmm-input-scope-feasibility.md
/// 3.1: the AD2 band is ~0.25 x the rate; 1 ms/div needs the chip's top
/// rate, 76.8 kS/s, 11.12). Below WAVE_PEAK_FS the record keeps a min / max
/// pair per block of a 38.4 kS/s stream (peak detect, `wave_stream_fs`).
pub const WAVE_TB_MIN: usize = 15;

/// Record rate (a hy3131::ad2_r26_for rung; below WAVE_PEAK_FS the stream
/// runs at WAVE_PEAK_FS, peak detect) for a wave timebase: >= 400
/// samples per screen up to 20 ms/div: 76800 S/s at 1 ms/div and 38400 at
/// 2 ms/div (768 samples on the 10 divisions; the hybrid / plain DMA
/// frames, feasibility 11.12 / 11.11), 9600 S/s at 5 ms/div. The chip's
/// sinc^3 decimator band-limits each rung (~0.25 x the rate): the RMS of a
/// square's samples reads 0.5 / 1 / 1.9 / 3.8 % low at 9600 / 4800 / 2400 /
/// 1200 S/s (device d8e249d: Vrms -1.6 % from 50 ms/div;
/// docs/dmm-input-scope-feasibility.md 3.2).
#[inline(always)] // (one more caller, tb_rate, must not outline it)
pub const fn wave_fs_for(tb: usize) -> u32 {
    match tb {
        0..=15 => 76800,
        16 => 38400,
        17 => 9600,
        18 | 19 => 4800,
        20 | 21 => 2400,
        _ => 1200,
    }
}

/// Peak detect (#337): below this rung the Wave view's stream runs at this
/// rate and the record keeps one min / max pair per block of
/// `2 * WAVE_PEAK_FS / fs` stream samples, so it keeps its rate `fs` and
/// length. The rungs' sinc^3 band ends at ~0.26 x the rate (1.2 kHz at 4800
/// S/s): a 5 kHz square at 20 ms/div was a flat line at its mean. 38 400
/// S/s widens the band to ~10 kHz and runs on every unit (76 800 needs the
/// hybrid frames, 11.12 / 11.13).
pub const WAVE_PEAK_FS: u32 = 38400;

/// The AD2 rate the Wave view streams at for the record rate `fs`.
pub const fn wave_stream_fs(fs: u32) -> u32 {
    if fs < WAVE_PEAK_FS { WAVE_PEAK_FS } else { fs }
}

/// Stream samples per record pair for the record rate `fs` (1: no peak
/// detect, one record sample per stream sample). A power of two (8 .. 64).
pub const fn wave_block(fs: u32) -> u32 {
    if fs < WAVE_PEAK_FS { 2 * WAVE_PEAK_FS / fs } else { 1 }
}

/// The Wave view's -3 dB band at the record rate `fs` (the stream's sinc^3,
/// ~0.26 x its rate, rounded as shown: 20 kHz at 76 800, 10 kHz at 38 400)
/// and whether it is peak detect: the record bar's `BW` / `PK` text.
pub const fn wave_band(fs: u32) -> (u32, bool) {
    let sfs = wave_stream_fs(fs);
    (sfs / 3840 * 1000, sfs != fs)
}

/// The sample rate (S/s) timebase `tb` gives: MCX, or the Wave view's
/// stream (`wave`); `Scope::sample_rate` (ACQ:SRAT?) at that timebase.
pub fn tb_rate(tb: usize, wave: bool) -> u32 {
    if wave { wave_real_fs(wave_fs_for(tb)) } else { tb_fs(tb) }
}

/// The sample rate a wave frame's measurements, FFT and CSV use for the
/// stream rung `fs` (`wave_fs_for`): the chip's real rate (hy3131.rs
/// AD2_OSR32_REAL_MHZ, the datasheet's since device c830e09: its 76 575 made
/// the Wave view's 1 ms/div read a 40 Hz square as 39.88 Hz).
pub const fn wave_real_fs(fs: u32) -> u32 {
    if fs == 76_800 { (crate::hy3131::ad2_real_rate_mhz(0) + 500) / 1000 } else { fs }
}

/// One vertical step of the wave view: V/div (SI), the MF range item
/// (`ui::range_items`, `Dmm::set_range`) it shows, and whether it is that
/// range's full-scale step (+-full on the 8 divisions: V/div = full / 4).
/// Ascending; the V/div + / - buttons, the pinch and AUTO step this list.
pub type WaveStep = (f32, u8, bool);

/// V function: 60 mV (item 5), 600 mV (0), 6 / 60 / 600 / 1000 V (1..4).
/// Between two full-scale steps the 1-2-5 values; each runs on the lowest
/// range whose AD2 window holds its +-4 divisions with >= 20 % to spare
/// (feasibility 3.3: +-125 mV, +-1.25 V, +-12.5 V, +-125 V, +-1250 V), so
/// the range changes only where a step needs it (2 V/div stays on 6 V).
pub const WAVE_STEPS_V: [WaveStep; 19] = [
    (0.015, 5, true),
    (0.02, 5, false),
    (0.05, 0, false),
    (0.1, 0, false),
    (0.15, 0, true),
    (0.2, 0, false),
    (0.5, 1, false),
    (1.0, 1, false),
    (1.5, 1, true),
    (2.0, 1, false),
    (5.0, 2, false),
    (10.0, 2, false),
    (15.0, 2, true),
    (20.0, 2, false),
    (50.0, 3, false),
    (100.0, 3, false),
    (150.0, 3, true),
    (200.0, 3, false),
    (250.0, 4, true),
];

/// A function: 600 / 6000 uA, 60 / 600 mA, 6 / 10 A (items 0..5); windows
/// +-2.6 / +-26 mA, +-250 mA, +-2.5 A, +-12.5 A (10 A: its own full-scale
/// step only). 500 mA/div -> 1 A/div moves from the mA to the A jack, as
/// the range step always did.
pub const WAVE_STEPS_A: [WaveStep; 19] = [
    (150e-6, 0, true),
    (200e-6, 0, false),
    (500e-6, 0, false),
    (1e-3, 1, false),
    (1.5e-3, 1, true),
    (2e-3, 1, false),
    (5e-3, 1, false),
    (10e-3, 2, false),
    (15e-3, 2, true),
    (20e-3, 2, false),
    (50e-3, 2, false),
    (0.1, 3, false),
    (0.15, 3, true),
    (0.2, 3, false),
    (0.5, 3, false),
    (1.0, 4, false),
    (1.5, 4, true),
    (2.0, 4, false),
    (2.5, 5, true),
];

/// The wave view's step list of the V (`amps` false) or A function.
pub fn wave_steps(amps: bool) -> &'static [WaveStep] {
    if amps { &WAVE_STEPS_A } else { &WAVE_STEPS_V }
}

/// Index of the full-scale step of range item `item` (None: no such
/// range in the list).
pub fn wave_full_step(amps: bool, item: u8) -> Option<usize> {
    wave_steps(amps).iter().position(|s| s.1 == item && s.2)
}

/// Index of the step showing `vdiv` (exact: the values come from the list).
pub fn wave_step_of(amps: bool, vdiv: f32) -> Option<usize> {
    wave_steps(amps).iter().position(|s| s.0 == vdiv)
}

/// The pinch in the wave view: the step for span ratio `r` (now / start;
/// fingers apart = zoom in) from step `i0`, taken once its V/div is
/// reached (as PINCH_STEP: a step only once its ratio is reached).
pub fn wave_pinch_step(amps: bool, i0: usize, r: f32) -> usize {
    let st = wave_steps(amps);
    let i0 = i0.min(st.len() - 1);
    let want = st[i0].0 / r.max(1e-3);
    if r >= 1.0 {
        (0..=i0).find(|&i| st[i].0 >= want * 0.999).unwrap_or(i0)
    } else {
        (i0..st.len()).rev().find(|&i| st[i].0 <= want * 1.001).unwrap_or(i0)
    }
}

/// Minimum interval between two triggered wave frames (ms): the drawing,
/// not the trigger, is the limit (25 frames/s).
const WAVE_FRAME_MS: u64 = 40;

/// Scale of a wave record: SI = a + b * code (10-bit code, trigsoft::
/// ad2_code10), the V/div shown (a `wave_steps` value: only the screen,
/// the codes do not depend on it), unit and coupling (dmm::Ad2Scale).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WaveScale {
    pub a: f32,
    pub b: f32,
    pub vdiv: f32,
    pub amps: bool,
    pub ac: bool,
}

impl WaveScale {
    /// From the raw-code scale (SI = raw * per_code - offset): a code
    /// stands for the centre of its 512 raw codes.
    pub fn of(per_code: f32, offset: f32, vdiv: f32, amps: bool, ac: bool) -> WaveScale {
        let b = 512.0 * per_code;
        WaveScale { a: (256.0 - 512.0 * 512.0) * per_code - offset, b, vdiv, amps, ac }
    }
}

#[derive(Clone, Copy)]
struct Wave {
    sc: WaveScale,
    /// Rate of the stream the record is taken at; `restart`: the app must
    /// (re)start the stream at `fs` (`take_wave_restart`); `live`: it runs
    /// at `fs` and the record follows it (`wave_live`).
    fs: u32,
    restart: bool,
    live: bool,
    /// The stream's rate (`wave_stream_fs`), stream samples per record pair
    /// (`wave_block`, 1: none), stream samples drained (the ring / ISR
    /// index), the current block's min / max and whether its max came last
    /// (the pair's order: the later extreme second).
    sfs: u32,
    blk: u32,
    stot: u64,
    pacc: (u16, u16, bool),
    /// Record samples drained this stream (= the ring / ISR sample index, u64),
    /// the index stored at packed slot 0 (slot of n = (n - slot0) % PCAP), the
    /// first index of the current record (after a resync), the ring's drop
    /// count seen.
    tot: u64,
    slot0: u64,
    first: u64,
    dropped: u32,
    /// Discard the backlog at the next arm (after STOP, a drop).
    stale: bool,
    /// Trigger: ISR generation, events seen, the earliest index the next
    /// frame may trigger at, an incomplete candidate (post part not in),
    /// a complete one waiting for the frame interval.
    gen: u32,
    seen: u32,
    next_min: u64,
    pend: Option<u64>,
    ready: Option<u64>,
    last_emit: u64,
    /// The last frame shown: its centre index and trigger (STOP keeps it).
    shown: Option<(u64, Option<u64>)>,
    /// Roll: samples per column, the current column's min / max and count.
    per: u32,
    racc: (u16, u16),
    rn: u32,
    /// Settings of the wave view (kept across entries, `wave_exit`) and
    /// the MCX settings to restore.
    s: Settings,
    mcx: Settings,
}

/// The wave state: a static, not a field of `Scope` in the App on the main
/// stack. On the device in SRAM (.dmabuf, NOLOAD: no 224-byte .data load
/// image in region B; region B audit #6), set up by `Scope::new` before any
/// other use. Main loop only.
#[cfg_attr(target_os = "none", link_section = ".dmabuf")]
static mut WAVE: Wave = Wave::NEW;

fn wv() -> &'static mut Wave {
    // SAFETY: main loop only (the ISR never sees it), no reference kept
    // across a call that takes another.
    unsafe { &mut *core::ptr::addr_of_mut!(WAVE) }
}

impl Wave {
    const NEW: Wave = Wave {
        sc: WaveScale { a: 0.0, b: 1.0, vdiv: 1.0, amps: false, ac: false },
        fs: 4800,
        restart: false,
        live: false,
        sfs: wave_stream_fs(4800),
        blk: wave_block(4800),
        stot: 0,
        pacc: (u16::MAX, 0, false),
        tot: 0,
        slot0: 0,
        first: 0,
        dropped: 0,
        stale: true,
        gen: 0,
        seen: 0,
        next_min: 0,
        pend: None,
        ready: None,
        last_emit: 0,
        shown: None,
        per: 1,
        racc: (u16::MAX, 0),
        rn: 0,
        s: Settings { tb: 18, trig_row: 140, ..Settings::DEFAULT },
        mcx: Settings::DEFAULT,
    };
}

impl Scope {
    pub fn new() -> Self {
        unsafe {
            modify32(RCU_AHB1EN, 0, (1 << 22) | 0x1F);
            modify32(RCU_APB2EN, 0, 0b11);
            modify32(RCU_APB1EN, 0, 1 << 1);
            // PB0..PB9 inputs with pull-down.
            modify32(GPIOB, 0xF_FFFF, 0);
            modify32(GPIOB + 0x0C, 0xF_FFFF, 0xA_AAAA);
            // PC6: TIM8_CH1 (AF3). PC8: TIM3_CH3 (AF2) offset PWM.
            modify32(GPIOC + 0x20, 0xF << 24, 3 << 24);
            modify32(GPIOC + 0x08, 3 << 12, 3 << 12);
            modify32(GPIOC, 3 << 12, 2 << 12);
            modify32(GPIOC + 0x24, 0xF, 2);
            modify32(GPIOC, 3 << 16, 2 << 16);
            w32(TIM3 + 0x28, 0);
            w32(TIM3 + 0x2C, 20000);
            w32(TIM3 + 0x1C, (6 << 4) | (1 << 3));
            w32(TIM3 + 0x20, 1 << 8);
            w32(TIM3 + 0x14, 1);
            w32(TIM3, 1 | (1 << 7));
        }
        // Range / coupling GPIOs; PC4 / PE2 keep their current levels.
        for (p, n) in [(GPIOC, 13), (GPIOB, 15), (GPIOD, 12), (GPIOD, 13), (GPIOE, 3)] {
            out(p, n);
        }
        let mut sc = Scope {
            s: Settings::DEFAULT,
            busy: false,
            deadline: 0,
            seq: 0,
            relay_until: 0,
            last_pc13: 2,
            // The levels board::init left (PE2 = 1, PC4 = 0). This used to
            // claim "scope on" while PC4 was low: rails() then never raised
            // PC4 with Both always or a non-DMM start page, and a later
            // switch to the scope dropped PE2 with PC4 still low, both rails
            // off = the power hold gone (the meter switched off, 2026-10-26).
            powered: rail_on(GPIOC, 4),
            screen: 0,
            rec: 0,
            roll: true,
            dmm_on: rail_on(GPIOE, 2),
            rolling: false,
            roll_written: 0,
            roll_last_wr: 0,
            roll_next: 0,
            stored_valid: false,
            rec_gen: 0,
            hold_restart: false,
            log: false,
            log_live: false,
            log_fs: 0,
            log_gen: 0,
            log_wr: 0,
            log_last: 0,
            log_ms: 0,
            log_cyc: 0,
            log_settle: false,

            stored_len: 0,
            stored_trig: None,
            stored_frac: 0.0,
            stored_d: 0.0,
            stored_anchor: 0,
            stored_fs: 0,
            stored_tb: 0,
            stored_range: 0,
            stored_vdiv: 0.01,
            stored_roll: false,
            stored_drawn: false,
            zoom_pending: false,
            off_record: false,
            stored_s: Settings::DEFAULT,
            stored_tv: 0.0,
            stored_rv: 0.0,
            stored_wvd: 1.0,
            hw: HwTrig::new(),
            hw_mode: false,
            hw_t0: 0,
            hw_wr: usize::MAX,
            quiet: None,
            flash_t: 0,
            trig_v: f32::NAN,
            runt_v: f32::NAN,
            stored_pos: 0,
            stream: false,
            st_scan: 0,
            st_idx: 0,
            st_armed: false,
            st_found: None,
            st_poll: 0,
            status: 0,
            last_frame: 0,
            hold: false,
            host_read: false,
            one_shot: false,
            stop_req: false,
            wave: false,
            lent: false,
            stored_ab: (0.0, 1.0),
            gsync: None,
            rec_base: 0,
            lin_pre: 0,
            stored_gen: None,
            gen_trace: false,
            gen_vdiv: 255,
            ch2_on: false,
            ch2_pos: 0,
            t_s0: None,
            t_step: 1.0,
            stored_t0: None,
        };
        // WAVE is not loaded on the device (.dmabuf): set up in place.
        unsafe { core::ptr::addr_of_mut!(WAVE).write(Wave::NEW) };
        crate::cring::init(base(), RB as u32);
        sc.hw.init();
        // Comparator trigger on by default (the stock always uses it): the
        // software search of a linear record only covered CAP - screen = 1624
        // samples from 100 us/div up (65 us .. 0.65 ms at 100 us .. 1 ms/div),
        // so a slow signal triggered only now and then (device 2026-10-14:
        // 100 Hz square, 1/5 .. 4/5 frames T'D at 100 us .. 1 ms/div; with
        // the comparator 16/16, 1891 hits, 0 misses, refined crossing -1..+7
        // samples from the estimate). Three misses in a row still hand the
        // scope back to the software trigger until the next range / timebase
        // / coupling / edge / mode change (apply); DBG:HWTRIG:ENABLE 0|1 switches
        // it at run time. hwtrig::DEFAULT_ENABLED stays the module default.
        sc.hw.set_enabled(true);
        sc.apply(Settings::DEFAULT, 0);
        sc
    }

    /// Analog rails: DMM side PE2, scope / generator side PC4 (the stock
    /// raises PC4 on its scope / generator pages and PE2 on the DMM page, never
    /// both). A rail that comes up does so 10 ms before one goes down, as the
    /// stock page switch; at least one rail stays on. Cheap when nothing
    /// changes (called every tick by App::update_rails). Decided on the pins' real levels, not on what was last asked: a rail
    /// can never be believed on while it is off, so one of the two always
    /// stays on (both off drops the power hold).
    pub fn rails(&mut self, dmm: bool, scope: bool, clk: &mut crate::clock::Clock) {
        let dmm = dmm || !scope;
        let (pe2, pc4) = (rail_on(GPIOE, 2), rail_on(GPIOC, 4));
        if dmm == pe2 && scope == pc4 {
            self.dmm_on = dmm;
            self.powered = scope;
            return;
        }
        if scope && !pc4 {
            pin(GPIOC, 4, true);
            out(GPIOC, 4);
            self.relay_until = clk.now_ms() + 200;
        }
        if dmm && !pe2 {
            pin(GPIOE, 2, true);
            out(GPIOE, 2);
        }
        if (!scope && pc4) || (!dmm && pe2) {
            clk.delay_ms(10);
        }
        if !scope && (pc4 || self.powered) {
            self.halt();
            pin(GPIOC, 4, false);
            out(GPIOC, 4);
        }
        if !dmm && pe2 {
            pin(GPIOE, 2, false);
            out(GPIOE, 2);
        }
        self.powered = scope;
        self.dmm_on = dmm;
    }

    /// DMM rail (PE2) on.
    pub fn dmm_rail(&self) -> bool {
        self.dmm_on
    }

    pub fn powered(&self) -> bool {
        self.powered
    }

    fn gain(&self, r: usize) -> (f32, f32) {
        cal_pair(0x08, r, (G_DEFAULT[r], 512.0))
    }

    /// Hardware range of the codes currently being served: the capture range
    /// of the stored record while stopped, else the live range. A V/div change
    /// while stopped then rescales the old codes with the gain they were taken
    /// at (a digital vertical zoom) instead of re-mapping them with the new
    /// range's gain. Right after STOP the two are equal, so the re-render maps
    /// every code to the same row as the live frame did.
    fn code_range(&self) -> usize {
        if !self.s.run && self.stored_valid { self.stored_range } else { self.s.range }
    }

    /// Voltage of ADC code g1 (stock v_c = pos * X / 141, FUN_080301a0): the
    /// offset PWM (apply) puts 0 V at code g1 - pos*..., so code g1 sits on
    /// the centre row whatever the position, and the position is already in
    /// the codes. Uses the capture position / range of the stored record
    /// while stopped (a position drag then moves the stored trace, as the
    /// stock STOP re-render).
    fn v_centre(&self) -> f32 {
        let (vd, pos) = if !self.s.run && self.stored_valid { (self.stored_vdiv, self.stored_pos) } else { (self.s.vdiv1(), self.s.pos) };
        pos as f32 * 4.0 * vd * self.s.probe / 141.0
    }

    /// ADC code -> volts (FUN_080301a0: v_c + (code - g1) X_r P / (g0 - g1)).
    /// The probe is the current one: it only relabels (stock: "P scales the
    /// sample map and the displayed V/div only"), so a probe change while
    /// stopped relabels the stored trace without moving it.
    pub fn volts(&self, code: f32) -> f32 {
        if self.wave {
            let (a, b) = if !self.s.run && self.stored_valid { self.stored_ab } else { (wv().sc.a, wv().sc.b) };
            return a + b * code;
        }
        let r = self.code_range();
        let (g0, g1) = self.gain(r);
        self.v_centre() + (code - g1) * XR[r] / (g0 - g1) * self.s.probe
    }

    /// Volts -> screen row (FUN_08030146): 140 + pos - 141 v / (4 V/div).
    pub fn row_of_volts(&self, v: f32) -> f32 {
        140.0 + self.s.pos as f32 - 141.0 * v / (4.0 * self.vdiv())
    }

    /// Volts (wave: SI, V or A) per division at the probe tip / the jacks.
    pub fn vdiv(&self) -> f32 {
        if self.wave { wv().sc.vdiv } else { self.s.vdiv1() * self.s.probe }
    }

    pub fn row_of_code(&self, code: f32) -> f32 {
        self.row_of_volts(self.volts(code))
    }

    /// TRIG:LEV: the level in volts as given, also off screen (its marker
    /// on the nearest edge row, as a level kept across a zoom). Returns the
    /// marker row for the settings the caller applies next (`apply` keeps
    /// the volts: the row does not move on its own).
    pub fn set_trig_volts(&mut self, v: f32) -> i32 {
        let r = self.row_of_volts(v);
        let row = if r.is_finite() { (if r >= 0.0 { r + 0.5 } else { r - 0.5 }).clamp(-10.0, 290.0) as i32 } else { self.s.trig_row };
        self.trig_v = v;
        self.s.trig_row = row;
        row
    }

    pub fn trig_volts(&self) -> f32 {
        if self.trig_v.is_finite() { self.trig_v } else { self.row_volts(self.s.trig_row) }
    }

    /// The runt's second level in volts (as `trig_volts`).
    pub fn runt_volts(&self) -> f32 {
        if self.runt_v.is_finite() { self.runt_v } else { self.row_volts(self.s.runt_row) }
    }

    /// V/div under settings `s` (the live wave scale in the wave view).
    fn vdiv_of(&self, s: &Settings) -> f32 {
        if self.wave { wv().sc.vdiv } else { s.vdiv1() * s.probe }
    }

    /// Keep the levels in volts across the change self.s -> `s` (`apply`,
    /// `preview`): a row that did not move, or moved only with the position
    /// (CH1 drag / centring keep the level's volts), is re-derived from the
    /// volts at the new scale (clamped to the screen rows -10..290, the
    /// level itself stays: off screen its marker sits at the edge); a row
    /// moved on its own (a level drag, AUTO, TRIG:LEV) sets the volts.
    fn sync_levels(&mut self, s: &mut Settings) {
        let o = self.s;
        let vd = self.vdiv_of(s);
        let dp = s.pos - o.pos;
        let volts = |row: i32| (140.0 + s.pos as f32 - row as f32) * 4.0 * vd / 141.0;
        let row = |v: f32| {
            let r = 140.0 + s.pos as f32 - 141.0 * v / (4.0 * vd);
            if r.is_finite() { (if r >= 0.0 { r + 0.5 } else { r - 0.5 }).clamp(-10.0, 290.0) as i32 } else { 140 }
        };
        let follows = |new: i32, old: i32| new == old || new == old + dp;
        if self.trig_v.is_finite() && follows(s.trig_row, o.trig_row) {
            s.trig_row = row(self.trig_v);
        } else {
            self.trig_v = volts(s.trig_row);
        }
        if self.runt_v.is_finite() && follows(s.runt_row, o.runt_row) {
            s.runt_row = row(self.runt_v);
        } else {
            self.runt_v = volts(s.runt_row);
        }
    }

    /// Forget the levels' volts: the next `apply` takes them from its rows
    /// (settings loaded from flash at their saved scale, the wave view's /
    /// MCX's own settings swapped in).
    pub fn levels_reset(&mut self) {
        self.trig_v = f32::NAN;
        self.runt_v = f32::NAN;
    }

    /// The levels' rows again at the current scale (the wave view's DMM
    /// range changed outside `apply`).
    fn levels_follow(&mut self) {
        let mut s = self.s;
        self.sync_levels(&mut s);
        self.s.trig_row = s.trig_row;
        self.s.runt_row = s.runt_row;
    }

    /// Screen row (unrounded, unclamped) of a level in volts.
    fn level_row(&self, v: f32, row: i32) -> f32 {
        let r = self.row_of_volts(v);
        if v.is_finite() && r.is_finite() { r } else { row as f32 }
    }

    /// Trigger level in ADC codes of the live range: relative to the centre
    /// row (code g1), since the offset PWM already shifted the codes by the
    /// position (stock FUN_08020e2a: code = v/k - c with the position in v
    /// and in c). Was g1 + trig_volts * k, which counted the position twice:
    /// after AUTOSET on a 0..9.6 V square (5 V/div, pos 33) the level sat at
    /// 9.36 V for a badge of 4.68 V.
    /// From the level in volts (`trig_v`): a level off screen after a zoom
    /// stays where it is, not at the clamped marker row.
    fn trig_code(&self) -> i32 {
        self.code_of_row(self.level_row(self.trig_v, self.s.trig_row))
    }

    /// ADC code of the runt's second level (from `runt_v`).
    fn runt_code(&self) -> i32 {
        self.code_of_row(self.level_row(self.runt_v, self.s.runt_row))
    }

    /// ADC code of a level row (trig_code; the runt's second level).
    fn code_of_row(&self, row: f32) -> i32 {
        if self.wave {
            // The wave codes are not shifted by the position (no offset
            // PWM): the level row's SI value through the live scale.
            let v = (140.0 + self.s.pos as f32 - row) * 4.0 * self.vdiv() / 141.0;
            let c = (v - wv().sc.a) / wv().sc.b;
            return if c.is_finite() { c.clamp(-100.0, 1124.0) as i32 } else { 512 };
        }
        let r = self.s.range;
        let (g0, g1) = self.gain(r);
        let dv = (140.0 - row) * 4.0 * self.s.vdiv1() / 141.0;
        let c = g1 + dv * (g0 - g1) / XR[r];
        // Off screen (a level kept across a zoom): beyond the ADC span, no
        // crossing (i32 range kept sane).
        if c.is_finite() { c.clamp(-100_000.0, 100_000.0) as i32 } else { g1 as i32 }
    }

    /// Volts of a level row (the runt's second level).
    pub fn row_volts(&self, row: i32) -> f32 {
        (140.0 + self.s.pos as f32 - row as f32) * 4.0 * self.vdiv() / 141.0
    }

    /// Software trigger of a pulse / runt type in a linear record: the
    /// trigger point in [lo, hi), or None (trigsoft.rs).
    fn find_soft(&self, d: Codes, lo: usize, hi: usize) -> Option<usize> {
        let l = self.trig_code();
        let w = self.s.pwidth * self.sample_rate() as f32;
        match self.s.ttype {
            crate::trigsoft::PULSE => crate::trigsoft::pulse(&d, lo, hi, l, self.s.rising, self.s.pcond, w),
            _ => crate::trigsoft::runt(&d, lo, hi, l, self.runt_code(), self.s.rising),
        }
    }

    /// Stock auto timeout (ms) of the current timebase (scope_auto_timeout_ms).
    fn auto_timeout(&self) -> u64 {
        match self.s.tb {
            0..=15 => 100,
            16 => 200,
            17 => 500,
            18 => 1000,
            _ => 2000,
        }
    }

    /// The acquisition about to start keeps a long record (the coded
    /// ring's coding on): Single, DIGitize (not a STOP's capture: the
    /// screen + 0.5 s), roll.
    fn long_rec(&self) -> bool {
        self.s.mode == TrigMode::Single || (self.one_shot && !self.stop_req) || self.roll_ok()
    }

    /// SCPI RUN: a pending STOP / DIGitize no longer ends the run (`apply`
    /// sees no run change while one is pending).
    pub fn run_on(&mut self) {
        self.one_shot = false;
        self.stop_req = false;
    }

    /// An untriggered frame may end the capture: Auto, or a STOP's capture
    /// (`stop_req`) in any sweep.
    fn untrig_ok(&self) -> bool {
        self.s.mode == TrigMode::Auto || self.stop_req
    }

    fn set_status(&mut self, st: u8) {
        self.status = st;
    }

    pub fn apply(&mut self, s: Settings, now: u64) {
        let mut s = s;
        if self.held() && !self.s.run {
            s.run = false;
        }
        if s.run != self.s.run {
            self.one_shot = false;
            // STOP: the capture in flight has overwritten the frame shown
            // before in BUF, and a running frame's record is only its
            // screen and trigger window. The run ends with one more
            // complete capture of the DIGitize length instead (pre- and
            // post-trigger parts at the trigger position, no seam): it goes
            // on with `one_shot` until that frame (poll_src). A second STOP
            // meanwhile freezes what is in (`freeze`). Roll and the wave
            // view freeze at once (their rings are linearised).
            if self.s.run && !s.run && !self.roll_ok() && !self.wave && !self.stop_req {
                s.run = true;
                self.one_shot = true;
                self.stop_req = true;
                // The run-state chip: WAIT until that capture is in.
                self.status = 0;
            } else {
                self.stop_req = false;
            }
        }
        // A new trigger mode or a RUN press waits for its first frame (WAIT).
        // So does leaving the roll range: the roll chip (RUN) and the roll
        // trace would otherwise stay until the first triggered frame (in
        // Normal possibly never).
        let rolls = |x: &Settings| self.roll && x.tb >= TB_ROLL && x.mode != TrigMode::Single;
        if s.mode != self.s.mode || (s.run && !self.s.run) || (self.status == 3 && !rolls(&s)) {
            self.set_status(0);
        }
        // A STOP that reaches here (roll, the wave view, a second STOP while
        // the capture of the first is pending) freezes what is on screen;
        // any other change just aborts the acquisition in flight (it
        // restarts in poll()). The first STOP's capture (`stop_req` above)
        // is what release/0.4.0's deferred STOP (PR #219) does there.
        let redraw = if self.s.run && !s.run {
            let r = self.freeze(now);
            self.off_record = !r;
            r
        } else {
            self.halt();
            if s.run {
                self.off_record = false;
            }
            true
        };
        // Roll on: full 0..29 (22.. rolls). Roll off: YT only, capped at 24
        // (1 s/div). Single never rolls (one linear record), so it is capped at
        // the YT maximum too: at 2..50 s/div a full linear record would take
        // 21..532 s with nothing drawn until it completes.
        let top = if self.roll && s.mode != TrigMode::Single { TB_MAX } else { TB_YT_MAX };
        s.tb = s.tb.clamp(if self.wave { WAVE_TB_MIN } else { TB_MIN }, top);
        // Stopped: no zoom in past the record's resolution (`tb_floor`; the
        // page's gestures toast "Max zoom", SCPI TIM:SCAL is clamped
        // silently); the floor never goes above the timebase shown.
        if !s.run && !self.s.run {
            s.tb = s.tb.max(self.tb_floor().min(self.s.tb));
        }
        // Stop-and-zoom: while stopped any change re-renders the stored record
        // at the new settings. The timebase is never clamped to the captured
        // extent: zooming out past it shows the record at the true scale with
        // empty columns around it (zoom_frame), so neither the STOP press nor a
        // later change silently picks a different s/div.
        if !s.run && self.stored_valid && redraw {
            self.zoom_pending = true;
        }
        s.range = s.range.min(9);
        s.vzoom = if s.range == 0 { s.vzoom.min(2) } else { 0 };
        s.trig_row = s.trig_row.clamp(-10, 290);
        s.runt_row = s.runt_row.clamp(-10, 290);
        s.ttype = s.ttype.min(2);
        s.pcond = s.pcond.min(2);
        s.pwidth = if s.pwidth.is_finite() { s.pwidth.clamp(crate::trigsoft::W_MIN, crate::trigsoft::W_MAX) } else { 1e-3 };
        s.pos = s.pos.clamp(-392, 392);
        s.hpos = s.hpos.clamp(0, COLS as i32);
        self.sync_levels(&mut s);
        // A comparator suspended by misses (hwtrig::note_miss: overdrive, a
        // settling front end, a bad map) gets another chance with a new
        // range / timebase / coupling / edge / mode / trigger type, e.g. the
        // result of AUTO, whose sweep through overdriven ranges collected
        // the misses. Level / position drags do not resume it (a broken map
        // would cost up to three miss frames per drag step).
        let o = &self.s;
        if s.range != o.range || s.vzoom != o.vzoom || s.tb != o.tb || s.ac != o.ac || s.rising != o.rising || s.mode != o.mode || s.ttype != o.ttype {
            self.hw.resume();
        }
        if self.wave {
            // No MCX hardware: the record's scale and coupling are the DMM
            // row's, the probe does not apply; a timebase in another rate
            // band restarts the stream (the app, `take_wave_restart`).
            s.ac = wv().sc.ac;
            s.probe = 1.0;
            self.s = s;
            let fs = wave_fs_for(s.tb);
            if fs != wv().fs {
                wv().fs = fs;
                wv().sfs = wave_stream_fs(fs);
                wv().blk = wave_block(fs);
                wv().restart = true;
                wv().live = false;
            }
            self.screen = ((25_000u64 * fs as u64 / TB[s.tb].0.max(1) as u64) as usize).clamp(2, PCAP - 2600);
            self.rec = PCAP;
            self.deadline = 0;
            return;
        }
        self.s = s;
        let g = GPIO_ROW[s.range];
        if g[0] != self.last_pc13 {
            self.last_pc13 = g[0];
            self.relay_until = now + 200;
        }
        pin(GPIOC, 13, g[0] != 0);
        pin(GPIOB, 15, g[1] != 0);
        pin(GPIOD, 12, g[2] != 0);
        pin(GPIOD, 13, g[3] != 0);
        pin(GPIOE, 3, !s.ac);
        // Offset PWM (FUN_080302d6): ADC code of 0 V at this position.
        let r = s.range;
        let (g0, g1) = self.gain(r);
        let code_t = g1 - s.pos as f32 * (4.0 * s.vdiv1() / XR[r]) * (g0 - g1) / 141.0;
        let (o0, o1) = cal_pair(0xA8, r, (730.0, 280.0));
        let ccr = 8800.0 + (code_t - o1) * (11636.0 - 8800.0) / (o0 - o1);
        let ccr = if ccr.is_finite() && ccr > 0.0 { ccr.min(20000.0) as u32 } else { 0 };
        unsafe { w32(TIM3 + 0x3C, ccr) };
        self.screen = tb_span(s.tb, tb_fs(s.tb)) as usize;
        // Every linear record is the full CAP: the trigger is searched over all
        // positions that keep a full screen around it (finish), CAP - screen
        // of them instead of the 800-sample refinement window, and Single keeps
        // the full record for the stored-record zoom (stock Single = 65520;
        // `start` sets the length).
        self.deadline = 0;
        // The decoder's log stream was stopped with the acquisition: on.
        if self.log_live {
            self.log_run(now);
        }
    }

    /// Before a reset (App::quiesce_for_reset): the acquisition hardware off.
    pub fn stop_hw(&mut self) {
        self.halt();
    }

    /// The acquisition still runs: RUN, or a STOP waiting for its capture
    /// (`stop_req`: `s.run` stays on until it is in; the DMM CH2 keeps its
    /// stream for that frame).
    pub fn acquiring(&self) -> bool {
        self.s.run
    }

    /// Stop the acquisition hardware (timers + DMA). Leaves BUF and the stored
    /// record state alone.
    fn halt(&mut self) {
        // A running ring: whether it has wrapped, taken before the stop. A
        // stream disabled by software sets its TCIF (RM0090 "DMA transfer
        // suspension"; the GD32F4 does too, device 2026-10-26), so after it
        // every stopped ring read as wrapped: the stale slots past the
        // write position (the previous record, already packed) joined the
        // record and were packed again (garbage at its start). NDTR first,
        // then the flag: a wrap between the two reads sets the flag, one
        // after them moves the write position back.
        let live = (unsafe { r32(S4) } & 1) != 0;
        self.hw_wr = self.raw_wr();
        let moves = !self.hw_still(self.hw_wr);
        let wr0 = self.raw_wr();
        let tc = self.raw_tc();
        unsafe {
            modify32(TIM1, 1, 0);
            w32(TIM8 + 0x08, 0); // no longer started by TIM1
            w32(TIM1 + 0x04, 0);
            w32(S2, 0); // with stream 4
            while r32(S2) & 1 != 0 {}
            modify32(TIM8, 1, 0);
            w32(S4, 0);
            w32(S3, 0);
            while r32(S4) & 1 != 0 || r32(S3) & 1 != 0 {}
        }
        if live {
            let wr = self.raw_wr();
            rg().wrap = tc || wr < wr0;
            rg().tail = if moves || rg().cut { TAIL } else { 0 };
            if rg().fast && self.hw_mode {
                self.fast_lost();
            }
        }
        self.hw.disarm();
        self.hw_mode = false;
        self.stream = false;
        self.busy = false;
        self.rolling = false;
    }

    /// STOP at once (roll, the wave view, a second STOP while the capture
    /// of the first is pending: `apply`): keep the frame the user is
    /// looking at, and always leave a stored record for Save CSV / the
    /// stopped zoom when samples exist.
    ///  * Roll: the roll display is the newest data in BUF, so linearise it.
    ///  * Nothing in flight: the stored record is the last frame poll() showed,
    ///    or the complete record it did not show (`finish`: no trigger in it;
    ///    the screen stays frozen as drawn, as below). Before this, a STOP
    ///    between such a record and the next start left no record (device,
    ///    100 us/div, a 1 kHz square: the 0.8 ms trigger window misses the
    ///    edge in about 1 record of 5; WAV:PRE? 0 points about 1 STOP in 8).
    ///  * A complete linear record in flight: treated exactly as poll() would
    ///    (trigger search and the Auto/Normal/Single show rule); a frame
    ///    poll() would have shown becomes the stored record and is drawn.
    ///  * Anything else in flight (a partial linear record, a record poll()
    ///    would have discarded, the circular hardware-trigger / stream ring)
    ///    has already overwritten the displayed frame in BUF, so the samples
    ///    captured so far (oldest first) become an untriggered stored record,
    ///    anchored on the newest screen. The screen stays frozen as drawn (as
    ///    the stock STOP does) until a zoom / pan re-renders the record
    ///    (returns false: no re-render for the STOP press itself). Before
    ///    this, STOP mid-acquisition left no record ("No record to save";
    ///    coordinator 2026-10-21): with Auto and no trigger event, nearly
    ///    every STOP lands mid-acquisition.
    fn freeze(&mut self, now: u64) -> bool {
        if self.wave {
            return self.wave_freeze();
        }
        let was_busy = self.busy;
        let was_rolling = self.rolling;
        let was_hw = self.hw_mode;
        let was_stream = self.stream;
        self.halt();
        if !was_busy {
            return self.stored_drawn;
        }
        // Read after the stop: the DMA was still running before it.
        let ndtr = self.raw_left();
        self.stored_valid = false;
        let pk = rg().pk;
        let Some((wr, wrapped)) = self.pos(now) else { return true };
        let (off, len) = if rg().lost {
            (0, 0)
        } else if was_rolling || was_stream || was_hw {
            self.span(wrapped, wr)
        } else if if pk { self.roll_written >= self.rec as u64 } else { ndtr == 0 } {
            // Shown: drawn now; else kept untriggered (`finish`).
            return self.finish(now).is_some();
        } else if pk {
            self.span(wrapped, wr)
        } else {
            // Samples written so far, less the discarded front (DMA.pre).
            let n = self.rec + self.lin_pre;
            (0, (n - ndtr.min(n)).saturating_sub(self.lin_pre + rg().tail))
        };
        if was_stream && !pk {
            // GEN / CH2: the raw ring's first stored sample, absolute.
            self.rec_base = self.stream_wr(now).unwrap_or(0).saturating_sub(len as u64);
        }
        if was_rolling {
            self.snapshot_mark(off, len, len.saturating_sub(1), None, true);
            return true;
        }
        self.snapshot_mark(off, len, len.saturating_sub(self.screen / 2), None, false);
        false
    }

    /// Pack a raw record (once), then mark ring slots off .. off + len as
    /// the stored record, captured with the current settings (fs, range).
    fn snapshot_mark(&mut self, off: usize, len: usize, anchor: usize, trig: Option<usize>, roll: bool) {
        let r = rg();
        if r.raw {
            r.raw = false;
            let n = ((off + len).min(self.cap()) + 3) & !3;
            if r.fast {
                pack10::pack_halves(base(), FAST_A, FAST_B, n);
            } else {
                pack10::pack_in_place(base(), n);
            }
        }
        r.off = off;
        // The coded ring's views: cap 0 (pack10::Codes).
        r.cap = if r.pk { 0 } else { self.cap() };
        if len < 2 {
            self.stored_valid = false;
            return;
        }
        self.stored_len = len;
        self.stored_fs = self.sample_rate();
        self.stored_tb = self.s.tb as u8;
        self.stored_range = self.s.range;
        self.stored_vdiv = self.s.vdiv1();
        self.stored_pos = self.s.pos;
        self.stored_s = self.s;
        self.stored_tv = self.trig_volts();
        self.stored_rv = self.runt_volts();
        self.stored_wvd = wv().sc.vdiv;
        self.stored_roll = roll;
        self.stored_drawn = true;
        self.stored_anchor = anchor.min(len - 1);
        self.stored_trig = trig;
        self.stored_ab = (wv().sc.a, wv().sc.b);
        // Absolute index of the record's first sample: the coded ring
        // counts from start(); a raw ring: rec_base.
        let rb = if r.pk { off as u64 } else { self.rec_base };
        self.stored_gen = self.gsync.filter(|g| g.1 == crate::gen::epoch()).map(|(g, _)| {
            let mut g = g;
            g.t0 += rb as f64 * g.s;
            g.t0 = crate::gen::wrap(g.t0, g.q);
            g
        });
        self.stored_t0 = self.t_s0.map(|t| t.wrapping_add((rb as f64 * self.t_step as f64) as u64 as u32));
        self.stored_valid = true;
        self.rec_gen = self.rec_gen.wrapping_add(1);
    }

    /// Size of the ring in flight (samples).
    fn cap(&self) -> usize {
        if rg().pk {
            PCAP
        } else if rg().fast {
            FAST_CAP
        } else {
            CAP
        }
    }

    /// The ring's samples oldest first, (first slot, count), from the next
    /// slot `wr` and whether it has wrapped.
    /// The coded ring (pk): its live samples.
    fn span(&self, wrapped: bool, wr: usize) -> (usize, usize) {
        if rg().pk {
            return (crate::cring::first() as usize, crate::cring::live() as usize);
        }
        let (off, n) = if wrapped { (wr, self.cap()) } else { (rg().head, wr.saturating_sub(rg().head)) };
        (off, n.saturating_sub(rg().tail))
    }

    /// Coded ring: the staging samples the DMA wrote since the last call
    /// into it (cring.rs; absolute count in roll_written). False when the gap since
    /// then overran the staging ring (samples lost: the caller stops; the
    /// next poll starts a new acquisition).
    fn pk_drain(&mut self, now: u64) -> bool {
        let r = rg();
        let wr = (STG - unsafe { r32(S4 + 0x04) } as usize % (STG + 1)) % STG;
        // ms * S/s in u32 (fs <= PK_FS): samples in the gap, x 1000.
        let lost = (now.saturating_sub(r.t).min(100_000) as u32) * self.sample_rate() + 64_000 >= STG as u32 * 1000;
        r.t = now;
        let stg = unsafe { &(&*core::ptr::addr_of!(DMA.buf))[STG0..] };
        let (mut rd, mut n) = (r.rd, self.roll_written);
        // Roll: the columns' min / max as the samples come (as wave_drain;
        // roll_poll draws them without reading the ring).
        let roll = self.rolling;
        let cols = unsafe { &mut *core::ptr::addr_of_mut!(ROLL_COLS) };
        let w = wv();
        let (per, mut acc, mut rn) = (w.per, w.racc, w.rn);
        while rd != wr {
            let c = stg[rd] & 0x3FF;
            crate::cring::push(c);
            if roll {
                acc = (acc.0.min(c), acc.1.max(c));
                rn += 1;
                if rn >= per {
                    cols.copy_within(1.., 0);
                    cols[COLS - 1] = acc;
                    acc = (u16::MAX, 0);
                    rn = 0;
                }
            }
            rd = if rd + 1 == STG { 0 } else { rd + 1 };
            n += 1;
        }
        r.rd = rd;
        (w.racc, w.rn) = (acc, rn);
        self.roll_written = n;
        !lost
    }

    /// Stop the circular ring in flight: its samples oldest first, (first
    /// slot, count); (0, 0) when the packed staging ring overran.
    #[inline(never)]
    fn halt_span(&mut self, now: u64) -> (usize, usize) {
        self.halt();
        match self.pos(now) {
            Some((wr, wrapped)) => self.span(wrapped, wr),
            None => (0, 0),
        }
    }

    /// The circular ring in flight: (next slot, wrapped at least once);
    /// None when the packed staging ring overran (pk_drain).
    fn pos(&mut self, now: u64) -> Option<(usize, bool)> {
        if rg().pk {
            // The written count; "wrapped": the oldest samples are gone.
            return self.pk_drain(now).then(|| (self.roll_written as usize, crate::cring::first() != 0));
        }
        // HISR TCIF4 while it runs: the ring has wrapped at least once;
        // stopped: as `halt` saw it.
        let wr = self.raw_wr();
        Some((wr, if (unsafe { r32(S4) } & 1) != 0 { self.raw_tc() } else { rg().wrap }))
    }

    /// Raw ring: the next slot the DMA writes.
    fn raw_wr(&self) -> usize {
        if rg().fast {
            // Stream 4 is ahead by no slot or one.
            let w = |s: u32| (FAST_M - unsafe { r32(s + 0x04) } as usize % (FAST_M + 1)) % FAST_M;
            let (a, b) = (w(S4), w(S2));
            return 2 * b + (a != b) as usize;
        }
        (CAP - unsafe { r32(S4 + 0x04) } as usize % (CAP + 1)) % CAP
    }

    /// HISR TCIF4 (the raw ring has wrapped, while the stream runs).
    fn raw_tc(&self) -> bool {
        if rg().fast {
            // LISR TCIF2: the odd samples end the ring.
            return (unsafe { r32(DMA1) } & (1 << 21)) != 0;
        }
        (unsafe { r32(DMA1 + 0x04) } & (1 << 5)) != 0
    }

    /// A stream of a fast comparator ring lost a request to a busy bus: the
    /// samples after it are paired one off, the record is dropped. TIM1's
    /// count at the stop tells the lead of stream 4 over stream 2: 1 from
    /// CC4 to CC2, else 0 (device 2026-12-22: 0.65 % of 7500 rings off).
    #[inline(never)]
    #[cfg_attr(all(target_os = "none", not(feature = "memprobe")), link_section = ".text.a2.scope_fast_lost")]
    fn fast_lost(&mut self) {
        // SAFETY: register reads, the timer and the streams are stopped.
        let (c, a, b) = unsafe { (r32(TIM1 + 0x24), r32(S4 + 0x04), r32(S2 + 0x04)) };
        let m = FAST_M as u32;
        if (b + m - a) % m != (FAST_C4..FAST_C2).contains(&c) as u32 {
            rg().lost = true;
            FAST_DROP.store(FAST_DROP.load(Relaxed) + 1, Relaxed);
        }
    }

    /// Samples a linear record still misses (0: complete).
    fn raw_left(&self) -> usize {
        (unsafe { r32(S4 + 0x04) + if rg().fast { r32(S2 + 0x04) } else { 0 } }) as usize
    }

    /// Stale samples at the front of a comparator ring record.
    fn head_hw(&self) -> usize {
        if rg().fast { HEAD_FAST } else { HEAD_HW }
    }

    /// The DMM channel on / off, `page`: on the page whose stream reads it
    /// (DMM + Scope has none). With the stream the fast option samples at
    /// 50 MS/s, so the record is started again.
    #[inline(never)]
    pub fn set_ch2(&mut self, on: bool, page: bool) {
        self.ch2_on = on;
        let fs = tb_fs(self.s.tb);
        CH2.store(on && page, Relaxed);
        // Only a record whose rate changes; BUF may be the log's or lent.
        if tb_fs(self.s.tb) != fs && !self.wave {
            if self.s.run && !self.log && !self.lent {
                self.halt();
            }
            self.screen = tb_span(self.s.tb, tb_fs(self.s.tb)) as usize;
        }
    }

    /// The 100 MS/s option on / off. The record in flight is dropped (its
    /// rate is not the new one); a stored one keeps its own. The caller
    /// applies the settings again (the screen's samples change).
    #[inline(never)]
    pub fn set_fast(&mut self, on: bool) {
        if on != fast() {
            if self.s.run && !self.wave {
                self.halt();
            }
            FAST.store(on, Relaxed);
        }
    }

    /// The stored record's ring view (valid or not).
    fn rec_view(&self) -> Codes {
        if rg().pk {
            return crate::cring::view(rg().off as u32, self.stored_len);
        }
        Codes::new(base(), rg().off, self.stored_len, rg().cap)
    }

    /// A frame of the stored record: the screen from `start`.
    fn frame(&mut self, start: usize, trig: Option<usize>) -> Option<Frame<'static>> {
        self.seq = self.seq.wrapping_add(1);
        let (round, d) = self.trig_shift(start, trig);
        let shift = round - d;
        // The anchor is the trigger's sample or the screen's middle.
        let c = (start as f32 - self.stored_anchor as f32) + shift;
        let (a, b) = (c + self.s.hpos as f32 * self.screen as f32 / COLS as f32, c + self.screen as f32 / 2.0);
        let f = if a.abs() < b.abs() { a } else { b };
        self.stored_frac = if f.abs() <= 2.0 { f } else { 0.0 };
        self.stored_d = d;
        Some(Frame { data: self.rec_view().sub(start, start + self.screen), cols: None, trig, fs: self.sample_rate(), shift, seq: self.seq })
    }

    /// `Frame::shift` of the screen from `start` in two parts: the trigger
    /// position's rounding to a sample less the crossing's fraction of a
    /// sample before `trig`. 0: untriggered, the wave view.
    #[inline(never)]
    fn trig_shift(&self, start: usize, trig: Option<usize>) -> (f32, f32) {
        let Some(t) = trig.filter(|_| !self.wave) else { return (0.0, 0.0) };
        let d = if self.gen_src() {
            self.stored_gen.map_or(0.0, |g| g.shape.crossing(self.trig_volts(), self.s.rising).map_or(0.0, |ph| g.past(t as u64, ph)))
        } else if self.ch2_src() {
            0.0
        } else {
            crate::sinc::cross(&self.rec_view(), t, self.trig_code() as f32)
        };
        let round = if self.screen < COLS {
            (t - start.min(t)) as f32 - self.s.hpos.clamp(0, COLS as i32) as f32 * self.screen as f32 / COLS as f32
        } else {
            0.0
        };
        (round, d)
    }

    /// A live MCX frame of the stored record (the screen from `start`): the
    /// Auto timeout starts again; a triggered one ends a Single run.
    #[inline(never)]
    fn emit(&mut self, start: usize, trig: Option<usize>) -> Option<Frame<'static>> {
        self.deadline = 0;
        if trig.is_some() && self.s.mode == TrigMode::Single {
            self.s.run = false;
        }
        self.frame(start, trig)
    }

    /// A min / max column frame (ROLL_COLS).
    fn cols_frame(&mut self, fs: u32) -> Option<Frame<'static>> {
        self.seq = self.seq.wrapping_add(1);
        Some(Frame { data: Codes::EMPTY, cols: Some(unsafe { &*core::ptr::addr_of!(ROLL_COLS) }), trig: None, fs, shift: 0.0, seq: self.seq })
    }

    /// A complete linear record (NDTR = 0, hardware halted): trigger search and
    /// the stock show rule. Returns the start of the visible window and the
    /// trigger when the frame is to be shown, and makes it the stored record
    /// (anchored on the on-screen centre). A record not shown (Normal / Single
    /// without trigger, Auto before its timeout) has replaced the frame shown
    /// before in BUF: it stays the stored record, untriggered and anchored on
    /// its newest screen as a partial one in `freeze`, but not drawn
    /// (`stored_drawn`), so a STOP before the next start keeps it; the next
    /// start drops it.
    fn finish(&mut self, now: u64) -> Option<(usize, Option<usize>)> {
        let n = self.rec;
        // Pre-trigger samples: the trigger point lands on column hpos. Every
        // trigger position with a full screen around it is searched (the
        // stock 800-sample window is the refinement around its comparator
        // estimate, not a search range): start = trig - pre >= 0 and
        // start + screen <= pre + win + screen = n.
        let pre = self.screen * self.s.hpos.clamp(0, COLS as i32) as usize / COLS;
        let win = n - self.screen;
        // Single / DIGitize: the trigger point at the trigger position of
        // the whole record (rec_split), not of its first screen.
        let lo = self.rec_split().0.min(pre + win);
        // Pack once here (snapshot_mark), then search in the packed record.
        self.snapshot_mark(0, n, 0, None, false);
        let data = self.rec_view();
        let trig = if self.gen_src() {
            self.gen_next(lo as u64).map(|t| t as usize).filter(|&t| t <= pre + win)
        } else if self.ch2_src() {
            self.ch2_next(lo as u64, (pre + win + 1) as u64).0.map(|t| t as usize)
        } else if self.s.ttype != 0 { self.find_soft(data, lo, pre + win) } else { self.find_trigger(data.sub(lo, pre + win)).map(|i| i + lo) };
        let show = match (trig, self.s.mode) {
            (Some(_), _) => true,
            (None, TrigMode::Auto) => now >= self.deadline,
            // A STOP's capture (stop_req): this complete record.
            (None, _) => self.stop_req,
        };
        if !show {
            self.stored_anchor = n - self.screen / 2;
            self.stored_drawn = false;
            return None;
        }
        let start = trig.map(|t| t - pre).unwrap_or(win / 2);
        if self.stored_valid {
            self.stored_trig = trig;
            self.stored_anchor = (start + self.screen / 2).min(self.stored_len - 1);
        }
        Some((start, trig))
    }

    /// The record in flight must not see a HY3131 exchange, and has not.
    fn quiet_rec(&self) -> bool {
        self.busy && self.quiet == Some(crate::hy3131::exchanges())
    }

    /// The DMM poll due since `due` waits for the end of the record in
    /// flight, but no longer than `DMM_WAIT_MS` (its input protection polls
    /// too), or `DMM_WAIT_POST_MS` with the trigger in and only the post
    /// part missing. A poll that does not wait drops the record (`requiet`).
    pub fn dmm_wait(&mut self, now: u64, due: u64) -> bool {
        self.quiet_rec()
            && (now < due + DMM_WAIT_MS
                || (now < due + DMM_WAIT_POST_MS && self.hw_mode && self.hw.fired()))
    }

    /// Asked once per pass: the SPI flash work (settings file, USB disk,
    /// screenshot preparation) waits for the end of the record in flight,
    /// but no longer than `DMM_WAIT_POST_MS`; then it has one pass.
    pub fn flash_hold(&mut self, now: u64) -> bool {
        let hold = self.quiet_rec() && now < self.flash_t + DMM_WAIT_POST_MS;
        if !hold {
            self.flash_t = now;
        }
        hold
    }

    /// Drop the record in flight when an SPI exchange fell into it (the DMM
    /// poll or the flash work after its wait, a function change): `acquire` starts a new
    /// one, the Auto deadline runs on.
    pub fn requiet(&mut self) {
        if self.busy && self.quiet.is_some() && !self.quiet_rec() {
            self.halt();
            self.quiet = None;
        }
    }

    fn start(&mut self) {
        let fs = tb_fs(self.s.tb);
        let fast = fs == FAST_FS;
        let (psc, arr, mut ccr4, step) = hw_row(fs);
        let hold = fs < DMM_QUIET_FS;
        if hold {
            ccr4 = (ADC_HOLD_RD / (psc + 1)).max(1);
        }
        // Slow rates: the DMA fills the staging ring, the polls pack it.
        let pk = fs <= PK_FS;
        *rg() = Ring { pk, raw: !pk, rd: 0, t: 0, off: 0, cap: 0, wrap: false, tail: 0, head: 0, fast, lost: false, quiet: (0, 0, false), cut: false };
        if pk {
            // Coded blocks for the long captures only (Single / DIGitize,
            // roll): the running frames' records fit the packed ring, and
            // its plain views cost no decoding (cring.rs).
            crate::cring::reset(self.long_rec());
        }
        // Linear: Single / DIGitize take the record rec_split waits for.
        let (p, q) = self.rec_split();
        self.rec = if fast { FAST_CAP } else { lin_len(fs).max(p + q) };
        let buf = unsafe { core::ptr::addr_of!(DMA.buf) } as u32 + if pk { 2 * STG0 as u32 } else { 0 };
        let k_lin = if fast { FAST_PRE } else { crate::dlog::scope_stale_head(fs) };
        unsafe {
            w32(LIFCR, 0x3D << 22);
            w32(HIFCR, 0x3D);
            w32(TIM8, 0);
            w32(TIM8 + 0x28, 0);
            w32(TIM8 + 0x2C, 3);
            w32(TIM8 + 0x34, 2);
            w32(TIM8 + 0x38, 0);
            w32(TIM8 + 0x18, 6 << 4);
            w32(TIM8 + 0x20, 1);
            w32(TIM8 + 0x44, 1 << 15);
            w32(TIM1, 0);
            w32(TIM1 + 0x28, psc);
            w32(TIM1 + 0x2C, arr);
            w32(TIM1 + 0x40, ccr4);
            w32(TIM1 + 0x1C, 6 << 12);
            w32(TIM1 + 0x20, 1 << 12);
            w32(TIM1 + 0x44, 1 << 15);
            w32(TIM1 + 0x0C, 0);
            w32(TIM1 + 0x14, 1);
            if fast {
                w32(LIFCR, 0x3D << 16);
                w32(TIM8 + 0x2C, FAST_T - 1);
                w32(TIM8 + 0x34, 1);
                w32(TIM1 + 0x38, FAST_C2);
                w32(TIM1 + 0x18, 6 << 12);
                w32(TIM1 + 0x20, 1 << 12 | 1 << 4);
            }
            // The ADC clock's pin (PC6) a step slower at 100 MS/s.
            modify32(GPIOC + 0x08, 3 << 12, if fast { 2 } else { 3 } << 12);
            w32(TIM8 + 0x0C, 0);
            w32(S4 + 0x08, GPIOB_IDR);
            // Roll from 200 ms/div (TB_ROLL) when Roll is on, except in Single,
            // which captures a full linear record like the stock Single mode.
            self.rolling = self.roll_ok();
            if self.rolling {
                // The roll columns (pk_drain): a screen's samples each.
                let w = wv();
                (w.per, w.racc, w.rn) = (((self.screen / COLS).max(1)) as u32, (u16::MAX, 0), 0);
                (*core::ptr::addr_of_mut!(ROLL_COLS)).fill((u16::MAX, u16::MAX));
            }
            // BUF is about to be overwritten: the previous stored record is gone
            // until this acquisition completes (or is snapshotted in stop()).
            self.stored_valid = false;
            // Comparator trigger: circular record over CAP, frozen in hardware
            // `hw_post` samples after the edge (hwtrig.rs), trimmed to `rec`.
            // Roll never triggers.
            // Pulse / runt (software, trigsoft.rs): one complete linear
            // record per frame.
            // GEN: the trigger is computed (edge only); the GEN trace needs
            // every record's phase, which a comparator stop does not give.
            let gen = self.gen_src() || self.gen_trace;
            let soft = self.s.ttype != 0 && !self.gen_src() && !self.ch2_src();
            let hw = self.hw.available() && !self.rolling && !soft && !gen && !self.ch2_on;
            // Software trigger at low rates: circular record searched while
            // it is written (stream_poll).
            let stream = !self.rolling && !hw && !soft && fs <= STREAM_FS;
            // A raw linear record starts k_lin samples early in DMA.pre: the
            // ADC's stale output (dlog::scope_stale_head) is not recorded,
            // the record's sample 0 is TIM1 period k_lin. The rings (and the
            // staging ring at <= PK_FS, sample 0 read >= 40 us after the
            // start) keep every sample.
            let ring = pk || self.rolling || hw || stream;
            self.lin_pre = if ring { 0 } else { k_lin };
            let (len, circ) = if pk {
                (STG as u32, 1 << 8)
            } else if ring {
                (self.cap() as u32, 1 << 8)
            } else {
                ((self.rec + self.lin_pre) as u32, 0)
            };
            // Fast: each stream half of them, into its half of BUF.
            let len = if fast { len / 2 } else { len };
            let buf = if fast { raw_slot(true, 0) as u32 - self.lin_pre as u32 } else { buf - 2 * self.lin_pre as u32 };
            w32(S4 + 0x0C, buf);
            self.roll_written = 0;
            self.roll_last_wr = 0;
            self.stream = stream;
            self.st_scan = 0;
            self.st_idx = 0;
            self.st_armed = false;
            self.st_found = None;
            w32(S4 + 0x04, len);
            w32(S4, (6 << 25) | (3 << 16) | (1 << 13) | (1 << 11) | (1 << 10) | circ | 1);
            if fast {
                w32(S2 + 0x08, GPIOB_IDR);
                w32(S2 + 0x0C, buf + (FAST_B - FAST_A) as u32);
                w32(S2 + 0x04, len);
                w32(S2, (6 << 25) | (3 << 16) | (1 << 13) | (1 << 11) | (1 << 10) | circ | 1);
            }
            if hw {
                let code = self.trig_code() as f32;
                // Fast: a TIM1 period is two samples (hw_post is even).
                self.hw.prepare(psc, arr, self.hw_post() as u32 >> fast as u32, code, self.s.rising);
            }
            if !hold && !fast && arr != 3 {
                // Stream 3 reads the port on every ADC clock into LATCH, for
                // nothing: with the DMA as busy as at 50 MS/s a CPU access
                // no longer holds stream 4's reads up (the DMM channel's ISR
                // did, by up to 3 conversions). Requested 2 ticks from the
                // phase; at 0 and 1 the two streams meet.
                w32(TIM8 + 0x0C, 1 << 10);
                w32(TIM8 + 0x38, (ADC_PH.load(Relaxed) + 2) & 3);
                w32(S3 + 0x08, GPIOB_IDR);
                w32(S3 + 0x0C, core::ptr::addr_of!(LATCH) as u32);
                w32(S3 + 0x04, 2);
                w32(S3, (7 << 25) | (1 << 13) | (1 << 11) | (1 << 8) | 1);
            }
            rg().head = if pk { 0 } else if hw { self.head_hw() } else if stream { HEAD_STREAM } else { 0 };
            self.hw_mode = hw;
            self.quiet = (fs >= DMM_QUIET_FS && !self.rolling && !stream).then(crate::hy3131::exchanges);
            self.rec_base = 0;
            // TIM1's OC2REF (TRGO) starts TIM8: the same phase of the ADC
            // clock at the reads (CC4) in every record and at every rate, a
            // TIM1 period being whole ADC clocks. It rises as the second
            // period begins (50 MS/s) or at count 4 of the first.
            let ph = if fast {
                FAST_PH.load(Relaxed)
            } else {
                ADC_PH.load(Relaxed).wrapping_add(2).wrapping_sub(ccr4 * (psc + 1)) & 3
            };
            // (Fast: CC2 is stream 2's request, up as the second begins.)
            if !fast {
                let (ccr2, oc2m) = if arr == 3 {
                    (2, 6 << 12)
                } else if hold {
                    ((ADC_HOLD / (psc + 1)).max(2), 7 << 12)
                } else {
                    (4, 7 << 12)
                };
                w32(TIM1 + 0x38, ccr2);
                w32(TIM1 + 0x18, oc2m);
            }
            w32(TIM1 + 0x04, 5 << 4);
            w32(TIM8 + 0x14, 1);
            w32(TIM8 + 0x24, ph);
            w32(TIM8 + 0x10, 0);
            // Trigger mode, ITR0 = TIM1; `hold`: gated, OC2REF low = stopped.
            // A gate open for a whole number of ADC clocks: the count rests
            // at 0 (output high) in every period.
            w32(TIM8 + 0x08, if hold { 5 } else { 6 });
            r32(TIM8 + 0x08);
            r32(TIM8 + 0x08);
            if hold {
                w32(TIM8, 1);
                w32(TIM8 + 0x24, 0);
            } else if r32(TIM8) & 1 != 0 {
                w32(TIM8, 0); // a stale edge: wait for the real one
                w32(TIM8 + 0x24, ph);
            }
            // The requests on only now, the DMA waiting: one left from the
            // last record would be a sample before the first.
            w32(TIM1 + 0x10, 0);
            w32(TIM1 + 0x0C, 1 << 12 | (fast as u32) << 10);
            // The generator's time at the TIM1 start: sample n is taken at
            // CC4 of TIM1 period n + lin_pre, (ccr4 + (n + lin_pre) (arr + 1))
            // (psc + 1) ticks later (both timers on the 200 MHz clock). An interrupt
            // between the reading and the start: no phase for this record.
            let g = if gen && !self.wave { crate::gen::now() } else { None };
            w32(TIM1, 1);
            let d_en = r32(DWT_CYCCNT);
            while r32(DWT_CYCCNT).wrapping_sub(d_en) < 64 + 4 * psc {}
            if r32(TIM8) & 1 == 0 {
                w32(TIM8, 1);
                ADC_SW.store(ADC_SW.load(Relaxed) + 1, Relaxed);
            }
            // 100 MS/s: the CPU, the display's bus and the interrupts stand
            // still for a linear record (0.38 ms).
            if fast && hw {
                let pre = hwtrig::pre_for(self.rec_split().0, WIN) + rg().head + 8;
                // (Whole TIM1 periods from its start, and FAST_ARM cycles.)
                self.hw.arm_at(d_en.wrapping_add((pre as u32 / 2 + 1) * 2 * FAST_T + FAST_ARM));
                let (_, e, done) = hwtrig::HwTrig::quiet_wait(crate::clock::HCLK_HZ / 500);
                rg().quiet = (d_en, e, done);
            }
            if fast && !ring {
                let m = hwtrig::irq_off();
                let n = (self.rec + self.lin_pre + 8) as u32 * FAST_T;
                while r32(DWT_CYCCNT).wrapping_sub(d_en) < n {}
                hwtrig::irq_restore(m);
            }
            self.t_step = step as f32;
            let c0 = ccr4 * (psc + 1) + self.lin_pre as u32 * step;
            self.t_s0 = (!hw).then(|| d_en.wrapping_add(c0));
            self.gsync = g.and_then(|(gt, d)| {
                let dt = d_en.wrapping_sub(d);
                let (t, shape) = crate::gen::running()?;
                let (q, k) = crate::gen::loop_ticks(&t);
                let t0 = gt as f64 + dt as f64 + c0 as f64 - lag(fast) as f64;
                let sy = crate::gen::Sync { t0: crate::gen::wrap(t0, q as f64), s: step as f64, q: q as f64, k: k as f64, shape };
                (dt < 400).then_some((sy, crate::gen::epoch()))
            });
        }
        self.busy = true;
    }

    /// Samples before / after the trigger point an acquisition waits for:
    /// the screen's (hw_split), or in Single / DIGitize the record's, split
    /// at the trigger position: the whole raw ring above PK_FS; from
    /// 100 ms/div (packed / coded ring) `lin_len` (26 624 samples), at least
    /// the screen, so a Single takes as long as a running frame (1.1 s at
    /// 100 ms/div), as before the record grew.
    fn rec_split(&self) -> (usize, usize) {
        let (pre, post) = self.hw_split();
        if self.s.mode != TrigMode::Single && !self.one_shot {
            return (pre, post);
        }
        let fs = self.sample_rate() as usize;
        // The coded ring (edge trigger: a circular record) holds up to
        // cring::NB blocks of a compressible signal, PCAP samples of any:
        // the post part fits in PCAP with the screen's pre part, so the
        // trigger point stays in.
        let ring = rg().pk && self.s.ttype == 0;
        let top = if ring { (crate::cring::NB - 2) * crate::cring::BLK as usize } else { self.cap() - 64 - WIN };
        // A STOP's capture (stop_req): the screen + 0.5 s (its deadline
        // gives 0.5 s more to the trigger: poll_frame).
        let lim = if self.stop_req {
            self.screen + fs / 2
        } else if fs <= PK_FS as usize {
            lin_len(fs as u32)
        } else {
            usize::MAX
        };
        let n = top.min(lim).max(self.screen);
        let p = n * self.s.hpos.clamp(0, COLS as i32) as usize / COLS;
        let q = if ring { (n - p).min(PCAP - 64 - WIN - pre) } else { n - p };
        (p.max(pre), q.max(post))
    }

    /// DWT count of the stored record's BUF[0] and DWT cycles per sample
    /// (the DMM CH2's alignment); None without a stored record, or for a
    /// comparator record (its stop instant is not known) or the wave view.
    pub fn rec_time(&self) -> Option<(u32, f32)> {
        if self.stored_valid && !self.wave { self.stored_t0.map(|t| (t, self.t_step)) } else { None }
    }

    /// Roll (live): DWT count at the end of the newest column and DWT
    /// cycles per column of the last roll frame.
    pub fn roll_time(&self) -> Option<(u32, f32)> {
        if !self.rolling || self.wave {
            return None;
        }
        let t = self.t_s0?;
        let per = (self.screen / COLS).max(1) as f32;
        Some((t.wrapping_add((self.roll_written as f64 * self.t_step as f64) as u64 as u32), per * self.t_step))
    }

    /// A stream record without the generator's phase (the reading at its
    /// start failed, or the generator was restarted since: a new epoch):
    /// read it now against the record's sample 0 (`t_s0`, the DWT of the
    /// TIM1 start + CC4), so a long Normal wait does not stay blind. `wr`
    /// (samples written) unwraps the 21 s DWT wrap. The samples before a
    /// generator restart get the new phase too (only later ones are
    /// searched; the GEN trace of that record is off by the restart).
    fn gen_resync(&mut self, wr: u64) {
        let Some(s0) = self.t_s0 else { return };
        let Some((t, shape)) = crate::gen::running() else { return };
        let ep = crate::gen::epoch();
        let Some((g, d)) = crate::gen::now() else { return };
        let (q, k) = crate::gen::loop_ticks(&t);
        let s = self.t_step as f64;
        let span = 4_294_967_296.0;
        let e0 = d.wrapping_sub(s0) as f64;
        let e = e0 + span * round_f64((wr as f64 * s - e0) / span);
        let t0 = g as f64 - e - gen_lag() as f64;
        let sy = crate::gen::Sync { t0: crate::gen::wrap(t0, q as f64), s, q: q as f64, k: k as f64, shape };
        self.gsync = Some((sy, ep));
    }

    /// The trigger source is the generator (MCX records only).
    fn gen_src(&self) -> bool {
        self.s.tsrc == TSRC_GEN && !self.wave
    }

    /// The trigger source is the DMM channel (MCX records with CH2 shown).
    fn ch2_src(&self) -> bool {
        self.s.tsrc == TSRC_CH2 && !self.wave && self.ch2_on
    }

    /// The trigger level on CH2's scale (SI): the trigger row read at the
    /// CH2 V/div and position (the right-edge T marker against the CH2
    /// trace).
    pub fn ch2_level(&self) -> f32 {
        let vd = crate::scope_ch2::store().scale().vdiv;
        (140 + self.ch2_pos as i32 - self.s.trig_row) as f32 * 4.0 * vd / 141.0
    }

    /// TRIG:LEV with source DMM: the trigger row of level `v` on CH2's
    /// scale (the inverse of `ch2_level`, rounded to a row, clamped to the
    /// marker rows -10..290).
    pub fn ch2_level_row(&self, v: f32) -> i32 {
        let vd = crate::scope_ch2::store().scale().vdiv;
        let r = 140.0 + self.ch2_pos as f32 - 141.0 * v / (4.0 * vd);
        if r.is_finite() { (if r >= 0.0 { r + 0.5 } else { r - 0.5 }).clamp(-10.0, 290.0) as i32 } else { self.s.trig_row }
    }

    /// CH2 trigger: the first sample index (absolute, of the acquisition in
    /// flight) in [n0, n1) at CH2's crossing of `ch2_level`, and the index
    /// up to which CH2's samples have been searched (its store lags the
    /// acquisition by the stream's latency).
    #[inline(never)] // one copy for finish and stream_poll
    fn ch2_next(&self, n0: u64, n1: u64) -> (Option<u64>, u64) {
        // Nothing to search yet (the stream's scan floor, the pre-trigger
        // part, is ahead of the samples taken just after a start).
        let Some(s0) = self.t_s0.filter(|_| n0 < n1) else { return (None, n0) };
        // Integer maths (no soft-float f64 in region B): the sample period
        // is a whole number of DWT cycles ((PSC+1)(ARR+1)), sample times
        // wrap with the 32-bit counter.
        let s = (self.t_step as u32).max(1);
        let t = |n: u64| s0.wrapping_add((n as u32).wrapping_mul(s));
        let (t0, t1) = (t(n0), t(n1));
        let (hit, upto) = crate::scope_ch2::store().crossing(t0, t1, self.ch2_level(), self.s.rising);
        let idx = |d: u32| n0 + ((d.wrapping_sub(t0) as i32).max(0) as u32 / s) as u64;
        // (min / max, not `clamp`: its min > max panic is a HardFault here.)
        (hit.map(idx).filter(|&n| n < n1), idx(upto).min(n1))
    }

    /// The generator against the record in flight, when still valid.
    fn gen_live(&self) -> Option<crate::gen::Sync> {
        self.gsync.filter(|g| g.1 == crate::gen::epoch()).map(|g| g.0)
    }

    /// GEN trigger: the first sample index (absolute, of the acquisition
    /// in flight) >= `n0` at the generator's crossing of the trigger level
    /// in the edge's direction. None: no phase, or the level is outside the
    /// generator's swing.
    fn gen_next(&self, n0: u64) -> Option<u64> {
        let g = self.gen_live()?;
        let ph = g.shape.crossing(self.trig_volts(), self.s.rising)?;
        Some(g.next(n0, ph))
    }

    /// The generator against the stored record (BUF[0] = sample 0), for
    /// the GEN trace; None without one.
    pub fn gen_sync(&self) -> Option<crate::gen::Sync> {
        if self.stored_valid { self.stored_gen } else { None }
    }

    /// GEN trigger, linear record (fs > STREAM_FS): its trigger window
    /// (CAP - screen samples) can be shorter than a generator period, so
    /// the record starts at the generator's phase that puts a crossing in
    /// the window's middle: true = start now (after at most `GEN_SPIN` of
    /// busy-wait), false = not this pass. Auto past its timeout, no
    /// generator, a level outside its swing: start at once (untriggered).
    fn gen_ready(&mut self, now: u64) -> bool {
        let fs = tb_fs(self.s.tb);
        if !self.gen_src() || fs <= STREAM_FS || self.roll_ok() {
            return true;
        }
        if self.deadline == 0 {
            self.deadline = now + self.auto_timeout();
        }
        if self.s.mode == TrigMode::Auto && now >= self.deadline {
            return true;
        }
        let Some((t, shape)) = crate::gen::running() else { return true };
        let Some(ph) = shape.crossing(self.trig_volts(), self.s.rising) else { return true };
        let (q, k) = crate::gen::loop_ticks(&t);
        let period = q as f64 / k as f64;
        let (psc, _, ccr4, step) = hw_row(fs);
        let ps = psc as f64 + 1.0;
        let s = step as f64;
        let (pre, _) = self.hw_split();
        let win = (self.rec - self.screen) as f64;
        if period <= 0.8 * win * s {
            return true;
        }
        let Some((g, d)) = crate::gen::now() else { return false };
        let x = (g as f64 - lag(fs == FAST_FS) as f64) * k as f64 / q as f64;
        let to_next = crate::gen::wrap(ph as f64 - x, 1.0) * period;
        let lead = (pre as f64 + win / 2.0) * s + ccr4 as f64 * ps;
        let wait = crate::gen::wrap(to_next - lead, period);
        if wait > GEN_SPIN as f64 {
            return false;
        }
        let wait = wait as u32;
        while unsafe { r32(DWT_CYCCNT) }.wrapping_sub(d) < wait {}
        true
    }

    /// Screen samples left / right of the trigger point (hpos column).
    fn hw_split(&self) -> (usize, usize) {
        let pre = self.screen * self.s.hpos.clamp(0, COLS as i32) as usize / COLS;
        (pre, self.screen - pre)
    }

    /// Comparator record: post-trigger samples, counted in hardware from the
    /// PA15 edge (TIM2 CCR2). As the stock (post = len - pre - trig_delay,
    /// `scope_gen_ui_v2_6.h` "Pre-trigger part"): arming waits for the
    /// pre-trigger part (`pre_for` of rec_split's pre part), so a post count
    /// of `rec - pre_for` makes every triggered record `rec` samples long
    /// (the software linear record's length, `lin_len`, or a Single /
    /// DIGitize's rec_split record) with the edge `pre_for` samples from its
    /// start; never less than `post_for` of rec_split's post part. Before,
    /// the post count was only the screen part right of the trigger plus
    /// the search slack (`post_for`), and the record was what had been
    /// written by the stop: 25.8 K at slow rates, 26..37 K at 1 ms/div
    /// (device 2026-10-31).
    fn hw_post(&self) -> usize {
        let (pre, post) = self.rec_split();
        hwtrig::post_rec(self.rec, pre, post, WIN) as usize & !(rg().fast as usize)
    }

    /// Keep the newest samples of a comparator record's span (first slot,
    /// count) up to its designed length, `pre_for` + `hw_post` (= `rec`
    /// while running; a Single / DIGitize / STOP capture whose post part is
    /// `post_for`'s floor is `rec` + 832); more were written when a late
    /// edge wrapped the ring. A coded-ring STOP capture keeps all of it.
    fn hw_trim(&self, (off, len): (usize, usize)) -> (usize, usize) {
        if rg().lost {
            return (0, 0);
        }
        if rg().pk && self.stop_req {
            return (off, len);
        }
        let n = (hwtrig::pre_for(self.rec_split().0, WIN) + self.hw_post()).min(len);
        let off = if rg().pk { off + (len - n) } else { (off + (len - n)) % self.cap() };
        (off, n)
    }

    /// The ring position has not moved since the last poll. At the fast rates
    /// it is read again 1 us (over two samples) later: the ring may have gone
    /// round exactly once.
    fn hw_still(&mut self, wr: usize) -> bool {
        let same = wr == self.hw_wr;
        self.hw_wr = wr;
        if same && self.quiet.is_some() {
            crate::clock::delay_us(1);
            return self.raw_wr() == wr;
        }
        same
    }

    /// Hardware-trigger acquisition in flight: arm after the pre-trigger part,
    /// then wait for TIM2 to gate TIM1 off (Done) or for the Auto timeout.
    fn hw_poll(&mut self, now: u64) -> Option<Frame<'static>> {
        if rg().fast && self.hw.is_armed() && !rg().quiet.2 {
            // 100 MS/s: as `start`, 2 ms at a time (Single, and Normal 50 ms
            // after the last edge: 20 ms, so that the edge seldom falls
            // between two silences). At the deadline the whole ring is
            // taken again in silence first.
            let end = now >= self.deadline;
            let rare = match self.s.mode {
                TrigMode::Auto => false,
                TrigMode::Normal => (now as u32).wrapping_sub(FAST_EDGE.load(Relaxed)) > 50,
                TrigMode::Single => true,
            };
            let max = crate::clock::HCLK_HZ / if rare { 50 } else { 500 };
            rg().quiet = hwtrig::HwTrig::quiet_wait(if end { FAST_CAP as u32 * FAST_T + 1000 } else { max });
            if end && !rg().quiet.2 {
                // Stop here: the accesses below would hold the last reads up.
                unsafe { w32(TIM1, 0) };
                rg().cut = true;
            }
        }
        let Some((wr, wrapped)) = self.pos(now) else {
            self.halt();
            return None;
        };
        // The timers are left alone while the DMA writes (hwtrig `status`): a
        // record that ended stands still. Before that only the deadline of a
        // whole record needs to know whether the edge came.
        let need = rg().head + TAIL + if self.stop_req { self.screen } else { self.rec };
        // (`cut`: the sampling has stopped, a whole ring of it.)
        let due = rg().cut || now >= self.deadline && (wrapped || wr >= need);
        let st = if !self.hw.is_armed() || self.hw_still(wr) {
            self.hw.status()
        } else if !due {
            return None;
        } else if self.hw.fired() {
            Status::Fired
        } else {
            Status::Armed
        };
        // Health: nothing written 100 ms after the start means the TIM1 gate
        // is stuck: give up on the comparator for good (a hardware fault, not
        // a signal condition; DBG:HWTRIG:ENABLE 1 retries), the software
        // path restarts.
        if wr == 0 && !wrapped && now >= self.hw_t0 + 100 {
            self.halt();
            self.hw.set_enabled(false);
            return None;
        }
        // Cut with the edge in, its post part not: TIM2 counted on without
        // samples, the edge is looked for in the record.
        let st = if rg().cut && st == Status::Done { Status::Fired } else { st };
        let (pre, post) = self.hw_split();
        match st {
            Status::Off => None,
            Status::Prepared => {
                if wrapped || wr >= hwtrig::pre_for(self.rec_split().0, WIN) + rg().head {
                    self.hw.arm();
                }
                None
            }
            Status::Armed | Status::Fired => {
                // Timeout without an edge (Auto: the stock timeout; Normal /
                // Single: the same period, as a comparator health check): stop
                // and look for a crossing in software. One found while the
                // comparator stayed quiet is a miss (no comparator on this
                // board, or the level map is off); three in a row hand the
                // scope back to the software trigger (hwtrig::note_miss).
                // A STOP's capture (stop_req) at its deadline: also with the
                // post part still running (Fired), the trigger kept if a
                // screen around it is in. Else the timeout waits for a whole
                // record (`rec` samples, as a triggered one).
                if (st != Status::Armed && !self.stop_req && !rg().cut) || !due {
                    return None;
                }
                // Re-read after the stop: the DMA was still running above.
                let span = self.halt_span(now);
                let (off, len) = self.hw_trim(span);
                if len < self.screen {
                    self.stored_valid = false;
                    return None;
                }
                self.snapshot_mark(off, len, len - self.screen / 2, None, false);
                let data = self.rec_view();
                let found = if len - post > pre { self.find_trigger(data.sub(pre, len - post)).map(|i| i + pre) } else { None };
                if found.is_some() && st == Status::Armed {
                    self.hw.note_miss();
                }
                let start = match found {
                    Some(t) => t - pre,
                    // Auto: the newest screen, untriggered (stock TIM5 UIF
                    // "record done without trigger").
                    None if self.untrig_ok() => len - self.screen,
                    None => {
                        self.stored_valid = false;
                        // No edge at all: a new, longer wait. The search above
                        // takes about 12 ms, the comparator off. (With the
                        // old deadline every next record ended as soon as it
                        // was full: 4 of 36 edges at 1 Hz taken.) Not a round
                        // time: a 1 Hz signal would meet the search again
                        // and again.
                        self.deadline = now + self.auto_timeout().max(1373);
                        return None;
                    }
                };
                self.stored_trig = found;
                self.stored_anchor = start + pre;
                self.emit(start, found)
            }
            Status::Done => {
                let span = self.halt_span(now);
                let (off, len) = self.hw_trim(span);
                // 100 MS/s, the edge late: the samples before it are from
                // before the silence. Taken again when another edge will
                // come soon, at most 20 times in a row: not in Single, nor in
                // Normal more than 50 ms after the last edge.
                let (qb, qe, _) = rg().quiet;
                let soon = match self.s.mode {
                    TrigMode::Auto => true,
                    TrigMode::Normal => (now as u32).wrapping_sub(FAST_EDGE.load(Relaxed)) <= 50,
                    TrigMode::Single => false,
                };
                FAST_EDGE.store(now as u32, Relaxed);
                if rg().fast && soon && qe.wrapping_sub(qb) < (len as u32 + 16) * FAST_T {
                    let k = FAST_NOISY.load(Relaxed);
                    FAST_NOISY.store(k + 1, Relaxed);
                    if k < 20 {
                        self.stored_valid = false;
                        return None;
                    }
                }
                FAST_NOISY.store(0, Relaxed);
                let post_n = self.hw_post();
                if len < self.screen + WIN || len < post_n + pre {
                    // Cannot happen after `arm` (pre + post samples written),
                    // kept as a guard against a stale TCIF (and a packed
                    // staging overrun).
                    self.stored_valid = false;
                    return None;
                }
                // Hardware estimate: the edge is post_n samples before the
                // newest sample; the stock software search refines it.
                let th = len - post_n;
                let lo = th.saturating_sub(WIN / 2).max(pre);
                let hi = (th + WIN / 2).min(len - post);
                self.snapshot_mark(off, len, th, None, false);
                let data = self.rec_view();
                // The crossing nearest the estimate: at slow rates the window
                // spans several periods, and the first crossing in it was a
                // period early (device: delta -250 samples at 100 ms/div).
                let found = if lo < hi { self.find_trigger_near(data.sub(lo, hi), th - lo).map(|i| i + lo) } else { None };
                let t = match found {
                    Some(t) => {
                        self.hw.note_hit(t as i32 - th as i32);
                        t
                    }
                    None => {
                        // Fired, but no crossing near the estimate: the map
                        // is off. Auto shows the frame at the estimate;
                        // Normal / Single wait for the next one.
                        self.hw.note_miss();
                        if !self.untrig_ok() {
                            self.stored_valid = false;
                            return None;
                        }
                        th.clamp(pre, len - post)
                    }
                };
                self.stored_trig = found;
                self.stored_anchor = t;
                self.emit(t - pre, found)
            }
        }
    }

    /// Wire-free comparator calibration (hwtrig::calibrate) at range 6 / DC
    /// with the scope's own offset points; the current settings are restored
    /// (acquisition restarts from poll). Needs PC4 on and nothing on the MCX.
    #[inline(never)] // SCPI calibration (region B: link-native.x)
    pub fn hw_calibrate(&mut self, now: u64, clk: &mut crate::clock::Clock) -> Result<hwtrig::CalResult, hwtrig::CalError> {
        if !self.powered {
            return Err(hwtrig::CalError::NoComparator);
        }
        let saved = self.s;
        let mut s = saved;
        s.range = 6;
        s.ac = false;
        self.apply(s, now);
        // Relay settle (PC13 changes when coming from r0..4) + rail.
        clk.delay_ms(250);
        let r = self.hw.calibrate(6, None);
        self.apply(saved, now);
        r
    }

    pub fn sample_rate(&self) -> u32 {
        if self.wave { wave_real_fs(wv().fs) } else { tb_fs(self.s.tb) }
    }

    /// Zoom anchor of the stored record (sample index at the screen centre),
    /// None while running or without a stored record. Taken at touch-down so
    /// a pan is relative to it (`pan_from`).
    pub fn anchor(&self) -> Option<f32> {
        if self.s.run || !self.stored_valid || self.stored_len < 2 {
            return None;
        }
        Some(if self.stored_roll {
            // Roll record: newest sample at the right edge.
            (self.stored_len as u64).saturating_sub(self.zoom_screen(self.s.tb) / 2) as f32
        } else {
            self.stored_anchor as f32 + self.stored_frac
        })
    }

    /// Stopped: show the stored record panned by `cols` screen columns from
    /// anchor `a0` (positive = the trace follows the finger to the right, so
    /// earlier samples come into view); re-rendered on the next poll.
    pub fn pan_from(&mut self, a0: f32, cols: i32) {
        if self.anchor().is_none() {
            return;
        }
        let per = self.zoom_screen(self.s.tb) as i64;
        let len = self.stored_len as i64;
        let x = a0 - cols as f32 * per as f32 / COLS as f32;
        let a = x as i64;
        // Clamped where the window stops (zoom_frame: start = anchor -
        // per / 2, at most len - per), so a pan back from an end moves at once.
        let (lo, hi) = if per <= len { (per / 2, len - per + per / 2) } else { (0, len - 1) };
        self.stored_anchor = a.clamp(lo, hi) as usize;
        self.stored_frac = if x >= 0.0 && (lo..hi).contains(&a) { x - a as f32 } else { 0.0 };
        self.stored_roll = false;
        self.zoom_pending = true;
    }

    /// The stored record (10-bit codes, oldest first), empty without one.
    /// Every frame `poll` returns is a window of it (or, zoomed out past
    /// it, the whole of it), valid until the next acquisition starts (the
    /// next `poll` while running).
    pub fn record(&self) -> Codes {
        if !self.stored_valid || self.stored_len < 2 {
            return Codes::EMPTY;
        }
        self.rec_view()
    }

    /// Stopped: centre the stored record on its trigger point (UF-09
    /// double tap); re-rendered on the next poll.
    pub fn centre_stored(&mut self) {
        if !self.s.run && self.stored_valid {
            if let Some(t) = self.stored_trig {
                self.stored_anchor = t.min(self.stored_len.saturating_sub(1));
                self.stored_frac = -self.stored_d;
                self.stored_roll = false;
                self.zoom_pending = true;
            }
        }
    }

    /// The stored record's sample rate, time-zero index (the trigger point,
    /// else the sample at the screen centre) and whether it triggered.
    pub fn record_info(&self) -> (u32, usize, bool) {
        let t0 = self.stored_trig.unwrap_or(if self.stored_roll { self.stored_len.saturating_sub(1) } else { self.stored_anchor });
        (self.stored_fs, t0, self.stored_trig.is_some())
    }

    /// The timebase (TB index) the stored record was captured at.
    pub fn record_tb(&self) -> usize {
        self.stored_tb as usize
    }

    /// Drag preview: take the position settings (CH1 position, trigger level
    /// row, trigger position) into `s` without touching the hardware or the
    /// acquisition in flight (same clamps as `apply`); the caller applies them
    /// once when the drag ends (../docs/history/scope-lag-fixes.md fix A). Labels and
    /// markers that read `s` follow at once.
    pub fn preview(&mut self, s: Settings) {
        let mut n = self.s;
        n.trig_row = s.trig_row.clamp(-10, 290);
        n.runt_row = s.runt_row.clamp(-10, 290);
        n.pos = s.pos.clamp(-392, 392);
        n.hpos = s.hpos.clamp(0, COLS as i32);
        self.sync_levels(&mut n);
        self.s = n;
    }

    /// The stored record must stay as it is (scope CSV being written, a
    /// host reading it): RUN does not restart the acquisition.
    pub fn held(&self) -> bool {
        self.hold || self.host_read
    }

    /// Roll mode applies to the next acquisition: Roll on, a roll timebase,
    /// and no single record wanted (Single sweep, DIGitize), which captures
    /// a full linear record like the stock Single mode.
    fn roll_ok(&self) -> bool {
        self.roll && self.s.tb >= TB_ROLL && self.s.mode != TrigMode::Single && !self.one_shot
    }

    /// Roll display active (running, timebase in the roll range).
    pub fn rolling(&self) -> bool {
        self.s.run && self.roll_ok()
    }

    /// Record bar (stock 2.3, FUN_0802d1c6) while stopped: the stored
    /// record's extent in screen widths relative to the shown window (0..1 =
    /// the screen: start = -(window start) / window, end = (record length -
    /// window start) / window; "[" drawn when 0 <= start < 1, "]" when end <=
    /// 1); (0, 1) while running or without a record.
    pub fn record_frac(&self) -> (f32, f32) {
        if self.s.run || !self.stored_valid || self.stored_len < 2 {
            return (0.0, 1.0);
        }
        let len = self.stored_len as f32;
        let want = self.zoom_screen(self.s.tb) as f32;
        let w0 = if self.stored_roll {
            len - want
        } else if want <= len {
            (self.stored_anchor as f32 - (want / 2.0) as u32 as f32).clamp(0.0, len - want)
        } else {
            self.stored_anchor as f32 - (want / 2.0) as u32 as f32
        };
        (-w0 / want, (len - w0) / want)
    }

    /// Ask for one re-render of the stored record while stopped (a scope view
    /// was (re)drawn, or its trace cache was invalidated). No-op while running.
    pub fn refresh(&mut self) {
        if !self.s.run && self.stored_valid {
            self.zoom_pending = true;
        }
    }

    /// As `refresh`, but only when the screen shows a window of the stored
    /// record (new CH2 samples for it): not after a STOP mid-acquisition,
    /// whose frozen frame stays until a zoom / pan.
    pub fn refresh_shown(&mut self) {
        if !self.off_record {
            self.refresh();
        }
    }

    /// Settings the stored record was captured with (the scope CSV header).
    pub fn record_settings(&self) -> Settings {
        self.stored_s
    }

    /// The stored record's trigger level and runt level (volts / SI) and
    /// V/div at the probe tip / the jacks (the current probe, as `volts`).
    pub fn record_levels(&self) -> (f32, f32, f32) {
        let vd = if self.wave { self.stored_wvd } else { self.stored_vdiv * self.s.probe };
        (self.stored_tv, self.stored_rv, vd)
    }

    /// Fastest timebase usable now: stopped with a record, the fastest whose
    /// window still holds `ZOOM_MIN` samples of it (`zoom_floor`), else the
    /// range's minimum.
    pub fn tb_floor(&self) -> usize {
        let lo = if self.wave { WAVE_TB_MIN } else { TB_MIN };
        if self.s.run || !self.stored_valid || self.stored_fs == 0 {
            return lo;
        }
        zoom_floor(lo, self.stored_fs)
    }

    /// Poll: start / finish frames. Returns the visible window when ready.
    /// Tracks the run-state chip: a live frame sets T'D / AUTO (RUN in
    /// roll); Normal / Single fall back to WAIT when nothing triggered for a
    /// timeout plus a screen (stock Normal expiry: status WAIT).
    pub fn poll(&mut self, now: u64) -> Option<Frame<'static>> {
        self.poll_src(now, None)
    }

    /// `poll` with the wave source (source DMM: the record comes from
    /// `src`; None there = nothing new).
    pub fn poll_src(&mut self, now: u64, src: Option<&mut dyn WaveSource>) -> Option<Frame<'static>> {
        let live = self.s.run;
        let f = self.poll_frame(now, src);
        // DIGitize: the first record frame ends the run (as Single does on
        // its trigger; the frame is the stored record, the DMA is idle).
        if live && self.one_shot && f.as_ref().is_some_and(|fr| fr.cols.is_none() && fr.data.len() > 0) {
            self.one_shot = false;
            self.stop_req = false;
            self.s.run = false;
        }
        if live {
            match &f {
                Some(fr) => {
                    self.last_frame = now;
                    self.set_status(if fr.cols.is_some() { 3 } else if fr.trig.is_some() { 2 } else { 1 });
                }
                None => {
                    if self.status == 2 && self.s.mode != TrigMode::Auto {
                        let screen_ms = self.screen as u64 * 1000 / self.sample_rate().max(1) as u64;
                        if now >= self.last_frame + self.auto_timeout() + screen_ms {
                            self.set_status(0);
                        }
                    }
                }
            }
        }
        f
    }

    fn poll_frame(&mut self, now: u64, src: Option<&mut dyn WaveSource>) -> Option<Frame<'static>> {
        if self.lent {
            return None;
        }
        if !self.s.run {
            // Stopped: re-render the stored record (stock STOP "keeps redrawing
            // the stored record", §4) once per change (zoom_pending: a settings
            // change, or `refresh` from a view redraw). Nothing is recomputed
            // while nothing changes, whatever view is shown.
            if self.stored_valid && self.zoom_pending {
                self.zoom_pending = false;
                return self.zoom_frame();
            }
            return None;
        }
        if self.wave {
            return src.and_then(|s| self.wave_frame(now, s));
        }
        self.acquire(now)
    }

    /// The MCX acquisition (running, or a STOP's capture): start / finish
    /// records, the visible window when one is ready.
    fn acquire(&mut self, now: u64) -> Option<Frame<'static>> {
        if !self.powered || now < self.relay_until {
            return None;
        }
        self.requiet();
        if !self.busy {
            if self.hold_restart {
                return None;
            }
            if !self.gen_ready(now) {
                return None;
            }
            self.start();
            rg().t = now;
            self.hw_t0 = now;
            self.hw_wr = usize::MAX;
            self.st_poll = now;
            if self.deadline == 0 {
                // Auto: untriggered frame after the stock timeout. A STOP's
                // capture: the time of its record (rec_split) + 0.5 s, then
                // it ends with what is in (hw_poll / stream_poll): at most
                // the screen's time + 1 s after the STOP.
                // Single / DIGitize: the timeout counts from the end of
                // the pre-trigger part (0.5 s at 100 ms/div).
                let (p, q) = self.rec_split();
                let ms = |n: usize| (n as u32 * 1000 / self.sample_rate().max(1)) as u64;
                self.deadline = now
                    + if self.stop_req {
                        ms(p + q) + 500
                    } else if self.one_shot || self.s.mode == TrigMode::Single {
                        ms(p) + self.auto_timeout()
                    } else {
                        self.auto_timeout()
                    };
            }
            return None;
        }
        if self.rolling {
            return self.roll_poll(now);
        }
        if self.hw_mode {
            return self.hw_poll(now);
        }
        if self.stream {
            return self.stream_poll(now);
        }
        if rg().pk {
            if !self.pk_drain(now) {
                self.halt();
                return None;
            }
            if self.roll_written < self.rec as u64 {
                return None;
            }
        } else if self.raw_left() != 0 {
            return None;
        }
        self.halt();
        // The shown frame becomes the stored record (trigger + on-screen centre
        // remembered so a later zoom stays on this feature).
        let (start, trig) = self.finish(now)?;
        self.emit(start, trig)
    }

    /// Absolute number of samples written since start() into the circular
    /// record (as roll_poll: the ring position advanced since the last call).
    /// None: the packed staging ring overran (pk_drain).
    fn stream_wr(&mut self, now: u64) -> Option<u64> {
        if rg().pk {
            return self.pk_drain(now).then_some(self.roll_written);
        }
        let wr = self.raw_wr();
        let d = (wr + CAP - self.roll_last_wr) % CAP;
        self.roll_written += d as u64;
        self.roll_last_wr = wr;
        Some(self.roll_written)
    }

    /// Continuous software trigger (fs <= STREAM_FS; the stock's comparator
    /// waits for the edge, this scans every sample as it arrives): the
    /// find_trigger rule with its hysteresis state carried across polls, over
    /// the samples whose pre-trigger part is still in the ring; once a
    /// crossing is found, wait (spin at most STREAM_SPIN_US) until the
    /// post-trigger part is written, stop, linearise. Auto: the newest
    /// screen, untriggered, after the timeout.
    fn stream_poll(&mut self, now: u64) -> Option<Frame<'static>> {
        let fs = self.sample_rate() as u64;
        // A gap between two polls longer than the ring: the modulo count in
        // stream_wr cannot see it, and the samples are gone anyway. Restart
        // the search at the write position.
        let cap = self.cap();
        let lost = now.saturating_sub(self.st_poll) * fs / 1000 + 64 >= cap as u64;
        self.st_poll = now;
        let Some(wr) = self.stream_wr(now) else {
            self.halt();
            return None;
        };
        if lost {
            self.st_found = None;
            self.st_armed = false;
            self.st_scan = wr;
            self.st_idx = (wr % cap as u64) as usize;
        }
        let (pre, _) = self.hw_split();
        if self.st_found.is_none() {
            // Oldest crossing whose pre-trigger part survives until the stop
            // (64 samples of margin for the stop itself).
            let floor = (wr + pre as u64 + 64).saturating_sub(cap as u64).max((self.rec_split().0 + rg().head) as u64);
            if self.st_scan < floor {
                self.st_scan = floor;
                self.st_idx = (floor % cap as u64) as usize;
                self.st_armed = false;
            }
            if self.gen_src() {
                // Computed, not searched: the next crossing at or after the
                // scan position, once it has been sampled.
                // (The scan below then starts at `wr`: nothing to scan.)
                if self.gen_live().is_none() {
                    self.gen_resync(wr);
                }
                if let Some(t) = self.gen_next(self.st_scan).filter(|&t| t < wr) {
                    self.st_found = Some(t);
                }
            }
            if self.ch2_src() {
                // CH2's samples up to its store's newest one; the rest at
                // the next poll (no CH1 scan).
                let (hit, upto) = self.ch2_next(self.st_scan, wr);
                self.st_found = hit;
                self.st_scan = hit.unwrap_or(upto).max(self.st_scan);
                self.st_idx = (self.st_scan % cap as u64) as usize;
            }
            let l = self.trig_code();
            let rising = self.s.rising;
            let (mut i, mut armed, mut n) = (self.st_idx, self.st_armed, if self.gen_src() || self.ch2_src() { wr } else { self.st_scan });
            let keep = self.ch2_src();
            while n < wr {
                let v = ring_at(i, n) as i32;
                let hit = if rising {
                    if v < l - 2 {
                        armed = true;
                        false
                    } else {
                        armed && v > l
                    }
                } else if v > l + 2 {
                    armed = true;
                    false
                } else {
                    armed && v < l
                };
                if hit {
                    self.st_found = Some(n);
                }
                n += 1;
                i += 1;
                if i == cap {
                    i = 0;
                }
                if hit {
                    break;
                }
            }
            if !keep {
                (self.st_idx, self.st_armed, self.st_scan) = (i, armed, n);
            }
        }
        let Some(t) = self.st_found else {
            if self.untrig_ok() && now >= self.deadline && wr >= (self.screen + rg().head) as u64 {
                return self.stream_emit(now, None);
            }
            return None;
        };
        // A STOP's capture past its deadline: the screen's post part only.
        let need = t + if self.stop_req && now >= self.deadline { self.hw_split().1 } else { self.rec_split().1 } as u64;
        if wr < need {
            if (need - wr) * 1_000_000 / fs > STREAM_SPIN_US {
                return None;
            }
            // Bounded (a stalled DMA must not hang the loop): ~10 cycles per
            // pass, 200 MHz -> far beyond STREAM_SPIN_US.
            let mut k = 0u32;
            loop {
                match self.stream_wr(now) {
                    Some(w) if w >= need => break,
                    None => {
                        self.halt();
                        return None;
                    }
                    _ => {}
                }
                k += 1;
                if k > 400_000 {
                    return None;
                }
            }
        }
        self.stream_emit(now, Some(t))
    }

    /// Stop the stream, linearise the ring (oldest sample first) and emit the
    /// screen around absolute crossing `t` (None: the newest screen).
    fn stream_emit(&mut self, now: u64, t: Option<u64>) -> Option<Frame<'static>> {
        self.halt();
        let Some(wr) = self.stream_wr(now) else { return None };
        let cap = self.cap();
        let (mut off, mut len) = self.span(wr >= cap as u64, self.roll_last_wr);
        // Coded ring, Single / DIGitize: the record is rec_split's pre part
        // before the trigger (the ring keeps more after a long wait), as
        // hw_trim; a STOP's capture keeps all.
        if let (Some(t), true) = (t, rg().pk && !self.stop_req && (self.s.mode == TrigMode::Single || self.one_shot)) {
            let d = (len as u64).saturating_sub(wr.saturating_sub(t) + self.rec_split().0 as u64) as usize;
            off += d;
            len -= d;
        }
        if len < self.screen {
            self.stored_valid = false;
            return None;
        }
        let base = wr - len as u64;
        self.rec_base = base;
        let (pre, post) = self.hw_split();
        let start = match t {
            Some(t) if t >= base + pre as u64 && t + post as u64 <= wr => (t - base) as usize - pre,
            // Pre-trigger part overwritten (the stop came too late): restart.
            Some(_) => {
                self.stored_valid = false;
                return None;
            }
            None => len - self.screen,
        };
        let trig = t.map(|_| start + pre);
        self.snapshot_mark(off, len, start + self.screen / 2, trig, false);
        self.emit(start, trig)
    }

    /// Roll (packed ring: TB_ROLL's rate is below PK_FS): every 100 ms,
    /// min/max of 400 columns over the latest screen.
    fn roll_poll(&mut self, now: u64) -> Option<Frame<'static>> {
        if !self.pk_drain(now) {
            self.halt();
            return None;
        }
        if now < self.roll_next {
            return None;
        }
        self.roll_next = now + 100;
        // The columns pk_drain keeps.
        self.cols_frame(self.sample_rate())
    }

    /// Samples of the stored record that fill the 400 px screen at timebase
    /// `tb`, using the sample rate the record was captured at. Equivalent to the
    /// stock stored-record re-render (§3): the s/div changes while fs is fixed,
    /// so the window = screen(tb) * stored_fs / fs(tb) (integer, no f32).
    /// Saturates at u32::MAX samples (zooming a 50 MS/s record out to 50 s/div
    /// asks for ~2.5e10); zoom_frame works in u64 with any value.
    fn zoom_screen(&self, tb: usize) -> u64 {
        tb_span(tb, self.stored_fs).clamp(2, u32::MAX as u64)
    }

    /// Re-render a window of the stored record at the current timebase, anchored
    /// on the feature that was on screen when acquisition stopped (a roll record
    /// on its newest sample at the right edge, as it was displayed).
    fn zoom_frame(&mut self) -> Option<Frame<'static>> {
        if !self.stored_valid || self.stored_len < 2 || self.stored_fs == 0 {
            return None;
        }
        self.off_record = false;
        let len = self.stored_len;
        let want = self.zoom_screen(self.s.tb);
        if want <= len as u64 {
            let want = want as usize;
            let start = if self.stored_roll {
                len - want
            } else {
                self.stored_anchor.saturating_sub(want / 2).min(len - want)
            };
            let trig = self.stored_trig.and_then(|t| t.checked_sub(start).filter(|_| t < start + want));
            // The screen's centre is start + want / 2 + shift, in full.
            let shift = if self.stored_roll { 0.0 } else { self.stored_frac - 0.5 * (want & 1) as f32 };
            self.seq = self.seq.wrapping_add(1);
            return Some(Frame { data: self.rec_view().sub(start, start + want), cols: None, trig, fs: self.stored_fs, shift, seq: self.seq });
        }
        // The screen spans more time than was captured: draw the record at its
        // true scale as per-column min/max (the roll-frame format) with empty
        // columns where there is no data, instead of stretching it to 400 px.
        // f32 column edges: exact up to 2^24 samples, and beyond that a column
        // spans >= 40 K samples (> the whole record), so rounding is invisible.
        let step = want as f32 / COLS as f32;
        let w0 = if self.stored_roll { len as f32 - want as f32 } else { self.stored_anchor as f32 - (want / 2) as f32 };
        let rec = self.rec_view();
        let cols = unsafe { &mut *core::ptr::addr_of_mut!(ROLL_COLS) };
        for (i, c) in cols.iter_mut().enumerate() {
            let af = w0 + i as f32 * step;
            let bf = af + step;
            *c = (u16::MAX, u16::MAX);
            if bf <= 0.0 || af >= len as f32 {
                continue; // no data in this column
            }
            // A negative left edge saturates to 0 in the cast.
            let a = af as usize;
            let b = (bf as usize).max(a + 1).min(len);
            *c = rec.min_max(a, b);
        }
        self.cols_frame(self.stored_fs)
    }

    /// As find_trigger, but the crossing closest to index `near` (the
    /// comparator's estimate) instead of the first one.
    fn find_trigger_near(&self, d: Codes, near: usize) -> Option<usize> {
        let mut best: Option<usize> = None;
        let mut from = 0;
        while from < d.len() {
            let Some(i) = self.find_trigger(d.sub(from, d.len())).map(|i| i + from) else { break };
            if best.is_some_and(|b| b.abs_diff(near) <= i.abs_diff(near)) {
                break; // crossings only get farther from here on
            }
            best = Some(i);
            from = i + 1;
        }
        best
    }

    /// Stock software trigger: beyond the hysteresis band (code -+ 2) on the
    /// far side, then the first sample across the level.
    fn find_trigger(&self, d: Codes) -> Option<usize> {
        let l = self.trig_code();
        let mut armed = false;
        for i in 0..d.len() {
            let v = d.at(i) as i32;
            if self.s.rising {
                if v < l - 2 {
                    armed = true;
                } else if armed && v > l {
                    return Some(i);
                }
            } else if v > l + 2 {
                armed = true;
            } else if armed && v < l {
                return Some(i);
            }
        }
        None
    }
}

// ------------------------------------------------------- source DMM (wave)
//
// The wave view (docs/dmm-input-scope-feasibility.md 5.2, TODO (A)): the
// record is the HY3131 AD2 stream of the DMM's AC row, drained every poll
// from the logger ring into BUF as a continuous circular record (10-bit
// codes, trigsoft::ad2_code10), so the pre-trigger history is always there
// and nothing is lost between frames (the ring holds 2048 samples, 213 ms
// at 9600 S/s, against main-loop passes of <= 25 ms). The trigger is
// detected per sample in the stream ISR (trigsoft::Stream, the same edge /
// pulse / runt rules as the MCX software search) and reported as sample
// indices: no dead time. Frames are linear windows of BUF (rotated so the
// oldest sample is at 0), so the renderer, the measurements, the stored
// record (STOP, zoom, CSV) and roll work as for the MCX record.
impl Scope {
    /// Source DMM on (the MCX acquisition stops; its settings are kept for
    /// `wave_exit`); the wave view's own settings come back.
    pub fn wave_enter(&mut self, sc: WaveScale, now: u64) {
        if self.wave {
            self.wave_scale(sc);
            return;
        }
        self.halt();
        self.levels_reset(); // the wave view's own rows, at its scale
        let ws = wv().s;
        *wv() = Wave::NEW;
        wv().s = ws;
        wv().mcx = self.s;
        self.stored_valid = false;
        self.wave = true;
        wv().sc = sc;
        wv().fs = 0; // apply: restart at the timebase's rate
        let mut s = ws;
        s.run = true;
        s.range = wv().mcx.range;
        self.apply(s, now);
    }

    /// Back to the MCX source with its settings (the stored wave record is
    /// dropped: BUF belongs to the MCX acquisition again).
    pub fn wave_exit(&mut self, now: u64) {
        if !self.wave {
            return;
        }
        self.halt();
        wv().s = self.s;
        self.wave = false;
        self.levels_reset(); // the MCX rows, at the MCX scale
        self.stored_valid = false;
        self.hold = false;
        let m = wv().mcx;
        self.apply(m, now);
    }

    pub fn wave_on(&self) -> bool {
        self.wave
    }

    /// Start (or restart at another rate) the decoder's frame log stream
    /// (app_log.rs): BUF is lent (the stored record is gone), the DMA
    /// fills its first LOG_RING samples circularly at the table rate at or
    /// above `fs` (at most LOG_FS_MAX). The front end stays as the scope
    /// set it. Returns the rate.
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_begin(&mut self, fs: u32, now: u64) -> u32 {
        if !self.log {
            self.lend_buf();
            self.log = true;
        } else {
            self.halt();
        }
        let fs = fs.min(LOG_FS_MAX);
        self.log_fs = HW.iter().rev().find(|h| h.0 >= fs).map_or(LOG_FS_MAX, |h| h.0);
        self.log_run(now);
        self.log_fs
    }

    /// The log's DMA (again: after a halt, a settings change).
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    fn log_run(&mut self, now: u64) {
        let (_, psc, arr, ccr4) = *HW.iter().find(|h| h.0 == self.log_fs).unwrap_or(&HW[0]);
        rg().fast = false;
        unsafe {
            modify32(GPIOC + 0x08, 3 << 12, 3 << 12); // `start` at 100 MS/s: 2
            w32(LIFCR, 0x3D << 22);
            w32(HIFCR, 0x3D);
            w32(TIM8, 0);
            w32(TIM8 + 0x28, 0);
            w32(TIM8 + 0x2C, 3);
            w32(TIM8 + 0x34, 2);
            w32(TIM8 + 0x38, 0);
            w32(TIM8 + 0x18, 6 << 4);
            w32(TIM8 + 0x20, 1);
            w32(TIM8 + 0x44, 1 << 15);
            w32(TIM1, 0);
            w32(TIM1 + 0x28, psc);
            w32(TIM1 + 0x2C, arr);
            w32(TIM1 + 0x40, ccr4);
            w32(TIM1 + 0x1C, 6 << 12);
            w32(TIM1 + 0x20, 1 << 12);
            w32(TIM1 + 0x44, 1 << 15);
            w32(TIM1 + 0x0C, 1 << 12);
            w32(TIM1 + 0x14, 1);
            w32(TIM8 + 0x0C, 1 << 10);
            w32(S3 + 0x08, GPIOB_IDR);
            w32(S3 + 0x0C, core::ptr::addr_of!(LATCH) as u32);
            w32(S3 + 0x04, 2);
            w32(S3, (7 << 25) | (3 << 16) | (1 << 13) | (1 << 11) | (1 << 8) | 1);
            w32(S4 + 0x08, core::ptr::addr_of!(LATCH) as u32);
            w32(S4 + 0x0C, core::ptr::addr_of!(DMA.buf) as u32);
            w32(S4 + 0x04, LOG_RING as u32);
            w32(S4, (6 << 25) | (3 << 16) | (1 << 13) | (1 << 11) | (1 << 10) | (1 << 8) | 1);
            w32(TIM8, 1);
            w32(TIM1, 1);
        }
        self.log_live = true;
        LOG_LIVE.store(true, core::sync::atomic::Ordering::Relaxed);
        self.log_gen = self.log_gen.wrapping_add(1);
        self.log_wr = 0;
        self.log_last = 0;
        self.log_ms = now;
        self.log_cyc = unsafe { r32(0xE000_1004) };
    }

    /// Pause the log stream (the log's memory stays); `log_resume` goes on.
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_halt(&mut self) {
        if self.log_live {
            self.halt();
            self.log_live = false;
            LOG_LIVE.store(false, core::sync::atomic::Ordering::Relaxed);
        }
    }

    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_resume(&mut self, now: u64) {
        if self.log && !self.log_live {
            self.log_run(now);
        }
    }

    /// End the log: BUF back to the scope (the next poll starts an
    /// acquisition; no stored record, `rec_gen` moves on so nothing kept
    /// for the old one shows).
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_end(&mut self) {
        if !self.log {
            return;
        }
        self.halt();
        self.log = false;
        self.log_live = false;
        LOG_LIVE.store(false, core::sync::atomic::Ordering::Relaxed);
        self.stored_valid = false;
        self.rec_gen = self.rec_gen.wrapping_add(1);
        crate::cring::reset(false);
        self.return_buf();
    }

    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_on(&self) -> bool {
        self.log
    }

    /// The log stream: (samples written since its start, its generation,
    /// whole ring laps missed), None while paused. A new generation starts
    /// at sample 0.
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_poll(&mut self, now: u64) -> Option<(u64, u32, u32)> {
        if !self.log_live {
            return None;
        }
        if !self.powered || now < self.relay_until {
            // The rail / relays settle (the log started from another
            // view, a V/div change): the stream starts again after.
            self.log_settle = true;
            return None;
        }
        if self.log_settle {
            self.log_settle = false;
            self.log_run(now);
            return None;
        }
        let cyc = unsafe { r32(0xE000_1004) };
        let r = LOG_RING;
        let wr = (r - unsafe { r32(S4 + 0x04) } as usize % (r + 1)) % r;
        let d = ((wr + r - self.log_last) % r) as u64;
        // The ring position shows the advance modulo the ring: whole laps
        // from the time since the last poll, on the cycle counter (it wraps
        // after 21 s; beyond 10 s the ms clock).
        let exp = if now.saturating_sub(self.log_ms) < 10_000 {
            cyc.wrapping_sub(self.log_cyc) as u64 * self.log_fs as u64 / crate::clock::HCLK_HZ as u64
        } else {
            now.saturating_sub(self.log_ms) * self.log_fs as u64 / 1000
        };
        let laps = if exp > d + r as u64 / 2 { (exp - d + r as u64 / 2) / r as u64 } else { 0 };
        self.log_wr += d + laps * r as u64;
        self.log_last = wr;
        self.log_ms = now;
        self.log_cyc = cyc;
        Some((self.log_wr, self.log_gen, laps as u32))
    }

    /// The log's sample ring (sample n at n % LOG_RING) and its rate.
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_ring(&self) -> (&'static [u16], u32) {
        // SAFETY: main loop only; the DMA writes the ring, readers take
        // samples well behind its position (app_log.rs).
        (unsafe { &(&*core::ptr::addr_of!(DMA.buf))[..LOG_RING] }, self.log_fs)
    }

    /// The log's memory: BUF above the ring (bytes).
    #[cfg_attr(not(feature = "dec-log"), allow(dead_code))]
    pub fn log_mem(&self) -> (*mut u8, usize) {
        (unsafe { (core::ptr::addr_of_mut!(DMA.buf) as *mut u8).add(LOG_RING * 2) }, (CAP - LOG_RING) * 2)
    }

    /// Lend BUF to the inrush capture (src/app_inrush.rs): the MCX
    /// acquisition stops (its DMA writes BUF) and stays idle, the stored
    /// record is dropped, until `return_buf`. Not with the wave view on.
    pub fn lend_buf(&mut self) {
        self.halt();
        self.stored_valid = false;
        self.lent = true;
        // A decode of the record in flight is gone with it.
        self.hold_restart = false;
    }

    /// BUF while lent (the inrush ring / trace), else None.
    #[inline(always)]
    pub fn lent_buf(&self) -> Option<&'static mut [u16]> {
        // SAFETY: main loop only; while lent nothing else in scope.rs
        // touches BUF (poll_frame returns at once, no DMA runs).
        self.lent.then(|| unsafe { &mut (&mut *core::ptr::addr_of_mut!(DMA.buf))[..INRUSH_LEN] })
    }

    /// BUF back to the scope: the next poll starts an acquisition.
    pub fn return_buf(&mut self) {
        if self.lent {
            self.lent = false;
            self.busy = false;
            self.hold_restart = false;
        }
    }

    /// The settings to persist: the MCX ones while the wave view runs.
    pub fn mcx_settings(&self) -> Settings {
        if self.wave { wv().mcx } else { self.s }
    }

    pub fn wave_scale_now(&self) -> WaveScale {
        wv().sc
    }

    /// New DMM range / function scale: the record restarts (the app
    /// restarts the stream on the new row, then `wave_live`).
    pub fn wave_scale(&mut self, sc: WaveScale) {
        wv().sc = sc;
        self.levels_follow(); // the levels keep their SI value
        self.s.ac = sc.ac;
        wv().live = false;
        self.busy = false;
        // Stopped: the stored record stays (its own scale, `stored_ab`),
        // drawn at the new V/div.
        if self.s.run {
            self.stored_valid = false;
        }
    }

    /// A screen-only V/div step (`wave_steps`, the same DMM row): the codes
    /// keep their scale; the acquisition in flight restarts (`apply`: the
    /// trigger levels keep their SI value, their rows and codes follow), a
    /// stopped record is drawn again at the new V/div.
    pub fn wave_vdiv_set(&mut self, vdiv: f32, now: u64) {
        wv().sc.vdiv = vdiv;
        let s = self.s;
        self.apply(s, now);
        self.refresh();
    }

    /// The stream has to be (re)started at this rate (once).
    pub fn take_wave_restart(&mut self) -> Option<u32> {
        if self.wave && wv().restart {
            wv().restart = false;
            return Some(wv().sfs);
        }
        None
    }

    /// Stream rate the wave view wants (0 = none; peak detect: above the
    /// record's rate, `wave_stream_fs`).
    pub fn wave_fs(&self) -> u32 {
        if self.wave { wv().sfs } else { 0 }
    }

    /// The record bar's band text while the wave view runs: (Hz, peak
    /// detect); None outside it.
    pub fn wave_band(&self) -> Option<(u32, bool)> {
        self.wave.then(|| wave_band(wv().fs))
    }

    /// The stream was (re)started at `wave_fs` with a fresh ring (index 0).
    pub fn wave_live(&mut self) {
        let w = wv();
        // A new ring: every index (record, trigger) starts again at 0.
        (w.tot, w.slot0, w.first, w.dropped, w.seen, w.next_min) = (0, 0, 0, 0, 0, 0);
        (w.stot, w.pacc) = (0, (u16::MAX, 0, false));
        let long = self.long_rec();
        crate::cring::reset(wv().fs <= PK_FS && long);
        (w.pend, w.ready, w.gen) = (None, None, 0);
        w.stale = false;
        w.live = true;
        w.shown = None;
        self.busy = false;
        if self.s.run {
            self.stored_valid = false;
        }
    }

    /// The stream is not running (stopped behind the view's back).
    pub fn wave_dead(&mut self) {
        wv().live = false;
        self.busy = false;
    }

    /// Arm a wave acquisition: the record resynchronised when stale (the
    /// backlog thrown away), roll set up, the ISR trigger configured.
    fn wave_start(&mut self, now: u64, src: &mut dyn WaveSource) {
        self.gsync = None; // the DMM's clock: no generator phase

        if wv().stale {
            let n = src.drain(&mut |_| {});
            let w = wv();
            // A partial block goes on from here (its pair from the rest).
            w.stot += n as u64;
            w.pacc = (u16::MAX, 0, false);
            w.tot = rec_of(w.stot, w.blk);
            w.slot0 = w.tot;
            w.first = w.tot;
            crate::cring::reset(w.fs <= PK_FS && self.long_rec());
            w.dropped = src.dropped();
            w.stale = false;
            w.shown = None;
            self.stored_valid = false;
        }
        // The wave record is the packed ring, written by wave_drain.
        (rg().pk, rg().raw, rg().fast) = (true, false, false);
        self.rolling = self.roll_ok();
        let (pre, _) = self.hw_split();
        let w = wv();
        w.pend = None;
        w.ready = None;
        w.next_min = w.next_min.max(w.first + pre as u64);
        if self.rolling {
            // Samples per column from the timebase, not `screen`: that is
            // clamped to the record (CAP), so from 5 s/div (1200 S/s) every
            // slower timebase rolled at the 2 s/div speed (device d8e249d:
            // ~20 px/s at 2, 20 and 50 s/div). Roll keeps no record.
            // From the stream's samples: peak detect at roll too.
            let full = 25_000u64 * w.sfs as u64 / TB[self.s.tb].0.max(1) as u64;
            w.per = (full / COLS as u64).clamp(1, u32::MAX as u64) as u32;
            w.racc = (u16::MAX, 0);
            w.rn = 0;
            unsafe { (*core::ptr::addr_of_mut!(ROLL_COLS)).fill((u16::MAX, u16::MAX)) };
            self.roll_next = now;
            src.trigger_off();
            w.gen = 0;
        } else {
            let st = self.s;
            let (wlo, whi) = crate::trigsoft::pulse_window(st.pcond, st.pwidth * w.sfs as f32);
            let c = crate::trigsoft::StreamCfg {
                ttype: st.ttype,
                rising: st.rising,
                l: self.trig_code(),
                l2: self.runt_code(),
                wlo,
                whi,
            };
            // Single: the first event after the pre-trigger history; the
            // others pick from the event list (`wave_frame`). The ISR
            // counts stream samples.
            let min = if st.mode == TrigMode::Single { str_of(wv().first + pre as u64, wv().blk) } else { 0 };
            wv().gen = src.set_trigger(&c, min as u32);
            wv().seen = src.event_count();
        }
        self.deadline = now + self.auto_timeout();
        self.busy = true;
    }

    /// The wave view between the scope pass's slow parts (app.rs
    /// `sp_paint_pass`: before the paint and before a measurement cell):
    /// the ring into BUF so it never holds more than one part's time. The
    /// ring holds 2048 samples, 26.7 ms at 76 800 S/s, and a pass with a
    /// status change (status badge ~6 ms + record bar ~7.6 ms) plus a cell
    /// (~10 ms) after the acquisition (~6 ms) took ~30 ms (emulator --mips
    /// 110, a 10 Hz square at 1 ms/div): the ring overflowed, `dropped` grew
    /// (device c785807 M3: ~50/s) and every overflow restarted the record.
    pub fn wave_keep(&mut self, src: &mut dyn WaveSource) {
        if self.wave && wv().live && self.busy {
            self.wave_drain(src);
        }
    }

    /// Ring -> BUF (packed, and the roll columns).
    fn wave_drain(&mut self, src: &mut dyn WaveSource) {
        let cols = unsafe { &mut *core::ptr::addr_of_mut!(ROLL_COLS) };
        let w = wv();
        let mut tot = w.tot;
        let roll = self.rolling;
        let (per, mut acc, mut rn) = (w.per, w.racc, w.rn);
        let (blk, mut stot, mut pacc) = (w.blk as u64, w.stot, w.pacc);
        src.drain(&mut |raw| {
            let c = crate::trigsoft::ad2_code10(raw) as u16;
            stot += 1;
            if blk <= 1 {
                crate::cring::push(c);
                tot += 1;
            } else {
                // Peak detect: the block's min and max, in time order.
                if c < pacc.0 {
                    (pacc.0, pacc.2) = (c, false);
                }
                if c > pacc.1 {
                    (pacc.1, pacc.2) = (c, true);
                }
                if stot & (blk - 1) == 0 {
                    let (a, b) = if pacc.2 { (pacc.0, pacc.1) } else { (pacc.1, pacc.0) };
                    crate::cring::push(a);
                    crate::cring::push(b);
                    tot += 2;
                    pacc = (u16::MAX, 0, false);
                }
            }
            if roll {
                acc = (acc.0.min(c), acc.1.max(c));
                rn += 1;
                if rn >= per {
                    cols.copy_within(1.., 0);
                    cols[COLS - 1] = acc;
                    acc = (u16::MAX, 0);
                    rn = 0;
                }
            }
        });
        (w.tot, w.racc, w.rn, w.stot, w.pacc) = (tot, acc, rn, stot, pacc);
    }

    /// Oldest index in BUF.
    fn wave_oldest(&self) -> u64 {
        wv().first.max(wv().slot0 + crate::cring::first() as u64)
    }

    /// The record oldest -> newest: (its first slot, length, the stream
    /// index of its first sample).
    fn wave_linear(&self) -> (usize, usize, u64) {
        let oldest = self.wave_oldest();
        (oldest.wrapping_sub(wv().slot0) as u32 as usize, (wv().tot - oldest) as usize, oldest)
    }

    /// Show the screen around trigger index `t` (None: the newest screen,
    /// untriggered) as the stored record's window.
    fn wave_emit(&mut self, now: u64, t: Option<u64>) -> Option<Frame<'static>> {
        let (off, len, base) = self.wave_linear();
        let (pre, _) = self.hw_split();
        if len < self.screen {
            return None;
        }
        let start = match t {
            Some(t) => (t - pre as u64 - base) as usize,
            None => len - self.screen,
        };
        let trig = t.map(|_| start + pre);
        self.snapshot_mark(off, len, start + self.screen / 2, trig, false);
        wv().shown = Some((base + (start + self.screen / 2) as u64, t));
        wv().last_emit = now;
        self.deadline = now + self.auto_timeout();
        if let Some(t) = t {
            wv().next_min = t + 1;
            if self.s.mode == TrigMode::Single {
                self.s.run = false;
                self.busy = false;
                wv().stale = true;
            }
        }
        self.frame(start, trig)
    }

    fn wave_frame(&mut self, now: u64, src: &mut dyn WaveSource) -> Option<Frame<'static>> {
        if !wv().live {
            // Waiting for the (re)start: whatever the old stream left.
            src.drain(&mut |_| {});
            return None;
        }
        if !self.busy {
            self.wave_start(now, src);
        }
        self.wave_drain(src);
        let holes = src.dropped();
        if holes != wv().dropped {
            // A hole: the ring overflowed (a main-loop stall > 213 ms at
            // 9600 S/s) or the ISR missed conversions. No triggered frame
            // spans it: the record starts again at the newest sample (and
            // the trigger re-arms); roll just goes on (a short gap in the
            // trace, as the timestamps say).
            wv().dropped = holes;
            // The current peak detect block lost samples: its pair is made
            // from the samples after the hole only.
            wv().pacc = (u16::MAX, 0, false);
            if !self.rolling {
                let w = wv();
                w.first = w.tot;
                (w.pend, w.ready, w.shown) = (None, None, None);
                self.busy = false;
                return None;
            }
        }
        if self.rolling {
            if now < self.roll_next {
                return None;
            }
            self.roll_next = now + 100;
            return self.cols_frame(wave_real_fs(wv().fs));
        }
        let (pre, post) = self.hw_split();
        let (tot, oldest) = (wv().tot, self.wave_oldest());
        let (stot, blk) = (wv().stot, wv().blk);
        let tail = stot as u32;
        // ISR index (u32, the ring's stream samples) -> record index (peak
        // detect: its block's pair); an event of a sample pushed after the
        // drain is ahead of `tot`.
        let abs = |i: u32| rec_of((stot as i64 - tail.wrapping_sub(i) as i32 as i64).max(0) as u64, blk);
        let ok = |t: u64, nm: u64| t >= nm && t >= oldest + pre as u64;
        if self.s.mode == TrigMode::Single {
            if let Some(t) = src.first(wv().gen).map(abs) {
                if t + post as u64 <= tot {
                    if ok(t, 0) {
                        return self.wave_emit(now, Some(t));
                    }
                    // Its pre-trigger part is gone (cannot happen: the
                    // minimum is first + pre): arm again.
                    self.busy = false;
                }
            }
            return None;
        }
        // Normal / Auto: the newest event whose post-trigger part is in;
        // else wait for the earliest incomplete one.
        let w = wv();
        let nm = w.next_min;
        if let Some(p) = w.pend {
            if p + post as u64 <= tot {
                w.ready = Some(p);
                w.pend = None;
            }
        }
        let (mut ready, mut pend) = (w.ready, w.pend);
        let mut seen = w.seen;
        src.events(&mut seen, &mut |i| {
            let t = abs(i);
            if !ok(t, nm) {
                return;
            }
            if t + post as u64 <= tot {
                ready = Some(t);
                pend = None;
            } else if pend.is_none() {
                pend = Some(t);
            }
        });
        let w = wv();
        (w.ready, w.pend, w.seen) = (ready, pend, seen);
        if let Some(t) = ready {
            if now >= w.last_emit + WAVE_FRAME_MS && ok(t, 0) {
                w.ready = None;
                return self.wave_emit(now, Some(t));
            }
            return None;
        }
        if self.s.mode == TrigMode::Auto && now >= self.deadline && tot - oldest >= self.screen as u64 {
            return self.wave_emit(now, None);
        }
        None
    }

    /// STOP in the wave view: the record linearised and kept, anchored on
    /// the frame on screen (roll: the newest sample at the right edge).
    fn wave_freeze(&mut self) -> bool {
        let (was_busy, was_rolling) = (self.busy, self.rolling);
        self.busy = false;
        self.rolling = false;
        wv().stale = true;
        if !was_busy || !wv().live {
            return true;
        }
        let (off, len, base) = self.wave_linear();
        if was_rolling {
            self.snapshot_mark(off, len, len.saturating_sub(1), None, true);
            return true;
        }
        match wv().shown {
            Some((c, t)) if c >= base && c < base + len as u64 => {
                let trig = t.filter(|&t| t >= base && t < base + len as u64).map(|t| (t - base) as usize);
                self.snapshot_mark(off, len, (c - base) as usize, trig, false);
            }
            _ => self.snapshot_mark(off, len, len.saturating_sub(self.screen / 2), None, false),
        }
        true
    }
}

/// Stream sample index -> record index (`wave_block` `blk`: the first of its
/// block's pair).
fn rec_of(s: u64, blk: u32) -> u64 {
    if blk <= 1 { s } else { s / blk as u64 * 2 }
}

/// Record index -> the stream index of its block's first sample,
/// Rounded up to a whole pair: an event in the returned block maps to a
/// record index of at least `r` (`rec_of`).
fn str_of(r: u64, blk: u32) -> u64 {
    if blk <= 1 { r } else { r.div_ceil(2) * blk as u64 }
}

/// Debug: latch word, record DMA count left, first sample, GPIOB IDR.
#[cfg_attr(not(feature = "dbg-diag"), allow(dead_code))]
pub fn debug() -> [u32; 4] {
    unsafe {
        [
            core::ptr::read_volatile(core::ptr::addr_of!(LATCH[0])),
            r32(S4 + 0x04),
            core::ptr::read_volatile(core::ptr::addr_of!(DMA.buf[0])) as u32,
            r32(GPIOB_IDR),
        ]
    }
}
