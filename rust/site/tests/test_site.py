import json
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import site_lib as L  # noqa: E402
import check_imports  # noqa: E402
import make_index  # noqa: E402

FM = """---
layout: example.html
title: Accessible Map
shortdesc: Example of an accessible map.
docs: >
  First line
  continues.


  Second para.

tags: "accessibility, tabindex"
resources:
  - https://cdn.example/a.css
  - https://cdn.example/b.js
sources:
  - path: x.worker.js
---
<div id="map"></div>
"""


class FrontMatter(unittest.TestCase):
    def test_parse(self):
        meta, body = L.parse_front_matter(FM)
        self.assertEqual(meta['title'], 'Accessible Map')
        self.assertEqual(meta['tags'], 'accessibility, tabindex')
        self.assertEqual(meta['docs'], 'First line continues.\n\nSecond para.')
        self.assertEqual(meta['resources'], ['https://cdn.example/a.css', 'https://cdn.example/b.js'])
        self.assertEqual(meta['sources'], [{'path': 'x.worker.js'}])
        self.assertEqual(body.strip(), '<div id="map"></div>')

    def test_none(self):
        self.assertEqual(L.parse_front_matter('<p>x</p>'), ({}, '<p>x</p>'))

    def test_tags(self):
        self.assertEqual(L.split_tags('a, b ,,c'), ['a', 'b', 'c'])
        self.assertEqual(L.split_tags(None), [])

    def test_templates(self):
        self.assertEqual(L.find_template_tokens('a <%= x %> b {{ y }}'), ['<%= x %>', '{{ y }}'])
        self.assertEqual(L.find_template_tokens('<div id="map"></div>'), [])


MODS = {'ol/Map.js': {'default': 'facade:Map'},
        'ol/proj.js': {'fromLonLat': 'facade:fromLonLat'}}


class Imports(unittest.TestCase):
    SRC = """
import Map from '../src/ol/Map.js';
import {fromLonLat, toLonLat as t} from 'ol/proj.js';
import 'ol/ol.css';
// import Fake from 'ol/Fake.js';
import proj4 from 'proj4';
import Draw, {createBox} from '../src/ol/interaction/Draw.js';
const x = await import('../src/ol/View.js');
"""

    def test_extract(self):
        imps = L.extract_imports(self.SRC)
        specs = sorted(i['spec'] for i in imps)
        self.assertEqual(specs, ['../src/ol/Map.js', '../src/ol/View.js', '../src/ol/interaction/Draw.js',
                                 'ol/ol.css', 'ol/proj.js', 'proj4'])
        proj = [i for i in imps if i['spec'] == 'ol/proj.js'][0]
        self.assertEqual(proj['names'], ['fromLonLat', 'toLonLat'])
        draw = [i for i in imps if i['spec'].endswith('Draw.js')][0]
        self.assertTrue(draw['default'])
        self.assertEqual(draw['names'], ['createBox'])

    def test_classify(self):
        self.assertEqual(L.classify_specifier('../src/ol/Map.js'), ('ol', 'ol/Map.js'))
        self.assertEqual(L.classify_specifier('ol/Map.js'), ('ol', 'ol/Map.js'))
        self.assertEqual(L.classify_specifier('ol/ol.css'), ('css', 'ol/ol.css'))
        self.assertEqual(L.classify_specifier('proj4')[0], 'external')
        self.assertEqual(L.classify_specifier('./helper.js')[0], 'local')

    def test_rewrite_only_specifiers(self):
        out = L.rewrite_source(self.SRC)
        self.assertIn("from 'ol/Map.js'", out)
        self.assertIn("import('ol/View.js')", out)
        self.assertIn("import 'ol/_empty.js'", out)
        self.assertIn("from 'proj4'", out)
        self.assertIn('// import Fake from', out)
        self.assertNotIn('../src/', out.replace('// import Fake', ''))
        self.assertEqual(L.rewrite_source("const s = '../src/ol/Map.js';"), "const s = '../src/ol/Map.js';")

    def test_problems(self):
        probs = L.find_problems(L.extract_imports(self.SRC), MODS)
        self.assertEqual(probs, ['ol/View.js', 'ol/interaction/Draw.js', 'ol/proj.js#toLonLat'])
        self.assertEqual(L.find_problems(L.extract_imports("import Map from 'ol/Map.js';"), MODS), [])
        self.assertEqual(L.find_problems(L.extract_imports("import {Map} from 'ol/Map.js';"), MODS), ['ol/Map.js#Map'])

    def test_resources(self):
        self.assertEqual(L.find_resource_refs("fetch('data/a.json'); x('./resources/b.png')"),
                         ['data/a.json', 'resources/b.png'])


