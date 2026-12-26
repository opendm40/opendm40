// Host test crate for src/meter.rs, src/dmm.rs and src/logger.rs (FR-05 smoothing / rate,
// UF-21): the modules are compiled for the host with their register-level
// dependencies; the tests only call pure logic (no MMIO is touched).
#![allow(dead_code, unused_imports, clippy::all)]
// src/lang.rs `tr!` as in the English image (stockfont.rs, which has it, is not here).
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $s
    };
}

#[path = "../../src/pack10.rs"]
mod pack10;
#[path = "../../src/mmio.rs"]
mod mmio;
#[path = "../../src/hy3131.rs"]
mod hy3131;
#[path = "../../src/hy3131_tables.rs"]
mod hy3131_tables;
#[path = "../../src/clock.rs"]
mod clock;
#[path = "../../src/sentinel.rs"]
mod sentinel;
// The danger alarm's pattern / event rules (pure).
#[path = "../../src/danger.rs"]
mod danger;
// FR-05 FAST: the unchopped AD1 offset (pure).
#[path = "../../src/fastvos.rs"]
mod fastvos;
// The battery level on a charger (pure).
#[path = "../../src/battlevel.rs"]
mod battlevel;
#[path = "../../src/dmm.rs"]
mod dmm;
#[path = "../../src/meter.rs"]
mod meter;
// The data logger's ring / gap accounting and the AD2 rate ladder (hy3131.rs).
// logger.rs: the DLG reply coder.
#[path = "../../src/fastenc.rs"]
mod fastenc;
#[path = "../../src/logger.rs"]
mod logger;
// logger.rs `start` / `dc_prepare` (the DC rows' AD2 row): chip access only.
mod ad2exp {
    pub fn dc_enter(_mode: u8, _r: u8, _r26: u8, _measure: bool) {}
}
// The wave view's streaming trigger (logger.rs `wave`).
#[path = "../../src/trigsoft.rs"]
mod trigsoft;
// The AD2 stream ISR's phase lock (pure; its model-chip tests).
// The inrush capture's detector / results (src/inrush.rs, pure).
#[path = "../../src/inrush.rs"]
mod inrush;
#[path = "../../src/ad2pll.rs"]
mod ad2pll;
// Scope / wave view measurements (src/scope_meas.rs; `compute` needs the
// scope's volt map, the tests use `compute_codes`).
#[path = "../../src/scope_meas.rs"]
mod scope_meas;
mod scope {
    pub const WAVE_PEAK_FS: u32 = 38400;
    pub const COLS: usize = 400;
    pub struct Scope;
    impl Scope {
        pub fn volts(&self, c: f32) -> f32 {
            c
        }
        pub fn wave_on(&self) -> bool {
            false
        }
        pub fn record(&self) -> crate::pack10::Codes {
            crate::pack10::Codes::EMPTY
        }
    }
}

// Frequency / period from whole cycles (scope_meas::compute_codes). Device
// d8e249d: the DMM wave view at 5 ms/div (480 samples at 9600 S/s) showed
// "Freq: --" for a 40 Hz square: two periods, triggered on a rising edge
// at the centre, leave one whole rise inside the frame.
#[cfg(test)]
mod meas {
    use crate::scope_meas::compute_codes;

    fn square(n: usize, fs: f32, f: f32, ph: f32) -> Vec<u16> {
        (0..n).map(|i| if ((i as f32 / fs * f + ph) % 1.0) < 0.5 { 800 } else { 200 }).collect()
    }

    #[test]
    fn two_periods_rising_edge_at_the_ends() {
        // A rise at sample 0 (no level before it) and one at 480 (past the
        // end), one inside at 240: the falls (120, 360) give the period.
        let d = square(480, 9600.0, 40.0, 0.0);
        let r = compute_codes(&d, 9600.0, 0.0, 0.01);
        assert!((r.v[0] - 40.0).abs() < 0.2, "Freq {}", r.v[0]);
        assert!((r.v[9] - 0.025).abs() < 1e-4, "Cycl {}", r.v[9]);
        assert!((r.v[1] - 50.0).abs() < 1.0, "duty {}", r.v[1]);
    }

