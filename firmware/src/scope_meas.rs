//! Scope measurements (scope_gen_ui_v2_6.h section 4): computed on the
//! samples of the visible window, refreshed at most every 300 ms; the timing
//! of a short window or a fast signal from the trace between the samples
//! (`fine_timing`).
//! Stock item IDs: 0 Freq 1 +Duty 2 -Duty 3 +Wid 4 -Wid 5 +Pul 6 -Pul
//! 9 Cycl 10 Vpp 11 Vrms 12 Vmax 13 Vmin 14 Vtop 15 Vbas 16 Vamp 18 Vcrm 19 Vavg
//! (7/8/17 are the cursor readouts). Invalid values: NaN.

use crate::scope::Scope;

pub const ITEMS: [(u8, &str, Unit); 20] = [
    (0, "Freq", Unit::Hz),
    (9, "Cycl", Unit::S),
    (10, "Vpp", Unit::V),
    (11, "Vrms", Unit::V),
    (12, "Vmax", Unit::V),
    (13, "Vmin", Unit::V),
    (14, "Vtop", Unit::V),
    (15, "Vbas", Unit::V),
    (16, "Vamp", Unit::V),
    (19, "Vavg", Unit::V),
    (18, "Vcrm", Unit::V),
    (1, "+Duty", Unit::Pct),
    (2, "-Duty", Unit::Pct),
    (3, "+Wid", Unit::S),
    (4, "-Wid", Unit::S),
    (5, "+Pul", Unit::N),
    (6, "-Pul", Unit::N),
    (7, "X2-1", Unit::S),
    (8, "Xf", Unit::Hz),
    (17, "Y2-1", Unit::V),
];

/// Default selection (stock 0x0804c6ac): Freq, Vpp, Cycl, Vrms.
pub const DEFAULT_SEL: [u8; MAX_SEL] = [0, 10, 9, 11, 0];
/// Selected items at most: 5 (opendm40: the wide graph's bar has a 5th
/// cell; the normal bar shows the first 4).
pub const MAX_SEL: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    V,
    Hz,
    S,
    Pct,
    N,
}

/// Results indexed by stock item ID (0..20).
#[derive(Clone, Copy)]
pub struct Results {
    pub v: [f32; 20],
}

fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..3 {
        y = 0.5 * (y + x / y);
    }
    y
}

use crate::pack10::{Codes, Src};

#[inline(never)]
pub fn compute(d: &Codes, fs: f32, sc: &Scope) -> Results {
    // Volts are linear in the code: precompute instead of calling the
    // calibrated map per sample (that made a 50k-sample frame take ~100 ms).
    let v_0 = sc.volts(0.0);
    let v_k = sc.volts(1.0) - v_0;
    let mut r = compute_codes(d, fs, v_0, v_k);
    // The frame's own rate, not the timebase now: a stopped peak detect
    // record zoomed to 1 or 2 ms/div is still min / max pairs.
    if sc.wave_on() {
        if fs < crate::scope::WAVE_PEAK_FS as f32 {
            peak_timing(d, &mut r, fs);
        }
    } else {
        let rec = sc.record();
        if let Some(at) = rec.offset_of(d) {
            fine_timing(&rec, at, d.len(), fs, v_0, v_k, &mut r);
        }
    }
    r
}

/// Points of the reconstructed trace per sample.
const FINE: usize = 4;
/// Codes `View::fill` gives at once.
const BLOCK: usize = 64;
/// Samples of the record `fine_timing` works on: at least a short screen's.
const FINE_LEN: usize = crate::scope::COLS;

