#!/usr/bin/env python3
"""opendm40 nA range (dmm.rs NA) by touch and keys, 20 nA into V/ohm (isrcv): in from DC, AC, AC+DC
and AUTO coupling, out by the AUTO key, another range, every function button, Wave, Inrush, the fuse
check and the power meter, and back in after each; HOLD, REL; the loggers refuse; Mode Remember over
a reset. After each entry the reading must be 20 nA (so the relay, the zeros and the row are right).

    emu/hy3131/natouchtest.py [--app ELF] [--port P] [--verbose] [range|bt|buttons|modes ...]

Parts (default all, ~5 min) can run at the same time, each on its own --port (BT: port + 1000).
"""
import argparse
import os
import socket
import subprocess
import sys
import time

EMU = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ap = argparse.ArgumentParser()
ap.add_argument('--app', default=os.path.join(EMU, '../firmware/target/native/thumbv7em-none-eabihf/release/opendm40'))
ap.add_argument('--port', type=int, default=3393)
ap.add_argument('--verbose', action='store_true')
ap.add_argument('parts', nargs='*', metavar='part', help='range, bt, buttons, modes (default all)')
A = ap.parse_args()
PARTS = A.parts or ['range', 'bt', 'buttons', 'modes']
if set(PARTS) - {'range', 'bt', 'buttons', 'modes'}:
    ap.error('parts: range, bt, buttons, modes')
os.environ['USBIP_PORT'] = str(A.port)
sys.path.insert(0, EMU)
import usbip_client as U  # noqa: E402

