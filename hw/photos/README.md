# DM40 teardown photos

**Copyright.** The photos in the first table are © CTAHOK, the author of the
review below. They are kept here for reference only and are **not** covered
by this repository's MIT license. Ask the author before any further use.

- Review: «Комбинированный прибор 3-в-1: Мультиметр, Осциллограф, Генератор:
  Alientek DM40C» (3-in-1 instrument: multimeter, oscilloscope, generator:
  Alientek DM40C)
- Author: CTAHOK (mysku.club)
- Published: 2025-04-25
- Page: https://mysku.club/blog/aliexpress/103047.html
- Retrieved: 2026-10-24. The files are the original JPEGs from the page,
  renamed by content, except [debug-header-annotated.jpg](debug-header-annotated.jpg), a marked-up crop
  made here (same copyright).

| File | Original URL | What it shows |
|---|---|---|
| [opened-case-overview.jpg](opened-case-overview.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/612ba0.jpg | The case opened: main board with the metal shield plate over the DMM area (fuse visible top left), MCU area below; back cover with foil lining and the battery |
| [battery-ln425272-label.jpg](battery-ln425272-label.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/7b053d.jpg | Battery label: LN425272, 3.7 V, 2000 mAh, 7.4 Wh, 4.2 V charge limit, 2025-02-10, protection PCB on the cell edge |
| [main-board-mcu-gd32f427.jpg](main-board-mcu-gd32f427.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/46e50d.jpg | MCU area: GD32F427VGT6, SPI flash, 25.000 MHz crystal, Bluetooth chip with 24.000 MHz crystal and PCB antenna, CA-IS3741HW, LT61 transformers, battery connector, USB-C, debug pads "VCC RX TX GND" and "V D C G", silkscreen TOUCH / VCCA / DCV |
| [dmm-isolation-hy3131-shield-area.jpg](dmm-isolation-hy3131-shield-area.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/1d5451.jpg | Isolation strip: CA-IS3741HW, LT61-117 / LT61-113 transformers with VPS8504B drivers, EL3H7 and "174 F163H" optocouplers, HFD4/3-LS relay, buzzer, 4.9152 MHz crystal at the HY3131 shield can, scope area can, CHA / GEN coaxial jacks |
| [charger-tp4056-and-power.jpg](charger-tp4056-and-power.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/e44e68.jpg | Power section: TP4056 charger, VBAT connector, USB-C, small transistors / regulators (unidentified markings), 2R2 inductor, tantalum capacitors |
| [input-jacks-shunts-fuse-relay.jpg](input-jacks-shunts-fuse-relay.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/6d0d95.jpg | DMM input area (under the shield plate): HFD4/3-LS relay, input resistors and varistors, 0.5 ohm "R500" shunt, wire shunt between the jacks, precision resistor, fuse in clips, COM and A/mA/uA jacks, HY3131 shield can |
| [isolated-supply-vps8504b-lt61.jpg](isolated-supply-vps8504b-lt61.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/0bdf36.jpg | Close-up: two VPS8504B transformer drivers under the LT61-1xx transformers, silkscreen TOUCH |
| [debug-header-annotated.jpg](debug-header-annotated.jpg) | derived from 46e50d.jpg (crop, 1.5x, annotations added in this repo) | The debug header: TX = PA2, RX = PA3, GND, VCC ~3.1 V; SWD row V, D = PA13, C = PA14, G |
| [relay-hfd4-and-varistor-closeup.jpg](relay-hfd4-and-varistor-closeup.jpg) | https://art.mysku-st.net/uploads/arts/01/56/73/2025/04/24/e5b7e4.jpg | Close-up: HFD4/3-LS relay and a 07D681K varistor (680 V) in the input network |

## Photos taken for this repository

Taken by the opendm40 maintainer on 2026-10-24 (camera metadata removed).
Unlike the photos above, they are under this repository's MIT licence.

| File | What it shows |
|---|---|
| [main-board-top-dmm-area-open.jpg](main-board-top-dmm-area-open.jpg) | Main board, top side, with the shield plate over the DMM area removed: GD32F427 at the top, scope area can on the left, DMM area with the HFD4/3-LS relay, input resistors and varistors, the "R500" shunt, the wire shunt and the fuse at the bottom |
| [dmm-area-max6190-shunt-fuse.jpg](dmm-area-max6190-shunt-fuse.jpg) | Close-up of the DMM area: CA-IS3741HW, a 48-pin QFP, MAX6190 ("MAX6190 AESA +124") next to the AGND test point, two EL3H7, the precision resistor row, the "R500" shunt, the fuse in clips |
| [bottom-input-jacks-and-mosfets.jpg](bottom-input-jacks-and-mosfets.jpg) | Board bottom at the input jacks (V/Ω/Hz, COM, A/mA/µA): two power MOSFETs next to the A jack, MOVs on the V input |
| [bottom-a-jack-mosfets-ru30j30m-ruh30j51m.jpg](bottom-a-jack-mosfets-ru30j30m-ruh30j51m.jpg) | Close-up of the two MOSFETs at the A jack, marked "RU30J30M 2AD11039" and "RUH30J51M 4AD28989" |

## Board V1.2

Photos of one board marked "DM40 V1.2", taken for this repository in December 2026 (camera metadata removed), under the
repository's MIT licence. The two whole-board images are mosaics of many photos, warped to a straight-on view: good for
placement and markings, not for exact dimensions. Designators in the annotated images are those of the
[reconstructed schematic](../schematic/README.md), not silkscreen. "2nd photorelay" has none: it is not drawn there.

| File | What it shows |
|---|---|
| [v12-board-top.jpg](v12-board-top.jpg) | Whole board, top (component side), both shields off |
| [v12-board-bottom.jpg](v12-board-bottom.jpg) | Whole board, bottom (LCD side) |
| [v12-board-top-annotated.jpg](v12-board-top-annotated.jpg) | Multimeter area and isolation strip with the schematic's designators |
| [v12-bottom-annotated.jpg](v12-bottom-annotated.jpg) | Bottom at the jacks with designators: D1, Q1, Q2, wire shunt ends |
| [v12-v-input-relay-photorelays.jpg](v12-v-input-relay-photorelays.jpg) | V/Ω input: three varistors, 1 kΩ 2 W, PTC "MZ6", two 220 kΩ mini-MELFs, HFD4/3-LS, the FMMT619 pair, the photorelay "174 1053H" and the relay driver |
| [v12-divider-hy3131.jpg](v12-divider-hy3131.jpg) | TC1746B6 divider, HY3131, MAX6190, test points PB2, PB4..PB7, AGND |
| [v12-current-input-shunts-fuse.jpg](v12-current-input-shunts-fuse.jpg) | A input: fuse, 47 Ω MELF, "R500", wire shunt, one gate network |
| [v12-bottom-jacks-mosfets.jpg](v12-bottom-jacks-mosfets.jpg) | Bottom at the jacks without labels: S6694, RU30J30M, SMB diode "KE" |
| [v12-isolation-strip.jpg](v12-isolation-strip.jpg) | Isolation strip: LT61-117, LT61-113, CA-IS3741HW, two optocouplers, the 4.9152 MHz crystal |

How these photos are used: [../README.md](../README.md).
