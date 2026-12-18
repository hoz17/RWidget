"""Windows x64 comparison of RWidget and Rainmeter, with no third-party Python packages.

Both engines run one at a time from disposable portable folders. Only run this
with trusted original binaries and local Flat Blue 1.2f files.
"""
import argparse
import datetime
import csv
import ctypes as c
from ctypes import wintypes as w
from hashlib import sha256
from pathlib import Path
import os
import re
import shutil
import statistics
import subprocess
import tempfile
import sys
import time
import winreg

ROOT = next((p for p in Path(__file__).resolve().parents if (p / 'Cargo.toml').is_file()), Path.cwd())
TARGET = ROOT / 'target' / 'bench'
SKIN = 'Flat Blue Theme'
PANELS = [
    ('Time/24h/Time - Blue.ini', 30, 25),
    ('Date/Date.ini', 25, 290),
    ('System/CPU/CPU.ini', 665, 35),
    ('System/RAM/RAM.ini', 665, 95),
    ('System/Swap/Swap.ini', 665, 155),
    ('System/HDD C/HDD.ini', 665, 215),
]
BARS = ('Visualizer/Visualizer.ini', 20, 380)
NCPU = os.cpu_count()
clock = time.perf_counter
u = c.WinDLL('user32', use_last_error=True)
k = c.WinDLL('kernel32', use_last_error=True)
ps = c.WinDLL('psapi', use_last_error=True)
u.SetProcessDPIAware()
dpi = u.GetDpiForSystem()
callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
u.EnumWindows.argtypes = [callback, w.LPARAM]
u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
u.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
u.IsWindowVisible.argtypes = [w.HWND]
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
k.OpenProcess.restype = w.HANDLE
k.CloseHandle.argtypes = [w.HANDLE]
k.GetProcessTimes.argtypes = [w.HANDLE] + [c.POINTER(c.c_uint64)] * 4
k.GetProcessHandleCount.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
k.QueryProcessCycleTime.argtypes = [w.HANDLE, c.POINTER(c.c_uint64)]


class Memory(c.Structure):
    _fields_ = [('cb', w.DWORD), ('faults', w.DWORD)] + [
        (name, c.c_size_t) for name in
        'peak ws peakPaged paged peakNonPaged nonPaged page peakPage private'.split()
    ]


ps.GetProcessMemoryInfo.argtypes = [w.HANDLE, c.POINTER(Memory), w.DWORD]


def check(ok):
    if not ok:
        raise c.WinError(c.get_last_error())


def sample(h):
    created, exited, kernel, user, cycles = (c.c_uint64() for _ in range(5))
    m = Memory()
    m.cb = c.sizeof(m)
    handles = w.DWORD()
    check(k.GetProcessTimes(h, created, exited, kernel, user))
    check(k.QueryProcessCycleTime(h, cycles))
    check(ps.GetProcessMemoryInfo(h, m, m.cb))
    check(k.GetProcessHandleCount(h, handles))
    return (clock(), (user.value + kernel.value) / 1e7, cycles.value,
            m.ws / 2**20, m.private / 2**20, handles.value)


def windows(pid):
    result = []

    @callback
    def visit(hwnd, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, owner)
        if owner.value == pid:
            cls = c.create_unicode_buffer(128)
            u.GetClassNameW(hwnd, cls, len(cls))
            r = w.RECT()
            u.GetWindowRect(hwnd, r)
            result.append((hwnd, cls.value, bool(u.IsWindowVisible(hwnd)),
                           r.right - r.left, r.bottom - r.top))
        return 1

    check(u.EnumWindows(visit, 0))
    return result


def widgets(pid):
    return [item for item in windows(pid) if item[2] and item[1] in
            ('RWidget.Desktop.1', 'RainmeterMeterWindow') and min(item[3:]) > 1]


def shutdown(p, app, exe):
    if p.poll() is not None:
        return
    if app == 'Rainmeter':
        subprocess.run([str(exe), '!Quit'], cwd=exe.parent, timeout=5, check=False)
    else:
        for hwnd, cls, visible, *_ in windows(p.pid):
            if not visible and cls == 'RWidget.Desktop.1':
                u.PostMessageW(hwnd, 0x10, 0, 0)
                break
    try:
        p.wait(timeout=4)
    except subprocess.TimeoutExpired:
        p.terminate()  # only our isolated child, never an existing desktop process
        p.wait(timeout=3)
        raise RuntimeError(f'{app} did not exit normally')


