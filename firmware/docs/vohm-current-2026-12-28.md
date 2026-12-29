# Current through the V/Ω jack: 0.1 nA to 0.6 mA with OP3 as a transimpedance amplifier (2026-12-28)

The HY3131 can measure current at V/Ω–COM without new parts. OP3 holds the
input at 0 V and passes the current through one of the divider resistors, so
that resistor adds nothing to the burden: the circuit under test sees the
input protection only, 1.36 kΩ.

§1 .. §7 were measured with a test build that overwrites bytes of the DC mV
row (not in the repository); §8 is the firmware's nA range built from them and
its own measurements. One unit, room temperature.

| | V/Ω jack, this mode | A jack, 600 µA range |
|---|---|---|
| Resistance in the circuit | 1.36 kΩ | 47.5 Ω shunt |
| Last digit | noise 0.03 nA per reading (1.11 MΩ leg) | 10 nA |
| Upper limit | 0.62 mA (reading, calculated), 1.5 mA (OP3) | 600 µA |

It suits nA and low µA from high-impedance sources (leakage, photodiodes,
flame ionisation). From about 100 µA the A jack is the better input.

## 1. Circuit

```
 V/Ω ── PTC ── relay ── 1k ── RLD ── RLU ──[ leg ]── PA7 / PA6 / PA4 ── DS bus ── OP3 out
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

The input parts are from the reconstructed schematic
([PR #347](https://github.com/opendm40/opendm40/pull/347)); switches: HY3131
[datasheet](../../hw/datasheets/hycon-hy3131-datasheet-v10.pdf) fig. 12.2.

## 2. Registers

Changes to the DC mV (600 mV) row. The accuracy and burden results (§4, §6)
were taken with R2E = 0x00 and R2F = 0x94 (PA8 floating); PS8 was added for
the zero through the relay and gives the same readings at 10 and 220 nA.

| Register | Value | Why |
|---|---|---|
| R20 | 0x00 | comparator off. With it on (0x90, the A-JACK check, or the stock 0xF0) and R31 = 0xC7 `READ?` returned one unchanging value; cause not found |
| R2F | 0x95 | ENVS, SMODE4 (RLU–RLD), DS bus = OP3, PS bus = AGND |
| R31 | 0xC7 | SAGND = 00, SFUVR = 7. With the stock 0xD7 (SAGND = 01) the input sits at +91 mV instead of 0 |
| R2E | 0x08 | PS8: the 10 MΩ input on AGND (needed for the zero, §5) |
| R30 | 0x80 | ACC = 0 |
| R32 | 0x38 / 0x3A | OP1+ = SENSE (far end) / RLU (input residue) |

| Leg | R2C | R2D | Reads up to |
|---|---|---|---|
| 1.11 MΩ, PA7 | 0x20 (FS5) | 0x50 (DS7 SS7) | 560 nA |
| 100 kΩ, PA6 | 0x20 (FS5) | 0x05 (DS6 SS6) | 6.2 µA |
| 1 kΩ, PA4 | 0x25 (FS5 DS4 SS4) | 0x00 | 620 µA |

"Reads up to" is calculated from the overload limit of the 600 mV range
(618 mV); the highest currents read were 220 nA, 5 µA and 529 µA. The relay is closed, as in the stock DC mV row.

The 10 kΩ leg (PA5, feedback through PA4: R2C 0x52) works, but is noisier
(0.26 mV per reading against 0.02 mV on 1 kΩ) and has a larger zero (0.68 mV).
In current its noise equals that of the 1 kΩ leg, so it is of no use here.

## 3. Leg values

No separate gain calibration was made. The legs come from the unit's factory
calibration: the gain of the ohm range that uses the leg, divided by the DC mV
×1 gain (the AD1 path), minus the 10 MΩ that the ohm rows put in parallel
(for 100 kΩ the parallel 10 MΩ is *inferred* from the switch table).

| Leg | From calibration | Measured another way |
|---|---|---|
| 1.11 MΩ | 1.095 MΩ | 1.093 .. 1.095 MΩ (8.962 MΩ on the jack, the 91 mV of SAGND = 01 as the source) |
| 100 kΩ | 99.70 kΩ | |
| 1 kΩ | 0.9962 kΩ | |

## 4. Accuracy

Source: a bench supply through a series resistor (8.962 MΩ + 99.52 kΩ,
99.52 kΩ, or 9.986 kΩ; measured with a UT61E+). Reference: the UT61E+, or the
supply's set voltage where noted. Zero subtracted.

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

## 5. Zero

| Condition (1.11 MΩ leg) | Far end | |
|---|---|---|
| Relay open, jack empty | 0.129 .. 0.131 mV | repeats to 2 pA |
| Relay closed, jack empty | 0.232 .. 0.246 mV | 0.10 nA more, the same on the 100 kΩ leg: a current from the parts before the relay |
| Relay closed, supply at 0 V through 9 MΩ | 0.275 .. 0.327 mV | moves about 0.03 nA in 5 min |

(R2E = 0x00, R2F = 0x94.)

**The relay can take the zero with the source connected**, but only with the
10 MΩ input (PA8) on AGND. With PA8 floating about 3 % of the current passes
the open relay (7 nA of 221 nA at 2 V). With PS8 closed:

| Calculated | DM40, zero through the relay |
|---|---|
| 220.68 nA | 220.59 nA |
| 10.02 nA | 10.01 nA |
| 0.97 nA | 0.90 and 0.96 nA (2 cycles) |

**The input is not exactly 0 V**: 0.05 .. 0.1 mV remain. This voltage drives
its own current through the circuit under test, and no zero taken with the
input open removes it: about 0.01 nA through 9 MΩ, 0.5 .. 1 nA through
100 kΩ, 35 .. 75 nA through a short (calculated).

## 6. Burden and limits

1 kΩ leg, 9.986 kΩ in series:

| Supply | Current | Voltage at RLU |
|---|---|---|
| 0.1 V | 8.80 µA | 0.14 mV |
| 1 V | 88.0 µA | 0.31 mV |
| 5 V | 441 µA | 0.62 mV |
| 6 V | 529 µA | 0.67 mV |
| 14 V | 1.23 mA (calculated) | 1.05 mV |
| 17 V | 1.50 mA (calculated) | 2.07 mV |
| 18 V | 1.53 mA (calculated) | 59 mV: OP3 at its limit |

- Burden: 1.36 kΩ (PTC, relay, 1 kΩ; the supply's set 5 V and 6 V taken as
  exact), the same at 441 and 529 µA. It
  was measured on the 1 kΩ leg only.
- At the limit OP3's output is at about −1.5 V (calculated); whether its swing or its
  current ends there was not separated. After the overload 5 V gave the same
  441.04 µA as before.
- 10 nF and 1 µF across the input (9 MΩ in parallel, 10 nA, 1.11 MΩ and
  100 kΩ legs, R31 = 0xD7, so the input at +91 mV) do not change the mean. ACC at 25 pF makes no difference. A
  fast oscillation would not show in 0.2 s conversions; no oscilloscope was
  used.

## 7. Not measured

- The zero through the relay against a true 0 A with a source connected.
- Warm-up and temperature: the zero, the 0.10 nA and the legs.
- A mains or other high voltage on the jack in this mode.
- AC, other units.

## 8. The firmware's nA range

`NA` in [`dmm.rs`](../src/dmm.rs): HY3131 mode 9 range 6, chosen by hand only
(Current Settings > **nA V/Ω**, or `CURRent:RANGe` of 600 nA or less).
Emulator tests: [natest.py](../../emu/hy3131/natest.py),
[natouchtest.py](../../emu/hy3131/natouchtest.py).

- **Row:** §2 with R22 = 0x16 (a result per 200 ms). The legs come from the
  calibration record as in §3.
- **Zero:** on entry and on each new choice, PS8 closed, relay open: per leg 2
  results dropped, 4 averaged. Then the relay closes, 4 results dropped. The
  first reading comes after 5.2 .. 6.1 s.
- **Autorange:** the next leg above 0.6 V, the one before below 40 mV
  (100 kΩ) or 5 mV (1 kΩ); 2 results dropped after each switch.
- **Overload:** 0L above 618 µA (616 µA reads, 635 µA is 0L). The relay stays closed, as in ohm.

Not done:

- The 0.10 nA from the jack side (§5) stays in the reading.
- No wrong-connection alerts: the A-JACK check
  ([power-meter-and-misconnect.md](power-meter-and-misconnect.md)) needs the
  comparator, which is off here.
- No check that OP3 still holds RLU at 0 V.
- The 1 kΩ leg is read against AGND, not RLU (see below).

### Measured (2026-12-29)

A bench supply through a series resistor, a UT61E+ on the supply's terminals.
Calculated current: the UT61E+ voltage over the series resistor plus the
1.36 kΩ of the input. Resistors: 9.06 MΩ, 99.51 kΩ and 9.985 kΩ (the last two
by a UT61E+; the DM40's own ohm range reads 99.51 kΩ and 9.988 kΩ). No zero
subtracted beyond the range's own.

All points: [data/na-range-2026-12-29.csv](data/na-range-2026-12-29.csv), the
chart and the notes in [data/README.md](data/README.md#na-range-against-a-ut61e-2026-12-29).
From them the range's accuracy, shown under the unit:
**±(0.5 % + 10 d) up to 6 µA, ±(1 % + 10 d) up to 600 µA**
([dmm-accuracy.md](dmm-accuracy.md)).

Positive current through 9.06 MΩ:

| Current | Error | Leg |
|---|---|---|
| 0.03 .. 2 nA | −0.017 .. +0.006 nA | 1.11 MΩ |
| 3 .. 8 nA | −0.18 .. +0.10 % | 1.11 MΩ |
| 22 .. 541 nA | −0.03 .. −0.06 % | 1.11 MΩ |
| 0.56 .. 2 µA | +0.20 .. +0.22 % | 100 kΩ |

Both directions, through 99.51 kΩ and 9.985 kΩ:

| Current | Series | Error, + | Error, − | Leg |
|---|---|---|---|---|
| 0.1 .. 0.5 µA | 99.51 kΩ | −0.1 .. 0 % | −0.3 .. +0.1 % | 1.11 MΩ |
| 0.7 .. 1 µA | 99.51 kΩ | +0.3 .. +0.4 % | +0.2 .. +0.3 % | 100 kΩ |
| 2 .. 5.8 µA | 99.51 kΩ | +0.20 .. +0.23 % | +0.21 .. +0.23 % | 100 kΩ |
| 5.2 .. 6.1 µA | 99.51 kΩ | −0.7 .. −1.0 % | −0.3 .. −0.6 % | 1 kΩ |
| 8.8 µA | 9.985 kΩ | −0.89 % | −0.55 % | 1 kΩ |
| 26 µA | 9.985 kΩ | −0.59 % | −0.75 % | 1 kΩ |
| 53 µA | 9.985 kΩ | −0.42 % | −0.73 % | 1 kΩ |
| 88 µA | 9.985 kΩ | −0.34 % | −0.65 % | 1 kΩ |
| 176 µA | 9.985 kΩ | −0.26 % | −0.50 % | 1 kΩ |
| 397 µA | 9.985 kΩ | −0.21 % | −0.35 % | 1 kΩ |
| 600 µA | 9.985 kΩ | −0.21 % | −0.29 % | 1 kΩ |

- **Resistor switching:** 100 kΩ to 1 kΩ between 5.85 and 6.1 µA, back
  between 5.2 and 4.95 µA; the reading steps down by 0.5 .. 1.2 % going up.
- **1 kΩ leg:** the missing 0.05 .. 1.8 µA grows with the current. The voltage
  at RLU (§6) enters the result because AD1 reads the leg against AGND
  (*inferred*: with + current the sizes fit).
- **100 kΩ leg:** a constant scale error, the same through 9.06 MΩ and
  99.51 kΩ. Not corrected.
- **The input's own voltage** (§5): with only 99.51 kΩ on the jacks the range reads 1.5 .. 1.8 nA,
  0.17 mV over the circuit.
- **Two readings**, each the first after a zero, were short: −0.49 µA by 10 nA,
  −0.29 µA by 3 nA.
  Repeated, they were within 1 nA; 45 s at −0.49 µA read 492.8 .. 493.5 nA
  (calculated 492.7 nA).
  Cause *unknown*.
- After 0L the readings return to the same values. V-JACK? appears when the
  source stays on V/Ω after a change from nA to 600 µA.
