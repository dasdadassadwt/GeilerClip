"""Pretends to be CS2: python tools/triggers.py kills deaths [watched]. Needs GEILERCLIP_DATA with a cs2.txt."""
import sys, os, json, urllib.request
t=open(os.path.join(os.environ['GEILERCLIP_DATA'],'cs2.txt')).read().strip()
b=json.dumps({"provider":{"name":"CS2","steamid":"1"},"player":{"steamid":"2" if len(sys.argv)>3 else "1","match_stats":{"kills":int(sys.argv[1]),"deaths":int(sys.argv[2])}},"auth":{"token":t}}).encode()
urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:47823',b),timeout=3).read()