class Shims(unittest.TestCase):
    def test_table_valid(self):
        t = L.load_exports()
        self.assertEqual(L.validate_exports(t), [])
        for mod in ('ol/Map.js', 'ol/View.js', 'ol/layer/Tile.js', 'ol/source/OSM.js', 'ol/proj.js'):
            self.assertIn(mod, t['modules'])

    def test_facade_in_sources(self):
        t = L.load_exports()
        scanned = L.scan_facade_exports(os.path.join(L.REPO, 'rust', 'crates', 'ol-wasm', 'src'))
        self.assertEqual(sorted(set(t['facade']) - scanned), [])

    def test_shim_source(self):
        s = L.shim_source('ol/layer/Tile.js', {'default': 'facade:TileLayer'})
        self.assertIn('from "../_runtime.js"', s)
        self.assertIn('export default R.TileLayer;', s)
        s = L.shim_source('ol/proj.js', {'fromLonLat': 'facade:fromLonLat', 'toLonLat': 'alias:proj.js:toLonLat'})
        self.assertIn('from "./_runtime.js"', s)
        self.assertIn('from "../alias/proj.js"', s)
        self.assertIn('export const toLonLat = A0.toLonLat;', s)

    def test_bare_alias(self):
        # `proj4` resolves through the import map and is not a problem.
        src = "import proj4 from 'proj4';\nimport {register} from 'ol/proj/proj4.js';\nimport x from 'other';"
        mods = {'ol/proj/proj4.js': {'register': 'alias:proj4-register.js:register'}}
        self.assertEqual(L.find_problems(L.extract_imports(src), mods), ['other'])
        im = L.build_importmap(mods, '../../')['imports']
        self.assertEqual(im['proj4'], '../../alias/proj4.js')
        self.assertEqual(L.rewrite_specifier('proj4'), 'proj4')
        t = L.load_exports()
        self.assertEqual(t['modules']['ol/proj/proj4.js'], {'register': 'alias:proj4-register.js:register'})
        for f in L.BARE_ALIASES.values():
            self.assertTrue(os.path.exists(os.path.join(L.SITE, f)))
        s = L.shim_source('ol/proj/proj4.js', mods['ol/proj/proj4.js'])
        self.assertIn('from "../../alias/proj4-register.js"', s)
        self.assertIn('export const register = A0.register;', s)

    def test_runtime_single_init(self):
        s = L.runtime_source(['Map', 'View'])
        self.assertEqual(s.count('await init()'), 1)

    def test_importmap(self):
        im = L.build_importmap(MODS, '../../')['imports']
        self.assertEqual(im['ol/Map.js'], '../../ol/Map.js')
        self.assertEqual(im['../src/ol/Map.js'], '../../ol/Map.js')
        self.assertIn('ol/_empty.js', im)


class Report(unittest.TestCase):
    def test_report(self):
        rep = check_imports.build_report({
            'a': "import Map from 'ol/Map.js';",
            'b': "import Map from 'ol/Map.js';\nimport X from 'ol/X.js';"}, MODS)
        self.assertEqual((rep['total'], rep['mappable']), (2, 1))
        self.assertEqual(rep['missing'], {'ol/X.js': ['b']})
        json.dumps(rep)


class Index(unittest.TestCase):
    E = [{'name': 'a', 'title': 'Alpha', 'shortdesc': 'maps', 'tags': ['osm', 'x']},
         {'name': 'b', 'title': 'Beta <b>', 'shortdesc': '', 'tags': []}]

    def test_filter(self):
        self.assertEqual([e['name'] for e in L.filter_entries(self.E, 'OSM maps')], ['a'])
        self.assertEqual(len(L.filter_entries(self.E, '')), 2)

    def test_render_escapes(self):
        h = make_index.render_index(self.E)
        self.assertIn('examples/a.html', h)
        self.assertIn('Beta &lt;b&gt;', h)


if __name__ == '__main__':
    unittest.main()