/// Samples on each side of a point its value comes from. The display's
/// kernel (sinc.rs, 3) lets the amplitude beat above fs / 3, and periods
/// were lost again at 0.4 fs (20 MHz at 50 MS/s).
const SIDE: usize = 6;
/// The weights of the samples around a point 0, 1/4, 1/2 and 3/4 of the way
/// to the next one: sinc(d) sinc(d / SIDE), sum 1 << 14 (meter-test checks).
pub const KERNEL: [[i16; 2 * SIDE]; FINE] = [
    [0, 0, 0, 0, 0, 16384, 0, 0, 0, 0, 0, 0],
    [-98, 309, -661, 1285, -2743, 14704, 4790, -1824, 923, -463, 190, -28],
    [-85, 348, -785, 1538, -3128, 10304, 10304, -3128, 1538, -785, 348, -85],
    [-28, 190, -463, 923, -1824, 4790, 14704, -2743, 1285, -661, 309, -98],
];

/// Samples `s0` .. `s0 + len` of a record: as they are, or (`fine`) with `FINE`
/// points per sample, sin(x)/x between them (Lanczos, `SIDE`). One type for
/// both, so that `measure` is in the image once.
struct View<'a, S: ?Sized> {
    rec: &'a S,
    s0: usize,
    len: usize,
    fine: bool,
}

impl<S: Src + ?Sized> View<'_, S> {
    #[inline(always)]
    fn len(&self) -> usize {
        if self.fine { self.len * FINE } else { self.len }
    }
    /// Codes `i` .. `i + BLOCK` (`i` a multiple of `BLOCK`; what lies past
    /// the end is not used). In blocks, so that the packed read is in the
    /// image once and without a call per sample.
    // Region A2 on the developer build (as `measure`), B on the others: the
    // memprobe build has no room in A2.
    #[inline(never)]
    #[cfg_attr(all(target_os = "none", feature = "dbg-dev"), link_section = ".text.a2.scope_measure_fill")]
    fn fill(&self, i: usize, out: &mut [u16; BLOCK]) {
        let (first, back, n) = if self.fine { (i / FINE, SIDE - 1, BLOCK / FINE + 2 * SIDE - 1) } else { (i, 0, BLOCK) };
        let last = self.rec.len() - 1;
        for (j, s) in out[..n].iter_mut().enumerate() {
            *s = self.rec.at((self.s0 + first + j).saturating_sub(back).min(last));
        }
        if !self.fine {
            return;
        }
        let s = *out;
        for (j, o) in out.iter_mut().enumerate() {
            let mut c = 1 << 13;
            for (w, &v) in KERNEL[j % FINE].iter().zip(&s[j / FINE..]) {
                c += *w as i32 * v as i32;
            }
            *o = (c >> 14).clamp(0, 1023) as u16;
        }
    }
}

/// The timing items (frequency, period, duty, widths, Vcrm) from the trace
/// between the samples, for a screen (`n` samples of `rec` from `at`) whose
/// own samples do not hold them. The edge search of `compute_codes` needs a
/// sample above 90 % and one below 10 % in each period: with fewer than 5
/// samples per period some peaks fall between two samples, and the reading
/// drops by the periods lost (device: 25 MHz read 17.6 MHz at 50 ns/div,
/// 100 MS/s). A screen of fewer samples than columns also has few or no
/// whole periods, and an edge is off by up to one sample of them.
///
/// Works on `FINE_LEN` samples around the screen's centre, off screen too
/// (a period longer than a fast timebase's screen still reads). A longer screen keeps its
/// own values unless the signal is that fast (> fs / 7); lost periods bring
/// the first reading down to 0.05 fs at worst, so below 0.04 fs there is
/// nothing to check. The pulses of such a fast signal are the whole periods on
/// the screen.
pub fn fine_timing<S: Src + ?Sized>(rec: &S, at: usize, n: usize, fs: f32, v_0: f32, v_k: f32, r: &mut Results) {
    let short = n < crate::scope::COLS;
    if !(short || r.v[0] > 0.04 * fs) {
        return;
    }
    let len = FINE_LEN.min(rec.len());
    let s0 = (at + n / 2).saturating_sub(len / 2).min(rec.len() - len);
    let q = measure(&View { rec, s0, len, fine: true }, fs * FINE as f32, v_0, v_k);
    let fast = q.v[0] > fs / 7.0;
    if short || fast {
        // Items 0..4, 9 and 18.
        for (id, (v, q)) in r.v.iter_mut().zip(&q.v).enumerate() {
            if 0x4021F >> id & 1 != 0 {
                *v = *q;
            }
        }
    }
    if fast {
        r.v[5] = (n as f32 * q.v[0] / fs) as u32 as f32;
        r.v[6] = r.v[5];
    }
}

