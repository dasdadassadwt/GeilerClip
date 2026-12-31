"""Drives a test window on a desktop of its own, so it never shows up, takes the focus or gets real key presses: python tools/window.py step... with steps such as open, open:file, wait:1, click:x,y, double:x,y, move:x,y, drag:x,y,x2,y2, key:0x20, text:abc, size:w,h, shot:file.png, mem, close"""
import ctypes, subprocess, sys, time, os
from ctypes import wintypes as W
u=ctypes.windll.user32; g=ctypes.windll.gdi32
try: ctypes.windll.shcore.SetProcessDpiAwareness(2)
except Exception: pass
u.FindWindowW.restype=ctypes.c_void_p; u.PostMessageW.argtypes=[ctypes.c_void_p,ctypes.c_uint,ctypes.c_size_t,ctypes.c_ssize_t]
for f in (u.GetClientRect,u.PrintWindow,u.GetDC,u.ReleaseDC,u.SetWindowPos,u.GetWindowThreadProcessId): f.argtypes=None
here=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); exe=os.path.join(here,'target',os.environ.get('PROFILE','fast'),'geilerclip.exe')
cls='GeilerClipWindow'
if not os.environ.get('GEILERCLIP_DATA'): sys.exit('GEILERCLIP_DATA is not set')
u.CreateDesktopW.restype=ctypes.c_void_p
desk=ctypes.c_void_p(u.CreateDesktopW('GeilerClipTest',None,None,0,0x10000000,None))
if not desk.value or not u.SetThreadDesktop(desk): sys.exit('no test desktop')
class SI(ctypes.Structure): _fields_=[('cb',W.DWORD),('r',W.LPWSTR),('desk',W.LPWSTR),('title',W.LPWSTR),('n',W.DWORD*8),('show',W.WORD),('cb2',W.WORD),('p',ctypes.c_void_p*4)]
class PI(ctypes.Structure): _fields_=[('h',ctypes.c_void_p),('t',ctypes.c_void_p),('pid',W.DWORD),('tid',W.DWORD)]
def start(args):
    si=SI(); si.cb=ctypes.sizeof(SI); si.desk='GeilerClipTest'; pi=PI()
    if not ctypes.windll.kernel32.CreateProcessW(exe,ctypes.create_unicode_buffer(subprocess.list2cmdline([exe]+args)),None,None,False,0,None,None,ctypes.byref(si),ctypes.byref(pi)): sys.exit('could not start')
def find(): return u.FindWindowW(cls,'GeilerClip (test)')
def xy(v): return [int(float(a)) for a in v.split(',')]
def lp(x,y): return (y&0xffff)<<16|(x&0xffff)
def shot(path):
    from PIL import Image
    h=ctypes.c_void_p(find()); r=W.RECT(); u.GetWindowRect(h,ctypes.byref(r)); w,hh=r.right-r.left,r.bottom-r.top
    u.GetDC.restype=g.CreateCompatibleDC.restype=g.CreateCompatibleBitmap.restype=ctypes.c_void_p
    dc=ctypes.c_void_p(u.GetDC(None)); m=ctypes.c_void_p(g.CreateCompatibleDC(dc)); b=ctypes.c_void_p(g.CreateCompatibleBitmap(dc,w,hh)); g.SelectObject(m,b); u.PrintWindow(h,m,2)
    bi=(ctypes.c_uint32*10)(40,w,(-hh)&0xffffffff,1|32<<16,0,0,0,0,0,0); buf=ctypes.create_string_buffer(w*hh*4); g.GetDIBits(m,b,0,hh,buf,bi,0)
    Image.frombuffer('RGB',(w,hh),buf,'raw','BGRX',0,1).save(path); g.DeleteObject(b); g.DeleteDC(m); u.ReleaseDC(None,dc)
for a in sys.argv[1:]:
    a,_,v=a.partition(':'); P=lambda m,w,l:u.PostMessageW(find(),m,w,l)
    if a=='open':
        if v: cls='GeilerClipPlayer'
        t=time.perf_counter(); start([v] if v else ['--window'])
        while not (find() and u.IsWindowVisible(ctypes.c_void_p(find()))): time.sleep(.001)
        print(f'window visible after {(time.perf_counter()-t)*1000:.0f} ms')
    elif a=='player': cls='GeilerClipPlayer'
    elif a=='wait': time.sleep(float(v))
    elif a=='click': x,y=xy(v); P(0x200,0,lp(x,y)); P(0x201,1,lp(x,y)); P(0x202,0,lp(x,y))
    elif a=='right': x,y=xy(v); P(0x205,0,lp(x,y))
    elif a=='double': x,y=xy(v); P(0x201,1,lp(x,y)); P(0x202,0,lp(x,y)); P(0x203,1,lp(x,y)); P(0x202,0,lp(x,y))
    elif a=='move': x,y=xy(v); P(0x200,0,lp(x,y))
    elif a=='drag':
        x,y,x2,y2=xy(v); P(0x201,1,lp(x,y))
        for i in range(1,21): P(0x200,1,lp(x+(x2-x)*i//20,y+(y2-y)*i//20)); time.sleep(.02)
        P(0x202,0,lp(x2,y2))
    elif a=='key': P(0x100,int(v,0),0); P(0x101,int(v,0),0)
    elif a=='text': [P(0x102,ord(c),0) for c in v]
    elif a=='size': x,y=xy(v); u.SetWindowPos(ctypes.c_void_p(find()),None,0,0,x,y,2|4|16)
    elif a=='shot': shot(v)
    elif a=='mem':
        import psutil; p=W.DWORD(); u.GetWindowThreadProcessId(ctypes.c_void_p(find()),ctypes.byref(p)); q=psutil.Process(p.value); c=q.cpu_times(); t=time.time(); time.sleep(float(v or 1)); d=q.cpu_times()
        print(f'window RAM {q.memory_info().wset/2**20:.0f} MB, CPU {(d.user+d.system-c.user-c.system)/(time.time()-t)*100:.1f}% of a core')
    elif a=='close':
        P(0x10,0,0)
        for _ in range(300):
            if not find(): break
            time.sleep(.01)
    elif a=='quit':
        u.FindWindowW.restype=ctypes.c_void_p; u.PostMessageW(u.FindWindowW('GeilerClipEngine','GeilerClip (test)'),0x8001,12,0); time.sleep(.5)
