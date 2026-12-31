"""Clips and screenshots in the less common modes, then deletes them: python tools/modes.py. Needs GEILERCLIP_DATA."""
import os,re,subprocess,sys,glob,shutil,ctypes
from ctypes import wintypes as W
d=os.environ['GEILERCLIP_DATA']; f=os.path.join(d,'settings.txt'); base=open(f,encoding='utf8').read(); out=os.path.join(d,'modes'); here=os.path.dirname(os.path.abspath(__file__))
names=[]
@ctypes.WINFUNCTYPE(ctypes.c_int,ctypes.c_void_p,ctypes.c_void_p,ctypes.c_void_p,ctypes.c_ssize_t)
def each(m,a,b,c):
    i=ctypes.create_string_buffer(104); ctypes.cast(i,ctypes.POINTER(ctypes.c_uint32))[0]=104; ctypes.windll.user32.GetMonitorInfoW(ctypes.c_void_p(m),i); names.append((i.raw[36] &1, i.raw[40:104].decode('utf-16le').split('\0')[0])); return 1
ctypes.windll.user32.EnumDisplayMonitors(None,None,each,0)
second=[n for m,n in names if not m]
run=lambda *a: subprocess.run(a,capture_output=True,text=True).stdout.strip()
modes={'120 fps':dict(fps=120),'1440p high':dict(height=0,quality='High'),'sound only':dict(video='no'),'webp':dict(webp='yes')}
if second: modes['second screen']=dict(display=second[0])
for n,s in modes.items():
    shutil.rmtree(out,ignore_errors=True); os.makedirs(out); t=base
    for k,v in {**s,'folder':out,'buffer':'no'}.items(): t=re.sub(rf'(?m)^{k} = .*$',lambda m:f'{k} = {v}',t)
    open(f,'w',encoding='utf8').write(t)
    state=run(sys.executable,here+'/tray.py','start','wait:.2','buffer','wait:4','shot','clip','wait:3.5','state','quit','gone').splitlines()[-1]
    print('==',n,'|',state)
    for p in glob.glob(out+'/*'):
        e=p[-5:]; bad=len(run('ffmpeg','-v','error','-i',p,'-f','null','-').splitlines())
        print('  ',e,run('ffprobe','-v','error','-show_entries','stream=codec_name,width,height,avg_frame_rate,duration','-of','csv=p=0',p).replace('\n',' | '),'decode errors',bad)
open(f,'w',encoding='utf8').write(base); shutil.rmtree(out,ignore_errors=True)