/// The Wave view's peak detect record (#337, one min / max pair per block
/// of stream samples). When most pairs span most of the frame's range the
/// signal swings within a block: its timing in the record is the pairs'
/// alternation, not the signal's, and may alias to a plausible value
/// (a 3.6 kHz sine at 20 ms/div read "Freq: 1.20kHz"); the mean and the RMS
/// weigh one minimum and one maximum per block, whatever the duty (a 6 %
/// pulse train read Vavg 50 %). Those items are "--" then; Vpp, Vmax and
/// Vmin (the envelope's) stay. Below the block rate a pair still holds an
/// edge as one high and one low sample, and a pulse within one block as one
/// high sample, so the duty, the widths, Vavg and Vrms are off by up to a
/// pair per edge: they need PEAK_MIN_SPP record samples per period (2 per
/// edge = 3 % of the period at most), else only the frequency and the
/// period stay (a 600 Hz pulse of 4 stream samples at 20 ms/div read duty
/// 12.5 % of 6.25 %).
#[inline(never)] // .cold (link-native.x): peak detect bands only, once per frame
pub fn peak_timing<S: Src + ?Sized>(d: &S, r: &mut Results, fs: f32) {
    if r.v[0] > 0.26 * fs || peak_unresolved(d) {
        for id in [0, 9, 1, 2, 3, 4, 5, 6, 11, 18, 19] {
            r.v[id] = f32::NAN;
        }
    } else if r.v[0] * PEAK_MIN_SPP > fs {
        for id in [1, 2, 3, 4, 5, 6, 11, 18, 19] {
            r.v[id] = f32::NAN;
        }
    }
}

/// Record samples per period the peak detect record needs for the duty,
/// the widths, Vavg and Vrms (`peak_timing`).
pub const PEAK_MIN_SPP: f32 = 64.0;

/// More than half of the pairs span over 60 % of the frame's range, for
/// either pair alignment (the frame may start on a pair's second sample).
/// A signal below the block rate keeps most pairs narrow: a square's only
/// wide pairs hold its edges; a sine at a quarter of the record rate has
/// about a third of its pairs wide.
#[inline(never)] // .cold (link-native.x), with peak_timing
pub fn peak_unresolved<S: Src + ?Sized>(d: &S) -> bool {
    let n = d.len();
    if n < 8 {
        return false;
    }
    let (mut lo, mut hi) = (u16::MAX, 0u16);
    for i in 0..n {
        let c = d.at(i);
        lo = lo.min(c);
        hi = hi.max(c);
    }
    let thr = (hi.saturating_sub(lo) as u32 * 3 / 5) as u16;
    if thr == 0 {
        return false;
    }
    (0..2).any(|o| {
        let (mut wide, mut pairs) = (0u32, 0u32);
        let mut i = o;
        while i + 1 < n {
            let (a, b) = (d.at(i), d.at(i + 1));
            wide += (a.abs_diff(b) > thr) as u32;
            pairs += 1;
            i += 2;
        }
        wide * 2 > pairs
    })
}

