"""Do apps get the volume they were given? Plays two very quiet tones from two programs: python tools/apps.py. Needs GEILERCLIP_DATA."""
import os,subprocess,sys,shutil,time,re,math
import numpy as np
d=os.environ['GEILERCLIP_DATA']; here=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); exe=os.path.join(here,'target','fast','geilerclip.exe'); W=0x08000000
src=os.path.realpath(shutil.which('ffplay')); ff=[]
for n in 'ab': t=os.path.join(d,f'tone{n}.exe'); os.path.exists(t) or shutil.copy(src,t); ff.append(t)
def tone(t,f): return subprocess.Popen([t,'-v','quiet','-nodisp','-f','lavfi','-i',f],creationflags=W)
def level(x,f): n=len(x); w=np.hanning(n); return abs(np.dot(x*w,np.exp(-2j*np.pi*f*np.arange(n)/48000)))*2/w.sum()
P=[tone(ff[0],'sine=15000:r=48000,volume=0.03,pan=stereo|c0=c0|c1=c0'),tone(ff[1],'sine=15700:r=48000,volume=0.03,pan=stereo|c0=c0|c1=c0')]
try:
    time.sleep(1.5); base=None
    for name,s in (('all as they are',''),('a 50%, b not recorded','app.tonea = 50 A\napp.toneb = 0 B\n'),('a 200%','app.tonea = 200 A\n'),('a 100% beside a changed one','app.toneb = 50 B\n')):
        open(os.path.join(d,'settings.txt'),'w').write('video = no\nmic = no\n'+s); o=os.path.join(d,'t.m4a')
        subprocess.run([exe,'--capture','4',o]); raw=subprocess.run(['ffmpeg','-v','error','-i',o,'-ac','1','-ar','48000','-f','s16le','-'],capture_output=True).stdout; os.remove(o)
        x=np.frombuffer(raw,np.int16)[72000:168000].astype(float); v=[level(x,15000),level(x,15700)]; base=base or v
        print(f'{name}: a {v[0]:.1f} ({v[0]/base[0]*100:.0f}%), b {v[1]:.1f} ({v[1]/base[1]*100:.0f}%)')
    # Timing: noise from one program, heard alone and in everything.
    P[0].kill(); P[0]=tone(ff[0],'anoisesrc=r=48000:a=0.008:c=white,highpass=f=13000,pan=stereo|c0=c0|c1=c0'); time.sleep(1)
    o=os.path.join(d,'al'); subprocess.run([exe,'--align',str(P[0].pid),o]); a,b=[np.fromfile(o+f'{i}.pcm',np.int16).reshape(-1,2)[:,0].astype(float) for i in (0,1)]
    n=1<<18; m=min(len(a),len(b)); s=m//3; a,b=np.diff(a[s:m],3),np.diff(b[s:m],3); c=np.fft.irfft(np.fft.rfft(a,n)*np.conj(np.fft.rfft(b,n)),n); k=int(np.argmax(np.abs(c))); k=k-n if k>n//2 else k
    print(f'one program against everything: {k/48:.2f} ms apart, peak {abs(c).max()/np.abs(c).std():.0f} times the rest')
finally:
    for p in P: p.kill()
    for i in (0,1):
        try: os.remove(os.path.join(d,f'al{i}.pcm'))
        except OSError: pass
