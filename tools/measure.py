"""Memory and processor time of a running GeilerClip: python tools/measure.py seconds [part of the command line]"""
import psutil, sys, time
n = int(sys.argv[1]); want = sys.argv[2] if len(sys.argv) > 2 else '--tray'
p = next(p for p in psutil.process_iter(['name','cmdline']) if p.info['name']=='geilerclip.exe' and any(want in a for a in p.info['cmdline'] or []))
c0=p.cpu_times(); io0=p.io_counters(); t0=time.time(); ws=[]
while time.time()-t0<n: ws.append(p.memory_info().wset/2**20); time.sleep(0.5)
c=p.cpu_times(); io=p.io_counters(); dt=time.time()-t0; m=p.memory_info()
u=(c.user+c.system-c0.user-c0.system)/dt*100
print(f'active RAM {sorted(ws)[len(ws)//2]:.1f} MB (max {max(ws):.1f}), private {m.private/2**20:.0f} MB, CPU {u/psutil.cpu_count():.3f}% of the PC ({u:.2f}% of a core), written {(io.write_bytes-io0.write_bytes)/dt/1024:.1f} KB/s, {p.num_threads()} threads')