/// RMS of v_0 + v_k c over `n` samples with code sum `s1` and code square
/// sum `s2`: the mean's square and the variance. The variance is exact in
/// integers (n s2 < 2^50), so a large offset costs no digits.
#[inline(never)]
fn rms(n: u32, s1: u32, s2: u64, v_0: f32, v_k: f32) -> f32 {
    let nf = n as f32;
    let mean = v_0 + v_k * (s1 as f32 / nf);
    let k = v_k / nf;
    sqrt(mean * mean + k * k * (n as u64 * s2 - s1 as u64 * s1 as u64) as f32)
}

/// `compute` on codes with volts = v_0 + v_k * code. Per sample only integer
/// work (device check 2026-10-21: 11.4 ms per frame on the device with f32
/// sums and float compares): a histogram (min / max / top / base and the
/// mean / RMS moments come from it), then the edge state machine on integer
/// thresholds, which keeps the high time and the moments of Vcrm at the
/// edges. The
/// sums are exact (integer moments), so the values match the old f32 running
/// sums to their rounding.
pub fn compute_codes<S: Src + ?Sized>(d: &S, fs: f32, v_0: f32, v_k: f32) -> Results {
    measure(&View { rec: d, s0: 0, len: d.len(), fine: false }, fs, v_0, v_k)
}

/// A 50 % crossing: its place and the time spent above 50 % before it, in
/// 1/256 sample, its sample, and the sums of the codes before that.
#[derive(Clone, Copy, Default)]
struct Edge {
    pos: i32,
    high: i32,
    n: u32,
    c1: u32,
    c2: u64,
}

