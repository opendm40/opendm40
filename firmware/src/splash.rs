//! Boot splash (owner 2026-10-26: "at least show 'Loading'"): "opendm40",
//! the version, "Loading..." and a progress bar that `step` advances once per boot phase (native.rs pre_main, then
//! main.rs up to the first frame, which replaces the splash); `note` under
//! it on a slow first start (calbackup.rs rewriting a file, mostly the
//! INFO/ mirror of vdisk.rs `mirror_boot`).
//!
//! A submodule of native.rs, so its code and data are region C (.cold,
//! link-native.x `8opendm406native`): it only runs before the main loop.
//!
//! Background image: a 480 x 320 SPLASH.BMP in the root of the SPI-flash
//! disk (the USB drive; any format gallery.rs reads except RLE4, not
//! scaled) is drawn under the splash, darkened behind the text and the bar
//! (`BOX`, and `NOTE_BOX` when the note comes), the text blended over it
//! (stockfont::Over). No file, a damaged one or another size: the plain
//! splash. Read row by row straight from the disk (~0.4 s for 16 bpp: device, 2026-12-04); the
//! note reads its rows again.

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::lcd::{self, Color};
use crate::stockfont::{self as sf, rect, Over};
use crate::ui::{BG, DIM, FG, SEL};

/// Top of "opendm40"; the version, "Loading...", the bar and the note
/// below it at fixed offsets: the block without the note sits a little
/// above the 320-px screen's centre, with the note a little below.
const TOP: i16 = 84;
/// Progress bar: outer frame x, y, w, h (1 px DIM frame, 1 px gap).
const BAR: (i16, i16, i16, i16) = (160, TOP + 114, 160, 8);
/// `note`'s two lines: named statics, so they are region C data (a string
/// literal's section has no module path: region B).
/// At most 48 characters each (stockfont `label`'s MAXG).
static NOTE1: [u8; 46] = *b"First start after update: copying system files";
static NOTE2: [u8; 22] = *b"Later starts are fast.";
const NOTE_FONT: sf::Font = sf::SC_F16;
/// Over the image: the darkened box behind the text and the bar (x, y, w,
/// h), and the note's below it (rows `NOTE_BOX.1 ..`, drawn with the note).
const BOX: (i16, i16, i16, i16) = (32, TOP - 14, 416, 150);
const NOTE_BOX: (i16, i16, i16, i16) = (BOX.0, BOX.1 + BOX.3, BOX.2, 56);
/// `step` calls from the splash to the first frame: pre_main's six
/// phases, then main's App::new.
pub const STEPS: u8 = 7;
#[cfg(not(test))]
const TIM13_CCR1: u32 = 0x4000_1C34;

/// SRAM (`.sram_bss`), as native.rs PHASE: the stack's headroom.
#[cfg_attr(target_os = "none", link_section = ".sram_bss")]
static STEP: AtomicU8 = AtomicU8::new(0);
/// The splash is up and `note` not drawn yet.
#[cfg_attr(target_os = "none", link_section = ".sram_bss")]
static NOTE_DUE: AtomicBool = AtomicBool::new(false);
/// The splash is drawn over the image (`draw_image`).
#[cfg_attr(target_os = "none", link_section = ".sram_bss")]
static IMAGE: AtomicBool = AtomicBool::new(false);

/// Draw the splash and light the backlight (at the backup-SRAM record's
/// level, else the default 55 %; App::new sets the saved level again).
#[cfg(not(test))]
pub fn show() {
    if image::open() {
        draw_image();
    } else {
        draw();
    }
    crate::persist::init();
    // The record's word 1 (App::restore) without the CRC check: a torn
    // record only sets this level until App::new; persist::load would pull
    // an outlined copy into region B.
    let level = crate::persist::stored().map_or(55, |_| (crate::persist::word(1) & 0xFF).clamp(10, 100));
    unsafe { crate::mmio::w32(TIM13_CCR1, level) };
}

/// "v" + the version.
fn version(b: &mut [u8; 24]) -> &str {
    b[0] = b'v';
    let v = crate::ident::VERSION.as_bytes();
    let n = v.len().min(b.len() - 1);
    b[1..1 + n].copy_from_slice(&v[..n]);
    core::str::from_utf8(&b[..1 + n]).unwrap_or("")
}

/// The splash's three lines: (top y, text, colour).
fn lines(ver: &str) -> [(i16, &str, Color); 3] {
    [(TOP, "opendm40", FG), (TOP + 32, ver, DIM), (TOP + 74, crate::tr!("Loading..."), DIM)]
}