    // #337: the Wave view's peak detect record at 20 ms/div: 38 400 S/s
    // stream, one min / max pair per 16 samples (time order), record rate
    // 4800. `start` offsets the frame by one sample (the other alignment).
    fn peak(f: impl Fn(f64) -> f64, n: usize, start: usize) -> Vec<u16> {
        let mut out = Vec::new();
        for b in 0..(n / 2 + 1) {
            let blk: Vec<(f64, usize)> = (0..16).map(|k| (f((b * 16 + k) as f64 / 38400.0), k)).collect();
            let mn = blk.iter().cloned().fold((f64::MAX, 0), |m, x| if x.0 < m.0 { x } else { m });
            let mx = blk.iter().cloned().fold((f64::MIN, 0), |m, x| if x.0 > m.0 { x } else { m });
            let (a, c) = if mn.1 <= mx.1 { (mn.0, mx.0) } else { (mx.0, mn.0) };
            out.push((512.0 + 300.0 * a) as u16);
            out.push((512.0 + 300.0 * c) as u16);
        }
        out[start..start + n].to_vec()
    }

    fn peak_r(d: &[u16]) -> crate::scope_meas::Results {
        let mut r = compute_codes(d, 4800.0, 0.0, 0.01);
        crate::scope_meas::peak_timing(d, &mut r, 4800.0);
        r
    }

    #[test]
    fn peak_detect_timing() {
        use std::f64::consts::PI;
        for start in [0, 1] {
            // Above the block rate: no timing, no mean / RMS; the envelope stays.
            // 3.6 kHz aliased to "1.20kHz" on the device (below 0.26 x fs).
            let d = peak(|t| (2.0 * PI * 3600.0 * t).sin(), 960, start);
            let r = peak_r(&d);
            assert!(r.v[0].is_nan() && r.v[9].is_nan() && r.v[19].is_nan() && r.v[11].is_nan(), "3.6 kHz: Freq {} Vavg {}", r.v[0], r.v[19]);
            assert!(r.v[10] > 5.5, "3.6 kHz Vpp {}", r.v[10]);
            let d = peak(|t| if (t * 5000.0) % 1.0 < 0.5 { 1.0 } else { -1.0 }, 960, start);
            assert!(peak_r(&d).v[0].is_nan(), "5 kHz square");
            // A 6 % pulse train at 2.4 kHz: one high sample per block; the
            // pairs' mean would be 50 % of the amplitude.
            let d = peak(|t| if (t * 2400.0) % 1.0 < 0.06 { 1.0 } else { -1.0 }, 960, start);
            let r = peak_r(&d);
            assert!(r.v[19].is_nan() && r.v[0].is_nan(), "pulse: Vavg {} Freq {}", r.v[19], r.v[0]);
            // Below it: timing and mean stay.
            let d = peak(|t| if (t * 50.0) % 1.0 < 0.5 { 1.0 } else { -1.0 }, 960, start);
            let r = peak_r(&d);
            assert!((r.v[0] - 50.0).abs() < 0.5 && (r.v[19] - 5.12).abs() < 0.2, "50 Hz square: Freq {} Vavg {}", r.v[0], r.v[19]);
            // Fewer than PEAK_MIN_SPP record samples per period: the
            // frequency stays; the duty, Vavg and Vrms of the pairs do not
            // (a 600 Hz pulse of 4 stream samples read duty 12.5 %).
            let d = peak(|t| (2.0 * PI * 600.0 * t).sin(), 960, start);
            let r = peak_r(&d);
            assert!((r.v[0] - 600.0).abs() < 6.0 && r.v[11].is_nan(), "600 Hz sine: Freq {} Vrms {}", r.v[0], r.v[11]);
            let d = peak(|t| if (t * 600.0) % 1.0 < 4.0 / 64.0 { 1.0 } else { -1.0 }, 960, start);
            let r = peak_r(&d);
            assert!((r.v[0] - 600.0).abs() < 6.0 && r.v[1].is_nan() && r.v[19].is_nan(), "600 Hz pulse: Freq {} duty {} Vavg {}", r.v[0], r.v[1], r.v[19]);
            // 50 Hz: 96 record samples per period, the duty within 3 %.
            let d = peak(|t| if (t * 50.0) % 1.0 < 0.1 { 1.0 } else { -1.0 }, 960, start);
            let r = peak_r(&d);
            assert!((r.v[1] - 10.0).abs() < 3.2, "50 Hz 10 % pulse: duty {}", r.v[1]);
        }
    }

