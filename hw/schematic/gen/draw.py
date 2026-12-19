"""DM40 multimeter part: KiCad schematic generator.

Run: python3 draw.py
Writes ../dm40-dmm.kicad_pro and its sheets, then checks:
  - KiCad's netlist (kicad-cli) against the generator's own connectivity,
  - KiCad's netlist against the hand-written target netlist (expected.py),
  - ERC, and text / wire / body overlaps (lint).
Facts and their sources: ../README.md, ../measurements.md, expected.py.

Drawing rules: solid wire = measured or seen on the V1.2 board; dashed wire = inferred; "?" after a value =
not read on the board. Markings and in-circuit readings are hidden fields of the symbols.
"""

import os

import kisch as K
import symbols as S
import expected

OUT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

pr = K.Project("dm40-dmm")
for ls in S.all_symbols():
    pr.define(ls)

G = 2.54
NAVY = (0, 0, 132, 1)


# ------------------------------------------------------------------ helpers

def R(s, ref, val, x, y, h=False, lib="Device:R", **kw):
    """Two-pin part centred at (x, y): vertical (pin 1 up) or horizontal (pin 1 left)."""
    return s.add(lib, ref, val, x, y, 90 if h else 0, **kw)


def C(s, ref, val, x, y, h=False, **kw):
    return R(s, ref, val, x, y, h, lib="Device:C", **kw)


def at_pin(s, lib, ref, val, pin, at, **kw):
    """Place a symbol so that its pin (number or name) lands on `at`."""
    ls = s.project.libsym(lib)
    probe = K.Placed(s, ls, ref, val, 0, 0, kw.get("rot", 0), kw.get("mirror"), kw.get("unit", 1))
    px, py = probe[pin]
    return s.add(lib, ref, val, at[0] - px, at[1] - py, **kw)


def gl(s, name, at, side="right", shape="bidirectional"):
    """Global label at a wire end; `side`: where the label body points."""
    s.glabel(name, at, {"right": 0, "left": 180, "up": 90, "down": 270}[side], shape)


POWER_KIND = {"COM": "GNDA", "GND": "Earth", "VSS": "GNDD", "VDD": "VDD", "+VO": "VCC",
              "+3V3": "+3V3", "VSYS": "VCC", "VGATE": "VCC"}


def pwr(s, net, at):
    return s.power(POWER_KIND[net], at[0], at[1], 0, net)


def down_to(s, net, a, dy=G):
    """Short wire down from `a`, then a ground-type symbol."""
    b = (a[0], a[1] + dy)
    s.wire(a, b)
    pwr(s, net, b)


def up_to(s, net, a, dy=G):
    b = (a[0], a[1] - dy)
    s.wire(a, b)
    pwr(s, net, b)


def cap(s, x, y, txt):
    """Block caption."""
    s.text(txt, x, y, size=1.524, bold=True)


def small(s, x, y, txt, size=1.27):
    s.text(txt, x, y, size=size, italic=True)


def head(s, x, y, txt):
    s.text(txt, x, y, size=2.54, bold=True)


def table(s, x, y, cols, rows, rh=4.064):
    """Text table with rules. cols: widths; first row = header."""
    w = sum(cols)
    for i in range(len(rows) + 1):
        s.line([(x, y + i * rh), (x + w, y + i * rh)], width=0.1524)
    xx = x
    for c in list(cols) + [0]:
        s.line([(xx, y), (xx, y + len(rows) * rh)], width=0.1524)
        xx += c
    for i, row in enumerate(rows):
        xx = x
        for c, t in zip(cols, row):
            if t:
                s.text(t, xx + 0.9, y + i * rh + 1.1, size=1.27, bold=(i == 0))
            xx += c


def V(marking=None, reading=None, **kw):
    """Hidden fields: marking on the part, reading in circuit."""
    d = dict(kw)
    if marking:
        d["Marking"] = marking
    if reading:
        d["Reading"] = reading
    return d


# ================================================================== sheet 2: HY3131 front end
# Layout after the Hycon typical application circuit (DS-HY3131 p. 10): the HY3131 as a box with the parts at
# its pins; V / ohm input upper left, current input lower left, amplifiers on top, MCU side right, supply below.
s1 = pr.sheet("frontend", "HY3131 measurement front end", paper="A3")
head(s1, 17.78, 15.24, "HY3131 measurement front end")

U1 = at_pin(s1, "DM40:HY3131", "U1", "HY3131", "PA9", (187.96, 60.96))
P = lambda n: U1[n]
XPL, XPR = P("PA9")[0], P("CS")[0]
row = lambda n: P(n)[1]

# ---- V input: J1 - R3 - R2 (PA8), R1 + C1 (PA9); varistor star straight down between R3 and K1 pin 6
XS, XV = 40.64, 81.28
Y8, Y9, YB, YL = row("PA8"), row("PA9"), row("PB0") - 2.54, row("RLD") - 2.54
J1 = s1.add("DM40:Jack", "J1", "V/Ω", 25.4, Y8, 90, ref_pos=(-1.27, -5.08, "left"), val_pos=(-1.27, -7.62, "left"))
s1.wire(J1["1"], (XS, Y8))
R3 = R(s1, "R3", "1k 2W", 60.96, Y8, h=True)
s1.wire((XS, Y8), R3["1"])
s1.wire(R3["2"], (XV, Y8))
XR = XPL - 15.24                               # the column of the parts at the PA pins
R2 = R(s1, "R2", "10M", XR, Y8, h=True, ref_pos=(0, -2.54, None), val_pos=(0, 2.54, None))
s1.wire((XV, Y8), R2["1"])
s1.wire(R2["2"], P("PA8"))
R1 = R(s1, "R1", "30k", 121.92, Y9, h=True, props=V(reading="30k in circuit"))
C1 = C(s1, "C1", "?", 142.24, Y9, h=True, props=V(Package="large beige SMD capacitor, value not read"))
s1.wire((XV, Y8), (XV, Y9), R1["1"])
s1.wire(R1["2"], C1["1"])
s1.wire(C1["2"], P("PA9"))

