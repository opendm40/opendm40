"""Custom symbols for the DM40 DMM schematic (lib "DM40")."""

from kisch import custom_symbol, g_rect, g_poly, g_circle, g_arc, g_text

L = 2.54


def ic(lib_id, ref, value, left=(), right=(), top=(), bottom=(), w=None, h=None,
       pin_len=2.54, desc="", hidden=(), fields="below"):
    """Box IC. Each side: list of (num, name[, type]) or None for a gap.

    Pins are spaced 2.54 mm; the box leaves room for the pin names so that
    names on adjacent sides never overlap."""
    import math
    cw = 1.15  # approximate width of a 1.27 mm character

    def names(lst):
        return [it[1] for it in lst if it is not None]

    def up(v):
        return math.ceil(v / L - 1e-6) * L

    mt = up(max([len(n) for n in names(top)] or [0]) * cw + 1.6) if names(top) else 0
    mb = up(max([len(n) for n in names(bottom)] or [0]) * cw + 1.6) if names(bottom) else 0
    ml = max([len(n) for n in names(left)] or [0]) * cw + 1.6
    mr = max([len(n) for n in names(right)] or [0]) * cw + 1.6
    rows = max(len(left), len(right), 1)
    cols = max(len(top), len(bottom), 1)
    hh = mt + mb + (rows + 1) * L
    if h:
        hh = max(hh, h)
    ww = up(ml + mr + (cols - 1) * L + 2 * L) if (top or bottom) else up(ml + mr + 2.54)
    if w:
        ww = max(ww, up(w))
    hh = up(hh)
    x0, x1 = -ww / 2, ww / 2
    # keep pins on the 2.54 grid: box edges on a 1.27 grid when the size is odd
    y0 = up(hh / 2) if (hh / L) % 2 == 0 else hh / 2
    y0 = round(y0 / 1.27) * 1.27
    y1 = y0 - hh
    pins = []

    def side(lst, fn):
        for i, it in enumerate(lst):
            if it is None:
                continue
            num, name, typ = (list(it) + ["passive"])[:3]
            x, y, a = fn(i)
            pins.append(dict(num=num, name=name, x=x, y=y, angle=a, length=pin_len, type=typ))

    ytop = y0 - mt - L
    side(left, lambda i: (x0 - pin_len, ytop - L * i, 0))
    side(right, lambda i: (x1 + pin_len, ytop - L * i, 180))
    nt, nb = len(top), len(bottom)
    xs = x0 + up(ml + 0.5) if (ml + mr + (cols - 1) * L) <= ww else x0 + L
    # centre the top / bottom rows in the box, on the grid
    span = (cols - 1) * L
    xs = round((-span / 2) / L) * L
    side(top, lambda i: (xs + i * L, y0 + pin_len, 270))
    side(bottom, lambda i: (xs + i * L, y1 - pin_len, 90))
    for num, name in hidden:
        pins.append(dict(num=num, name=name, x=0, y=0, angle=0, length=0, type="no_connect", hide=True))
    body = [g_rect(x0, y0, x1, y1, fill="background")]
    if fields == "inside":
        ra, va = (0, 1.905, 0, None), (0, -1.905, 0, None)
    elif fields == "above":
        ra, va = (x0, y0 + 3.81, 0, "left"), (x0, y0 + 1.27, 0, "left")
    else:
        ra, va = (x0, y0 + 1.27, 0, "left"), (x0, y1 - 1.27, 0, "left")
    ls = custom_symbol(lib_id, ref, value, body, pins, desc=desc, ref_at=ra, val_at=va)
    return ls