    /// Triangle (`ramp` false) or rising ramp of codes lo..hi, `f` Hz.
    fn tri(n: usize, fs: f32, f: f32, lo: f32, hi: f32, ramp: bool) -> Vec<u16> {
        (0..n)
            .map(|i| {
                let p = (i as f32 / fs * f + 0.13) % 1.0;
                let x = if ramp { p } else if p < 0.5 { 2.0 * p } else { 2.0 - 2.0 * p };
                (lo + (hi - lo) * x).round() as u16
            })
            .collect()
    }

    // #129: a triangle / ramp fills the top and base bands evenly; their
    // "mode" was any bin there (emulator: triangle +Duty 64.9 %, Vamp 627 mV
    // of 905). Top / base are then Vmax / Vmin: 50 % duty, Vamp = Vpp.
    #[test]
    fn triangle_and_ramp_top_base_are_the_extremes() {
        for (ramp, n, fs, f) in [(false, 25_000, 12.5e6, 2000.0), (true, 25_000, 12.5e6, 1000.0), (false, 400, 4000.0, 30.0), (true, 2048, 1e5, 210.0)] {
            let d = tri(n, fs, f, 300.0, 727.0, ramp);
            let r = compute_codes(&d, fs, 0.0, 0.01);
            let what = if ramp { "ramp" } else { "triangle" };
            assert!((r.v[14] - 7.27).abs() < 0.011 && (r.v[15] - 3.0).abs() < 0.011, "{what} {n}: Vtop {} Vbas {}", r.v[14], r.v[15]);
            assert!((r.v[16] - r.v[10]).abs() < 1e-4, "{what} {n}: Vamp {} Vpp {}", r.v[16], r.v[10]);
            assert!((r.v[1] - 50.0).abs() < 1.0, "{what} {n}: +Duty {}", r.v[1]);
            assert!((r.v[0] - f).abs() < f * 0.01, "{what} {n}: Freq {}", r.v[0]);
        }
    }

    // A plateau keeps the mode: a square with a 3-code overshoot spike per
    // edge and +-2 codes of noise has Vtop / Vbas on its flat parts, not on
    // the spikes; a 10 % duty pulse train too.
    #[test]
    fn square_top_base_stay_on_the_plateau() {
        let noise = |i: usize| ((i * 7919) % 5) as i32 - 2;
        for duty in [0.5f32, 0.1] {
            let d: Vec<u16> = (0..20_000)
                .map(|i| {
                    let p = (i as f32 / 1e6 * 1000.0) % 1.0;
                    let base = if p < duty { 800 } else { 200 };
                    let spike = if p < 0.002 { 40 } else if (p - duty).abs() < 0.002 { -40 } else { 0 };
                    (base + spike + noise(i)) as u16
                })
                .collect();
            let r = compute_codes(&d, 1e6, 0.0, 0.01);
            assert!((r.v[14] - 8.0).abs() <= 0.021 && (r.v[15] - 2.0).abs() <= 0.021, "duty {duty}: Vtop {} Vbas {}", r.v[14], r.v[15]);
            assert!((r.v[1] - duty * 100.0).abs() < 1.0, "duty {duty}: +Duty {}", r.v[1]);
        }
    }