# ---- RN1 star and the parts on the RLU foot (legs from the RLU bus to the pins)
XL = XPL - 33.02
legs = [("PA7", "R7", "1.11M", "R", "÷10"), ("PA6", "R8", "101k", "R", "÷100"), ("PA5", "R9", "10k", "R", "÷1000"),
        ("PA4", "R10", "1k", "R", "÷10000"), ("PA3", "C2", "?", "C", None), ("PA2", "R11", "10M", "R", None),
        ("PA1", "R12", "1k", "R", None), ("RLU", None, None, None, None)]
PROPS = {"R7": V("TC1746B6", "1.072M"), "R8": V("TC1746B6", "100k"), "R9": V("TC1746B6", "10k"),
         "R10": V("TC1746B6", "1k"), "R11": V("1005"), "R12": V("1001"), "C2": V(Package="1206")}
for pin, ref, val, kind, div in legs:
    y = row(pin)
    if ref:
        fp = (dict(ref_pos=(0, -2.54, None), val_pos=(0, 2.54, None)) if kind == "R" else
              dict(ref_pos=(-2.54, -2.032, "right"), val_pos=(2.54, -2.032, "left")))
        part = (R if kind == "R" else C)(s1, ref, val, XR, y, h=True, props=PROPS[ref], **fp)
        s1.wire((XL, y), part["1"])
        s1.wire(part["2"], P(pin))
        if div:
            small(s1, XL + 1.27, y - 2.54, div, size=1.1)
    else:
        s1.wire((XL, y), P(pin))
for a, b in zip(legs, legs[1:]):
    s1.wire((XL, row(a[0])), (XL, row(b[0])))
s1.frame(XL - 2.54, Y8 - 4.318, XR + 6.35, row("PA4") + 3.81)
s1.text("RN1 divider network\nTC1746B6", XL - 29.21, row("PA6") - 2.54, size=1.27)
small(s1, XL - 34.5, row("PA3") + 1.0, "RLU: divider common,\nto AGND inside U1 in V modes")
small(s1, P("PA0")[0] - 9.0, row("PA0") - 1.9, "open ?")
small(s1, P("PB5")[0] - 28.5, row("PB5") - 0.6, "not on RLU, AGND level ?")

# ---- varistor star (R3 far end, K1 pin 6, COM), K1, PTC, ohm source line with the clamp
XK = 96.52
R65 = R(s1, "R65", "220k", 52.07, YB, h=True, props=V(Package="mini-MELF"))
R63 = R(s1, "R63", "220k", 69.85, YB, h=True, props=V(Package="mini-MELF"))
s1.wire((XS, Y8), (XS, YB), R65["1"])
s1.wire(R65["2"], R63["1"])
s1.wire(R63["2"], (XV, YB))
YN = K.snap((Y8 + YB) / 2)
RV2 = R(s1, "RV2", "07D681K", XV, YN - 15.24, lib="Device:Varistor", ref_pos=(-3.81, -1.27, "right"), val_pos=(-3.81, 1.27, "right"))
RV3 = R(s1, "RV3", "07D681K", XV, YN + 15.24, lib="Device:Varistor", ref_pos=(-3.81, -1.27, "right"), val_pos=(-3.81, 1.27, "right"))
RV1 = R(s1, "RV1", "07D681K", XV + 10.16, YN, h=True, lib="Device:Varistor")
s1.wire((XV, Y8), RV2["1"])
s1.wire(RV2["2"], (XV, YN), RV3["1"])
s1.wire(RV3["2"], (XV, YB))
s1.wire((XV, YN), RV1["1"])
s1.wire(RV1["2"], (XV + 19.05, YN))
down_to(s1, "COM", (XV + 19.05, YN))
cap(s1, 45.72, YN - 1.27, "Surge clamp")

kf = dict(ref_pos=(-2.54, -5.08, "left"), val_pos=(0, 7.62, "left", True))
K1C = s1.add("DM40:HFD4_L", "K1", "HFD4/3-LS", XK, YB, unit=3, **kf)
K1B = s1.add("DM40:HFD4_L", "K1", "HFD4/3-LS", XK, YL, unit=2, **kf)
s1.wire((XV, YB), K1C["6"])
s1.nc(K1C["7"])
s1.nc(K1B["2"])
s1.line([(XK, YB + 2.54), (XK, YL - 6.6)], dash=True)
RT1 = R(s1, "RT1", "PTC 1.3k", 60.96, YL, h=True, lib="Device:Thermistor_PTC", props=V("MZ6", "1.31k"))
s1.wire((XS, YB), (XS, YL), RT1["1"])
s1.wire(RT1["2"], K1B["3"])
s1.wire(K1C["5"], P("PB0"))
XC1 = 116.84
R61 = R(s1, "R61", "100", 130.81, row("RLD"), h=True, props=V(reading="99.6", Package="mini-MELF"))
s1.wire(K1B["4"], (XC1, row("RLD")), R61["1"])
s1.wire(R61["2"], P("RLD"))
s1.label("RLD", (160.02, row("RLD")))
Q3 = s1.add("Device:Q_NPN", "Q3", "FMMT619", XC1 - 2.54, row("RLD") + 6.35, 0, mirror="x",
            ref_pos=(6.35, -1.27, "left"), val_pos=(6.35, 1.27, "left"))
Q4 = s1.add("Device:Q_NPN", "Q4", "FMMT619", XC1 - 2.54, row("RLD") + 16.51, 0,
            ref_pos=(6.35, -1.27, "left"), val_pos=(6.35, 1.27, "left"))
