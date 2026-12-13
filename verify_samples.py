"""Read-only integration checks against the user's recordings and installed FFmpeg."""
from pathlib import Path
import json
import os
import argparse
import tempfile
import subprocess


ROOT = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--exe', type=Path, default=ROOT / 'target/release' / ('jdr-player.exe' if os.name == 'nt' else 'jdr-player'))
parser.add_argument('--samples', type=Path, required=True)
parser.add_argument('--damaged', type=Path, required=True)
args = parser.parse_args()
EXE = args.exe.resolve()
SAMPLES = args.samples
CASES = [
    ('damaged-gon3', args.damaged, [1646, 1646, 1646], ['hevc']*3),
    ('good-gon3', SAMPLES / '-=GNET=-/G-ON3/2021-07-27 08_20_29.719.JDR', [1530,1530,1529], ['hevc']*3),
    ('good-l2', SAMPLES / '-=GNET=-/L2/00000024.jdr', [1452,1450], ['h264']*2),
    ('iroad-x10', SAMPLES / '-=IROAD=-/X10/2024-02-06 18_16_30.651.ivs', [1877,625], ['hevc']*2),
]

def run(args, **kwargs):
    return subprocess.run(list(map(str,args)),check=True,capture_output=True,encoding='utf-8',errors='replace',timeout=300,**kwargs).stdout

def main():
    out=ROOT/'verification'
    out.mkdir(exist_ok=True)
    out=Path(tempfile.mkdtemp(dir=out))
    report=[]
    for name,source,counts,codecs in CASES:
        target=out/name
        run([EXE,'--prepare',source,target])
        results=[]
        for ch,(count,codec) in enumerate(zip(counts,codecs),1):
            video=target/f'CH{ch}.mp4'
            info=json.loads(run(['ffprobe','-v','error','-show_streams','-show_format','-of','json',video]))
            stream=next(s for s in info['streams'] if s['codec_type']=='video')
            assert int(stream['nb_frames'])==count,(video,stream['nb_frames'],count)
            assert stream['codec_name']==codec,(video,stream['codec_name'])
            assert any(s['codec_type']=='audio' for s in info['streams']),video
            log=run(['ffmpeg','-hide_banner','-v','error','-xerror','-i',video,'-f','null','-'])
            assert not log.strip(),log
            results.append({'channel':ch,'frames':count,'codec':codec,'size':[stream['width'],stream['height']],'fps':stream['r_frame_rate'],'full_decode':'OK'})
        report.append({'sample':name,'source':str(source),'channels':results})
        (out/'report.json').write_text(json.dumps(report,indent=2),encoding='utf-8')
        print(name, 'PASS',len(results),'channels',flush=True)
    print('PASS: all 10 streams fully decoded; frame counts, codecs and audio verified.')

if __name__=='__main__':
    main()
