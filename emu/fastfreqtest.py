#!/usr/bin/env python3
"""Scope: the Freq reading of fast signals (few samples per period).

  cd firmware && ./build.sh --dev
  emu/fastfreqtest.py --app firmware/target/native/thumbv7em-none-eabihf/release/opendm40

Sines on the scope input at the fast timebases (50 MS/s) and at a slower
one; SCOP:MEAS:FREQ? five times each must be the input frequency within
0.5 %. Once whole periods were lost above a fifth of the sample rate (20 MHz
read 10 MHz). --report prints the readings and checks nothing (an older build).

Exit status 0 = all passed.
"""
import argparse
import os
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument('--app', required=True, help='opendm40 native ELF')
ap.add_argument('--port', type=int, default=None, help='USB/IP port (default: run.free_port)')
ap.add_argument('--hz', type=float, help='only this input frequency')
ap.add_argument('--scale', type=float, action='append', help='with --hz: these timebases (s/div), any frequency')
ap.add_argument('--report', action='store_true', help='print the readings only')
ap.add_argument('--mips', default='200')
A = ap.parse_args()
sys.path.insert(0, HERE)
import run  # noqa: E402
if A.port is None:
    A.port = run.free_port()
os.environ['USBIP_PORT'] = str(A.port)
import usbip_client as uc  # noqa: E402

FAIL = []
OUT = os.path.join(HERE, 'out')
os.makedirs(OUT, exist_ok=True)


def one(hz, scales):
    tag = 'fastfreq-%d-%d' % (A.port, os.getpid())
    cmd = [sys.executable, os.path.join(HERE, 'run.py'), 'fwrs', '--mips', A.mips, '--app', os.path.abspath(A.app),
           '--usbip', '0.01', '--usbip-port', str(A.port), '--run-for', '3000', '--name', tag,
           '--log', os.path.join(OUT, tag + '.log'), '--scope', 'sine,%.10g,1.0' % hz]
    # The model schedules every comparator edge: 40 million a second at 20 MHz.
    script = os.path.join(OUT, tag + '.script')
    with open(script, 'w') as f:
        f.write('0.001 monitor sysbus.scopefeed Comparator false\n')
    cmd += ['--script', script]
    emu = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        t = None
        for _ in range(60):
            if emu.poll() is not None:
                sys.exit('fastfreqtest: run.py ended (%d), run it by hand' % emu.returncode)
            try:
                t = uc.Usbtmc(uc.Dev('1-0'))
                break
            except Exception:
                time.sleep(2)
        if t is None:
            sys.exit('fastfreqtest: no USB/IP device on port %d' % A.port)

        def q(line):
            t.write(line)
            return t.read(maxlen=8192, timeout=60).decode(errors='replace').strip() if '?' in line else None

        def wait_ms(ms):
            t0 = int(q('DBG:PING?').split(',')[0])
            while int(q('DBG:PING?').split(',')[0]) - t0 < ms:
                time.sleep(0.1)

        q('DBG:KEY 0')
        wait_ms(500)
        q('DBG:TAP 341,107')  # the Oscilloscope tile
        wait_ms(1500)
        for c in ('DBG:HWTRIG:ENABLE 0', 'CHAN1:SCAL 0.2', 'TRIG:SWE AUTO', 'TRIG:LEV 0', 'RUN'):
            q(c)
        for s in scales:
            q('TIM:SCAL %g' % s)
            wait_ms(900)
            r = []
            for _ in range(5):
                r.append(float(q('SCOP:MEAS:FREQ?')))
                wait_ms(350)
            ok = all(abs(f / hz - 1) < 5e-3 for f in r)
            print('  %s %.4g MHz at %g s/div, %s S/s: %s MHz, Vpp %s' % (
                '    ' if A.report else 'ok  ' if ok else 'FAIL', hz / 1e6, s, q('ACQ:SRAT?'),
                ' '.join('%.3f' % (f / 1e6) for f in r), q('SCOP:MEAS:VPP?')), flush=True)
            if not ok and not A.report:
                FAIL.append((hz, s))
    finally:
        if emu.poll() is None:
            os.killpg(emu.pid, signal.SIGTERM)
        emu.wait()
        os.remove(script)


CASES = [(1.013e6, (100e-9, 200e-9, 500e-9)), (10.03e6, (100e-9, 200e-9, 1e-6)),
         (15.07e6, (100e-9, 500e-9, 2e-6)), (20.03e6, (100e-9, 200e-9, 1e-6))]
if A.scale:
    CASES = [(A.hz, A.scale)]
for hz, scales in CASES:
    if A.hz is None or abs(A.hz - hz) < 1:
        one(hz, scales)
print('FAILED: %s' % FAIL if FAIL else 'done' if A.report else 'all passed')
sys.exit(bool(FAIL))