    // Review of #131: small squares (a 30 % band of 9..18 bins, under
    // ~half a division) keep their plateau too: from code 500 to 500 + amp,
    // noise 0..2 codes, a +5 / -5 code spike at the rising / falling edge.
    // A triangle of the same small size still takes the extremes.
    #[test]
    fn small_square_keeps_the_plateau() {
        let noise = |i: usize| ((i * 7919) % 3) as i32;
        for amp in [30i32, 36, 40, 60, 100] {
            for duty in [0.5f32, 0.1] {
                let d: Vec<u16> = (0..20_000)
                    .map(|i| {
                        let p = (i as f32 / 1e6 * 1000.0) % 1.0;
                        let base = if p < duty { 500 + amp } else { 500 };
                        let spike = if p < 0.002 { 5 } else if (p - duty).abs() < 0.002 { -5 } else { 0 };
                        (base + spike + noise(i)) as u16
                    })
                    .collect();
                let r = compute_codes(&d, 1e6, 0.0, 0.01);
                let (top, bas) = ((r.v[14] * 100.0).round() as i32, (r.v[15] * 100.0).round() as i32);
                assert!((500 + amp..=502 + amp).contains(&top) && (500..=502).contains(&bas),
                    "amp {amp} duty {duty}: Vtop code {top} Vbas code {bas} (Vmax {} Vmin {})", r.v[12] * 100.0, r.v[13] * 100.0);
            }
        }
        let d = tri(25_000, 12.5e6, 2000.0, 500.0, 540.0, false);
        let r = compute_codes(&d, 12.5e6, 0.0, 0.01);
        assert!(r.v[14] == r.v[12] && r.v[15] == r.v[13], "triangle 40 codes: Vtop {} Vbas {}", r.v[14], r.v[15]);
    }

