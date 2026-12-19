#!/usr/bin/env python3
"""Build runnable pages for JS examples against the wasm facade.

  python3 build_examples.py accessible center ...   # names
  python3 build_examples.py --all-mappable          # every example whose imports resolve

Output: rust/site/dist/examples/<name>.html (+ copied data/resources, ol.css)
and dist/examples.json (consumed by make_index.py). Fails with the list of
unresolved imports per example (exit 1) unless --skip-unresolved is given.
"""
import html
import json
import os
import shutil
import sys

import site_lib as L

DIST = os.path.join(L.SITE, 'dist')
OL_CSS = os.path.join(L.REPO, 'rust', 'crates', 'ol-controls', 'ol.css')

PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="initial-scale=1.0, user-scalable=no, width=device-width">
<title>{title} (ol-rust)</title>
<link rel="stylesheet" href="../ol.css">
{ext_css}<style>
body {{ margin: 0; font-family: sans-serif; }}
.rs-header {{ padding: 6px 12px; background: #243447; color: #fff; }}
.rs-header a {{ color: #9cf; }}
.rs-header small {{ margin-left: 12px; opacity: .8; }}
.rs-body {{ padding: 8px 12px; }}
.map {{ width: 100%; height: 400px; }}
</style>
{own_css}</head>
<body>
<div class="rs-header"><a href="../index.html">&larr; index</a> &nbsp; <strong>{title}</strong><small>{shortdesc}</small></div>
<div class="rs-body">
{body}
</div>
{ext_js}<script type="importmap">
{importmap}
</script>
<script type="module">
{script}
</script>
</body>
</html>
"""


def read(path):
    with open(path, encoding='utf-8') as f:
        return f.read()


def load_example(name, modules):
    """Everything needed to render one example; `problems` lists unresolved items."""
    hp = os.path.join(L.EXAMPLES, name + '.html')
    jp = os.path.join(L.EXAMPLES, name + '.js')
    if not (os.path.exists(hp) and os.path.exists(jp)):
        return {'name': name, 'problems': ['missing examples/%s.html or .js' % name]}
    meta, body = L.parse_front_matter(read(hp))
    js = read(jp)
    problems = L.find_problems(L.extract_imports(js), modules)
    tokens = L.find_template_tokens(body)
    problems += ['template:' + t for t in tokens]
    return {'name': name, 'meta': meta, 'body': body, 'js': js, 'problems': problems}


def render_page(ex, importmap):
    meta = ex['meta']
    resources = meta.get('resources') or []
    ext_css = ''.join('<link rel="stylesheet" href="%s">\n' % html.escape(r) for r in resources if r.endswith('.css'))
    ext_js = ''.join('<script src="%s"></script>\n' % html.escape(r) for r in resources if r.endswith('.js'))
    own_css = ''
    if os.path.exists(os.path.join(L.EXAMPLES, ex['name'] + '.css')):
        own_css = '<link rel="stylesheet" href="%s.css">\n' % ex['name']
    script = L.rewrite_source(ex['js']).replace('</script', '<\\/script')
    return PAGE.format(
        title=html.escape(str(meta.get('title', ex['name']))),
        shortdesc=html.escape(str(meta.get('shortdesc', ''))),
        ext_css=ext_css, ext_js=ext_js, own_css=own_css, body=ex['body'],
        importmap=json.dumps(importmap, indent=1), script=script)


def copy_assets(ex, out_dir):
    for rel in L.find_resource_refs(ex['js'] + ex['body']):
        src = os.path.join(L.EXAMPLES, rel)
        if os.path.isfile(src):
            dst = os.path.join(out_dir, rel)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copyfile(src, dst)
    css = os.path.join(L.EXAMPLES, ex['name'] + '.css')
    if os.path.exists(css):
        shutil.copyfile(css, os.path.join(out_dir, ex['name'] + '.css'))


def main(argv):
    skip = '--skip-unresolved' in argv
    names = [a for a in argv if not a.startswith('--')]
    table = L.load_exports()
    modules = table['modules']
    if '--all-mappable' in argv:
        skip = True
        names = sorted(f[:-3] for f in os.listdir(L.EXAMPLES)
                       if f.endswith('.js') and os.path.exists(os.path.join(L.EXAMPLES, f[:-3] + '.html')))
    if not names:
        sys.exit(__doc__)
    out_dir = os.path.join(DIST, 'examples')
    os.makedirs(out_dir, exist_ok=True)
    shutil.copyfile(OL_CSS, os.path.join(DIST, 'ol.css'))
    importmap = L.build_importmap(modules, prefix='../../')
    built, failed = [], {}
    for name in names:
        ex = load_example(name, modules)
        if ex['problems']:
            failed[name] = ex['problems']
            continue
        with open(os.path.join(out_dir, name + '.html'), 'w', encoding='utf-8') as f:
            f.write(render_page(ex, importmap))
        copy_assets(ex, out_dir)
        meta = ex['meta']
        built.append({'name': name, 'title': str(meta.get('title', name)),
                      'shortdesc': str(meta.get('shortdesc', '')), 'tags': L.split_tags(meta.get('tags'))})
    with open(os.path.join(DIST, 'examples.json'), 'w', encoding='utf-8') as f:
        json.dump(built, f, indent=1)
    print('built %d example(s) into %s' % (len(built), out_dir))
    if failed:
        stream = sys.stdout if skip else sys.stderr
        print('unresolved imports in %d example(s):' % len(failed), file=stream)
        if not skip:
            for n, p in failed.items():
                print('  %s: %s' % (n, ', '.join(p)), file=stream)
            sys.exit(1)
        print('(skipped; see check_imports.py for details)')


if __name__ == '__main__':
    main(sys.argv[1:])