def graph(source, mode):
    # Both programs receive exactly the same materialized meters. The original
    # template writes files with Lua; the RMSKIN already contains its output.
    inc = source / '@Resources/include'
    bars = (inc / 'MeterBars.inc').read_text(encoding='ascii')
    if bars.count('Meter=BAR') != 75:
        raise ValueError('Expected 75 original bars')
    period = 33 if mode == 'calc33' else 10
    ini = f'[Rainmeter]\nUpdate={period}\nDynamicWindowSize=1\n[Variables]\n@include=#@#variables.ini\n'
    if mode == 'audio':
        ini += ('[MeasureAudio]\nMeasure=Plugin\nPlugin=AudioLevel\nPort=Output\n'
                'FFTSize=#FFTSize#\nFFTOverlap=(#FFTSize#/2)\nFFTAttack=#FFTAttack#\n'
                'FFTDecay=#FFTDecay#\nBands=#BarCountCalc#\nFreqMin=#FreqMin#\n'
                'FreqMax=#FreqMax#\nSensitivity=#Sensitivity#\n'
                '@include2=#@#include\\BandMeasures.inc\n')
    else:
        for n in range(101):
            ini += (f'[MeasureAudioRaw{n}]\nMeasure=Calc\n'
                    f'Formula=(1+Sin(Counter*0.12+{n}*0.29))*0.45\n')
    ini += '@include3=#@#include\\BandMeasuresSmoothed.inc\n'
    # Avoid fractional-pixel rounding differences between the renderers.
    bars = bars.replace('X=(7*0.8)R', 'X=6R').replace('W=(8*0.8)', 'W=6')
    ini += bars.replace('Meter=BAR', 'Meter=BAR\nBarColor=255,255,255') + '\n'
    if mode == 'audio':
        # Keep the real Flat Blue factory declaration for RWidget's
        # silence optimization, with the generated INI preloaded for Rainmeter.
        template = (source / BARS[0]).read_text(encoding='latin1')
        template = template.split('[ScriptFactoryBars]')[1].split('UpdateDivider')[0]
        template = re.sub(r'(?m)^(Measure|ScriptFile|IncFile)=.*\n', '', template)
        template = re.sub(r'(?m)^Value3=.*', 'Value3=6R', template)
        template = re.sub(r'(?m)^Value5=.*', 'Value5=6', template)
        ini += '[ScriptFactoryBars]\n' + template
        ini += ('[StyleStaticBar]\nBarColor=255,255,255\n[MeasureShowDynamicColors]\n'
                'Measure=Calc\nFormula=0\nIfBelowValue=1\nUpdateDivider=-1\n'
                'IfBelowAction=[!SetOptionGroup GroupBarColor MeterStyle StyleStaticBar]\n')
        # Observe whether the device produced energy in the graph. No recording.
        energy = '+'.join(f'MeasureAudioRaw{n}' for n in range(0, 75, 3))
        ini += (f'[Activity]\nMeasure=Calc\nFormula={energy}\nIfAboveValue=0.05\n'
                'IfAboveAction=[!SetOption Marker H 155][!Log benchActive]\n'
                'IfBelowValue=0.05\nIfBelowAction=[!SetOption Marker H 150][!Log benchQuiet]\n'
                '[Marker]\nDynamicVariables=1\nMeter=Image\nX=0\nY=0\nW=1\nH=150\nSolidColor=0,0,0,1\n')
        return ini, 0
    # Measure actual skin update frequency, not the requested interval or FPS.
    # Two marker height changes for RWidget, two timestamped log events for Rainmeter.
    start, stop = (30, 170) if period == 33 else (55, 290)
    for threshold, height in [(start, 152), (stop, 154)]:
        ini += (f'[Bench{threshold}]\nMeasure=Calc\nFormula=Counter\n'
                f'IfAboveValue={threshold}\nIfAboveAction=[!SetOption Marker H {height}][!Log bench{height}]\n')
    ini += '[Marker]\nDynamicVariables=1\nMeter=Image\nX=0\nY=0\nW=1\nH=150\nSolidColor=0,0,0,1\n'
    return ini, stop - start