/// `compute_codes`. Between the samples the levels are the extremes, not a
/// plateau (a fast sine's points repeat every few periods and pile up on
/// levels that look like one), and the thresholds 20 / 80 %, inside the ringing of an edge.
// Region A2 (zero-wait, like B): B is full on the developer build.
#[inline(never)]
#[cfg_attr(target_os = "none", link_section = ".text.a2.scope_measure")]
fn measure<S: Src + ?Sized>(d: &View<S>, fs: f32, v_0: f32, v_k: f32) -> Results {
    let mut r = Results { v: [f32::NAN; 20] };
    let n = d.len();
    if n < 4 {
        return r;
    }
    let volts = |c: f32| v_0 + v_k * c;
    let mut hist = [0u16; 1024];
    let mut blk = [0u16; BLOCK];
    for i in 0..n {
        if i % BLOCK == 0 {
            d.fill(i, &mut blk);
        }
        let c = (blk[i % BLOCK] & 0x3FF) as usize;
        hist[c] = hist[c].saturating_add(1);
    }
    let (mut lo, mut hi) = (1023u16, 0u16);
    let (mut s1, mut s2) = (0u32, 0u64);
    for (c, &h) in hist.iter().enumerate() {
        if h != 0 {
            lo = lo.min(c as u16);
            hi = c as u16;
            s1 += h as u32 * c as u32;
            s2 += h as u64 * (c * c) as u64;
        }
    }
    let (vmax, vmin) = (volts(hi as f32), volts(lo as f32));
    r.v[12] = vmax;
    r.v[13] = vmin;
    r.v[19] = volts(s1 as f32 / n as f32);
    r.v[11] = rms(n as u32, s1, s2, v_0, v_k);
    let clipped = lo == 0 || hi >= 1023;
    r.v[10] = if clipped { f32::NAN } else { vmax - vmin };
    // Top / base: most populated bin in the upper / lower 30 % band, when
    // it is a plateau: the band's best three-bin window holds at least 4x
    // the band's mean for three bins (a wide band), or at least half of the
    // band's samples (a narrow band: a small square, where 4x the mean is
    // more than the whole band). Else (a triangle or ramp fills the band
    // evenly, so its "mode" is any bin of the band) the extreme, Vmax /
    // Vmin (#129).
    let pp_c = (hi - lo) as f32;
    let top_from = (hi as f32 - 0.3 * pp_c) as usize;
    let base_to = (lo as f32 + 0.3 * pp_c) as usize;
    let mode_in = |a: usize, b: usize, ext: usize| -> usize {
        let b = b.min(1023);
        let (mut best, mut sum, mut win) = (a, 0usize, 0usize);
        for i in a..=b {
            sum += hist[i] as usize;
            if hist[i] > hist[best] {
                best = i;
            }
            let w: usize = hist[i.saturating_sub(1).max(a)..=(i + 1).min(b)].iter().map(|&h| h as usize).sum();
            win = win.max(w);
        }
        if win * (b + 1 - a) >= 12 * sum || 2 * win >= sum { best } else { ext }
    };
    let tb = mode_in(top_from, hi as usize, hi as usize);
    let bb = mode_in(lo as usize, base_to, lo as usize);
    let (vtop, vbas) = (volts(tb as f32), volts(bb as f32));
    r.v[14] = vtop;
    r.v[15] = vbas;
    r.v[16] = if bb == 0 || tb == 1023 { f32::NAN } else { vtop - vbas };
    // Edge analysis on codes: 10 / 50 / 90 % of base..top.
    let (tb, bb, k) = if d.fine { (hi as usize, lo as usize, 0.2) } else { (tb, bb, 0.1) };
    if tb > bb + 4 {
        let span = (tb - bb) as f32;
        let l10 = bb as f32 + k * span;
        let l50 = bb as f32 + 0.5 * span;
        let l90 = bb as f32 + (1.0 - k) * span;
        // The same tests on integer codes (all three levels are > 0):
        // c >= l <=> c >= ceil(l); c <= l <=> c <= floor(l).
        let ceil = |l: f32| -> u16 {
            let f = l as u16;
            if (f as f32) < l { f + 1 } else { f }
        };
        let (h50, h90, f10) = (ceil(l50), ceil(l90), l10 as u16);
        let l50q = (l50 * 256.0) as i32;
        // State: true = high (passed 90 %), false = low (passed 10 %).
        let mut state: Option<bool> = None;
        // The first and the last falling [0] and rising [1] edge, and their
        // number. Falling ones too: a frame of two periods triggered on a
        // rising edge has one whole rise inside (the other two sit on its
        // ends) but two falls (the DMM wave view at 5 ms/div with 40 Hz
        // showed "Freq: --").
        let mut edge = [[Edge::default(); 2]; 2];
        let mut count = [0u32; 2];
        // The last 50 % crossing, the sums up to this sample, and where the
        // level last rose.
        let (mut cross, mut sum) = (Edge::default(), Edge::default());
        let mut up = 0;
        let mut prev = lo;
        for i in 0..n {
            if i % BLOCK == 0 {
                d.fill(i, &mut blk);
            }
            let c = blk[i % BLOCK];
            if (c >= h50) != (prev >= h50) || i == 0 {
                // Linear between the two samples.
                let (cq, dc) = ((c as i32) << 8, c as i32 - prev as i32);
                sum.pos = ((i as i32) << 8) - if i == 0 { 0 } else { (cq - l50q) / dc };
                if c >= h50 {
                    up = sum.pos;
                } else if i != 0 {
                    sum.high += sum.pos - up;
                }
                sum.n = i as u32;
                cross = sum;
            }
            prev = c;
            sum.c1 += c as u32;
            sum.c2 += (c as u32 * c as u32) as u64;
            let now = if c >= h90 {
                Some(true)
            } else if c <= f10 {
                Some(false)
            } else {
                state
            };
            if now != state {
                if state.is_some() {
                    let k = (now == Some(true)) as usize;
                    if count[k] == 0 {
                        edge[k][0] = cross;
                    }
                    edge[k][1] = cross;
                    count[k] += 1;
                }
                state = now;
            }
        }
        // Whole cycles between the first and the last rise, else fall.
        let k = (count[1] >= 2) as usize;
        let [a, b] = edge[k];
        if count[k] >= 2 && b.pos > a.pos {
            let cycles = (count[k] - 1) as f32;
            let len = (b.pos - a.pos) as f32;
            let high = (b.high - a.high) as f32;
            r.v[0] = fs * 256.0 * cycles / len;
            r.v[9] = 1.0 / r.v[0];
            r.v[1] = high * 100.0 / len;
            r.v[2] = 100.0 - r.v[1];
            r.v[3] = high / len * r.v[9];
            r.v[4] = r.v[9] - r.v[3];
            r.v[18] = rms(b.n - a.n, b.c1 - a.c1, b.c2 - a.c2, v_0, v_k);
        }
        r.v[5] = count[0] as f32;
        r.v[6] = count[1] as f32;
    }
    r
}