    /// A record of 26 000 samples at `fs`: codes 512 + 130 x `f(cycles)`,
    /// +-2 codes of noise.
    fn rec(fs: f64, hz: f64, ph: f64, f: impl Fn(f64) -> f64) -> Vec<u16> {
        let mut x = 0x2545_F491u32;
        (0..26_000)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (512.0 + 130.0 * f((i as f64 / fs * hz + ph) % 1.0) + (x % 5) as f64 - 2.0).round() as u16
            })
            .collect()
    }

    /// The screen of `n` samples at the record's centre, as `compute` does.
    fn screen(d: &[u16], n: usize, fs: f64) -> (crate::scope_meas::Results, crate::scope_meas::Results) {
        let at = 13_000 - n / 2;
        let old = compute_codes(&d[at..at + n], fs as f32, 0.0, 0.01);
        let mut r = compute_codes(&d[at..at + n], fs as f32, 0.0, 0.01);
        crate::scope_meas::fine_timing(d, at, n, fs as f32, 0.0, 0.01, &mut r);
        (r, old)
    }

    #[test]
    fn kernel_is_the_windowed_sinc() {
        let sinc = |x: f64| if x == 0.0 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
        for (i, k) in crate::scope_meas::KERNEL.iter().enumerate() {
            let w: Vec<f64> = (0..12).map(|j| i as f64 / 4.0 + 5.0 - j as f64).map(|d| sinc(d) * sinc(d / 6.0)).collect();
            let sum: f64 = w.iter().sum();
            assert_eq!(k.iter().map(|&q| q as i32).sum::<i32>(), 1 << 14);
            assert!(k.iter().zip(&w).all(|(&q, w)| (q as f64 / 16384.0 - w / sum).abs() < 1e-4), "{k:?}");
        }
    }

    fn sine(p: f64) -> f64 {
        (2.0 * std::f64::consts::PI * p).sin()
    }

    // Device 2026-12-25: a 24.03 MHz sine read 16.7 .. 25 MHz at 50 and
    // 20 ns/div (100 MS/s: 50 and 20 samples on the screen). Peaks between
    // two samples were lost, and with them whole periods. At 50 MS/s from
    // 100 ns/div and at every slower timebase it began at fs / 5.
    #[test]
    fn fast_sine_frequency() {
        let mut worst_old = 0.0f64;
        for (fs, hz) in [
            (100e6, 24.03e6), (100e6, 24.97e6), (100e6, 25e6), (100e6, 10.03e6), (100e6, 3.03e6), (100e6, 40e6),
            (50e6, 1.013e6), (50e6, 5.03e6), (50e6, 10.03e6), (50e6, 12.5e6), (50e6, 15.07e6), (50e6, 17.53e6), (50e6, 20.03e6),
            (2.5e6, 0.9e6), (2.5e6, 0.6e6),
        ] {
            for n in [10, 20, 50, 100, 250, 500, 1250, 25_000] {
                for k in 0..16 {
                    let d = rec(fs, hz, k as f64 / 16.0, sine);
                    let (r, old) = screen(&d, n, fs);
                    worst_old = worst_old.max((old.v[0] as f64 / hz - 1.0).abs());
                    let e = (r.v[0] as f64 / hz - 1.0).abs();
                    assert!(e < 2e-3, "{hz} Hz at {fs} S/s, {n} samples, phase {k}: {} (was {})", r.v[0], old.v[0]);
                    assert!((r.v[9] as f64 * hz - 1.0).abs() < 2e-3, "Cycl {}", r.v[9]);
                    assert!((r.v[1] - 50.0).abs() < 2.0, "{hz} Hz at {fs} S/s, {n} samples: +Duty {}", r.v[1]);
                }
            }
        }
        // The signals above do show the fault without the fix.
        assert!(worst_old > 0.5, "{worst_old}");
    }

    // Vrms, Vcrm and Vavg against f64 sums, with an offset of 100x the
    // signal too.
    #[test]
    fn rms_and_mean() {
        let d = rec(50e6, 0.4e6, 0.2, sine);
        for (v_0, v_k) in [(0.0f32, 0.01f32), (-5.12, 0.01), (-2.12, 0.004137), (120.0, 0.01), (-0.6, 1e-5)] {
            let r = compute_codes(&d, 50e6, v_0, v_k);
            let v = || d.iter().map(|&c| v_0 as f64 + v_k as f64 * c as f64);
            let (rms, avg) = ((v().map(|v| v * v).sum::<f64>() / d.len() as f64).sqrt(), v().sum::<f64>() / d.len() as f64);
            let tol = 1e-5 * (rms + 1023.0 * v_k as f64);
            assert!((r.v[11] as f64 - rms).abs() < tol && (r.v[19] as f64 - avg).abs() < tol, "{v_0} {v_k}: Vrms {} {rms}, Vavg {} {avg}", r.v[11], r.v[19]);
            assert!((r.v[18] as f64 - rms).abs() < 2e-3 * (rms + 100.0 * v_k as f64), "{v_0} {v_k}: Vcrm {} {rms}", r.v[18]);
        }
    }

    // The pulse counts are the screen's: 24 MHz on 50 samples is 12 periods,
    // on 1000 samples 240.
    #[test]
    fn fast_sine_pulse_count() {
        for k in 0..16 {
            let (r, _) = screen(&rec(100e6, 24.03e6, k as f64 / 16.0, sine), 50, 100e6);
            assert!((11.0..=13.0).contains(&r.v[5]) && (11.0..=13.0).contains(&r.v[6]), "+Pul {} -Pul {}", r.v[5], r.v[6]);
            let (r, _) = screen(&rec(100e6, 24.03e6, k as f64 / 16.0, sine), 1000, 100e6);
            assert!((239.0..=241.0).contains(&r.v[5]), "+Pul {}", r.v[5]);
        }
    }

    // Slow signals on a long screen keep the values of its own samples, and
    // so does a noisy level without a signal.
    #[test]
    fn slow_signals_are_untouched() {
        for hz in [2e3, 50e3, 400e3, 1.9e6, 6e6] {
            let (r, old) = screen(&rec(50e6, hz, 0.3, sine), 25_000, 50e6);
            assert!(r.v.iter().zip(&old.v).all(|(a, b)| a.to_bits() == b.to_bits()), "{hz} Hz");
        }
    }

    // A square and a 25 % pulse on a fast screen: the reconstruction rings
    // at the edges, which adds no periods. Volts are the samples'.
    #[test]
    fn fast_square_and_pulse() {
        for (hz, duty) in [(1.013e6, 0.5), (3.03e6, 0.5), (5.03e6, 0.5), (1.013e6, 0.25), (3.03e6, 0.25)] {
            for n in [10, 20, 50, 250] {
                for k in 0..16 {
                    let d = rec(50e6, hz, k as f64 / 16.0, |p| if p < duty { 1.0 } else { -1.0 });
                    let (r, old) = screen(&d, n, 50e6);
                    assert!((r.v[0] as f64 / hz - 1.0).abs() < 0.01, "{hz} Hz duty {duty}, {n} samples: {}", r.v[0]);
                    assert!((r.v[1] as f64 / 100.0 - duty).abs() < 0.03, "{hz} Hz duty {duty}, {n} samples: +Duty {}", r.v[1]);
                    for id in [10, 11, 12, 13, 14, 15, 16, 19] {
                        assert!(r.v[id].to_bits() == old.v[id].to_bits(), "item {id}");
                    }
                }
            }
        }
    }

    // A screen at either end of the record, and a record shorter than the
    // stretch: no index outside it.
    #[test]
    fn fast_screen_at_the_record_ends() {
        let d = rec(100e6, 24.03e6, 0.1, sine);
        for (d, at, n) in [(&d[..], 0, 50), (&d[..], 25_950, 50), (&d[..60], 5, 50), (&d[..50], 0, 50), (&d[..300], 0, 300)] {
            let mut r = compute_codes(&d[at..at + n], 100e6, 0.0, 0.01);
            crate::scope_meas::fine_timing(d, at, n, 100e6, 0.0, 0.01, &mut r);
            assert!((r.v[0] / 24.03e6 - 1.0).abs() < 5e-3, "at {at} of {}: {}", d.len(), r.v[0]);
        }
    }

    #[test]
    fn rises_preferred_and_one_edge_is_none() {
        let d = square(4800, 9600.0, 40.0, 0.25);
        let r = compute_codes(&d, 9600.0, 0.0, 0.01);
        assert!((r.v[0] - 40.0).abs() < 0.05, "Freq {}", r.v[0]);
        // Less than a period with one rise and one fall: no frequency.
        let d = square(200, 9600.0, 40.0, 0.25);
        assert!(compute_codes(&d, 9600.0, 0.0, 0.01).v[0].is_nan());
    }
}