s1.wire((XC1, row("RLD")), Q3["E"])
s1.wire(Q3["C"], Q4["C"])
YM = K.snap((Q3["C"][1] + Q4["C"][1]) / 2)
XB = Q3["B"][0] - 2.54
s1.wire(Q3["B"], (XB, Q3["B"][1]), (XB, Q4["B"][1]), Q4["B"])
s1.wire((XB, YM), (XC1, YM))
down_to(s1, "COM", Q4["E"])
cap(s1, XC1 + 20.0, row("RLD") + 10.16, "Clamp to COM")
R6 = R(s1, "R6", "47k", XR, row("PB8"), h=True, ref_pos=(0, 2.54, None), val_pos=(0, 5.08, None), props=V("473", "47k"))
s1.wire(R6["2"], P("PB8"))
s1.wire(R6["1"], (XR - 7.62, row("PB8")))
down_to(s1, "COM", (XR - 7.62, row("PB8")))
table(s1, 106.68, YB - 22.0, (16.5, 25.0), [("K1", "functions"), ("reset", "V, A, mA, µA"), ("set", "Ω, beep, diode,"), ("", "C, Hz, mV, °C")])
small(s1, 106.68, YB - 5.0, "drawn in reset; coil: sheet 3")
cap(s1, 45.72, YB + 5.6, "Sense path, 440k")
cap(s1, 45.72, YL + 8.4, "Ω source path")
cap(s1, 45.72, Y8 - 7.6, "V input")

# ---- A / mA / uA input: J3 - F1 - R30 47 - R31 0.5 - R32 wire - COM jack J2
YA, XQ = 208.28, 167.64
J3 = s1.add("DM40:Jack", "J3", "A/mA/µA", 25.4, YA, 90, ref_pos=(-1.27, -5.08, "left"), val_pos=(-1.27, -7.62, "left"))
F1 = R(s1, "F1", "ceramic", 41.91, YA, h=True, lib="Device:Fuse")
s1.wire(J3["1"], F1["1"])
N05, N10, NC = (XQ, YA + 22.86), (XQ, YA + 40.64), (XQ, YA + 55.88)
R30 = R(s1, "R30", "47", XQ, YA + 11.43, props=V(Package="MELF 0207"))
R31 = R(s1, "R31", "0.5", XQ, YA + 31.75, props=V("R500", Package="2512"))
R32 = R(s1, "R32", "wire ?", XQ, YA + 48.26, props=V(Package="bent copper wire between the jacks"))
for a, r, b in (((XQ, YA), R30, N05), (N05, R31, N10), (N10, R32, NC)):
    s1.wire(a, r["1"])
    s1.wire(r["2"], b)
J2 = s1.add("DM40:Jack", "J2", "COM", 25.4, NC[1], 90, ref_pos=(-1.27, -5.08, "left"), val_pos=(-1.27, -7.62, "left"))
s1.wire(J2["1"], NC)
down_to(s1, "COM", NC, 2.54)
XD1, XQ1, XQ2 = 55.88, 102.87, 153.67
D1 = s1.add("Device:D_TVS", "D1", "TVS ?", XD1, YA + 20.32, 90, ref_pos=(3.81, -1.27, "left"), val_pos=(3.81, 1.27, "left"),
            props=V("KE", Package="SMB"))
dt, db = sorted([D1["1"], D1["2"]], key=lambda p: p[1])
s1.wire((XD1, YA), dt)
Q1 = s1.add("DM40:NMOS_Dual_AntiPar", "Q1", "S6694", XQ1, YA + 7.62, 0, ref_pos=(5.08, -1.27, "left"), val_pos=(5.08, 1.27, "left"))
Q2 = s1.add("DM40:NMOS_Dual_AntiPar", "Q2", "RU30J30M", XQ2, YA + 7.62, 0, ref_pos=(-5.08, -5.08, "right"), val_pos=(-5.08, -2.54, "right"))
for q, x in ((Q1, XQ1), (Q2, XQ2)):
    s1.wire(q["2"], (x, YA))
s1.wire(Q1["9"], (XQ1, N10[1]))
s1.wire(db, (XD1, N10[1]), N10)
s1.wire(Q2["9"], (XQ2, N05[1]), N05)


def gate_net(q, rg, rgs, dz, lab, traced):
    """1R0 in the gate path; 20k and the "2WF" diode from the gate to the return node."""
    g, pad = q["1"], q["9"]
    yg, yr = g[1], g[1] + 10.16
    xr, xd, xg = g[0] - 2.54, g[0] - 11.43, g[0] - 20.32
    r2 = s1.add("Device:R", rgs, "20k", xr, yg + 5.08, 0, props=V("30C"), ref_pos=(-1.6, -0.9, "right"), val_pos=(-1.6, 1.5, "right"))
    d = s1.add("Device:D_Zener", dz, "zener ?", xd, yg + 5.08, 270, props=V("2WF"), ref_pos=(-1.9, -1.2, "right"), val_pos=(-1.9, 1.2, "right"))
    r1 = R(s1, rg, "1", xg, yg, h=True, props=V("1R0"), ref_pos=(0, -2.54, None), val_pos=(0, 2.54, None))
    s1.wire(g, (xr, yg))
    s1.wire((xr, yg), r2["1"])
    s1.inferred = not traced
    s1.wire((xr, yg), (xd, yg))
    s1.wire((xd, yg), r1["2"])
    s1.wire((xd, yg), d["K"])
    s1.wire(d["A"], (xd, yr), (xr, yr))
    s1.inferred = False
    s1.wire(r2["2"], (xr, yr), (pad[0], yr))
    s1.inferred = not traced
    s1.wire(r1["1"], (xg - 6.35, yg))
    s1.inferred = False
    gl(s1, lab, (xg - 6.35, yg), side="left", shape="input")


gate_net(Q1, "R37", "R38", "D2", "GATE_A", False)
gate_net(Q2, "R40", "R41", "D3", "GATE_mA", True)
xs = [F1["2"][0], XD1, XQ1, XQ2, XQ]
for a, b in zip(xs, xs[1:]):
    s1.wire((a, YA), (b, YA))