run = subprocess.Popen([sys.executable, os.path.join(EMU, 'run.py'), 'fwrs', '--app', A.app, '--fast', '--usbip', '0.01', '--usbip-port', str(A.port),
                        '--bt-port', str(A.port + 1000), '--name', 'natouch%d' % A.port, '--dmm', 'isrcv:2e-8', '--run-for', '900'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
fails = 0
MENU, RUN, AUTO, MF = 0, 1, 2, 3
BTN = {n: 36 + 68 * i for i, n in enumerate(['V', 'A', 'R', 'C', 'D', 'H', 'W'])}
d = None
sock = None
q_dmm = q_range = ''


def check(ok, what):
    global fails
    fails += not ok
    print(('ok    ' if ok else 'FAIL  ') + what, flush=True)


def connect():
    global d
    for _ in range(60):
        d = None
        try:
            d = U.Dev('1-0')
            if 'opendm40' in U.usbtmc_query(d, '*IDN?'):
                return
        except (Exception, SystemExit):
            pass
        if d:
            d.s.close()  # (the emulator refuses a second import)
        time.sleep(1)
    sys.exit('no answer')


def q(c):
    r = U.usbtmc_query(d, c).strip()
    if A.verbose:
        print('   ', c, '->', r, flush=True)
    return r


def do(c, wait=0.8):
    q(c + ';:SYST:ERR?')
    time.sleep(wait)


def tap(x, y, wait=0.8):
    do('DBG:TAP %d,%d' % (x, y), wait)


def key(k, wait=0.8):
    do('DBG:KEY %d' % k, wait)


def frame(cmd, data):
    b = bytes([0xAF, 0x05, 0x03, cmd, len(data)]) + data
    return b + bytes([(0x100 - sum(b)) & 0xFF])


def bt(cmd, *data):
    """One frame of the phone app's protocol."""
    global sock
    if sock is None:
        sock = socket.create_connection(('127.0.0.1', A.port + 1000))
    sock.sendall(frame(cmd, bytes(data)))


def is_na():
    return abs(float(q('CURR:RANG?')) - 6e-7) < 1e-9 and q('CONF?').startswith('"CURR')


def reads(what):
    end = time.time() + 14
    v = None
    while time.time() < end:
        v = float(q('FETC?'))
        if abs(v - 2e-8) < 3e-10:
            break
        time.sleep(0.4)
    check(is_na() and abs(v - 2e-8) < 3e-10, '%s: %s, %+.4e A' % (what, q('CONF?'), v))


def view():
    return q('DBG:VIEW?').split(',')[0]


def page():
    """The range page (MF on it closes it)."""
    if view() != q_range:
        key(MF)


def enter(what):
    """The range page's nA item, from any current function, then back."""
    page()
    tap(80, 159, 0.3)
    reads(what)
    if view() == q_range:
        key(MF)


try:
    connect()
    tap(BTN['A'], 298)
    check('CURR' in q('CONF?'), 'A button: ' + q('CONF?'))
    q_dmm = view()
    key(MF)
    q_range = view()
    check(q_range != q_dmm, 'MF: the range page (view %s, %s)' % (q_dmm, q_range))
    enter('from DC A')
    enter('chosen again')
    if 'range' in PARTS:
        # Coupling buttons, then nA from each.
        for n, x in (('AC', 178), ('AC+DC', 295), ('AC/DC', 412), ('DC', 64)):
            page()
            tap(x, 200)
            # DC is nA's own coupling: nothing to change.
            check(is_na() == (n == 'DC'), '%s %s nA: %s' % (n, 'keeps' if n == 'DC' else 'leaves', q('CONF?')))
            enter('from ' + n)
        # Another range and AUTO on the page, the AUTO key.
        for n, x, y in (('600 uA', 64, 70), ('AUTO', 415, 116), ('AUTO+', 298, 116)):
            page()
            tap(x, y, 2)
            check(not is_na(), '%s leaves nA: %s' % (n, q('CONF?')))
            enter('from ' + n)
        key(AUTO, 2)
        check(not is_na(), 'AUTO key leaves nA: %s' % q('CONF?'))
        enter('after the AUTO key')
        # HOLD and REL.
        key(RUN)
        a = q('FETC?')
        time.sleep(1)
        check(q('FETC?') == a and is_na(), 'RUN holds: ' + a)
        key(RUN)
        reads('HOLD off')
        tap(440, 224)
        time.sleep(1.5)
        print('      REL on: FETC? %s' % q('FETC?'))
        tap(440, 224)
        reads('REL off')
    if 'bt' in PARTS:
        # The phone app's bytes (cmd 06: group 1 = A, range 7 / 6 = AUTO, sub AC / DC / AC+DC), cmd 05 0.
        for n, c, b in (('AC AUTO', 6, 0x71), ('AC AUTO+', 6, 0x79), ('DC AUTO', 6, 0x31), ('AC+DC AUTO', 6, 0xB1)):
            bt(c, b)
            time.sleep(1.5)
            check(not is_na() and 'CURR' in q('CONF?'), 'BT %s leaves nA: %s' % (n, q('CONF?')))
            enter('back from BT ' + n)
        bt(5, 0)
        time.sleep(1)
        reads('BT cmd 05 0 stays')
    if 'buttons' in PARTS:
        # Every function button, then back.
        for n in ('V', 'R', 'C', 'D', 'H', 'W'):
            if n == 'W':
                do('CONF:POW', 2)  # (the button asks about the wiring first)
            else:
                tap(BTN[n], 298, 2)
            c = q('CONF?')
            check(not c.startswith('"CURR +6.000000E-07'), '%s button: %s' % (n, c))
            if n == 'V':
                v = float(q('FETC?'))
                check(abs(v - 0.2) < 0.01, 'V reads 20 nA x 10 Mohm: %g' % v)
            tap(BTN['A'], 298, 1.5)
            if n == 'W':
                print('      A after W: ' + q('CONF?'))
            enter('back from ' + n)
    if 'modes' in PARTS:
        # Wave, Inrush, Fuse check from the nA page.
        for n, x, y in (('Wave', 298, 259), ('Inrush', 394, 159), ('Fuse check', 237, 159)):
            page()
            tap(x, y, 3)
            print('      %s: view %s, %s' % (n, view(), q('CONF?')))
            for _ in range(3):
                if view() == q_dmm:
                    break
                key(MENU, 1.5)
                if view() == 'Main menu':
                    tap(145, 105, 1.5)
            print('      after: view %s, %s' % (view(), q('CONF?')))
            if 'CURR' not in q('CONF?'):
                tap(BTN['A'], 298, 1.5)
            enter('back from ' + n)
        # The loggers.
        q('SYST:ERR?')
        for s in ('LOG:SOUR AD1', 'LOG:SOUR AD2'):
            do(s, 0.2)
            e = q('LOG:STAT ON;:SYST:ERR?')
            check(not e.startswith('0,') and q('LOG:STAT?').startswith('0'), '%s refused: %s' % (s, e))
        reads('after the refused loggers')
        # Mode Remember.
        do('MEM:STAT:REC:AUTO ON', 3)
        try:
            U.usbtmc_query(d, 'DBG:RESET;:SYST:ERR?')
        except (Exception, SystemExit):
            pass
        d.s.close()  # (the emulator refuses a second import)
        time.sleep(3)
        connect()
        time.sleep(1)
        reads('after a reset with Mode Remember')
finally:
    run.terminate()
    run.wait()
print('natouchtest: %d failures' % fails)
sys.exit(fails > 0)
