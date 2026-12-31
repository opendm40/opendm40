"""DM40 DMM front end, simplified schematic (board V1.2; facts: hw/README.md "DMM front end").

Render: python3 dmm_frontend.py  (needs schemdraw; writes dmm_frontend.svg)
"""
import os

import schemdraw
import schemdraw.elements as elm

schemdraw.use('svg')
schemdraw.config(unit=2, inches_per_unit=0.46, fontsize=13, lw=1.5, bgcolor='white',
                 font='Arial, Helvetica, sans-serif')

GREY = '#808080'     # inferred
RED = '#c03030'      # isolation barrier
FS = 13              # label size


def wire(d, *pts):
    for p, q in zip(pts, pts[1:]):
        d += elm.Line().at(p).to(q)


def text(d, xy, s, halign='center', color='black', size=FS):
    d += elm.Label().at(xy).label(s, halign=halign, color=color, fontsize=size).zorder(4)


def box(d, x0, y0, x1, y1, s, size=FS):
    d += elm.Rect(corner1=(x0, y0), corner2=(x1, y1), fill='white').at((0, 0)).theta(0).zorder(3)
    text(d, ((x0 + x1) / 2, (y0 + y1) / 2), s, size=size)


def jack(d, xy, name, halign):
    d += elm.Dot(open=True, radius=0.18).at(xy)
    dx = 0.35 if halign == 'left' else -0.35
    text(d, (xy[0] + dx, xy[1]), name, halign=halign, size=13)


