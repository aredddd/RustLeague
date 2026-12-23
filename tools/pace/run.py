#!/usr/bin/env python3
"""真实窗口的滚动测量，只在 Mac 上用。先编好各版本的 pace、present.dylib 和录屏程序。

run.py <工作目录> <轮数> 名称=pace程序:模式:每秒滚动次数[:录屏] ...
每轮按给的顺序跑一遍，下一轮倒过来。工作目录里要有 present.dylib，要录屏时还要有 record。
"""
import os, signal, subprocess, sys, time

work, rounds, cases = sys.argv[1], int(sys.argv[2]), [c.split("=", 1) for c in sys.argv[3:]]


def stats(times, start, end):
    # 掉头和开头那一下不算特殊情况，全程都在动；0 是没上屏的帧
    at = sorted(t for t in times if start + 0.3 <= t <= end)
    gaps = [(b - a) * 1000 for a, b in zip(at, at[1:]) if b - a > 0.0005]
    order = sorted(gaps)
    if len(order) < 20:
        return f"只有 {len(order)} 帧"
    p99 = order[int((len(order) - 1) * 0.99)]
    over = lambda ms: sum(g > ms for g in gaps)
    return f"{len(gaps) / sum(gaps) * 1000:6.1f} 帧/秒  中位 {order[len(order) // 2]:5.1f}  P99 {p99:5.1f}  最长 {order[-1]:5.1f}  >25毫秒 {over(25):3d}  >34毫秒 {over(34):3d}"


def one(name, spec, turn):
    program, mode, rate, *rest = spec.split(":")
    base = os.path.join(work, f"{name}-{turn}")
    env = dict(os.environ, DYLD_INSERT_LIBRARIES=os.path.join(work, "present.dylib"), PRESENT_LOG=base + ".present")
    app = subprocess.Popen([program, base + ".csv", mode, rate], env=env, stdout=subprocess.DEVNULL)
    rec = None
    if rest:
        rec = subprocess.Popen([os.path.join(work, "record"), os.path.basename(program), base + ".mov", base + ".pts"], stdout=subprocess.DEVNULL)
    try:
        app.wait(40)
    finally:
        if app.poll() is None:
            app.kill()
        if rec:
            rec.send_signal(signal.SIGINT)
            rec.wait(20)
    rows = [l.split(",") for l in open(base + ".csv").read().split()]
    start, end, active = map(float, rows[0][1:])
    if mode == "focus" and not active:
        print("  没拿到焦点", flush=True)
    events = [float(r[1]) for r in rows if r[0] == "event"]
    cpu = [(float(r[1]), float(r[3])) for r in rows if r[0] == "tick" and start + 0.3 <= float(r[1]) <= end]
    ticks = [(float(r[1]), r[2]) for r in rows if r[0] == "tick" and float(r[1]) >= start + 0.3]
    draws = sorted(float(d) for _, took in ticks for d in took.split("+") if d)
    if not events:
        print(f"{turn} {name:<14} 静止 {end - start:.0f} 秒，重画 {len(draws)} 次，主线程占用 {(cpu[-1][1] - cpu[0][1]) / (cpu[-1][0] - cpu[0][0]):.1f} 毫秒/秒（含测量自己每次刷新的回调）", flush=True)
        return
    late = max(float(r[2]) - float(r[1]) for r in rows if r[0] == "event") * 1000
    wait = max(b - a for a, b in zip(events, events[1:])) * 1000
    # 刷新来了却没画：期间有滚动事件才算漏画
    idle = sum(not took for _, took in ticks[1:])
    missed = sum(not took and any(a < e < b - 0.001 for e in events) for (a, _), (b, took) in zip(ticks, ticks[1:]))
    shown = [float(l) for l in open(base + ".present")]
    print(f"{turn} {name:<14} 上屏 {stats(shown, start, end)}  系统没报上屏时刻的 {shown.count(0)} 帧", flush=True)
    print(f"  {'':<14} 刷新 {stats([t for t, _ in ticks], start, end)}", flush=True)
    print(f"  {'':<14} 绘制 {len(draws)} 次 中位 {draws[len(draws) // 2]:.1f} 最慢 {draws[-1]:.1f} 毫秒，没画的刷新 {idle}（有事件却没画 {missed}），发滚动的线程自己最多停了 {wait:.0f} 毫秒，程序最晚 {late:.0f} 毫秒收到，负载 {os.getloadavg()[0]:.0f}", flush=True)
    # 迟到的刷新：这段时间里主线程自己干了多久的活。干得少，就是在等系统
    slow = [f"{(b[0] - a[0]) * 1000:.0f}（自己用 {b[1] - a[1]:.0f}）" for a, b in zip(cpu, cpu[1:]) if b[0] - a[0] > 0.025]
    print(f"  {'':<14} 主线程占用 {(cpu[-1][1] - cpu[0][1]) / (cpu[-1][0] - cpu[0][0]):.0f} 毫秒/秒，迟到的刷新 {len(slow)} 次 {'、'.join(slow[:6])}", flush=True)
    if rec:
        pts = [l.split(",") for l in open(base + ".pts").read().split()[1:]]
        print(f"  {'':<14} 录到 {stats([float(a) for a, b in pts if b == '0'], start, end)}", flush=True)
        os.remove(base + ".mov")


for turn in range(1, rounds + 1):
    for name, spec in cases if turn % 2 else cases[::-1]:
        one(name, spec, turn)
        time.sleep(0.5)