for i, (node, ref, pin) in enumerate([((XQ, YA), "R33", "PB1"), (N10, "R34", "PB2"), (NC, "R35", "PB3")]):
    xr = XPL - 6.35 + 2.54 * i
    r = R(s1, ref, "10k", XQ + 6.35, node[1], h=True, props=V("1002"), ref_pos=(0, -2.54, None), val_pos=(0, 2.54, None))
    s1.wire(node, r["1"])
    s1.wire(r["2"], (xr, node[1]), (xr, row(pin)), P(pin))
cap(s1, 45.72, YA - 5.6, "A / mA / µA input")

table(s1, 195.58, 254.0, (12.0, 12.0, 12.0, 17.0, 17.0, 26.0),
      [("range", "PE0", "PE1", "Q1", "Q2", "shunt"), ("µA", "0", "0", "off", "off", "R30 + R31 + R32"),
       ("mA", "0", "1", "off", "on", "R31 + R32"), ("A", "1", "0", "on", "off", "R32")])

# ---- right: frequency input, buzzer, SPI, crystal
yc, ym = row("CNT"), row("CMP")
NA, NB = (XPR + 6.35, yc), (XPR + 15.24, yc)
s1.wire(P("CNT"), NA, NB)
R62 = R(s1, "R62", "1M", NA[0], yc - 6.35, props=V("01E"), ref_pos=(1.8, -0.9, "left"), val_pos=(1.8, 1.5, "left"))
R66 = R(s1, "R66", "1M", NB[0], yc + 6.35, props=V("01E"), ref_pos=(1.8, -0.9, "left"), val_pos=(1.8, 1.5, "left"))
s1.wire(R62["2"], NA)
s1.wire(NB, R66["1"])
up_to(s1, "VDD", R62["1"])
down_to(s1, "VSS", R66["2"])
C30 = s1.add("Device:C", "C30", "?", XPR + 24.13, yc, 270, ref_pos=(0, -3.3, None), val_pos=(0, 3.6, None), props=V(Package="1206"))
s1.wire(C30["2"], NB)
U9 = at_pin(s1, "Relay_SolidState:TLP175A", "U9", "photorelay ?", "4", (XPR + 33.02, yc), mirror="y",
            ref_pos=(0, -7.62, None), val_pos=(0, 6.6, None), props=V("174 1053H"))
s1.wire(U9["4"], C30["1"])
s1.wire(U9["6"], (U9["6"][0] - 7.62, U9["6"][1]))
s1.label("RLD", (U9["6"][0] - 7.62, U9["6"][1]))
R54 = s1.add("Device:R", "R54", "510", U9["3"][0] + 6.35, U9["3"][1], 270, props=V("511"), ref_pos=(0, 2.54, None), val_pos=(0, 5.08, None))
s1.wire(U9["3"], R54["2"])
s1.wire(R54["1"], (R54["1"][0] + 2.54, U9["3"][1]))
down_to(s1, "GND", (R54["1"][0] + 2.54, U9["3"][1]))
s1.wire(U9["1"], (U9["1"][0] + 10.16, U9["1"][1]))
gl(s1, "HZ_EN", (U9["1"][0] + 10.16, U9["1"][1]), shape="input")
cap(s1, XPR + 22.86, yc - 17.0, "Frequency input")
R64 = R(s1, "R64", "1k", XPR + 12.7, ym, h=True, props=V("01B"))
s1.wire(P("CMP"), R64["1"])
XBB = XPR + 21.59
Q5 = s1.add("Device:Q_NPN", "Q5", "S8050 ?", XBB + 8.89, ym, 0, ref_pos=(5.08, -1.27, "left"), val_pos=(5.08, 1.27, "left"), props=V("J3Y"))
s1.wire(R64["2"], (XBB, ym), Q5["B"])
R67 = R(s1, "R67", "10k", XBB, ym + 6.35, props=V("103"), ref_pos=(-1.8, -0.9, "right"), val_pos=(-1.8, 1.5, "right"))
s1.wire((XBB, ym), R67["1"])
down_to(s1, "VSS", R67["2"])
down_to(s1, "VSS", Q5["E"], 5.08)
BZ1 = at_pin(s1, "Device:Buzzer", "BZ1", "buzzer", "2", (Q5["C"][0] + 5.08, ym - 8.89), ref_pos=(3.81, -1.27, "left"), val_pos=(3.81, 1.27, "left"))
s1.wire(Q5["C"], (Q5["C"][0], BZ1["2"][1]), BZ1["2"])
small(s1, BZ1["1"][0] + 8.5, BZ1["1"][1] + 6.4, "+: 120 Ω to VDD, not traced")
for pin, lab, shp in [("DO", "DMM_MISO", "output"), ("DI", "DMM_MOSI", "input"), ("CK", "DMM_SCK", "input"), ("CS", "DMM_CS", "input")]:
    s1.inferred = True
    s1.wire(P(pin), (XPR + 12.7, row(pin)))
    s1.inferred = False
    gl(s1, lab, (XPR + 12.7, row(pin)), shape=shp)
small(s1, XPR + 29.0, row("DI") - 0.2, "to U5, sheet 3")
xin, xout = P("XIN"), P("XOUT")
Y1 = s1.add("Device:Crystal", "Y1", "4.9152 MHz", XPR + 10.16, (xin[1] + xout[1]) / 2, 270, ref_pos=(3.81, -1.27, "left"), val_pos=(3.81, 1.27, "left"))
s1.inferred = True
s1.wire(xin, (XPR + 10.16, xin[1]), Y1["1"])
s1.wire(xout, (XPR + 10.16, xout[1]), Y1["2"])
s1.inferred = False

# ---- top: OP1 / OP2 gain networks, AC coupling, AD1 filter, reference
YC = P("OP1N")[1] - 7.62
op1n, op1o, pb4, op2n, op2o = P("OP1N"), P("OP1O"), P("PB4"), P("OP2N"), P("OP2O")
for p in (op1n, op1o, pb4, op2n, op2o):
    s1.wire(p, (p[0], YC))
