# Current through the V/Ω jack: 0.1 nA to 0.6 mA with OP3 as a transimpedance amplifier (2026-12-28)

The nA range (**nA V/Ω**) measures DC current between V/Ω and COM without new
parts. OP3 of the HY3131 holds the input at 0 V and passes the current through
one of the divider resistors (a *leg*); AD1 reads the voltage across it. The
circuit under test sees only the input protection, 1.36 kΩ.

| | V/Ω jack, nA range | A jack, 600 µA range |
|---|---|---|
| Resistance in the circuit | 1.36 kΩ | 47.5 Ω shunt |
| Resolution | 0.01 nA shown, noise 0.03 nA per 200 ms result (1.11 MΩ leg) | 10 nA |
| Upper limit | 616 µA reads, 635 µA is 0L | 600 µA |

It suits nA and low µA from high-impedance sources (leakage, photodiodes,
flame ionisation). From about 100 µA the A jack is the better input.

The measurements come from two builds. One unit, room temperature.

- **the test build** (2026-12-28): a build that overwrites bytes of the DC mV
  row (not in the repository), zero subtracted by hand;
- **the firmware** (2026-12-29): the nA range described here.

## 1. How it works

```
 V/Ω ── PTC ── relay ── 100R ── RLD ── RLU ──[ leg ]── PA7 / PA6 / PA4 ── DS bus ── OP3 out
                                        │                    │
                             PA5 (FS) ──┴── OP3 −            └── SENSE ── OP1 + ── AD1
                                            OP3 + = AGND = COM
```

- OP3 drives the DS bus and through it the far end of the leg. Its feedback
  (FB) comes from RLU through the PA5 resistor, which carries no current, so
  OP3 keeps RLU at AGND.
- AD1 reads the far end through a separate switch (SENSE), so the resistance
  of the DS switch is outside the measurement.
- I = (V(RLU) − V(far end)) / R(leg). A current into V/Ω gives a negative
  far-end voltage.

**Input protection.** The current takes the path of the Ω ranges: the PTC
(1.31 kΩ cold on the V1.2 board), the relay in its Ω position, a clamp to COM
(two FMMT619) and 100 Ω to RLD. There is no fuse in it, as in Ω.

