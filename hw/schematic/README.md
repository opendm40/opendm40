# DM40 multimeter part: reconstructed schematic

[dm40-dmm.pdf](dm40-dmm.pdf) is the schematic of the DM40's multimeter front
end: the V/Ω and A inputs, the HY3131 converter and the isolation to the MCU.
It is drawn from a **hardware V1.2** board and is not a manufacturer's
document. The scope, the generator, the display and the battery part are not
drawn.

![HY3131 measurement front end](frontend.png)

| File | What |
|---|---|
| [dm40-dmm.pdf](dm40-dmm.pdf) | all sheets |
| [dm40-dmm.kicad_pro](dm40-dmm.kicad_pro) | KiCad 10 project |
| [measurements.md](measurements.md) | the readings the drawing rests on |
| [gen/](gen/) | the script that draws the sheets |

Where each part sits on the board:
[top side](../photos/v12-board-top-annotated.jpg),
[jack end, bottom side](../photos/v12-bottom-annotated.jpg). The reference
designators are ours; the board has none. How the circuit works:
[hardware description](../README.md#dmm-front-end-hy3131).

## How to read it

- **Solid wire**: measured with a meter or seen on the V1.2 board.
  **Dashed wire**: inferred from a datasheet, the Hycon reference circuit or
  the firmware's register settings.
- **"?"** after a value: not read on the board. The marking on the part and
  the in-circuit reading are in the symbol's fields (Marking, Reading,
  Package).
- **COM** is the input jack and the HY3131's AGND. **VDD / VSS** are the
  HY3131's floating supply, named after the test points. **GND** is the MCU
  side, isolated from COM.
- "PA9" exists twice: HY3131 pin 37 and an MCU pin. On the sheets MCU
  signals have functional names (K1_SET, RANGE_mA, HZ_EN).

## Notes on single blocks

- **Divider.** A star, not a ladder
  ([readings](measurements.md#divider-network-tc1746b6)). The HY3131 closes
  its internal switch SMODE<5> from RLU to AGND in the V modes. The stock
  firmware uses PA4 and PA5 together in the 1000 V range: 1 kΩ ∥ 10 kΩ is
  909 Ω, and the gain factors of four units need another 90–110 Ω in series,
  which fits that switch (*inferred*; the datasheet does not give its
  resistance).
- **PB5** is not traced; it is not on RLU (open). Its level in the V modes is AGND, not RLU
  (*inferred*: the AC V rows measure against AGND, the DC V rows against PB5,
  and both have the same gain steps between ranges).
- **Range MOSFETs.** Each package holds two MOSFETs with common gates,
  connected anti-parallel: pins 2–7 on one side, the pad on the other. The
  [RU30J30M](../datasheets/ruichips-ru30j30m.pdf) pinout is from its
  datasheet; the inside of the S6694 (maker unknown) is assumed to be the
  same.
- **Q1 gate network.** R38 is measured, at both ends; R37 and D2 are drawn as
  in the Q2 network.
- **Relay driver U11.** SOT-23-6, marking "212?" or "2A?". Drawn with the
  pinout of a CN8021B, which fits the measured pins; the GND pin is inferred.
- **Isolated supplies.** Parts and wiring inferred from photos of this and
  other units. T2 feeding VGATE is measured; T1 feeding "+VO" follows from the
  routed slots.
- **VGATE** is our name for the supply of the range MOSFETs' gates: the common
  collector rail of the two optocouplers (pins 4), made by T2 (LT61-117) and
  its diodes. It is 5.1 V above COM, not above VSS, so an enabled gate gets
  about 5 V. The MAX6190 runs from the same rail through 10 Ω (R68). The
  unnamed test point right of U3 is on it.

## On the board, not in the drawing

- A second photorelay next to the shield can. Its LED is on the MCU's PE3, the
  scope's AC / DC coupling signal; its contacts go to the scope and are not
  traced.
- Near PB2: 2001 (2 kΩ) and a small double diode. Near PB4: 67C (48.7 kΩ),
  two 0 Ω.
- Between T2's diodes and the VGATE test point: a second capacitor and a 30C
  (20 kΩ).
- Capacitor / 1R0 / capacitor beside U11; 10 kΩ beside U7.
- Two 0 Ω by the wire shunt, probably sense links; an empty four-terminal
  shunt footprint on the bottom side.

## Still open

1. PA0 and PB5.
2. The coupling capacitor between OP1O and PB4, and the values of C1, C2 and
   C30.
3. The buzzer's other lead.
4. The LDO and the wiring of the HY3131 supply (T1).
5. The wire shunt's resistance and the fuse rating.
6. The contacts of the second photorelay.

## Changing the schematic

Edit [gen/draw.py](gen/draw.py), not the KiCad files:

```sh
cd gen && python3 draw.py     # needs KiCad 10 (kicad-cli and its symbol libraries)
kicad-cli sch export pdf -o ../dm40-dmm.pdf ../dm40-dmm.kicad_sch
pdftoppm -r 130 -f 2 -l 2 -singlefile -png ../dm40-dmm.pdf ../frontend
```

The script compares KiCad's netlist with its own and with the hand-written
[target netlist](gen/expected.py), which names the evidence for every net, and
checks the text for overlaps. ERC's remaining errors are the untraced pins
(PA0, PB5, PB7, buzzer) and the MAX6190's supply pin, which is fed through R68.
