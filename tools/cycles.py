"""Exact processor use of a test tray, by cycles instead of 15.6 ms ticks: python tools/cycles.py seconds"""
import psutil,sys,time,ctypes,winreg
k=ctypes.windll.kernel32; k.OpenProcess.restype=k.OpenThread.restype=ctypes.c_void_p
p=next(p for p in psutil.process_iter(['name','cmdline']) if p.info['name']=='geilerclip.exe' and '--tray' in (p.info['cmdline'] or []))
hz=winreg.QueryValueEx(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,r'HARDWARE\DESCRIPTION\System\CentralProcessor\0'),'~MHz')[0]*1e6
h=ctypes.c_void_p(k.OpenProcess(0x1000,False,p.pid)); ts=[ctypes.c_void_p(k.OpenThread(0x800,False,t.id)) for t in p.threads()]
def c(f,h): v=ctypes.c_uint64(); f(h,ctypes.byref(v)); return v.value
a=c(k.QueryProcessCycleTime,h); b=[c(k.QueryThreadCycleTime,t) for t in ts]; c0=p.cpu_times(); t0=time.perf_counter(); n=float(sys.argv[1]); time.sleep(n)
dt=time.perf_counter()-t0; x=(c(k.QueryProcessCycleTime,h)-a)/hz/dt*100; y=sorted(((c(k.QueryThreadCycleTime,t)-v)/hz/dt*100 for t,v in zip(ts,b)),reverse=True); c1=p.cpu_times()
print(f'cycles: {x/psutil.cpu_count():.3f}% of the PC, {x:.2f}% of a core; threads {" ".join(f"{v:.2f}" for v in y[:6])}; ticks say {(c1.user+c1.system-c0.user-c0.system)/dt*100/psutil.cpu_count():.3f}%; PC busy {psutil.cpu_percent(1):.0f}%')