def hy3131():
    """Pins arranged like the Hycon datasheet's typical application circuit
    (DS-HY3131 p. 10): input pins down the left, op-amp / filter pins along
    the top, MCU side and crystal on the right, references and supply along
    the bottom. Gaps leave room for the parts at the pins."""
    g = lambda n: [None] * n
    left = []
    for it in [(37, "PA9"), (38, "PA8"), (39, "PA7"), (40, "PA6"), (41, "PA5"), (42, "PA4"),
               (43, "PA3"), (44, "PA2"), (45, "PA1"), (46, "PA0"), (47, "RLU"), (8, "PB5")]:
        left += [it] + g(2)
    left += (g(1) + [(16, "PB0")] + g(2) + [(17, "PB8")] + g(4) + [(1, "RLD")] + g(8) + [(15, "PB1")] + g(1) +
             [(11, "PB2")] + g(1) + [(10, "PB3")])
    top = ([(18, "OP1N", "input")] + g(4) + [(19, "OP1O", "output")] + g(4) + [(9, "PB4")] + g(8) +
           [(20, "OP2N", "input")] + g(4) + [(21, "OP2O", "output")] + g(2) + [(22, "FTP")] + g(4) +
           [(23, "FTN")] + g(2) + [(7, "PB6")] + g(2) + [(6, "PB7")])
    right = (g(3) + [(34, "CNT", "input")] + g(8) + [(33, "CMP", "output")] + g(7) + [(32, "DO", "output")] + g(1) +
             [(31, "DI", "input")] + g(1) + [(30, "CK", "input")] + g(1) + [(29, "CS", "input")] + g(5) +
             [(28, "XIN", "input")] + g(2) + [(27, "XOUT", "output")])
    bottom = ([(4, "REFO")] + g(4) + [(3, "AGND")] + g(4) + [(13, "ACM")] + g(4) + [(5, "VSSA", "power_in")] + g(4) +
              [(35, "VSS", "power_in")] + g(4) + [(14, "VDDA", "power_in")] + g(4) + [(25, "VDD", "power_in")])
    # pins 2, 12, 24, 26, 36, 48 are NC and left out of the symbol
    return ic("DM40:HY3131", "U", "HY3131", left, right, top, bottom,
              desc="Hycon HY3131 50000-count DMM analog front end, LQFP-48 (pins 2, 12, 24, 26, 36, 48 NC)",
              fields="inside")


def ca_is3741():
    left = [(1, "VDDA", "power_in"), None, (3, "VI1", "input"), (4, "VI2", "input"),
            (5, "VI3", "input"), (6, "VO4", "output"), None, (7, "ENA", "input"), None,
            (2, "GNDA", "power_in"), (8, "GNDA", "passive")]
    right = [(16, "VDDB", "power_in"), None, (14, "VO1", "output"), (13, "VO2", "output"),
             (12, "VO3", "output"), (11, "VI4", "input"), None, (10, "ENB", "input"), None,
             (15, "GNDB", "power_in"), (9, "GNDB", "passive")]
    ls = ic("DM40:CA-IS3741", "U", "CA-IS3741HW", left, right, w=15.24,
            desc="Chipanalog quad digital isolator, 3 forward / 1 reverse, SOIC-16W")
    # isolation barrier: dashed line in the middle
    ls.node[-2] += []  # keep body
    return ls


def max6190():
    left = [(2, "IN", "power_in"), None, (4, "GND", "power_in")]
    right = [(6, "OUT", "power_out"), None, None]
    return ic("DM40:MAX6190", "U", "MAX6190", left, right, w=10.16,
              desc="1.25 V precision series reference, SO-8 (pins 1, 3, 5, 7, 8 not connected)")


def cn8021b():
    left = [(3, "INA", "input"), (6, "INB", "input")]
    right = [(4, "OUTA", "output"), (1, "OUTB", "output")]
    return ic("DM40:CN8021B", "U", "CN8021B", left, right, top=[(5, "VDD", "power_in")],
              bottom=[(2, "GND", "power_in")], w=12.7,
              desc="ChipNorth bidirectional latching-relay driver, SOT-23-6; IN 00 = outputs Hi-Z", fields="above")


def vps8504b():
    left = [(5, "VIN", "power_in"), (1, "EN", "input"), (3, "CLK", "input")]
    right = [(6, "VD1", "open_collector"), None, (4, "VD2", "open_collector")]
    return ic("DM40:VPS8504B", "U", "VPS8504B", left, right, bottom=[(2, "GND", "power_in")], w=10.16,
              desc="Push-pull transformer driver, SOT-23-6", fields="above")


def jack():
    """Banana jack: one pin at the bottom of a ring."""
    body = [g_circle(0, 1.524, 1.524, width=0.254), g_circle(0, 1.524, 0.635, width=0.254, fill="outline")]
    pins = [dict(num=1, name="~", x=0, y=-2.54, angle=90, length=2.54)]
    return custom_symbol("DM40:Jack", "J", "Jack", body, pins, hide_pin_numbers=True, hide_pin_names=True,
                         ref_at=(2.54, 2.54, 0), val_at=(2.54, 0.508, 0), desc="4 mm banana jack")