fn main() {}

// Calibration record CRC (dmm.rs `rec_crc_ok`, `load_record`): a record
// whose CRC fails is treated as erased, as the stock does. Expected CRC from
// an independent implementation (CRC-16/CMS: poly 0x8005, init 0xFFFF, no
// reflection, no final XOR; its check value for "123456789" is 0xAEE7).
#[cfg(test)]
mod rec_crc {
    use crate::dmm::{rec_crc_ok, REC_CRC_END};

    /// Bytes 4..0x320 = (i * 7 + 3) & 0xFF; their CRC is 0x6FE8.
    fn record() -> Vec<u32> {
        let mut b: Vec<u8> = (0..REC_CRC_END).map(|i| (i * 7 + 3) as u8).collect();
        b[0..4].copy_from_slice(&(0x6FE8u32 | (!0x6FE8u32 & 0xFFFF) << 16).to_le_bytes());
        b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    }

    #[test]
    fn good_record_passes() {
        let r = record();
        assert!(rec_crc_ok(|i| r[i]));
    }

    #[test]
    fn one_flipped_bit_fails() {
        let mut r = record();
        r[0x168 / 4] ^= 1 << 3;
        assert!(!rec_crc_ok(|i| r[i]));
    }

    #[test]
    fn wrong_complement_fails() {
        let mut r = record();
        r[0] ^= 1 << 16;
        assert!(!rec_crc_ok(|i| r[i]));
    }

