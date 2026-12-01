import json
import sys
from pathlib import Path
import ezdxf

repo, work = map(Path, sys.argv[1:3])
sys.path.insert(0, str(repo / 'tests' / 'conformance'))
import bim_extract as b
work.mkdir(parents=True, exist_ok=False)
exe = repo / 'target/release/ArchLine.exe'
env = b.isolated_env(work / 'config')
src = b.build_case_a_door(work / 'source.dxf')
session = b.Session([exe, '--serve'], env, work, work / 'create.stderr.txt')
try:
    assert session.request({'op': 'open', 'path': str(src)})['ok']
    for cmd in (b.HEIGHT_CMD, *b.DOOR_CMDS, 'AL_DEMOLISCI 4.05,0 4.05,3'):
        result = session.request({'op': 'run', 'cmd': cmd})
        assert result['ok'] and result['status'] == 'completed', result
    assert session.request({'op': 'save', 'path': str(work / 'working.dxf')})['ok']
finally:
    session.close()
doc = ezdxf.readfile(work / 'working.dxf')
zone = next(e for e in doc.modelspace().query('HATCH') if e.dxf.layer == 'AL-DEMOLIZIONI')
zone.paths.clear()
zone.paths.add_polyline_path([(3.9, 0), (4.2, 0), (4.2, 3), (3.9, 3)], is_closed=True, flags=1)
zone.paths.add_polyline_path([(3.99, .99), (3.99, 1.91), (4.11, 1.91), (4.11, .99)], is_closed=True, flags=0)
doc.saveas(work / 'zone-with-hole.dxf')
session = b.Session([exe, '--serve'], env, work, work / 'check.stderr.txt')
try:
    assert session.request({'op': 'open', 'path': str(work / 'zone-with-hole.dxf')})['ok']
    response = session.request({'op': 'run', 'cmd': f'AL_ABACO_CSV {work / "abaco.csv"}'})
    assert response['ok'], response
finally:
    session.close()
_, _, _, rows = b.read_abaco_csv(work / 'abaco.csv')
results = {'fixture': 'zone 3.9..4.2 x 0..3; hole 3.99..4.11 x 0.99..1.91 contains entire door',
           'expected_gross_volume': (0.3 * 3 - 0.12 * 0.92) * 2.7,
           'expected_door_deduction': 0,
           'actual_zone_rows': [r for r in rows if r['codice'].startswith('D1')]}
(work / 'results.json').write_text(json.dumps(results, indent=2), encoding='utf-8')
print(json.dumps(results, indent=2))