/// The splash with an empty bar (tools/ui-render draws it too).
pub fn draw() {
    NOTE_DUE.store(true, Ordering::Relaxed);
    IMAGE.store(false, Ordering::Relaxed);
    lcd::fill_rect(0, 0, lcd::W, lcd::H, BG);
    let mut b = [0u8; 24];
    for (y, t, c) in lines(version(&mut b)) {
        sf::label(sf::ASCII26, rect(0, y, lcd::W as i16, 30), t, c, BG, 8, 1);
    }
    frame();
}

/// The bar's frame, empty.
fn frame() {
    let (x, y, w, h) = BAR;
    lcd::fill_rect(x as u16, y as u16, w as u16, h as u16, DIM);
    lcd::fill_rect(x as u16 + 1, y as u16 + 1, w as u16 - 2, h as u16 - 2, BG);
}

/// The splash over the background image (`image::open` found it; on the
/// host, tools/ui-render, a test picture), with an empty bar.
pub fn draw_image() {
    NOTE_DUE.store(true, Ordering::Relaxed);
    IMAGE.store(true, Ordering::Relaxed);
    let mut b = [0u8; 24];
    let [a, v, l] = lines(version(&mut b)).map(|(y, t, c)| Over::new(sf::ASCII26, rect(0, y, lcd::W as i16, 30), t, c, 8, 1));
    paint(0, lcd::H as i16, BOX, &mut [a, v, l]);
    frame();
}

/// 1/4 of the colour: the box behind the text.
fn dark(c: Color) -> Color {
    (c >> 2) & 0x39E7
}

/// Screen rows y0..y1: the image, the box `bx` darkened, `texts` over it.
/// Region A2 (zero-wait, link-native.x): boot only, and region C had too
/// little room for it in the developer image (`--dev`: < 4 KiB free).
#[inline(never)]
#[cfg_attr(target_os = "none", link_section = ".text.a2.splash_paint")]
fn paint(y0: i16, y1: i16, bx: (i16, i16, i16, i16), texts: &mut [Over]) {
    let mut row = [BG; lcd::W as usize];
    lcd::set_window(0, y0 as u16, lcd::W - 1, y1 as u16 - 1);
    image::rows(y0, y1, &mut row, &mut |y, row| {
        if y >= bx.1 && y < bx.1 + bx.3 {
            for c in &mut row[bx.0 as usize..(bx.0 + bx.2) as usize] {
                *c = dark(*c);
            }
        }
        for t in texts.iter_mut() {
            t.row(y, row);
        }
        for &c in row.iter() {
            lcd::data(c);
        }
    });
}

/// One boot phase done: the bar's next part.
pub fn step() {
    let n = (STEP.load(Ordering::Relaxed) + 1).min(STEPS);
    STEP.store(n, Ordering::Relaxed);
    let (x, y, w, h) = BAR;
    let inner = w - 4;
    let fill = inner * n as i16 / STEPS as i16;
    lcd::fill_rect(x as u16 + 2, y as u16 + 2, fill as u16, h as u16 - 4, SEL);
}

/// Under the bar, once while the splash is up: why this start is slow.
#[inline(never)]
pub fn note() {
    if !NOTE_DUE.swap(false, Ordering::Relaxed) {
        return;
    }
    let [a, b] = [&NOTE1[..], &NOTE2[..]];
    let (a, b) = (core::str::from_utf8(a).unwrap_or(""), core::str::from_utf8(b).unwrap_or(""));
    let r = |i: i16| rect(0, TOP + 140 + 26 * i, lcd::W as i16, 22);
    if IMAGE.load(Ordering::Relaxed) {
        let (y0, h) = (NOTE_BOX.1, NOTE_BOX.3);
        paint(y0, y0 + h, NOTE_BOX, &mut [Over::new(NOTE_FONT, r(0), a, DIM, 8, 0), Over::new(NOTE_FONT, r(1), b, DIM, 8, 0)]);
    } else {
        sf::label(NOTE_FONT, r(0), a, DIM, BG, 8, 0);
        sf::label(NOTE_FONT, r(1), b, DIM, BG, 8, 0);
    }
}

/// The first frame replaced the splash: no `note` from now on.
pub fn done() {
    NOTE_DUE.store(false, Ordering::Relaxed);
}

/// The background image: SPLASH.BMP on the SPI-flash disk.
#[cfg(target_os = "none")]
mod image {
    use super::BG;
    use crate::calbackup::chain_of;
    use crate::gallery::{Bmp, Fmt, BMP_ZERO};
    use crate::lcd::{self, Color};
    use crate::spiflash::SpiFlash;

