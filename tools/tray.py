"""Talks to a test tray (GEILERCLIP_DATA set): python tools/tray.py step... with steps such as start, clip, record, shot, mark, buffer, reload, quit, state, wait:3, measure:10"""
import ctypes, subprocess, sys, time, os
u=ctypes.windll.user32; u.FindWindowW.restype=ctypes.c_void_p; u.SendMessageW.argtypes=[ctypes.c_void_p,ctypes.c_uint,ctypes.c_size_t,ctypes.c_ssize_t]; u.SendMessageW.restype=ctypes.c_ssize_t; u.PostMessageW.argtypes=u.SendMessageW.argtypes
here=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); exe=os.path.join(here,'target',os.environ.get('PROFILE','fast'),'geilerclip.exe')
find=lambda: u.FindWindowW('GeilerClipEngine','GeilerClip (test)')
CMD=0x8001; ASK=0x8002; names=dict(clip=0,record=1,shot=2,mark=3,buffer=10,reload=11,quit=12)
for a in sys.argv[1:]:
    a,_,v=a.partition(':')
    if a=='start':
        t=time.perf_counter(); subprocess.Popen([exe,'--tray'])
        while not (find() and u.SendMessageW(find(),ASK,0,0)>=0 and u.SendMessageW(find(),ASK,4,0)>=0): time.sleep(.001)
        print(f'tray answers after {(time.perf_counter()-t)*1000:.0f} ms')
    elif a=='wait': time.sleep(float(v))
    elif a=='gone':
        for _ in range(300):
            if not find(): break
            time.sleep(.01)
        time.sleep(.2)
    elif a=='state':
        q=lambda i:u.SendMessageW(find(),ASK,i,0); s=q(0)
        print(f"on={s&1} rec={s>>1&1} lost={s>>2&1} fail={s>>8} held={q(1)/1000:.1f}s recorded={q(2)/1000:.1f}s buffer={q(3)/2**20:.1f} MB keys not free={q(4)}")
    elif a=='measure': subprocess.run([sys.executable,os.path.join(here,'tools','measure.py'),v])
    else: u.PostMessageW(find(),CMD,names[a],0)
