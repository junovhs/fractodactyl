#!/usr/bin/env python3
"""Film the full frozen path with stripe and trap graphs; inspect lossless frames/routes."""
import argparse,json,subprocess,time
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--fd',required=True);p.add_argument('--out',required=True,type=Path);p.add_argument('--size',default='320x180');p.add_argument('--fps',default='24');p.add_argument('--timeout',type=int,default=900);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
root=Path(__file__).resolve().parents[2];rows=[l.split() for l in (root/'docs/2026-10-20/series-frames/results/frames.txt').read_text().splitlines() if l and not l.startswith('#')]
results=[]
for graph in ['metallic','bubbles']:
 for mode,flags in [('keyframes',[]),('direct',['--keyframes','off'])]:
  out=a.out/(graph+'-'+mode);out.mkdir(exist_ok=True);raw=out/'raw'
  cmd=[a.fd,'film',*rows[0][:2],'--from','4','--to',rows[-1][2],'--seconds','1','--fps',a.fps,'--size',a.size,'--threads','4','--style',str(root/('tools/research/looks/probes/'+graph+'.style')),'--x264','ultrafast','--raw-dir',str(raw),'--mp4',str(out/'film.mp4'),*flags]
  t=time.monotonic();r=subprocess.run(cmd,text=True,capture_output=True,timeout=a.timeout);(out/'stderr.log').write_text(r.stderr);(out/'film.json').write_text(r.stdout)
  assert r.returncode==0,(graph,mode,r.stderr[-1000:]);report=json.loads(r.stdout);frames=list(raw.glob('frame-*.rgb'));assert len(frames)==int(a.fps)
  w,h=map(int,a.size.split('x'));blank=[]
  for frame in frames:
   data=frame.read_bytes();assert len(data)==w*h*3
   if not any(data):blank.append(frame.name)
  assert not blank,(graph,mode,'unexpected blank frames',blank)
  assert isinstance(report['routes'],dict)
  results.append({'graph':graph,'mode':mode,'seconds':time.monotonic()-t,'frames':len(frames),'routes':report['routes']});print(json.dumps(results[-1]),flush=True)
(a.out/'report.json').write_text(json.dumps(results,indent=2))