    const NAME: [u8; 11] = *b"SPLASH  BMP";
    /// Clusters of the file at most: 32 bpp is 150 x 4 KiB.
    const MAX_CL: usize = 160;
    /// Bytes of a stored row at most (32 bpp).
    const MAX_ROW: usize = 4 * lcd::W as usize;
    const SECTOR: u32 = 4096;

    /// The file found by `open`: its header, (first data block, blocks per
    /// cluster), its cluster chain.
    struct File {
        bmp: Bmp,
        data: u32,
        spc: u32,
        cl: [u16; MAX_CL],
    }

    #[link_section = ".sram_bss"]
    static mut FILE: File = File { bmp: BMP_ZERO, data: 0, spc: 0, cl: [0; MAX_CL] };

    fn file() -> &'static mut File {
        unsafe { &mut *core::ptr::addr_of_mut!(FILE) }
    }

    /// Find SPLASH.BMP and check its header: true = draw over it.
    pub fn open() -> bool {
        let f = file();
        let mut disk = SpiFlash::new();
        let Some((data, spc, size, _)) = chain_of(&mut disk, &NAME, &mut f.cl) else {
            return false;
        };
        (f.data, f.spc) = (data, spc);
        let mut h = [0u8; 256];
        let n = (size as usize).min(h.len());
        if !disk.read_at(f.addr(0), &mut h[..n]) {
            return false;
        }
        match Bmp::parse(&h[..n], size) {
            Ok(b) if b.w == lcd::W as u32 && b.h == lcd::H as u32 && b.fmt != Fmt::Rle4 && b.row as usize <= MAX_ROW => {
                f.bmp = b;
                true
            }
            _ => false,
        }
    }

    impl File {
        /// Flash address of file byte `o`, and the bytes from there to the
        /// end of its cluster.
        fn at(&self, o: u32) -> (u32, u32) {
            let cb = self.spc * SECTOR;
            let c = self.cl.get((o / cb) as usize).copied().unwrap_or(2) as u32;
            ((self.data + (c - 2) * self.spc) * SECTOR + o % cb, cb - o % cb)
        }

        fn addr(&self, o: u32) -> u32 {
            self.at(o).0
        }
    }

    /// Screen rows y0..y1 of the image, top to bottom, each into `row` and
    /// then to `f`. A row that cannot be read is BG.
    pub fn rows(y0: i16, y1: i16, row: &mut [Color; lcd::W as usize], f: &mut dyn FnMut(i16, &mut [Color; lcd::W as usize])) {
        let fl = file();
        let b = fl.bmp;
        let mut disk = SpiFlash::new();
        let mut raw = [0u8; MAX_ROW];
        let len = b.row as usize;
        for y in y0..y1 {
            let k = if b.up { b.h - 1 - y as u32 } else { y as u32 };
            let o = b.off + k * b.row;
            let mut got = 0;
            let mut ok = true;
            while ok && got < len {
                let (a, left) = fl.at(o + got as u32);
                let take = (len - got).min(left as usize);
                ok = disk.read_at(a, &mut raw[got..got + take]);
                got += take;
            }
            for (x, c) in row.iter_mut().enumerate() {
                let (p, n) = b.pix(x as u32);
                *c = if ok { b.color(&raw[p as usize..(p + n) as usize], x as u32) } else { BG };
            }
            f(y, row);
            crate::wdt::kick_if_feeding();
        }
    }
}

/// tools/ui-render: no disk; a test picture, light (the box's worst case)
/// with dark stripes.
#[cfg(not(target_os = "none"))]
#[allow(dead_code)]
mod image {
    use crate::lcd::{self, Color};

    pub fn open() -> bool {
        false
    }

    pub fn rows(y0: i16, y1: i16, row: &mut [Color; lcd::W as usize], f: &mut dyn FnMut(i16, &mut [Color; lcd::W as usize])) {
        for y in y0..y1 {
            for (x, c) in row.iter_mut().enumerate() {
                let (r, g, b) = (200 + (x * 55 / 480) as u16, 170 + (y as u16 * 60 / 320), 230u16);
                let s = if (x as i16 + y) / 24 % 5 == 0 { 3 } else { 1 };
                *c = ((r / s) & 0xF8) << 8 | ((g / s) & 0xFC) << 3 | (b / s) >> 3;
            }
            f(y, row);
        }
    }
}
