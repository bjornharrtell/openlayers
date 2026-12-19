#!/usr/bin/env python3
"""Generate rust/site/ol/*.js shims, ol/_runtime.js and importmap.json from
exports.json. Fails if exports.json refers to facade names that ol-wasm does
not export.

  python3 gen_shims.py
"""
import json
import os
import shutil
import sys

import site_lib as L


def main():
    table = L.load_exports()
    errs = L.validate_exports(table)
    scanned = L.scan_facade_exports(os.path.join(L.REPO, 'rust', 'crates', 'ol-wasm', 'src'))
    for n in table['facade']:
        if n not in scanned:
            errs.append('facade export %s not found in ol-wasm sources' % n)
    for n in sorted(scanned - set(table['facade'])):
        print('note: ol-wasm exports %s, not listed in exports.json "facade"' % n)
    if errs:
        sys.exit('exports.json errors:\n  ' + '\n  '.join(errs))
    out = os.path.join(L.SITE, 'ol')
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)

    def write(rel, text):
        p = os.path.join(out, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w', encoding='utf-8') as f:
            f.write(text)

    write('_runtime.js', L.runtime_source(table['facade']))
    write('_empty.js', '// Stand-in for `ol/ol.css` imports (the page links the stylesheet).\nexport {};\n')
    for mod, entry in table['modules'].items():
        write(mod[len('ol/'):], L.shim_source(mod, entry))
    with open(os.path.join(L.SITE, 'importmap.json'), 'w', encoding='utf-8') as f:
        json.dump(L.build_importmap(table['modules']), f, indent=1)
    print('wrote %d shims and importmap.json' % len(table['modules']))


if __name__ == '__main__':
    main()