with schemdraw.Drawing(show=False) as d:
    # ---- HY3131 --------------------------------------------------------
    H = 14.0
    right = [('CNT', 13.0), ('RLD', 11.8), ('PB0', 10.0), ('PA8', 7.2), ('PA7', 6.2),
             ('PA6', 5.3), ('PA5', 4.4), ('PA4', 3.5), ('RLU', 2.6), ('PB5', 1.5), ('PB6', 0.5)]
    hy = elm.Ic(size=(5, H), leadlen=0.6, pins=[
        elm.IcPin(name='SPI', side='left', pos=10.5 / H),
        elm.IcPin(name='VDD', side='left', pos=7.5 / H),
        elm.IcPin(name='', side='left', pos=4.5 / H, anchorname='X1'),
        elm.IcPin(name='', side='left', pos=2.9 / H, anchorname='X2'),
    ] + [elm.IcPin(name=n, side='right', pos=y / H) for n, y in right] + [
        elm.IcPin(name='PB3', side='bottom', pos=0.2),
        elm.IcPin(name='PB2', side='bottom', pos=0.5),
        elm.IcPin(name='PB1', side='bottom', pos=0.8),
    ])
    d += hy.at((7.2, 0.0)).label('HY3131', loc='center', fontsize=15)

    # ---- isolation barrier (MCU side on the left) ----------------------
    BX = 4.0
    text(d, (BX - 0.3, 17.6), 'MCU side', halign='right', color=RED)
    text(d, (BX + 0.3, 17.6), 'DMM side (isolated)', halign='left', color=RED)

    W = 1.55

    def crossing(y, name, mcu_lines):
        box(d, BX - W, y - 0.65, BX + W, y + 0.65, name)
        wire(d, (BX - W - 0.8, y), (BX - W, y))
        n = len(mcu_lines)
        for i, s in enumerate(mcu_lines):
            text(d, (BX - W - 0.9, y + 0.32 * (n - 1) - 0.64 * i), s, halign='right')

    RLY_Y, U9_Y = 16.5, 14.8
    crossing(RLY_Y, 'relay K1\nHFD4/3-LS', ['PA9 / PA10,', 'coil driver'])
    crossing(U9_Y, 'photorelay\nU9', ['PC7'])
    ys = hy.SPI[1]
    crossing(ys, 'CA-IS3741', ['SPI2', 'PC10..12, PD2'])
    yv = hy.VDD[1]
    crossing(yv, 'VPS8504B\n+ LT61', ['PE2 rail'])
    GATE_Y = -5.2
    crossing(GATE_Y, '2 x EL3H7', ['PE0 / PE1'])
    wire(d, (BX + W, GATE_Y), (BX + W + 0.7, GATE_Y))
    text(d, (BX + W + 0.8, GATE_Y), 'to the Q1, Q2 gates', halign='left')

    # the barrier line, interrupted by the parts that cross it
    edges = [-6.1] + sorted(v for y in (GATE_Y, yv, ys, U9_Y, RLY_Y)
                            for v in (y - 0.65, y + 0.65)) + [17.3]
    for y0, y1 in zip(edges[::2], edges[1::2]):
        d += elm.Line(ls='--', lw=2.5, color=RED).at((BX, y0)).to((BX, y1))

    d += elm.Line(lw=3.5).at((BX + W, ys)).to(hy.SPI)
    wire(d, (BX + W, yv), hy.VDD)

    # crystal
    xc = hy.X1[0] - 0.9
    wire(d, hy.X1, (xc, hy.X1[1]))
    wire(d, hy.X2, (xc, hy.X2[1]))
    d += elm.Crystal().at((xc, hy.X1[1])).to((xc, hy.X2[1]))
    text(d, (xc - 0.45, (hy.X1[1] + hy.X2[1]) / 2), '4.9152\nMHz', halign='right')

    # reference and PB5
    wire(d, hy.PB6, (14.2, hy.PB6[1]))
    box(d, 14.2, hy.PB6[1] - 0.45, 18.0, hy.PB6[1] + 0.45, 'MAX6190 1.25 V')
    wire(d, hy.PB5, (13.8, hy.PB5[1]))
    text(d, (13.95, hy.PB5[1]), '?', halign='left', size=13)

    def contact(x0, x1, y):
        """Open contact between (x0, y) and (x1, y); returns its middle."""
        xm = (x0 + x1) / 2
        wire(d, (x0, y), (xm - 0.5, y))
        wire(d, (xm + 0.5, y), (x1, y))
        for x in (xm - 0.5, xm + 0.5):
            d.add(elm.Dot(open=True, radius=0.1).at((x, y)))
        d.add(elm.Line().at((xm + 0.45, y + 0.08)).to((xm - 0.45, y + 0.5)))
        return xm

    def link(*pts):
        """Dotted mechanical / optical link."""
        for p, q in zip(pts, pts[1:]):
            d.add(elm.Line(ls=':').at(p).to(q))

    # ---- V / ohm input -------------------------------------------------
    JX = 27.0                                   # jack bus
    ya, yb, yc = hy.RLD[1], hy.PB0[1], hy.PA8[1]
    MX = 22.0                                   # varistor column
    wire(d, (JX, ya), (JX, yc))
    wire(d, (JX, yb), (JX + 1.2, yb))
    d += elm.Dot().at((JX, yb))
    jack(d, (JX + 1.4, yb), 'V/Ω', 'left')

    # RLD: 100 ohm, clamp, K1, PTC
    HX = 14.0
    wire(d, hy.RLD, (15.0, ya))
    d += elm.Dot().at((HX, ya))
    d += elm.Resistor().at((15.0, ya)).to((17.4, ya)).label('100 Ω', loc='bottom', fontsize=FS)
    KX0, KX1 = 19.2, 21.2
    wire(d, (17.4, ya), (KX0, ya))
    d += elm.Dot().at((18.4, ya))
    wire(d, (18.4, ya), (18.4, 12.7))
    wire(d, (18.4, 13.9), (18.4, 14.5))
    box(d, 16.8, 12.7, 20.0, 13.9, 'clamp\n2 x FMMT619')
    text(d, (18.4, 14.8), 'COM')
    km = contact(KX0, KX1, ya)
    wire(d, (KX1, ya), (23.6, ya))
    d += elm.Thermistor().at((23.6, ya)).to((26.2, ya)).label('PTC', loc='bottom', fontsize=FS)
    wire(d, (26.2, ya), (JX, ya))

    # Hz input: RLD node through the photorelay and a capacitor to CNT
    yh = hy.CNT[1]
    d += elm.Capacitor().at(hy.CNT).to((hy.CNT[0] + 1.2, yh))
    hm = contact(hy.CNT[0] + 1.2, 15.9, yh)
    wire(d, (15.9, yh), (15.9, yh - 0.5), (HX, yh - 0.5), (HX, ya))
    link((BX + W, U9_Y), (hm, U9_Y), (hm, yh + 0.35))

    # PB0: K1, 2 x 220 k
    wire(d, hy.PB0, (KX0, yb))
    contact(KX0, KX1, yb)
    wire(d, (KX1, yb), (23.6, yb))
    d += elm.Resistor().at((23.6, yb)).to((26.2, yb)).label('2 x 220 k', loc='bottom', fontsize=FS)
    wire(d, (26.2, yb), (JX, yb))
    link((BX + W, RLY_Y), (km, RLY_Y), (km, ya + 0.35))
    link((km, ya - 0.1), (km, yb + 0.35))
    text(d, (km + 0.2, RLY_Y - 0.5), 'K1, closed for Ω / mV', halign='left')

    # PA8: 10 M, 1 k
    d += elm.Resistor().at(hy.PA8).to((16.8, yc)).label('10 M', loc='top', fontsize=FS)
    wire(d, (16.8, yc), (23.6, yc))
    d += elm.Resistor().at((23.6, yc)).to((26.2, yc)).label('1 k 2 W', loc='bottom', fontsize=FS)
    wire(d, (26.2, yc), (JX, yc))

    # varistor star
    ym = (yb + yc) / 2
    for y in (yb, yc):
        d += elm.Dot().at((MX, y))
        d += elm.Thermistor().at((MX, y)).to((MX, ym))
    d += elm.Dot().at((MX, ym))
    d += elm.Thermistor().at((MX, ym)).to((19.6, ym))
    text(d, (19.4, ym), 'COM', halign='right')
    text(d, (MX + 0.5, ym), '3 x 07D681K', halign='left')

    # divider star on PA7..PA4, common = RLU
    SX = 16.8
    for p, s in (('PA7', '1.1 M, /10'), ('PA6', '100 k, /100'), ('PA5', '10 k, /1000'),
                 ('PA4', '1 k, /10000 with PA5')):
        a = getattr(hy, p)
        d += elm.Resistor().at(a).to((SX, a[1]))
        text(d, (SX + 0.25, a[1]), s, halign='left')
        d += elm.Dot().at((SX, a[1]))
    wire(d, (SX, hy.PA7[1]), (SX, hy.RLU[1]), hy.RLU)
    text(d, (SX + 0.25, hy.RLU[1]), 'RLU to AGND inside the HY3131, ~100 Ω', halign='left', color=GREY)
    text(d, (23.4, hy.PA6[1]), '10 M and star: TC1746B6', halign='left')

    # ---- current path --------------------------------------------------
    IY = -2.1
    C, N1, N2, N3 = hy.PB3[0], 12.8, 17.2, 21.6
    jack(d, (6.8, IY), 'COM', 'right')
    wire(d, (7.0, IY), (C, IY))
    d += elm.Resistor().at((C, IY)).to((N1, IY)).label('wire shunt, 10 mΩ', loc='bottom', fontsize=FS)
    d += elm.Resistor().at((N1, IY)).to((N2, IY)).label('0.5 Ω', loc='top', fontsize=FS)
    d += elm.Resistor().at((N2, IY)).to((N3, IY)).label('47 Ω', loc='top', fontsize=FS)
    d += elm.Fuse().at((N3, IY)).to((25.0, IY)).label('fuse', loc='top', fontsize=FS)
    jack(d, (25.2, IY), 'A/mA/µA', 'left')
    for x in (C, N1, N2, N3):
        d += elm.Dot().at((x, IY))

    # taps, 10 k each
    wire(d, hy.PB3, (C, IY))
    wire(d, hy.PB2, (hy.PB2[0], -1.1), (N1, -1.1), (N1, IY))
    wire(d, hy.PB1, (hy.PB1[0], -0.75), (N3, -0.75), (N3, IY))
    text(d, (N3 + 0.3, -0.75), 'PB1, PB2, PB3: 10 k each', halign='left')

    # MOSFET pairs in parallel with the upper part of the chain
    Y2, Y1 = -3.7, -5.2
    wire(d, (N2, IY), (N2, Y2), (17.9, Y2))
    wire(d, (20.9, Y2), (N3, Y2))
    wire(d, (N1, IY), (N1, Y1), (15.2, Y1))
    wire(d, (19.2, Y1), (N3, Y1))
    wire(d, (N3, IY), (N3, Y1))
    d += elm.Dot().at((N3, Y2))
    box(d, 17.9, Y2 - 0.5, 20.9, Y2 + 0.5, 'Q2: mA (PE1)')
    box(d, 15.2, Y1 - 0.5, 19.2, Y1 + 0.5, 'Q1: A (PE0)')
    text(d, (N3 + 0.3, Y2), 'RU30J30M', halign='left')
    text(d, (N3 + 0.3, Y1), 'S6694 (V1.2) / RUH30J51M', halign='left')

    # room for the right-aligned MCU labels (their width is estimated low)
    d += elm.Line(color='white').at((-1.7, ys)).to((-1.6, ys))

    # legend
    text(d, (BX - 3.6, -6.9),
         'Grey = inferred.  ? = not known.  Dotted = actuated by.  Red dashed line = isolation barrier.',
         halign='left', size=13)

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'dmm_frontend.svg')
d.save(out)
