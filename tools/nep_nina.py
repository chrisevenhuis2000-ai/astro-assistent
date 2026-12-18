"""Nep-NINA voor tests zonder telescoop: doet zich voor als de Advanced API (v2) op poort 1888.

    python tools/nep_nina.py        # rustige nacht, HFR loopt aan het eind op
    python tools/nep_nina.py bad    # slechte guiding

Start daarna Nightgazer met NACHTWACHT_PAGE=nina. Pillow is nodig voor de "laatste opname".
"""
import json, math, random, time, io, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from datetime import datetime, timedelta, timezone
start = time.time()
def jpg():
    from PIL import Image, ImageDraw, ImageFilter
    im = Image.new("RGB", (600, 400), (8, 10, 18))
    d = ImageDraw.Draw(im)
    random.seed(4)
    for _ in range(260):
        x, y, r = random.randint(0,599), random.randint(0,399), random.choice([1,1,1,2,2,3])
        b = random.randint(120,255)
        d.ellipse((x-r,y-r,x+r,y+r), fill=(b,b,int(b*0.95)))
    d.ellipse((230,140,370,260), fill=(90,40,70))
    im = im.filter(ImageFilter.GaussianBlur(1.2))
    b = io.BytesIO(); im.save(b, "JPEG", quality=80); return b.getvalue()
JPG = jpg()
def hist():
    now = datetime.now(timezone.utc)
    out = []
    for i in range(24):
        hfr = 2.1 + 0.05*math.sin(i/3) + (0.9 if i > 20 else 0)
        out.append({"ExposureTime":120.0,"ImageType":"LIGHT","HFR":round(hfr,2),"Stars":420-i,
                    "Date":(now - timedelta(minutes=2*(24-i))).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3]+"Z"})
    return out
class H(BaseHTTPRequestHandler):
    def log_message(self,*a): pass
    def ok(self, resp):
        b = json.dumps({"Success":True,"Response":resp,"Error":"","StatusCode":200,"Type":"API"}).encode()
        self.send_response(200); self.send_header("Content-Type","application/json"); self.send_header("Content-Length",str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        p = self.path.split("?")[0].replace("/v2/api","")
        t = time.time()-start
        rms = 0.7 + 0.25*math.sin(t/7) + (1.6 if sys.argv[1:] == ["bad"] else 0)
        if p == "/version": return self.ok("2.2.6.0")
        if p == "/equipment/camera/info": return self.ok({"Connected":True,"Name":"Canon EOS 6D","CameraState":"Exposing","Gain":800,"Battery":72})
        if p == "/equipment/mount/info": return self.ok({"Connected":True,"Name":"iOptron CEM25","RightAscensionString":"05:35:17","DeclinationString":"-05° 23' 28\"","AltitudeString":"38° 12'","AtPark":False,"TrackingEnabled":True,"TimeToMeridianFlipString":"01:07:42"})
        if p == "/equipment/guider/info": return self.ok({"Connected":True,"Name":"PHD2","State":"Guiding","RMSError":{"Total":{"Arcseconds":round(rms,3)},"RA":{"Arcseconds":round(rms*0.62,3)},"Dec":{"Arcseconds":round(rms*0.78,3)}}})
        if p == "/equipment/focuser/info": return self.ok({"Connected":False})
        if p == "/image-history": return self.ok(hist())
        if p == "/prepared-image":
            self.send_response(200); self.send_header("Content-Type","image/jpeg"); self.send_header("Content-Length",str(len(JPG))); self.end_headers(); self.wfile.write(JPG); return
        self.send_response(404); self.end_headers()
ThreadingHTTPServer(("127.0.0.1", 1888), H).serve_forever()