def setup(source, folders, mode):
    panels = PANELS.copy()
    steps = 0
    if mode != 'static':
        vis, steps = graph(source, mode)
        panels.append(BARS)
    for app, home in folders.items():
        tree = home / 'Skins' / SKIN
        if not tree.exists():
            shutil.copytree(source / '@Resources', tree / '@Resources',
                            ignore=shutil.ignore_patterns('*.lua', '*.dll', '*.exe'))
        rm = ['[Rainmeter]', 'Language=1033', f'Logging={int(mode != "static")}', 'Debug=0',
              'DisableVersionCheck=1', 'AutoUpdate=0', 'HardwareAcceleration=0',
              f'SkinPath={home}\\Skins\\']
        rw = []
        for name, x, y in panels:
            file = tree / name
            file.parent.mkdir(parents=True, exist_ok=True)
            if name == BARS[0]:
                file.write_text(vis, encoding='ascii')
            else:
                shutil.copyfile(source / name, file)
            key = file.parent.relative_to(home / 'Skins')
            rm += [f'[{key}]', 'Active=1', f'WindowX={x}', f'WindowY={y}',
                   'ClickThrough=1', 'Draggable=0', 'AlwaysOnTop=-2']
            zoom = round(9600 / dpi)
            rw.append(f'{x}\t{y}\t{zoom}\t255\t-1\ttrue\ttrue\t{file}\n')
        if app == 'Rainmeter':
            (home / 'Rainmeter.ini').write_text('\n'.join(rm) + '\n', encoding='utf-16')
        else:
            (home / 'portable.ini').touch()
            (home / 'session.tsv').write_text(''.join(rw), encoding='utf-8')
    return len(panels), steps