def hR(ref, val, a, b, kind="R", **kw):
    """Part between two nodes of the top row; pin 1 on a's side."""
    r = (R if kind == "R" else C)(s1, ref, val, (a + b) / 2, YC, h=True, **kw)
    s1.wire((a, YC), r["1"])
    s1.wire(r["2"], (b, YC))
XGL, XGR = op1n[0] - 12.7, (pb4[0] + op2n[0]) / 2
hR("R22", "10k", XGL, op1n[0])
hR("R21", "91k", op1n[0], op1o[0])
s1.inferred = True
hR("C10", "? ", op1o[0], pb4[0], "C")
s1.inferred = False
hR("R20", "1M", pb4[0], XGR)
hR("R24", "10k", XGR, op2n[0])
hR("R23", "91k", op2n[0], op2o[0])
down_to(s1, "COM", (XGL, YC))
down_to(s1, "COM", (XGR, YC))
s1.inferred = True
ftp, ftn = P("FTP"), P("FTN")
s1.wire(ftp, (ftp[0], YC))
s1.wire(ftn, (ftn[0], YC))
hR("C12", "27n ?", ftp[0], ftn[0], "C")
s1.inferred = False
yy = YC - 8.4
cap(s1, op1n[0] - 1.27, yy, "OP1 ×10")
cap(s1, op1o[0] + 1.0, yy, "AC coupling")
cap(s1, op2n[0], yy, "OP2 ×10")
cap(s1, ftp[0] - 1.27, yy, "AD1 filter")
pb6 = P("PB6")
U2 = at_pin(s1, "DM40:MAX6190", "U2", "MAX6190A", "OUT", (pb6[0] + 25.4, YC - 10.16), mirror="y")
out = U2["OUT"]
s1.wire(pb6, (pb6[0], out[1]), out)
s1.inferred = True
C11 = C(s1, "C11", "100n ?", pb6[0] + 12.7, out[1] + 5.08)
s1.wire((C11["1"][0], out[1]), C11["1"])
down_to(s1, "COM", C11["2"])
s1.inferred = False
s1.wire(U2["GND"], (U2["GND"][0] + 2.54, U2["GND"][1]))
down_to(s1, "COM", (U2["GND"][0] + 2.54, U2["GND"][1]))
R68 = R(s1, "R68", "10", U2["IN"][0] + 7.62, U2["IN"][1], h=True, props=V("01X ?", "10"))
s1.wire(U2["IN"], R68["1"])
s1.wire(R68["2"], (R68["2"][0] + 3.81, U2["IN"][1]))
up_to(s1, "VGATE", (R68["2"][0] + 3.81, U2["IN"][1]))
small(s1, R68["2"][0] + 8.0, U2["IN"][1] - 1.0, "5.1 V, sheet 3")
cap(s1, U2.x - 14.0, yy - 10.5, "1.25 V reference")

# ---- bottom: REFO, AGND, ACM, supplies (typical values of the HY3131 datasheet)
s1.inferred = True
yb = P("REFO")[1]
refo, agnd, acm, vssa, vss, vdda, vdd = (P(n) for n in ("REFO", "AGND", "ACM", "VSSA", "VSS", "VDDA", "VDD"))
C15 = C(s1, "C15", "100n ?", refo[0], yb + 6.35)
s1.wire(refo, C15["1"])
down_to(s1, "COM", C15["2"])
s1.wire(agnd, (agnd[0], yb + 12.7))
pwr(s1, "COM", (agnd[0], yb + 12.7))
C16 = C(s1, "C16", "100n ?", acm[0], yb + 6.35)
s1.wire(acm, C16["1"])
down_to(s1, "VSS", C16["2"])
s1.wire(vssa, (vssa[0], yb + 7.62), (vss[0], yb + 7.62))
s1.wire(vss, (vss[0], yb + 7.62))
down_to(s1, "VSS", (vss[0], yb + 7.62), 5.08)
YS = yb + 2.54
s1.wire(vdda, (vdda[0], YS))
s1.wire(vdd, (vdd[0], YS))
xe = vdd[0] + 35.56
s1.wire((vdda[0], YS), (xe, YS))
for i, (ref, val) in enumerate([("C13", "1u ?"), ("C14", "100n ?")]):
    xx = vdd[0] + 10.16 + 12.7 * i
    c = C(s1, ref, val, xx, YS + 6.35)
    s1.wire((xx, YS), c["1"])
    down_to(s1, "VSS", c["2"])
up_to(s1, "VDD", (xe, YS))
s1.inferred = False

LEG = "Solid wire: measured or seen on the board.  Dashed wire: inferred.  ?: not read on the board."
GNDS = ("COM: input jack, HY3131 AGND.  VSS / VDD: HY3131 supply (test points), floating.\n"
        "GND: battery / USB / scope side, isolated from COM.")
small(s1, 195.58, 246.0, GNDS, size=1.27)

# ================================================================== sheet 3: isolation
s4 = pr.sheet("isolation", "Isolation: SPI, range drive, K1 coil, supply")
head(s4, 17.78, 15.24, "Isolation barrier")
XM, XBAR = 63.5, 180.34
U12 = at_pin(s4, "DM40:MCU_DMM", "U12", "GD32F427VGT6", "PC10", (XM, 48.26))
M = lambda n: U12[n]
small(s4, 17.78, U12.y - 4.0, "MCU: only the\npins used by\nthis part", size=1.27)
s4.line([(XBAR, 24.13), (XBAR, 270.0)], dash=True, width=0.4)
s4.text("MCU side (GND)", XBAR - 24.0, 21.59, size=1.524, bold=True)
s4.text("measurement side (COM, VDD / VSS)", XBAR + 3.81, 21.59, size=1.524, bold=True)

# ---- SPI
s4.inferred = True
U5 = at_pin(s4, "DM40:CA-IS3741", "U5", "CA-IS3741HW", "VI1", (XBAR - 10.16, M("PC10")[1]))
for pin, m, lab in [("VI1", "PC10", "SCK"), ("VI2", "PC12", "MOSI"), ("VI3", "PD2", "CS"), ("VO4", "PC11", "MISO")]:
    s4.wire(M(m), U5[pin])
    s4.label(lab, (XM + 7.62, M(m)[1]))
