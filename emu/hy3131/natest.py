#!/usr/bin/env python3
"""opendm40 nA range (dmm.rs NA: V/ohm jack, OP3 as a transimpedance amplifier) in the emulator: a
schedule of currents (isrcv) from 0.1 nA to 600 uA, both signs and an overload, read over FETCh?; the
model gives each leg a zero of its own (HY3131.cs NaZeroMv), so a missed zero or a wrong leg shows.
Then a new zero under current, REL over a leg change, and DC V, 600 ohm and the A jack after it. No claim about the analog
behaviour: the model is ideal.

    emu/hy3131/natest.py [--app ELF] [--port P] [--shots DIR]
"""
import argparse
import os
import subprocess
import sys
import time

EMU = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ap = argparse.ArgumentParser()
ap.add_argument('--app', default=os.path.join(EMU, '../firmware/target/native/thumbv7em-none-eabihf/release/opendm40'))
ap.add_argument('--port', type=int, default=3392)
ap.add_argument('--shots')
A = ap.parse_args()
os.environ['USBIP_PORT'] = str(A.port)
sys.path.insert(0, EMU)
import usbip_client as U  # noqa: E402

# (current A, tolerance A)
STEPS = [(1e-10, 5e-11), (5e-8, 2e-10), (-5e-7, 2e-9), (3e-6, 1e-8), (-3e-6, 1e-8), (1e-4, 3e-7), (-6e-4, 2e-6), (1e-3, None), (2e-8, 2e-10)]
T0, DT = 22.0, 5.0
SCRIPT = os.path.join(EMU, 'out', 'natest-%d.txt' % A.port)
os.makedirs(os.path.dirname(SCRIPT), exist_ok=True)
with open(SCRIPT, 'w') as f:
    for i, (a, _) in enumerate(STEPS):
        f.write('%g dmm isrcv:%g\n' % (T0 + i * DT, a))
        if A.shots:
            f.write('%g shot %s/na-%d.png\n' % (T0 + i * DT + DT - 0.5, os.path.abspath(A.shots), i))
    f.write('%g dmm isrcv:3e-6\n' % (T0 + len(STEPS) * DT + 14))
run = subprocess.Popen([sys.executable, os.path.join(EMU, 'run.py'), 'fwrs', '--app', A.app, '--fast', '--usbip', '0.01', '--usbip-port', str(A.port),
                        '--name', 'natest%d' % A.port, '--dmm', 'isrcv:0', '--script', SCRIPT, '--run-for', '140'],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
fails = 0


def check(ok, what):
    global fails
    fails += not ok
    print(('ok    ' if ok else 'FAIL  ') + what, flush=True)


try:
    d = None
    for _ in range(60):
        try:
            d = U.Dev('1-0')
            if 'opendm40' in U.usbtmc_query(d, '*IDN?'):
                break
        except (Exception, SystemExit):
            time.sleep(1)
    q = lambda c: U.usbtmc_query(d, c).strip()
    q('DISP:BURD ON;:SYST:ERR?')
    q('CONF:CURR:DC 100E-9;:SYST:ERR?')
    check(float(q('CURR:RANG?')) == 6e-7, 'CURR:RANG? 600 nA')
    log = []
    end = time.time() + 75
    want = 0
    while want < len(STEPS) and time.time() < end:
        v = float(q('FETC?'))
        log.append(v)
        a, tol = STEPS[want]
        if (tol is None and abs(v) > 1e30) or (tol is not None and abs(v - a) <= tol):
            check(True, '%+.3e A reads %s' % (a, 'OL' if tol is None else '%+.4e' % v))
            want += 1
        time.sleep(0.2)
    for a, _ in STEPS[want:]:
        check(False, '%+.3e A not read (last %s)' % (a, log[-6:]))
    # New zero with the last current (20 nA) flowing.
    q('CURR:RANG 1E-7;:SYST:ERR?')
    time.sleep(7)
    v = float(q('FETC?'))
    check(abs(v - 2e-8) < 2e-10, 'chosen again under 20 nA: %+.4e' % v)
    b = float(q('FETC:BURD?'))
    check(abs(b - 2e-8 * 1360) < 1e-6, 'FETC:BURD? of 20 nA: %.3e V (x 1360 ohm)' % b)
    # REL on in nA; the current then goes to uA (the script): REL ends with the unit, nA stays.
    q('DBG:TAP 440,224;:SYST:ERR?')
    time.sleep(1.5)
    check(abs(float(q('FETC?'))) < 2e-10, 'REL on: ' + q('FETC?'))
    end = time.time() + 40
    v = 0
    while time.time() < end and abs(v - 3e-6) > 1e-8:
        time.sleep(0.4)
        v = float(q('FETC?'))
    check(abs(v - 3e-6) <= 1e-8 and float(q('CURR:RANG?')) == 6e-7, '20 nA -> 3 uA under REL: %+.4e, still nA' % v)
    q('CURR:RANG:AUTO ON;:SYST:ERR?')
    time.sleep(2)
    check(float(q('CURR:RANG?')) > 1e-4 and q('CURR:RANG:AUTO?') == '1', 'AUTO leaves for the A jack: ' + q('CURR:RANG?'))
    q('CONF:CURR:DC 1E-7;:SYST:ERR?')
    q('CONF:RES 600;:SYST:ERR?')
    time.sleep(2)
    check(float(q('RES:RANG?')) == 600, 'then 600 ohm')
    q('CONF:VOLT:DC;:SYST:ERR?')
    time.sleep(2)
    v = float(q('FETC?'))  # 3 uA into 10 Mohm: the model source's 10 V limit
    check(abs(v - 10) < 0.05, 'then DC V: %g' % v)
finally:
    run.terminate()
    run.wait()
print('natest: %d failures' % fails)
sys.exit(fails > 0)