def testpoint():
    body = [g_circle(0, 0.762, 0.762, width=0.1524)]
    pins = [dict(num=1, name="~", x=0, y=0, angle=90, length=0)]
    return custom_symbol("DM40:TP", "TP", "TP", body, pins, hide_pin_numbers=True, hide_pin_names=True,
                         ref_at=(1.27, 1.524, 0), val_at=(1.27, 0, 0), desc="Test pad")


def ptc():
    """PTC thermistor drawn like a resistor with the slanted line."""
    body = [g_rect(-1.016, 2.54, 1.016, -2.54, fill="none"),
            g_poly([(-2.032, -3.048), (-2.032, -2.032), (2.032, 2.032)], width=0.1524),
            g_text("+t°", 2.6, -2.2, 0.9)]
    pins = [dict(num=1, name="~", x=0, y=3.81, angle=270, length=1.27),
            dict(num=2, name="~", x=0, y=-3.81, angle=90, length=1.27)]
    return custom_symbol("DM40:PTC", "PTC", "PTC", body, pins, hide_pin_numbers=True, hide_pin_names=True,
                         desc="PTC thermistor")


def all_symbols():
    return [hy3131(), ca_is3741(), max6190(), cn8021b(), vps8504b(), jack(), testpoint(), ptc(),
            relay_hfd4(), transformer_ct(), ldo_adj(), nmos_dual_antipar(), mcu()]


def mcu():
    """The MCU pins that reach the multimeter part, in the row order of the isolation sheet."""
    g = lambda n: [None] * n
    right = ([(78, "PC10"), (80, "PC12"), (83, "PD2"), (79, "PC11")] + g(10) + [(97, "PE0")] + g(8) + [(98, "PE1")] +
             g(8) + [(64, "PC7")] + g(8) + [(68, "PA9"), (69, "PA10")] + g(13) + [(1, "PE2")] + g(1))
    return ic("DM40:MCU_DMM", "U", "GD32F427VGT6", (), right, w=17.78, fields="above",
              desc="GD32F427VGT6, LQFP-100: only the pins used by the multimeter part")


def relay_hfd4():
    """HFD4/3-LS: 1-coil latching DPDT. Unit 1 coil (1, 8), units 2 / 3 poles.

    Pin numbers per the Hongfa drawing: coil 1 (+ set) / 8; pole 1: common 3,
    reset contact 2, set contact 4; pole 2: common 6, reset 7, set 5."""
    coil = [g_rect(-2.54, 1.524, 2.54, -1.524, fill="none"),
            g_poly([(-2.54, -1.524), (2.54, 1.524)], width=0.1524),
            g_text("+", 1.6, 3.4, 1.0)]
    def pole():
        return [g_poly([(-2.54, 0), (2.286, 2.032)], width=0.254),
                g_circle(-2.54, 0, 0.381, fill="outline"),
                g_circle(2.794, 2.54, 0.381), g_circle(2.794, -2.54, 0.381),
                ]
    pins = [dict(num=1, name="+", x=0, y=5.08, angle=270, length=3.556, unit=1),
            dict(num=8, name="-", x=0, y=-5.08, angle=90, length=3.556, unit=1),
            dict(num=3, name="C1", x=-5.08, y=0, angle=0, length=2.54, unit=2),
            dict(num=2, name="R1", x=5.08, y=2.54, angle=180, length=1.905, unit=2),
            dict(num=4, name="S1", x=5.08, y=-2.54, angle=180, length=1.905, unit=2),
            dict(num=6, name="C2", x=-5.08, y=0, angle=0, length=2.54, unit=3),
            dict(num=7, name="R2", x=5.08, y=2.54, angle=180, length=1.905, unit=3),
            dict(num=5, name="S2", x=5.08, y=-2.54, angle=180, length=1.905, unit=3)]
    return custom_symbol("DM40:HFD4_L", "K", "HFD4/3-LS", {1: coil, 2: pole(), 3: pole()}, pins,
                         hide_pin_names=True, units=3, ref_at=(0, 6.35, 0), val_at=(0, -6.35, 0),
                         desc="Hongfa HFD4/3-LS, 3 V single-coil latching DPDT (R = reset, S = set position)")


