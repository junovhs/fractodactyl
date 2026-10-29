#!/usr/bin/env python3
"""Check full-orbit traps against independent high-precision iteration and report cost.
Run: STYL-11.py --fd target/release/fd --out target/styl11-check [--points 1024]
"""
import argparse, json, math, struct, subprocess, time
from pathlib import Path
import mpmath as mp
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--fd',required=True);p.add_argument('--out',required=True,type=Path);p.add_argument('--points',type=int,default=1024);p.add_argument('--size',default='640x360');p.add_argument('--ss',default='2');p.add_argument('--runs',default='3')
a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
root=Path(__file__).resolve().parents[2]
re,im,_=next(l.split() for l in (root/'docs/2026-10-20/series-frames/results/frames.txt').read_text().splitlines() if l and not l.startswith('#'))
base=[a.fd,'bench','--re',re,'--im',im,'--width','1e-12','--size',a.size,'--ss',a.ss,'--threads','4','--runs',a.runs]
def run(cmd):
 r=subprocess.run(cmd,text=True,capture_output=True,check=True);return r.stdout
baseline=json.loads(run(base));trap=json.loads(run(base+['--columns','+trap','-o',str(a.out/'traps.fds')]))
ratio=(trap['timing']['warm_seconds'] or trap['timing']['cold_seconds'])/(baseline['timing']['warm_seconds'] or baseline['timing']['cold_seconds']);print('trap/plain warm ratio',ratio,flush=True)
b=(a.out/'traps.fds').read_bytes();nx,ny,ss=struct.unpack_from('<III',b,16);bits=struct.unpack_from('<I',b,12)[0];pos=56
for _ in range(4): n=struct.unpack_from('<H',b,pos)[0];pos+=2+n
pos=(pos+7)&~7;offset={}
for bit,width in enumerate([1,8,4,2,4,4,8,8]):
 if bits&(1<<bit):offset[bit]=pos;pos=(pos+width*nx*ny+7)&~7
assert 6 in offset and 7 in offset
mp.mp.dps=70;centre=mp.mpc(re,im);width=mp.mpf('1e-12');errors=[];phases=[];checked=0;started=time.monotonic()
# Spread fixed points across the entire sample grid, including its edges.
for index in range(0,nx*ny,max(1,(nx*ny)//a.points)):
 if checked==a.points:break
 if b[offset[0]+index]&3:continue
 x=index%nx;y=index//nx;c=centre+width/nx*mp.mpc(mp.mpf(x)+mp.mpf('.5')-mp.mpf(nx)/2,mp.mpf(ny)/2-mp.mpf(y)-mp.mpf('.5'))
 z=mp.mpc(0);mins=[mp.inf,mp.inf];at=[0,0]
 for n in range(1,100001):
  z=z*z+c
  for axis,d in enumerate([abs(z-mp.mpc('.5','.5')),abs(z.imag)]):
   if d<mins[axis]:mins[axis]=d;at[axis]=n
  if abs(z)>mp.mpf('1e10'):break
 for axis,col in enumerate([6,7]):
  distance,phase=struct.unpack_from('<ff',b,offset[col]+index*8)
  errors.append(float(abs(distance-mins[axis])/max(mins[axis],mp.mpf('1e-30'))));phases.append(abs(phase-at[axis]/n))
 checked+=1
run([a.fd,'style','render',str(root/'tools/research/looks/probes/bubbles.style'),str(a.out/'traps.fds'),'-o',str(a.out/'bubbles.png')])
report={'points':checked,'max_relative_error':max(errors),'over_2_percent':sum(e>.02 for e in errors),'max_phase_error':max(phases),'trap_plain_ratio':ratio,'overhead_target_met':ratio<=1.15,'oracle_seconds':time.monotonic()-started,'baseline':baseline['timing'],'trap':trap['timing']}
(a.out/'report.json').write_text(json.dumps(report,indent=2));print(json.dumps(report))
assert checked==a.points and max(errors)<=.02,'full-orbit trap correctness failed'
# Cost is reported separately: never hide a real correctness result behind a
# noisy speed gate, and never call the performance target met when it is not.
