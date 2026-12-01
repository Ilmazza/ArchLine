"""Read-only branch review probes; outputs go to a disposable test directory."""
import json
import sys
from pathlib import Path

import ezdxf

repo, work = map(Path, sys.argv[1:3])
sys.path.insert(0, str(repo / 'tests' / 'conformance'))
import bim_extract as b

work.mkdir(parents=True, exist_ok=False)
exe = repo / 'target' / 'release' / 'ArchLine.exe'
env = b.isolated_env(work / 'config')
results = {}
transcript = []

def request(session, obj):
    response = session.request(obj)
    transcript.append({'request': obj, 'response': response})
    return response

for kind in ('missing-height', 'views-and-elevation'):
    folder = work / kind
    folder.mkdir()
    src = b.build_case_a_door(folder / 'source.dxf')
    session = b.Session([exe, '--serve'], env, folder, folder / 'stderr.txt')
    try:
        assert request(session, {'op': 'open', 'path': str(src)}).get('ok')
        commands = [b.HEIGHT_CMD, *b.DOOR_CMDS]
        if kind == 'missing-height':
            commands[1] = 'AL_PORTA 4.05,1 4.05,1.9 E'
        for cmd in commands:
            response = request(session, {'op': 'run', 'cmd': cmd})
            assert response.get('ok') and response.get('status') == 'completed', response
        if kind == 'missing-height':
            request(session, {'op': 'run', 'cmd': f'AL_ABACO_CSV {folder / "abaco.csv"}'})
            request(session, {'op': 'run', 'cmd': 'AL_ABACO'})
            request(session, {'op': 'save', 'path': str(folder / 'working.dxf')})
            _, _, _, rows = b.read_abaco_csv(folder / 'abaco.csv')
            results[kind] = {'wall_rows': [r for r in rows if '-PA' in r['codice']],
                             'opening_rows': [r for r in rows if r['codice'] == 'P1']}
        else:
            for cmd in ('AL_MODELLO3D', 'AL_PROSPETTO 45', 'AL_PROSPETTO S'):
                results[cmd] = request(session, {'op': 'run', 'cmd': cmd})
            request(session, {'op': 'save', 'path': str(folder / 'working.dxf')})
            out = folder / 'out'
            out.mkdir()
            request(session, {'op': 'run', 'cmd': f'AL_ESTRAI {out}'})
    finally:
        results[kind + '-exit'] = session.close()
        (work / 'transcript.json').write_text(json.dumps(transcript, indent=2), encoding='utf-8')
    if kind == 'views-and-elevation':
        doc = ezdxf.readfile(folder / 'working.dxf')
        results['source_views'] = [v.dxf.name for v in doc.views]
        for dwg in sorted((folder / 'out').glob('*.dwg')):
            target = folder / (dwg.stem + '.dxf')
            import subprocess
            subprocess.run([str(exe), '--export', str(dwg), str(target)], env=env,
                           capture_output=True, check=True, timeout=180)
            extracted = ezdxf.readfile(target)
            results[dwg.name] = {'views': [v.dxf.name for v in extracted.views],
                                'faces': len(extracted.modelspace().query('3DFACE'))}

(work / 'results.json').write_text(json.dumps(results, indent=2), encoding='utf-8')
print(json.dumps(results, indent=2))