for pin, lab, shp in [("VO1", "DMM_SCK", "output"), ("VO2", "DMM_MOSI", "output"), ("VO3", "DMM_CS", "output"), ("VI4", "DMM_MISO", "input")]:
    a = U5[pin]
    s4.wire(a, (a[0] + 17.78, a[1]))
    gl(s4, lab, (a[0] + 17.78, a[1]), side="right", shape=shp)
va, vb = U5["1"], U5["16"]
s4.wire(va, (va[0] - 5.08, va[1]))
up_to(s4, "+3V3", (va[0] - 5.08, va[1]))
s4.wire(vb, (vb[0] + 5.08, vb[1]))
up_to(s4, "VDD", (vb[0] + 5.08, vb[1]))
for p1, p2, d, net in (("2", "8", -5.08, "GND"), ("15", "9", 5.08, "VSS")):
    a, b = U5[p1], U5[p2]
    s4.wire(a, (a[0] + d, a[1]), (a[0] + d, b[1]))
    s4.wire(b, (a[0] + d, b[1]))
    down_to(s4, net, (a[0] + d, b[1]))
s4.nc(U5["7"])
s4.nc(U5["10"])
s4.inferred = False
cap(s4, 76.2, M("PC10")[1] - 8.0, "SPI to the HY3131")


# ---- current range drive
def gate_drive(refu, rled, mcu, out, meas):
    y = M(mcu)[1]
    u = at_pin(s4, "Isolator:LTV-357T", refu, "EL3H7 ?", "1", (XBAR - 7.62, y), ref_pos=(1.27, -6.35, "left"), val_pos=(1.27, 6.35, "left"))
    s4.wire(M(mcu), u["1"])
    r = R(s4, rled, "510", u["2"][0] - 10.16, u["2"][1], h=True, props=V("511"), ref_pos=(0, 2.54, None), val_pos=(0, 5.08, None))
    s4.inferred = not meas
    s4.wire(r["2"], u["2"])
    s4.inferred = True
    s4.wire(r["1"], (r["1"][0] - 2.54, r["1"][1]))
    down_to(s4, "GND", (r["1"][0] - 2.54, r["1"][1]))
    s4.inferred = False
    s4.wire(u["4"], (u["4"][0] + 5.08, u["4"][1]))
    up_to(s4, "VGATE", (u["4"][0] + 5.08, u["4"][1]))
    s4.inferred = not meas
    s4.wire(u["3"], (u["3"][0] + 17.78, u["3"][1]))
    s4.inferred = False
    gl(s4, out, (u["3"][0] + 17.78, u["3"][1]), shape="output")


gate_drive("U3", "R36", "PE0", "GATE_A", False)
gate_drive("U4", "R39", "PE1", "GATE_mA", True)
s4.label("RANGE_A", (XM + 7.62, M("PE0")[1]))
s4.label("RANGE_mA", (XM + 7.62, M("PE1")[1]))
cap(s4, 76.2, M("PE0")[1] - 8.0, "Current range MOSFET drive")

# ---- Hz enable to the photorelay on sheet 2
s4.wire(M("PC7"), (XM + 25.4, M("PC7")[1]))
gl(s4, "HZ_EN", (XM + 25.4, M("PC7")[1]), shape="output")
small(s4, XM + 37.0, M("PC7")[1] - 1.0, "Hz function: photorelay U9, sheet 2")

# ---- K1 coil
U11 = at_pin(s4, "DM40:CN8021B", "U11", "relay driver ?", "INA", (111.76, M("PA9")[1]), props=V("212? / 2A?", Package="SOT-23-6"),
             ref_pos=(2.54, -13.97, "left"), val_pos=(2.54, -11.43, "left"))
s4.wire(M("PA9"), U11["INA"])
s4.wire(M("PA10"), U11["INB"])
s4.label("K1_SET", (XM + 7.62, M("PA9")[1]))
s4.label("K1_RESET", (XM + 7.62, M("PA10")[1]))
s4.inferred = True
up_to(s4, "+3V3", U11["VDD"], 2.54)
down_to(s4, "GND", U11["GND"], 2.54)
s4.inferred = False
K1A = s4.add("DM40:HFD4_L", "K1", "HFD4/3-LS", 157.48, K.snap((M("PA9")[1] + M("PA10")[1]) / 2 + 0.01), unit=1,
             ref_pos=(5.08, -1.27, "left"), val_pos=(5.08, 1.27, "left"))
oa, ob = U11["OUTA"], U11["OUTB"]
s4.wire(oa, (oa[0] + 7.62, oa[1]), (oa[0] + 7.62, K1A["1"][1]), K1A["1"])
s4.wire(ob, (ob[0] + 7.62, ob[1]), (ob[0] + 7.62, K1A["8"][1]), K1A["8"])
cap(s4, 76.2, M("PA9")[1] - 10.5, "Latching relay: 10 ms pulses")
small(s4, 162.56, K1A.y + 3.3, "contacts:\nsheet 2")


