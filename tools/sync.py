"""Compares flashes and beeps in a captured file: python tools/sync.py file x y [audio stream]"""
import subprocess, sys, re, array
f, x, y = sys.argv[1:4]; a = sys.argv[4] if len(sys.argv) > 4 else '1'
p = subprocess.run(['ffmpeg','-v','error','-i',f,'-map','0:a:'+a,'-ac','1','-af','bandpass=f=1000:width_type=h:w=60','-f','s16le','-'],capture_output=True).stdout
s = array.array('h', p[:len(p)//2*2])
# Level per 2 ms, then the median over all seconds: other sounds don't repeat every second, the beep does.
env=[max(map(abs,s[i:i+96])) for i in range(0,len(s)-96,96)]
fold=[sorted(env[i::500])[len(env[i::500])//2] for i in range(500)]
top=max(fold); k=max(range(500),key=lambda i:sum(fold[(i+j)%500] for j in range(50)))
beep=k*2/1000
o = subprocess.run(['ffmpeg','-v','info','-i',f,'-map','0:v:0','-vf',f'crop=60:60:{x}:{y},signalstats,metadata=print:key=lavfi.signalstats.YAVG','-fps_mode','passthrough','-f','null','-'],capture_output=True,text=True).stderr
fl=[]; prev=0
for t,v in re.findall(r'pts_time:([\d.]+).*?YAVG=([\d.]+)',o,re.S):
    v=float(v)
    if v>150 and prev<=150: fl.append(float(t))
    prev=v
d=[round(((beep-v+.5)%1-.5)*1000) for v in fl]
print('flashes',fl); print('beep level',top,'sound after picture, ms:',d)