/// "label value unit" in the stock style (<= 15 chars).
#[allow(dead_code)] // tools (ui-render); the app uses format_unit
pub fn format<'a>(buf: &'a mut [u8; 24], id: u8, v: f32) -> &'a str {
    format_unit(buf, id, v, false)
}

/// `format`; `amps`: the vertical items are currents (the DMM wave view's
/// A rows): "Irms: 12.3mA" instead of "Vrms: 12.3mV".
pub fn format_unit<'a>(buf: &'a mut [u8; 24], id: u8, v: f32, amps: bool) -> &'a str {
    let (name, unit) = ITEMS.iter().find(|i| i.0 == id).map(|i| (i.1, i.2)).unwrap_or(("?", Unit::V));
    let amps = amps && unit == Unit::V;
    let mut n = 0;
    let mut put = |b: &mut [u8; 24], s: &[u8]| {
        let k = s.len().min(24 - n);
        b[n..n + k].copy_from_slice(&s[..k]);
        n += k;
    };
    if amps && name.starts_with('V') {
        put(buf, b"I");
        put(buf, &name.as_bytes()[1..]);
    } else {
        put(buf, name.as_bytes());
    }
    put(buf, b":");
    if !v.is_finite() || (v < 0.0 && unit != Unit::V) {
        put(buf, b" --");
        return core::str::from_utf8(&buf[..n]).unwrap_or("");
    }
    // Scale on a value nudged up by 1e-6 so 0.999999e-3 s shows as 1.00 ms.
    let v = v * 1.000_001;
    let (scaled, pre): (f32, &str) = match unit {
        Unit::V => {
            let a = v.abs();
            if a >= 1e3 {
                (v / 1e3, "kV")
            } else if a >= 1.0 || a == 0.0 {
                (v, "V")
            } else if a >= 1e-3 {
                (v * 1e3, "mV")
            } else {
                (v * 1e6, "uV")
            }
        }
        Unit::Hz => {
            if v >= 1e6 {
                (v / 1e6, "MHz")
            } else if v >= 1e3 {
                (v / 1e3, "kHz")
            } else if v >= 1.0 {
                (v, "Hz")
            } else {
                (v * 1e3, "mHz")
            }
        }
        Unit::S => {
            if v >= 1.0 {
                (v, "s")
            } else if v >= 1e-3 {
                (v * 1e3, "ms")
            } else if v >= 1e-6 {
                (v * 1e6, "us")
            } else {
                (v * 1e9, "ns")
            }
        }
        Unit::Pct => (v, "%"),
        Unit::N => (v, ""),
    };
    let a = scaled.abs();
    let dec = if unit == Unit::N {
        0
    } else if a < 9.995 {
        2
    } else if a < 99.95 {
        1
    } else {
        0
    };
    let mut t = [0u8; 16];
    let s = crate::dmm::format(&mut t, scaled, dec);
    put(buf, s.as_bytes());
    if amps {
        // The prefix only, then the unit (pre = "kV" / "V" / "mV" / "uV").
        put(buf, &pre.as_bytes()[..pre.len() - 1]);
        put(buf, b"A");
    } else {
        put(buf, pre.as_bytes());
    }
    core::str::from_utf8(&buf[..n]).unwrap_or("")
}