# ---- supplies (all inferred)
def iso_supply(refu, reft, tval, d1r, d2r, cr, enr, y, out, txt, gnd="VSS", traced=False):
    s4.inferred = True
    u = s4.add("DM40:VPS8504B", refu, "VPS8504B ?", 138.43, y, ref_pos=(-5.08, 10.2, "right"), val_pos=(-5.08, 12.7, "right"))
    t = s4.add("DM40:Transformer_CT", reft, tval, XBAR, y, 0, ref_pos=(-5.08, -8.0, "right"), val_pos=(-5.08, 8.0, "right"))
    s4.wire(u["VD1"], (u["VD1"][0] + 5.08, u["VD1"][1]), (u["VD1"][0] + 5.08, t["1"][1]), t["1"])
    s4.wire(u["VD2"], (u["VD2"][0] + 5.08, u["VD2"][1]), (u["VD2"][0] + 5.08, t["3"][1]), t["3"])
    YV = y - 12.7
    vin = u["VIN"]
    s4.wire(t["2"], (t["2"][0] - 5.08, t["2"][1]), (t["2"][0] - 5.08, YV), (vin[0] - 2.54, YV), (vin[0] - 2.54, vin[1]), vin)
    up_to(s4, "VSYS", (vin[0] - 2.54, YV))
    en = u["EN"]
    r0 = R(s4, enr, "0", en[0] - 15.24, en[1], h=True)
    s4.wire(r0["2"], en)
    down_to(s4, "GND", u["GND"], 2.54)
    s4.nc(u["CLK"])
    dk = dict(ref_pos=(0, -2.54, None), val_pos=(0, 2.54, None, True))
    d1 = s4.add("Device:D_Schottky", d1r, "diode ?", t["4"][0] + 7.62, t["4"][1], 180, **dk)
    d2 = s4.add("Device:D_Schottky", d2r, "diode ?", t["6"][0] + 7.62, t["6"][1], 180, **dk)
    s4.wire(t["4"], d1["2"])
    s4.wire(t["6"], d2["2"])
    xo = d1["1"][0] + 5.08
    s4.inferred = not traced
    s4.wire(d1["1"], (xo, d1["1"][1]), (xo + 10.16, d1["1"][1]))
    up_to(s4, out, (xo + 10.16, d1["1"][1]))
    s4.inferred = True
    s4.wire(d2["1"], (xo, d2["1"][1]), (xo, d1["1"][1]))
    c = C(s4, cr, "10u ?", xo + 10.16, d1["1"][1] + 7.62)
    s4.wire((xo + 10.16, d1["1"][1]), c["1"])
    down_to(s4, gnd, c["2"])
    s4.inferred = not traced
    s4.wire(t["5"], (t["5"][0] + 2.54, t["5"][1]))
    s4.wire((t["5"][0] + 2.54, t["5"][1]), (t["5"][0] + 2.54, y + 10.16))
    pwr(s4, gnd, (t["5"][0] + 2.54, y + 10.16))
    s4.inferred = False
    cap(s4, XBAR + 10.0, y - 17.0, txt)
    return r0["1"], (xo + 10.16, d1["1"][1])


YP = M("PE2")[1]
a1, o1 = iso_supply("U6", "T1", "LT61-113", "D4", "D5", "C20", "R50", YP + 2.54, "+VO", "HY3131 supply")
a2, o2 = iso_supply("U7", "T2", "LT61-117", "D6", "D7", "C21", "R51", YP + 43.18, "VGATE", "Gate drive supply", gnd="COM", traced=True)
s4.inferred = True
s4.wire(M("PE2"), (83.82, YP))
s4.wire((83.82, YP), (83.82, a1[1]), a1)
s4.wire((83.82, YP), (83.82, a2[1]), a2)
s4.label("DMM_PWR_EN", (XM + 2.54, YP))
U8 = at_pin(s4, "DM40:LDO_ADJ", "U8", "LDO ?", "VIN", (o1[0] + 20.32, o1[1]), props=V("G103 ?", Package="SOT-23-5"))
s4.wire(o1, U8["VIN"])
xe1 = U8["EN"][0] - 2.54
s4.wire(U8["EN"], (xe1, U8["EN"][1]), (xe1, o1[1]))
down_to(s4, "VSS", U8["GND"], 2.54)
vo = U8["VOUT"]
XF = vo[0] + 10.16
s4.wire(vo, (XF, vo[1]))
R52 = R(s4, "R52", "38.3k", XF, vo[1] + 7.62, props=V("57C"))
R53 = R(s4, "R53", "20k", XF, vo[1] + 20.32, props=V("30C"))
s4.wire((XF, vo[1]), R52["1"])
s4.wire(R52["2"], R53["1"])
down_to(s4, "VSS", R53["2"])
adj = U8["ADJ"]
ya = K.snap(vo[1] + 13.97)
s4.wire(adj, (adj[0] + 3.81, adj[1]), (adj[0] + 3.81, ya), (XF, ya))
C22 = C(s4, "C22", "1u ?", XF + 12.7, vo[1] + 7.62)
s4.wire((XF, vo[1]), (XF + 12.7, vo[1]), C22["1"])
down_to(s4, "VSS", C22["2"])
s4.wire((XF + 12.7, vo[1]), (XF + 22.86, vo[1]))
up_to(s4, "VDD", (XF + 22.86, vo[1]))
s4.inferred = False
cap(s4, U8.x - 6.35, o1[1] - 12.0, "3.6 V LDO")

small(s4, 251.46, 45.72, GNDS + "\nVGATE: 5.1 V above COM, measured with the meter on in DC V.", size=1.27)
s4.text("ERC power flags", 17.78, 262.5, size=1.0)
for i, net in enumerate(["COM", "VSS", "GND", "+3V3", "VSYS", "+VO", "VGATE"]):
    x0, y0 = 20.32 + i * 15.24, 271.78
    s4.wire((x0, y0), (x0 + 5.08, y0))
    pwr(s4, net, (x0, y0))
    s4.power("PWR_FLAG", x0 + 5.08, y0, 0 if net in ("COM", "VSS", "GND") else 180, "")

# ================================================================== root sheet: block diagram
rt = K.Sheet.__new__(K.Sheet)
rt.texts, rt.notes = [], []
K.Sheet.text(rt, "Alientek DM40 multimeter part, reconstructed from hardware V1.2", 20.32, 25.4, size=3.5, bold=True)
K.Sheet.text(rt, "Scope, generator, display, battery and the rest of the MCU are not drawn.", 20.32, 34.29, size=1.778)


def box(x, y, w, h, title, sub=""):
    rt.frame(x, y, x + w, y + h, dash=False)
    rt.text(title, x + 2, y + 2.2, size=1.778, bold=True)
    if sub:
        rt.text(sub, x + 2, y + 6.6, size=1.524)