def transformer_ct():
    """Push-pull transformer, centre tap on both windings."""
    body = []
    for side, x in ((-1, -2.54), (1, 2.54)):
        for i in range(4):
            yc = 3.81 - 2.54 * i
            m = (x + (1.27 if side < 0 else -1.27), yc)
            body.append(g_arc((x, yc + 1.27), m, (x, yc - 1.27), width=0.254))
    body += [g_poly([(-0.508, 5.08), (-0.508, -5.08)], width=0.254),
             g_poly([(0.508, 5.08), (0.508, -5.08)], width=0.254)]
    pins = [dict(num=1, name="P1", x=-7.62, y=5.08, angle=0, length=5.08),
            dict(num=2, name="PC", x=-7.62, y=0, angle=0, length=5.08),
            dict(num=3, name="P2", x=-7.62, y=-5.08, angle=0, length=5.08),
            dict(num=4, name="S1", x=7.62, y=5.08, angle=180, length=5.08),
            dict(num=5, name="SC", x=7.62, y=0, angle=180, length=5.08),
            dict(num=6, name="S2", x=7.62, y=-5.08, angle=180, length=5.08)]
    return custom_symbol("DM40:Transformer_CT", "T", "Transformer", body, pins, hide_pin_names=True,
                         ref_at=(0, 7.62, 0), val_at=(0, -7.62, 0),
                         desc="Isolation transformer, centre-tapped primary and secondary (pin numbers not verified)")


def ldo_adj():
    left = [(1, "VIN", "power_in"), (3, "EN", "input")]
    right = [(5, "VOUT", "power_out"), (4, "ADJ", "input")]
    return ic("DM40:LDO_ADJ", "U", "LDO", left, right, bottom=[(2, "GND", "power_in")], w=12.7,
              desc="Adjustable LDO, SOT-23-5 (marking J610, part not identified)", fields="above")



def nmos_dual_antipar():
    """Dual N-MOSFET (RU30J30M / S6694, PDFN5x6) as used on the DM40 V1.2:
    pins 2-7 (D1 and S2) on one net, the pad (S1 = D2) on the other, G1 = G2.
    Drawn as two FETs side by side, anti-parallel between the top pin (2, with
    3-7 hidden and stacked) and the pad pin (9); the gate pin 1 carries G2
    (pin 8, hidden, stacked)."""
    def fet(x0, mirror, src_top):
        d = -1 if mirror else 1          # gate side: left (d = 1) or right (d = -1)
        gx, cx = x0 - 2.54 * d, x0 - 1.778 * d
        b = [g_poly([(gx, -1.27), (gx, 1.27)], width=0.254),
             g_poly([(cx, -1.524), (cx, 1.524)], width=0.254),
             g_poly([(cx, 1.016), (x0, 1.016), (x0, 2.54)], width=0.1524),
             g_poly([(cx, -1.016), (x0, -1.016), (x0, -2.54)], width=0.1524)]
        ys = 1.016 if src_top else -1.016  # arrow on the source lead, pointing to the channel
        b.append(g_poly([(cx + 0.254 * d, ys), (cx + 1.016 * d, ys + 0.381), (cx + 1.016 * d, ys - 0.381),
                         (cx + 0.254 * d, ys)], width=0.1524, fill="outline"))
        return b
    body = fet(-1.27, False, False) + fet(1.27, True, True)
    body += [g_poly([(-1.27, 2.54), (1.27, 2.54)], width=0.1524),
             g_poly([(-1.27, -2.54), (1.27, -2.54)], width=0.1524),
             g_poly([(-3.81, -1.27), (-3.81, -5.08), (-0.762, -5.08)], width=0.1524),
             g_arc((-0.762, -5.08), (0, -4.318), (0.762, -5.08), width=0.1524),
             g_poly([(0.762, -5.08), (3.81, -5.08), (3.81, -1.27)], width=0.1524)]
    pins = [dict(num=2, name="D1/S2", x=0, y=5.08, angle=270, length=2.54),
            dict(num=9, name="S1/D2", x=0, y=-7.62, angle=90, length=5.08),
            dict(num=1, name="G", x=-7.62, y=-5.08, angle=0, length=3.81)]
    pins += [dict(num=n, name="D1/S2", x=0, y=5.08, angle=270, length=2.54, hide=True) for n in (3, 4, 5, 6, 7)]
    pins += [dict(num=8, name="G", x=-7.62, y=-5.08, angle=0, length=3.81, hide=True)]
    return custom_symbol("DM40:NMOS_Dual_AntiPar", "Q", "RU30J30M", body, pins, hide_pin_names=True,
                         hide_pin_numbers=True, ref_at=(5.08, 1.27, 0, "left"), val_at=(5.08, -1.27, 0, "left"),
                         desc="Dual N-MOSFET used anti-parallel: pins 2-7 (D1, S2) one net, pad 9 (S1 = D2) the other, G1 = G2")