    #[test]
    fn erased_flash_fails() {
        assert!(!rec_crc_ok(|_| u32::MAX));
    }
}

// DMM frequency mode (mode 14) end to end from synthetic HY3131 counter
// values: counters -> kHz -> auto range -> readout text (main and the AC V/A
// aux strip), plus the SI value SCPI / BT report. Owner report: 700 Hz and
// 999 Hz showed "1 kHz", 1.5 kHz "2 kHz".
#[cfg(test)]
mod freq {
    use crate::dmm::{counter_vals, freq_range_for, freq_val};

    /// 60000 counts: factor 6 * over 1.03.
    const X: f32 = 6.0 * 1.03;

    /// Counter registers for an input of `hz` with 50 % duty: the gate of
    /// 0x40000 time base ticks (4.9152 MHz) ends on the next input edge.
    fn counters(hz: f64) -> (u32, u32, u32) {
        let tb = 4_915_280.0;
        let ctb = (262_144.0 * hz / tb).ceil().max(1.0);
        let n = (ctb * tb / hz).round();
        ((n / 2.0) as u32, ctb as u32, (n - 262_144.0) as u32)
    }

    fn show(hz: f64) -> (String, String, String, String, f32, f32) {
        let (ctc, ctb, cta) = counters(hz);
        let (f, duty) = counter_vals(ctc, ctb, cta);
        let r = freq_range_for(f, X, 0);
        let mut b = [0u8; 16];
        let m = freq_val(f, r, false);
        let a = freq_val(f, r, true);
        let mt = crate::meter::text(&mut b, &m).to_string();
        let at = crate::meter::text(&mut b, &a).to_string();
        (mt, m.unit.to_string(), at, a.unit.to_string(), f * 1e3, duty)
    }

    #[test]
    fn readout_text() {
        let cases: [(f64, &str, &str, &str); 11] = [
            (50.0, "50.000", "Hz", "50.00"),
            (600.0, "600.00", "Hz", "600.0"),
            (700.0, "0.7000", "kHz", "0.700"),
            (999.0, "0.9990", "kHz", "0.999"),
            (1_000.0, "1.0000", "kHz", "1.000"),
            (1_500.0, "1.5000", "kHz", "1.500"),
            (32_768.0, "32.768", "kHz", "32.77"),
            (40_000.0, "40.000", "kHz", "40.00"),
            (100_000.0, "100.00", "kHz", "100.0"),
            (1_000_000.0, "1.0000", "MHz", "1.000"),
            (10_000_000.0, "10.000", "MHz", "10.00"),
        ];
        for (hz, main, unit, aux) in cases {
            let (mt, mu, at, au, si, duty) = show(hz);
            assert_eq!((mt.as_str(), mu.as_str()), (main, unit), "{hz} Hz main");
            assert_eq!((at.as_str(), au.as_str()), (aux, unit), "{hz} Hz aux");
            assert!(((si as f64) - hz).abs() <= hz * 2e-5, "{hz} Hz: SI {si}");
            assert!((duty - 50.0).abs() < 0.01, "{hz} Hz: duty {duty}");
        }
    }

    #[test]
    fn ranges() {
        // Range r spans up to X * 10^(r-2) kHz; above all ranges: unchanged.
        let r = |f: f32| freq_range_for(f, X, 9);
        assert_eq!([r(0.0), r(0.0617), r(0.0619), r(0.617), r(0.619), r(6.17), r(6.19)], [0, 0, 1, 1, 2, 2, 3]);
        assert_eq!([r(61.7), r(61.9), r(617.0), r(619.0), r(6170.0), r(6190.0), r(61_900.0)], [3, 4, 4, 5, 5, 6, 9]);
    }
}
