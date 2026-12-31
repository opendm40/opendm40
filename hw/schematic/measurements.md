# Readings on a DM40 V1.2 board

Taken with a multimeter on one opened meter with a V1.2 board (TC1746B6
divider network) on 2026-12-18 and 2026-12-19: power off, in circuit (so a
resistance can read low). Reference designators are those of the
[schematic](README.md); "HY3131 n" and "MCU n" are package pin numbers.
"0 Ω" = the continuity beeper or a reading at the lead resistance.

## V / Ω input

| From | To | Reading |
|---|---|---|
| V/Ω jack | R3, RT1 and R65, near ends | 0 Ω; no varistor is on the jack |
| R3 | across | 1 kΩ |
| R3 far end | RV2, divider position 8, R1 | 0 Ω |
| R1 | across | 30 kΩ |
| R1 far end | C1 | 0 Ω |
| C1 far end | HY3131 37 (PA9) | 0 Ω |
| RT1 (green disc, "MZ6") | across, cold | 1.31 kΩ |
| RT1 far end | K1 pin 3 | 0 Ω |
| R65, R63 (mini-MELF) | across | 220 kΩ each, in series |
| R63 far end | K1 pin 6, RV3 | 0 Ω |
| RV1 | COM; other lead to RV2 and RV3 | 0 Ω |
| K1 pins 1 – 8 | coil | 90 Ω |
| K1 pin 2 | — | not connected |
| K1 pin 4 | R61 and Q3 emitter | 0 Ω |
| K1 pin 4 | HY3131 1 (RLD) | 100 Ω |
| R61 (mini-MELF) | across | 99.6 Ω |
| K1 pin 5 | HY3131 16 (PB0) | 0 Ω |
| Q3, Q4 | base – collector of each; the two collectors | 0 Ω |
| Q4 emitter | COM | 0 Ω |
| Q3 emitter | COM, diode test | 2 V in both directions |
| R6 | across | 47 kΩ |

## Divider network (TC1746B6)

Positions are counted along the footprint, left to right on the top side;
position 1 is empty, position 8 is the single lead beyond the slot.

| Between positions | Reading |
|---|---|
| 2 – 3, 2 – 4, 2 – 5, 2 – 6 | 1 kΩ, 10 kΩ, 100 kΩ, 1.072 MΩ (leads reversed: 1.063 MΩ) |
| 3 – 4, 4 – 5, 5 – 6 | 11 kΩ, 110 kΩ, 1.2 MΩ |
| 7 – 8 | 10 MΩ |
| 7 – 2, 7 – 6 | 23.8 MΩ, 20.5 MΩ (through the unpowered HY3131, *inferred*) |

| Position | HY3131 pin |
|---|---|
| 2 | 47 (RLU) |
| 3, 4, 5, 6, 7 | 42 (PA4), 41 (PA5), 40 (PA6), 39 (PA7), 38 (PA8) |

The neighbours read the **sum** of two legs: a star with RLU as the common
point. A series ladder would read 9 kΩ / 90 kΩ / about 1 MΩ.

By the network: the lower ends of "1001" (R12), "1005" (R11) and the turned
1206 (C2) are on HY3131 45 (PA1), 44 (PA2) and 43 (PA3); their upper ends are
on position 2 (0 Ω each). Position 2 to HY3131 8 (PB5): open.

## Op amps and PB4

| From | To | Reading |
|---|---|---|
| HY3131 18 (OP1N) | AGND test point | 10 kΩ |
| HY3131 18 (OP1N) | HY3131 19 (OP1O) | 91 kΩ |
| HY3131 20 (OP2N) | AGND test point | 10 kΩ |
| HY3131 20 (OP2N) | HY3131 21 (OP2O) | 91 kΩ |
| HY3131 9 (PB4) | AGND test point | 1 MΩ |
| HY3131 17 (PB8) | AGND test point | 47 kΩ (an earlier try gave 9.9 kΩ, which fits the neighbouring pin 18) |

## Current input

| From | To | Reading |
|---|---|---|
| Fuse, board side | R30 near end, pins 2–7 of Q1 and Q2 | 0 Ω |
| R30 far end | R31 ("R500") near end | 0 Ω |
| R31 far end | wire shunt R32 | 0 Ω |
| R32 far end | COM jack | 0 Ω |
| Q2 (RU30J30M) pad | its pins 2–7 | 47 Ω |
| Q1 (S6694) pad | its pins 2–7 | 47 Ω |
| Q1 pad | Q2 pad | 0.5 Ω |
| Q1 pad | R31 far end | 0 Ω |
| Q1, Q2 | pin 1 – pin 8 of each | 0 Ω |
| Q1 pin 1 | pad | 20 kΩ |
| R38, end away from the gate | R31 far end | 0 Ω |
| R41, gate end | R40, upper end | 0 Ω |
| D1 ("KE", SMB) | R31 far end | 0 Ω |
| D3 ("2WF") | diode test, return to gate / gate to return | 0.7 V / 2.94 V |
| Fuse, board side | HY3131 15 (PB1) | 10 kΩ |
| R31 far end | HY3131 11 (PB2) | 10 kΩ |
| COM jack | HY3131 10 (PB3) | 10 kΩ |
| U4 (optocoupler next to the board edge) | pin 1 to MCU 98 (PE1); drives Q2 | 0 Ω |
| U3 | pin 1 to MCU 97 (PE0) | 0 Ω |
| U4 pin 3 | R40, lower end | 0 Ω |
| U3 pin 4 | U4 pin 4 | 0 Ω |
| U4 pin 4 (VGATE) | unnamed test point right of U3 | 0 Ω |
| U4 pin 4 (VGATE) | upper end of the straight diode at T2 (LT61-117) | 0 Ω |
| T2, middle pin of the measurement side | AGND test point / VSS test point | 0 Ω / open |
| VGATE test point | AGND test point, meter on battery, DC V, jacks empty | +5.11 V |

## Frequency input, buzzer, relay driver, reference

| From | To | Reading |
|---|---|---|
| U9 output | R61 | 0 Ω |
| U9 other output | C30 | 0 Ω |
| C30 far end | HY3131 34 (CNT) | 0 Ω |
| HY3131 34 (CNT) | VDD and VSS test points | 1 MΩ each (R62, R66) |
| HY3131 34 (CNT) | HY3131 33 (CMP) | 330 kΩ (no resistor found; through the chip, *inferred*) |
| U9 LED anode / cathode | MCU 64 (PC7) / R54 to ground | 0 Ω |
| HY3131 33 (CMP) | R64 (1 kΩ), then Q5 pin 1 | 0 Ω |
| Q5 pin 3 / pin 2 | buzzer / VSS | 0 Ω |
| Buzzer, other lead | VDD | about 120 Ω |
| U11 pin 3 / pin 6 | MCU 68 (PA9) / 69 (PA10) | 0 Ω |
| U11 pin 4 / pin 1 | K1 pin 1 / pin 8 | 0 Ω |
| U11 pin 5 | voltage, meter switched on | 3.16 V |
| MAX6190 pin 6 / pin 4 | HY3131 7 (PB6) / COM | 0 Ω |
| MAX6190 pin 2 | "+VO" and VDD test points, HY3131 14 (VDDA) | open |
| MAX6190 pin 2 | U4 pin 4 | 10 Ω |
| AGND test point | COM jack | 0 Ω |
| Second photorelay (at the scope shield), LED side | MCU 2 (PE3) | 0 Ω |
