#!/usr/bin/env python3
"""Scan all examples/*.js: imported OpenLayers modules and which are unmapped.

Writes import-report.json and prints a summary.
  python3 check_imports.py [-v]
"""
import json
import os
import sys

import site_lib as L


def build_report(example_sources, modules):
    """`example_sources`: {name: js source}. Pure; returns the report dict."""
    per = {}
    for name in sorted(example_sources):
        imps = L.extract_imports(example_sources[name])
        probs = L.find_problems(imps, modules)
        per[name] = {'modules': L.ol_modules_used(imps), 'unmapped': probs, 'mappable': not probs}
    ok = sum(1 for e in per.values() if e['mappable'])
    missing = {}
    for name, e in per.items():
        for p in e['unmapped']:
            missing.setdefault(p, []).append(name)
    return {'total': len(per), 'mappable': ok, 'examples': per,
            'missing': {k: sorted(v) for k, v in sorted(missing.items(), key=lambda kv: (-len(kv[1]), kv[0]))}}


def main(argv):
    modules = L.load_exports()['modules']
    srcs = {}
    for f in sorted(os.listdir(L.EXAMPLES)):
        if f.endswith('.js'):
            with open(os.path.join(L.EXAMPLES, f), encoding='utf-8') as fh:
                srcs[f[:-3]] = fh.read()
    rep = build_report(srcs, modules)
    with open(os.path.join(L.SITE, 'import-report.json'), 'w', encoding='utf-8') as f:
        json.dump(rep, f, indent=1)
    if '-v' in argv:
        for name, e in rep['examples'].items():
            print('%s: %s | unmapped: %s' % (name, ', '.join(e['modules']) or '-', ', '.join(e['unmapped']) or '-'))
    print('examples: %d, fully mappable: %d' % (rep['total'], rep['mappable']))
    print('most common missing (item: examples):')
    for k, v in list(rep['missing'].items())[:25]:
        print('  %s: %d' % (k, len(v)))


if __name__ == '__main__':
    main(sys.argv[1:])
