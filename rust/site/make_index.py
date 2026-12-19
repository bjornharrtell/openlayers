#!/usr/bin/env python3
"""Write dist/index.html listing the examples built into dist/examples.json
(title, shortdesc, tags, filter box).  python3 make_index.py
"""
import html
import json
import os

import site_lib as L

DIST = os.path.join(L.SITE, 'dist')

TEMPLATE = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>OpenLayers examples on ol-rust</title>
<style>
body {{ font-family: sans-serif; margin: 16px; }}
li {{ margin: 6px 0; }} .tags {{ color: #666; font-size: 12px; }} .desc {{ color: #333; }}
#q {{ width: 24em; padding: 4px; }}
</style></head><body>
<h1>OpenLayers examples on the Rust/wasm facade</h1>
<p><input id="q" type="search" placeholder="filter by name, title, tag" autofocus>
<span id="count"></span></p>
<ul id="list">
{items}
</ul>
<script>
const q = document.getElementById('q'), count = document.getElementById('count');
const items = [...document.querySelectorAll('#list li')];
function apply() {{
  const words = q.value.toLowerCase().split(/\\s+/).filter(Boolean);
  let n = 0;
  for (const li of items) {{
    const show = words.every((w) => li.dataset.text.includes(w));
    li.hidden = !show;
    if (show) n++;
  }}
  count.textContent = n + ' / ' + items.length;
}}
q.addEventListener('input', apply);
apply();
</script></body></html>
"""


def render_index(entries):
    rows = []
    for e in entries:
        text = ' '.join([e['name'], e['title'], e['shortdesc'], ' '.join(e['tags'])]).lower()
        rows.append(
            '<li data-text="%s"><a href="examples/%s.html">%s</a> '
            '<span class="desc">%s</span> <span class="tags">%s</span></li>' % (
                html.escape(text, quote=True), html.escape(e['name']), html.escape(e['title']),
                html.escape(e['shortdesc']), html.escape(', '.join(e['tags']))))
    return TEMPLATE.format(items='\n'.join(rows))


def main():
    with open(os.path.join(DIST, 'examples.json'), encoding='utf-8') as f:
        entries = sorted(json.load(f), key=lambda e: e['title'].lower())
    with open(os.path.join(DIST, 'index.html'), 'w', encoding='utf-8') as f:
        f.write(render_index(entries))
    print('wrote dist/index.html with %d example(s)' % len(entries))


if __name__ == '__main__':
    main()