def trial(home, app, mode, count, steps, args):
    exe = home / (app + '.exe')
    if app == 'Rainmeter' and (home / 'Rainmeter.log').exists():
        (home / 'Rainmeter.log').rename(home / f'previous-{time.time_ns()}.log')
    start = clock()
    p = subprocess.Popen([str(exe)], cwd=home)
    h = None
    try:
        while clock() - start < 6:
            if p.poll() is not None:
                raise RuntimeError(f'{app} exited with code {p.returncode}')
            visible = widgets(p.pid)
            if len(visible) == count:
                break
            time.sleep(.01)
        else:
            raise RuntimeError(f'Expected {count} widgets: {windows(p.pid)}')
        startup = (clock() - start) * 1000
        h = k.OpenProcess(0x410, False, p.pid)
        check(h)
        graph_hwnd = None
        if mode != 'static':
            graph_hwnd = max(visible, key=lambda x: x[3])[0]
        if args.verbose:
            print(app, mode, 'windows', [v[3:] for v in visible], flush=True)
        warm = clock()
        samples, markers, levels = [], {}, []
        r = w.RECT()
        while True:
            now = clock()
            if graph_hwnd:
                check(u.GetWindowRect(graph_hwnd, r))
                width, height = r.right - r.left, r.bottom - r.top
                if not 895 <= width <= 905:
                    raise RuntimeError(f'Unexpected visualizer width {width}')
                markers.setdefault(height, now)
            if now - warm >= args.warmup:
                if not samples or now - samples[-1][0] >= .24 or now - samples[0][0] >= args.seconds:
                    samples.append(sample(h))
                    if mode == 'audio':
                        levels.append(height >= 155)
                if samples[-1][0] - samples[0][0] >= args.seconds:
                    break
            time.sleep(.009 if steps else .045)
        if args.verbose:
            print('markers:', {k: round(v-warm, 3) for k, v in markers.items()}, flush=True)
        if len(widgets(p.pid)) != count:
            raise RuntimeError('Widget count changed during test')
        if app == 'Rainmeter' and mode != 'static':
            data = (home / 'Rainmeter.log').read_bytes()
            log = data.decode('utf-16' if data.startswith(b'\xff\xfe') else 'utf-8-sig', errors='replace')
            if 'ERRO (' in log:
                print('\n'.join(x for x in log.splitlines() if 'ERRO (' in x)[:500])
            events = re.findall(r'NOTE \(([\d:.]+)\) .*Visualizer.ini: bench(152|154|Active|Quiet)', log)
            if args.verbose:
                print('log markers', events[:10], flush=True)
            def seconds(t):
                d = datetime.datetime.strptime(t, '%H:%M:%S.%f')
                return d.hour * 3600 + d.minute * 60 + d.second + d.microsecond / 1e6
            if steps:
                markers = {int(code): seconds(t) for t, code in events if code.isdigit()}
            else:
                end = time.time()
                last = datetime.datetime.fromtimestamp(end)
                local_s = last.hour * 3600 + last.minute * 60 + last.second + last.microsecond / 1e6
                timeline = [(local_s - seconds(t), code == 'Active') for t, code in events]
                levels = [next((active for age, active in reversed(timeline)
                                if age >= samples[-1][0] - point[0]), False) for point in samples]
        hz = None
        if steps and 152 in markers and 154 in markers and markers[154] != markers[152]:
            hz = steps / ((markers[154] - markers[152]) % 86400)
        if steps and not hz:
            print(f'Warning: no timing signal from {app}: {markers}')
        duration = samples[-1][0] - samples[0][0]
        cpu = 1000 * (samples[-1][1] - samples[0][1]) / duration
        cycles = (samples[-1][2] - samples[0][2]) / duration / 1e6
        mean = lambda field: statistics.mean(s[field] for s in samples)
        return dict(mode=mode, app=app, windows=count, seconds=round(duration, 3),
                    startup_ms=round(startup, 2), cpu_ms_s=round(cpu, 3),
                    cpu_pct=round(cpu / (10 * NCPU), 4), mcycles_s=round(cycles, 3),
                    ws_mib=round(mean(3), 3), private_mib=round(mean(4), 3),
                    handles=round(mean(5)), updates_s=round(hz, 3) if hz else None,
                    audio_active_pct=round(100*statistics.mean(levels), 1) if levels else None)
    finally:
        if h:
            k.CloseHandle(h)
        shutdown(p, app, exe)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--rainmeter', type=Path, default=TARGET / 'rm')
    parser.add_argument('--rwidget', type=Path, default=ROOT / 'target/release/rwidget.exe')
    parser.add_argument('--skin', type=Path,
                        default=ROOT / 'dist/FlatBlue/Skins/flat-blue-theme' / SKIN)
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--seconds', type=float, default=15)
    parser.add_argument('--warmup', type=float, default=3)
    parser.add_argument('--modes', nargs='+', choices=['static', 'audio', 'calc10', 'calc33'],
                        default=['static', 'calc33', 'calc10', 'audio'])
    parser.add_argument('--verbose', action='store_true')
    args = parser.parse_args()
    if args.rounds < 1 or args.seconds < 1 or args.warmup < 0:
        parser.error('Invalid duration or number of runs')
    tasklist = subprocess.check_output(['tasklist.exe', '/FO', 'CSV', '/NH']).lower()
    if any((b'"' + proc + b'"') in tasklist for proc in [b'rwidget.exe', b'rainmeter.exe']):
        raise SystemExit('Close existing Rainmeter and RWidget instances before testing.')
    TARGET.mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix='run-', dir=TARGET))
    print('Result directory', run, flush=True)
    folders = {app: run / app for app in ('RWidget', 'Rainmeter')}
    for home in folders.values():
        home.mkdir()
    shutil.copy2(args.rwidget, folders['RWidget'] / 'RWidget.exe')
    for name in ['Rainmeter.exe', 'Rainmeter.dll', 'Rainmeter.exe.config']:
        shutil.copy2(args.rainmeter / name, folders['Rainmeter'] / name)
    for name in ['Languages', 'Defaults']:
        shutil.copytree(args.rainmeter / name, folders['Rainmeter'] / name)
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                        r'HARDWARE\DESCRIPTION\System\CentralProcessor\0') as key:
        cpu = winreg.QueryValueEx(key, 'ProcessorNameString')[0].strip()
    env = [cpu, f'{NCPU} logical CPUs, {dpi} DPI, Windows {sys.getwindowsversion().build}',
           f'{args.warmup}s warmup, {args.seconds}s per run']
    for file in (args.rwidget, args.rainmeter / 'Rainmeter.dll'):
        env.append(file.name + ' SHA256 ' + sha256(file.read_bytes()).hexdigest())
    print('\n'.join(env), flush=True)
    (run / 'environment.txt').write_text('\n'.join(env) + '\n', encoding='utf-8')
    with (run / 'samples.csv').open('w', encoding='utf-8', newline='') as out:
        writer = None
        for i in range(args.rounds):
            for j, mode in enumerate(args.modes):
                count, steps = setup(args.skin, folders, mode)
                order = list(folders)
                if (i + j) % 2:
                    order.reverse()
                for app in order:
                    row = trial(folders[app], app, mode, count, steps, args)
                    row['round'] = i + 1
                    if writer is None:
                        writer = csv.DictWriter(out, fieldnames=list(row))
                        writer.writeheader()
                    writer.writerow(row)
                    out.flush()
                    print(row, flush=True)


if __name__ == '__main__':
    main()