The input parts are from the schematic reconstructed on a V1.2 board
([PR #347](https://github.com/opendm40/opendm40/pull/347)); switches: HY3131
[datasheet](../../hw/datasheets/hycon-hy3131-datasheet-v10.pdf) fig. 12.2.

## 2. Registers

Changes to the DC mV (600 mV) row:

| Register | Value | Why |
|---|---|---|
| R20 | 0x00 | comparator off. With it on (0x90, the A-JACK check, or the stock 0xF0) and R31 = 0xC7 `READ?` returned one unchanging value; cause not found |
| R22 | 0x16 | a result per 200 ms |
| R2E | 0x08 | PS8: the 10 MΩ input on AGND (needed for the zero, §6) |
| R2F | 0x95 | ENVS, SMODE4 (RLU–RLD), DS bus = OP3, PS bus = AGND |
| R30 | 0x80 | ACC = 0 |
| R31 | 0xC7 | SAGND = 00, SFUVR = 7. With the stock 0xD7 (SAGND = 01) the input sits at +91 mV instead of 0 |
| R32 | 0x38 | OP1+ = SENSE (far end). The test build also used 0x3A, OP1+ = RLU, to read the voltage left at the input |

| Leg | R2C | R2D | Reads up to |
|---|---|---|---|
| 1.11 MΩ, PA7 | 0x20 (FS5) | 0x50 (DS7 SS7) | 560 nA |
| 100 kΩ, PA6 | 0x20 (FS5) | 0x05 (DS6 SS6) | 6.2 µA |
| 1 kΩ, PA4 | 0x25 (FS5 DS4 SS4) | 0x00 | 620 µA |

"Reads up to" is calculated from the overload limit of the 600 mV range
(618 mV).

The 10 kΩ leg (PA5, feedback through PA4: R2C 0x52) works, but is noisier
(0.26 mV per reading against 0.02 mV on 1 kΩ) and has a larger zero (0.68 mV).
In current its noise equals that of the 1 kΩ leg, so it is not used.

The test build's accuracy and burden results (§5, §7) were taken with
R2E = 0x00 and R2F = 0x94 (PA8 floating). PS8 was added for the zero through
the relay and gives the same readings at 10 and 220 nA.

## 3. The range in the firmware

`NA` in [`dmm.rs`](../src/dmm.rs): HY3131 mode 9 range 6. Emulator tests:
[natest.py](../../emu/hy3131/natest.py),
[natouchtest.py](../../emu/hy3131/natouchtest.py).

- **Choosing it:** by hand only, Current Settings > **nA V/Ω** or
  `CURRent:RANGe` of 600 nA or less.
- **Zero:** on entry and each time the range is chosen again, PS8 closed,
  relay open: per leg 2 results dropped, 4 averaged. Then the relay closes,
  4 results dropped. The first reading comes after 5.2 .. 6.1 s.
- **Autorange:** the next leg above 0.6 V, the one before below 40 mV
  (100 kΩ) or 5 mV (1 kΩ); 2 results dropped after each switch.
- **Overload:** 0L above 618 µA. The relay stays closed, as in Ω.
- **Burden voltage** (when switched on, and `FETCh:BURDen?`): I × 1.36 kΩ, shown
  with two significant digits because the PTC changes with temperature. The
  input's own voltage (§6) is not in it.
- **Accuracy label:** follows the leg. Between 5 and 6 µA on the way down the
  1 kΩ leg is still in use and the label is ±(1 % + 10 d).
- **No wrong-connection alerts:** the A-JACK check
  ([power-meter-and-misconnect.md](power-meter-and-misconnect.md)) needs the
  comparator, which is off here.
- **Data logger:** `LOG:STATe ON` is refused in this range.

## 4. Leg values

No separate gain calibration was made. The legs come from the unit's factory
calibration: the gain of the ohm range that uses the leg, divided by the DC mV
×1 gain (the AD1 path), minus the 10 MΩ that the ohm rows put in parallel
(for 100 kΩ the parallel 10 MΩ is *inferred* from the switch table).

| Leg | From calibration | Measured another way |
|---|---|---|
| 1.11 MΩ | 1.095 MΩ | 1.093 .. 1.095 MΩ (8.962 MΩ on the jack, the 91 mV of SAGND = 01 as the source) |
| 100 kΩ | 99.70 kΩ | |
| 1 kΩ | 0.9962 kΩ | |

## 5. Accuracy

**±(0.5 % + 10 d) up to 6 µA, ±(1 % + 10 d) up to 600 µA**, shown under the
unit: opendm40's own figures ([dmm-accuracy.md](dmm-accuracy.md)). 122 of 123
readings of the firmware are inside, with 0.2 mV over the series resistor
added to the tolerance.

### The firmware (2026-12-29)

A bench supply through a series resistor, a UT61E+ on the supply's terminals.
Calculated current: the UT61E+ voltage over the series resistor plus the
1.36 kΩ of the input. Resistors: 9.06 MΩ, 99.51 kΩ and 9.985 kΩ (the last two
by a UT61E+; the DM40's own ohm range reads 99.51 kΩ and 9.988 kΩ). No zero
subtracted beyond the range's own.

All points: [data/na-range-2026-12-29.csv](data/na-range-2026-12-29.csv); the
chart and the notes: [data/README.md](data/README.md#na-range-against-a-ut61e-2026-12-29).

Positive current through 9.06 MΩ:

| Current | Error | Leg |
|---|---|---|
| 0.03 .. 2 nA | −0.017 .. +0.007 nA | 1.11 MΩ |
| 3 .. 8 nA | −0.18 .. +0.11 % | 1.11 MΩ |
| 22 .. 541 nA | −0.02 .. −0.06 % | 1.11 MΩ |
| 0.56 .. 2 µA | +0.20 .. +0.22 % | 100 kΩ |

Both directions, through 99.51 kΩ and 9.985 kΩ:

| Current | Series | Error, + | Error, − | Leg |
|---|---|---|---|---|
| 0.1 .. 0.5 µA | 99.51 kΩ | −0.1 .. 0 % | −0.3 .. +0.1 % | 1.11 MΩ |
| 0.7 .. 1 µA | 99.51 kΩ | +0.3 .. +0.4 % | +0.2 .. +0.3 % | 100 kΩ |
| 2 .. 5.8 µA | 99.51 kΩ | +0.20 .. +0.23 % | +0.20 .. +0.22 % | 100 kΩ |
| 5.2 .. 6.1 µA | 99.51 kΩ | −0.7 .. −1.0 % | −0.3 .. −0.6 % | 1 kΩ |
| 8.8 µA | 9.985 kΩ | −0.89 % | −0.55 % | 1 kΩ |
| 26 µA | 9.985 kΩ | −0.60 % | −0.75 % | 1 kΩ |
| 53 µA | 9.985 kΩ | −0.43 % | −0.74 % | 1 kΩ |
| 88 µA | 9.985 kΩ | −0.35 % | −0.66 % | 1 kΩ |
| 176 µA | 9.985 kΩ | −0.27 % | −0.51 % | 1 kΩ |
| 397 µA | 9.985 kΩ | −0.22 % | −0.36 % | 1 kΩ |
| 600 µA | 9.985 kΩ | −0.22 % | −0.30 % | 1 kΩ |

The table leaves out two readings, each the first after a zero, that were
short: −0.49 µA by 10 nA (the one outside the tolerance), −0.29 µA by 3 nA.
Repeated, they were within 1 nA; 45 s at −0.49 µA read 492.8 .. 493.5 nA
(calculated 492.7 nA). Cause *unknown*.

- **100 kΩ leg:** a constant scale error, the same through 9.06 MΩ and
  99.51 kΩ. Not corrected.
- **1 kΩ leg:** the missing 0.05 .. 1.8 µA grows with the current. The voltage
  at RLU (§7) enters the result because AD1 reads the leg against AGND, not
  RLU (*inferred*: with + current the sizes fit).
- **Leg switching:** 100 kΩ to 1 kΩ between 5.85 and 6.1 µA, back between 5.2
  and 4.95 µA; going up, the reading steps down by 0.5 .. 1.2 %.
- **After 0L** the readings return to the same values.
- **V-JACK?** appears when the source stays on V/Ω after a change from nA to
  600 µA.

### The test build (2026-12-28)

A bench supply through a series resistor (8.962 MΩ + 99.52 kΩ, 99.52 kΩ, or
9.986 kΩ; measured with a UT61E+). Reference: the UT61E+, or the supply's set
voltage where noted. Zero subtracted.

| Current | DM40 | Reference | Error | Leg | Reference from |
|---|---|---|---|---|---|
| 0.11 nA | 0.102 nA | 0.110 nA | −0.008 nA | 1.11 MΩ | supply, 1 mV step |
| 0.22 nA | 0.212 nA | 0.221 nA | −0.009 nA | 1.11 MΩ | supply, 2 mV step |
| 1 nA | 0.992 nA | 0.992 nA | within ~1 % (noise and drift) | 1.11 MΩ | UT61E+ at the supply |
| 10 nA | 10.01 .. 10.08 nA | 10.02 .. 10.04 nA | −0.1 .. +0.4 % | 1.11 MΩ | UT61E+ on the resistors |
| 44 nA | 44.01 nA | 44.14 nA | −0.3 % | 1.11 MΩ | supply |
| 110 nA | 110.25 nA | 110.35 nA | −0.1 % | 1.11 MΩ | supply |
| 220 nA | 220.6 nA | 220.7 nA | −0.04 % | 1.11 MΩ | supply |
| 550 nA | 553.4 nA | 551.9 nA | +0.26 % | 100 kΩ | UT61E+ on 99.52 kΩ |
| 1 µA | 1.001 µA | 0.999 µA | +0.2 % | 100 kΩ | UT61E+ on 99.52 kΩ |
| 4 µA | 3.999 µA | 3.993 µA | +0.15 % | 100 kΩ | UT61E+ on 99.52 kΩ |
| 20 µA | 20.02 µA | 20.02 µA | 0.0 % | 1 kΩ | UT61E+ on 99.52 kΩ |
| 440 µA | 440.7 µA | 441.2 µA | −0.12 % | 1 kΩ | UT61E+ on 9.986 kΩ |

- For 1, 4 and 20 µA the zero was measured later in the session, not next to
  the point; it moves these results by 0.05 .. 0.2 %.
- Errors of 0.1 .. 0.2 % are about what the reference itself is good for.
- The UT61E+ loads the resistor with 10 MΩ in V (corrected); in mV its input
  is high, but across the 9 MΩ it added about 0.9 nA to the circuit. It was
  taken off for the 10 nA reading and put on the supply for 1 nA.

## 6. Zero

Test build, 1.11 MΩ leg, R2E = 0x00, R2F = 0x94:

| Condition | Far end | |
|---|---|---|
| Relay open, jack empty | 0.129 .. 0.131 mV | repeats to 2 pA |
| Relay closed, jack empty | 0.232 .. 0.246 mV | 0.10 nA more, the same on the 100 kΩ leg: a current from the parts before the relay |
| Relay closed, supply at 0 V through 9 MΩ | 0.275 .. 0.327 mV | moves about 0.03 nA in 5 min |

The 0.10 nA from the jack side stays in the firmware's reading.

**The relay can take the zero with the source connected**, but only with the
10 MΩ input (PA8) on AGND. With PA8 floating about 3 % of the current passes
the open relay (7 nA of 221 nA at 2 V). With PS8 closed:

| Calculated | DM40, zero through the relay |
|---|---|
| 220.68 nA | 220.59 nA |
| 10.02 nA | 10.01 nA |
| 0.97 nA | 0.90 and 0.96 nA (2 cycles) |

**The input is not exactly 0 V.** The voltage left there drives its own
current through the circuit under test, and a zero taken with the input open
does not remove it; REL with the source off does.

- Test build: 0.05 .. 0.1 mV, that is about 0.01 nA through 9 MΩ, 0.5 .. 1 nA
  through 100 kΩ, 35 .. 75 nA through a short (calculated).
- Firmware: 1.5 .. 1.8 nA with only 99.51 kΩ on the jacks, 0.17 mV over the
  circuit.

## 7. Burden and limits

Test build, 1 kΩ leg, 9.986 kΩ in series:

| Supply | Current | Voltage at RLU |
|---|---|---|
| 0.1 V | 8.80 µA | 0.14 mV |
| 1 V | 88.0 µA | 0.31 mV |
| 5 V | 441 µA | 0.62 mV |
| 6 V | 529 µA | 0.67 mV |
| 14 V | 1.23 mA (calculated) | 1.05 mV |
| 17 V | 1.50 mA (calculated) | 2.07 mV |
| 18 V | 1.53 mA (calculated) | 59 mV: OP3 at its limit |

- **Burden:** 1.36 kΩ, the same at 441 and 529 µA (the supply's set 5 V and
  6 V taken as exact). Measured on the 1 kΩ leg only.
- **A source without a series resistor** reads 0L from about 0.85 V
  (calculated: 620 µA through 1.36 kΩ).
- **OP3's limit:** its output is then at about −1.5 V (calculated); whether its
  swing or its current ends there was not separated. After the overload 5 V
  gave the same 441.04 µA as before. The firmware does not check that OP3
  still holds RLU at 0 V.
- **Capacitance at the input:** 10 nF and 1 µF (9 MΩ in parallel, 10 nA,
  1.11 MΩ and 100 kΩ legs, R31 = 0xD7, so the input at +91 mV) do not change
  the mean. ACC at 25 pF makes no difference. A fast oscillation would not
  show in 0.2 s conversions; no oscilloscope was used.

## 8. Not checked

- High voltage, mains included, on the jack in this range.
- A source connected without a series resistor.
- The zero through the relay against a true 0 A with a source connected.
- Warm-up and temperature: the zero, the 0.10 nA and the legs.
- AC, other units.
