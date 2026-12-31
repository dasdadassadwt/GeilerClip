"""Stands in for Google and checks linking and uploading, also over a bad connection: python tools/youtube.py. Needs GEILERCLIP_DATA."""
import base64,hashlib,http.server,json,os,re,subprocess,threading,time,urllib.parse,urllib.request
d=os.environ['GEILERCLIP_DATA']; here=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); exe=os.path.join(here,'target','fast','geilerclip.exe')
os.makedirs(d,exist_ok=True); clip=os.path.join(d,'clip.bin'); data=os.urandom(20*1024*1024+123); open(clip,'wb').write(data)
S={}
class G(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(s,*a): pass
    def say(s,code,o=None,**h):
        b=json.dumps(o or {}).encode(); s.send_response(code)
        for k,v in h.items(): s.send_header(k,v)
        s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_POST(s):
        b=s.rfile.read(int(s.headers.get('Content-Length',0)))
        if s.path=='/token':
            q=dict(urllib.parse.parse_qsl(b.decode())); S['asked'].append(q['grant_type'])
            if q['grant_type']=='refresh_token': return s.say(400,{'error':'invalid_grant'}) if S['expired'] else s.say(200,{'access_token':'A1'})
            ok=base64.urlsafe_b64encode(hashlib.sha256(q['code_verifier'].encode()).digest()).rstrip(b'=').decode()==S['challenge'] and q['code']=='4/c ode' and q['redirect_uri']==S['back']; S['proof']=ok; S['expired']=False
            return s.say(200,{'access_token':'A1','refresh_token':'R1','scope':S.get('scope','https://www.googleapis.com/auth/youtube.upload')})
        if s.path.startswith('/upload/'):
            S['meta']=json.loads(b); S['auth']=s.headers['Authorization']; S['got']=b''
            if S['refuse']: return s.say(403,{'error':{'errors':[{'reason':S['refuse']}]}})
            return s.say(200,None,Location='https://www.googleapis.com/upload/session?id=1')
        s.say(404)
    def do_PUT(s):
        n=int(s.headers.get('Content-Length',0)); r=s.headers['Content-Range']; S['puts']+=1; bad=S['bad'].pop(0) if S['bad'] and n else None
        if bad=='drop': S['got']+=s.rfile.read(3*1024*1024); s.close_connection=True; s.connection.close(); return
        b=s.rfile.read(n)
        if bad=='503': return s.say(503)
        if n:
            at=int(re.match(r'bytes (\d+)-',r)[1]); assert at==len(S['got']),(at,len(S['got']))
            S['got']+=b[:2*1024*1024] if bad=='part' else b
        if len(S['got'])==len(data): return s.say(200,{'kind':'youtube#video','id':'abc-_123','status':{'privacyStatus':'unlisted'}})
        s.say(308,None,**({'Range':f"bytes=0-{len(S['got'])-1}"} if S['got'] else {}))
import sys
if sys.argv[1:2]==['serve']: # For the window: every upload works.
    S.update(asked=[],bad=[],puts=0,refuse=None,expired=False,got=b''); s=http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[2])),G); s.handle_error=lambda *a: None
    data=open(sys.argv[3],'rb').read(); os.remove(clip); s.serve_forever()
srv=http.server.ThreadingHTTPServer(('127.0.0.1',0),G); srv.handle_error=lambda *a: None; threading.Thread(target=srv.serve_forever,daemon=True).start()
def go(name,*args,link=None,**k):
    S.clear(); S.update(dict(asked=[],bad=[],puts=0,refuse=None,expired=False,got=b'')); S.update(k)
    log=os.path.join(d,'log.txt'); o=os.path.join(d,'open.txt')
    for f in (log,o):
        if os.path.exists(f): os.remove(f)
    t=time.time(); p=subprocess.Popen([exe,'--upload',clip,*args],env={**os.environ,'GEILERCLIP_FAKE':str(srv.server_port)})
    while p.poll() is None and time.time()-t<40:
        if link and os.path.exists(o) and os.path.getsize(o):
            time.sleep(.1); q=dict(urllib.parse.parse_qsl(urllib.parse.urlparse(open(o).read()).query)); S['challenge']=q['code_challenge']; S['back']=q['redirect_uri']
            for w in ('state=wrong&code=evil',urllib.parse.urlencode({'state':q['state'],**link})):
                try: urllib.request.urlopen(q['redirect_uri']+'/?'+w,timeout=5).read()
                except urllib.error.HTTPError as e: assert e.code==404
            link=None
        time.sleep(.05)
    if p.poll() is None: p.kill(); print('HANGS')
    print(f"{name}: {time.time()-t:.1f} s, {S['asked']}, {S['puts']} parts, same bytes {S['got']==data}, proof {S.get('proof')}\n   ", ' | '.join(l.split(' ',2)[2].strip() for l in open(log,encoding='utf8')))
key=os.path.join(d,'youtube.bin')
if os.path.exists(key): os.remove(key)
go('user says no',link={'error':'access_denied'})
go('box not ticked',link={'code':'4/c ode'},scope='openid')
go('first time',link={'code':'4/c ode'}); print('   ',S['meta'],S['auth'],'| sign-in readable in file:',b'R1' in open(key,'rb').read())
go('next time'); go('bad connection',bad=['503','drop','part']); go('cancelled','x'); go('used up',refuse='quotaExceeded')
go('expired',link={'code':'4/c ode'},expired=True); os.remove(clip)