def arrow(*pts, both=False):
    rt.line(pts, width=0.3)
    def tip(a, b):
        import math
        d = math.hypot(b[0] - a[0], b[1] - a[1])
        ux, uy = (b[0] - a[0]) / d, (b[1] - a[1]) / d
        rt.line([(b[0] - 2.2 * ux - 1.1 * uy, b[1] - 2.2 * uy + 1.1 * ux), b, (b[0] - 2.2 * ux + 1.1 * uy, b[1] - 2.2 * uy - 1.1 * ux)], width=0.3)
    tip(pts[-2], pts[-1])
    if both:
        tip(pts[1], pts[0])


Y0 = 112.0
box(22, Y0 + 12, 24, 16, "V/Ω jack", "J1")
box(60, Y0 + 12, 46, 16, "Protection", "R3, RT1, RV1-RV3")
box(124, Y0, 50, 16, "Divider RN1", "V: ÷10 ... ÷10000")
box(124, Y0 + 24, 50, 16, "Relay K1", "Ω source, sense, mV")
box(22, Y0 + 56, 24, 16, "A jack", "J3")
box(60, Y0 + 56, 46, 16, "Fuse, shunts", "F1, R30-R32")
box(124, Y0 + 56, 50, 16, "Range MOSFETs", "Q1 (A), Q2 (mA)")
box(206, Y0 - 2, 46, 58, "HY3131", "U1: ADCs, op amps,\nΩ source,\ncomparator, counter")
box(276, Y0, 46, 14, "SPI isolator", "U5")
box(276, Y0 + 18, 46, 14, "Hz photorelay", "U9")
box(276, Y0 + 36, 46, 14, "Isolated supply", "T1 + U8, T2")
box(276, Y0 + 57, 46, 14, "Optocouplers", "U3, U4")
box(346, Y0, 42, 92, "MCU", "GD32F427VGT6")
box(306, Y0 + 78, 28, 14, "K1 driver", "U11")
arrow((46, Y0 + 20), (60, Y0 + 20))
arrow((106, Y0 + 16), (115, Y0 + 16), (115, Y0 + 8), (124, Y0 + 8))
arrow((106, Y0 + 24), (115, Y0 + 24), (115, Y0 + 32), (124, Y0 + 32))
arrow((174, Y0 + 8), (206, Y0 + 8))
arrow((174, Y0 + 32), (206, Y0 + 32), both=True)
arrow((46, Y0 + 64), (60, Y0 + 64))
arrow((124, Y0 + 64), (106, Y0 + 64))
arrow((83, Y0 + 56), (83, Y0 + 48), (206, Y0 + 48))
rt.text("shunt voltage", 130, Y0 + 44.5, size=1.524)
arrow((252, Y0 + 7), (276, Y0 + 7), both=True)
arrow((276, Y0 + 25), (252, Y0 + 25))
rt.text("to CNT", 258, Y0 + 21.5, size=1.524)
arrow((276, Y0 + 43), (252, Y0 + 43))
arrow((276, Y0 + 64), (174, Y0 + 64))
for dy, b2 in ((7, True), (25, False), (43, False), (64, False)):
    arrow((346, Y0 + dy), (322, Y0 + dy), both=b2)
arrow((346, Y0 + 85), (334, Y0 + 85))
arrow((306, Y0 + 85), (186, Y0 + 85), (186, Y0 + 36), (174, Y0 + 36))
rt.text("K1 coil", 190, Y0 + 81.5, size=1.524)
for y0_, y1_ in ((-9, 0), (14, 18), (32, 36), (50, 57), (71, 95)):
    rt.line([(299, Y0 + y0_), (299, Y0 + y1_)], dash=True, width=0.5)
rt.text("isolation barrier", 288, Y0 - 13, size=1.524, bold=True)
rt.text("Everything on the HY3131 pins:\ninputs, divider, shunts, range MOSFETs,\namplifier parts, reference, Hz input, buzzer", 33, 66, size=1.524)
rt.text("Everything that crosses to the MCU:\nSPI, range drive, relay coil, isolated supplies", 122, 66, size=1.524)
K.Sheet.text(rt, LEG + "\n" + GNDS + "\nReference designators are this drawing's own: the board has none. "
             "Markings and readings: symbol fields, README.md, measurements.md.", 20.32, Y0 + 112, size=1.524)
pr.root_notes = rt.notes

# ================================================================== write + checks
COMMENTS = ("Reverse-engineered from board V1.2, not a manufacturer's drawing",
            "Solid wire: measured or seen. Dashed: inferred. ?: not read on the board")
pr.write(OUT, "DM40 multimeter part: overview", company="opendm40", rev="1", date="2026-12-19", comments=COMMENTS)
K.verify(pr, OUT)

kn = K.kicad_nets(os.path.join(OUT, "dm40-dmm.net"))
by_pin = {f"{r}.{p}": name for name, nodes in kn.items() for r, p in nodes}
bad, listed = 0, set()
for net, (pins, cls, ev) in expected.NETS.items():
    listed |= set(pins)
    names = {by_pin.get(p, "<missing>") for p in pins}
    if len(names) != 1:
        bad += 1
        print(f"SPLIT  {net}: " + ", ".join(f"{p}->{by_pin.get(p)}" for p in pins))
        continue
    kname = names.pop()
    extra = sorted(f"{r}.{p}" for r, p in kn[kname] if f"{r}.{p}" not in pins and not r.startswith("#"))
    if extra:
        bad += 1
        print(f"EXTRA  {net} ({kname}): {extra}")
for name, nodes in kn.items():
    real = [f"{r}.{p}" for r, p in nodes if not r.startswith("#")]
    if len(real) > 1 and not set(real) & listed:
        bad += 1
        print(f"UNLISTED net {name}: {real}")
print("target netlist: OK" if not bad else f"target netlist: {bad} problems")
K.lint(pr)
