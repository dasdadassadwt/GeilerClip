"""Processor time by thread of a test tray: python tools/threads.py seconds"""
import psutil,sys,time
p=next(p for p in psutil.process_iter(['name','cmdline']) if p.info['name']=='geilerclip.exe' and '--tray' in (p.info['cmdline'] or []))
a={t.id:t.user_time+t.system_time for t in p.threads()}; n=float(sys.argv[1]); time.sleep(n)
d=sorted(((t.user_time+t.system_time-a.get(t.id,0))/n*100 for t in p.threads()),reverse=True)
print('of a core per thread:',' '.join(f'{x:.2f}%' for x in d[:8]),f'= {sum(d)/psutil.cpu_count():.3f}% of the PC')
