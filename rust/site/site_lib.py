"""Pure helpers for the rust/site example runner (no file or network access
except `load_exports`, `scan_facade_exports`).

Node is not assumed to be installed, so the tooling is Python 3 (stdlib only).
"""
import json
import os
import re

SITE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(SITE, '..', '..'))
EXAMPLES = os.path.join(REPO, 'examples')

# ---------------------------------------------------------------- front matter


def _unquote(v):
    v = v.strip()
    if len(v) >= 2 and v[0] == v[-1] and v[0] in '"\'':
        return v[1:-1]
    if v == 'true':
        return True
    if v == 'false':
        return False
    return v


_KEY_RE = re.compile(r'^([A-Za-z_][\w-]*):\s*(.*)$')


def parse_front_matter(text):
    """Split `---` YAML-subset front matter from the body.

    Supported: `key: scalar` (optionally quoted), folded/literal block scalars
    (`>`, `|`), lists of scalars and lists of one-level maps (`- path: x`).
    Returns `(meta dict, body str)`; no front matter gives `({}, text)`.
    """
    lines = text.split('\n')
    if not lines or lines[0].strip() != '---':
        return {}, text
    end = None
    for i in range(1, len(lines)):
        if lines[i].strip() == '---':
            end = i
            break
    if end is None:
        return {}, text
    meta = {}
    block = lines[1:end]
    i = 0
    while i < len(block):
        m = _KEY_RE.match(block[i])
        i += 1
        if not m:
            continue
        key, val = m.group(1), m.group(2).strip()
        if re.match(r'^[>|][+-]?$', val):
            folded = val[0] == '>'
            chunk = []
            while i < len(block) and (block[i].startswith(' ') or block[i].strip() == ''):
                chunk.append(block[i].strip())
                i += 1
            while chunk and chunk[-1] == '':
                chunk.pop()
            if folded:
                paras, cur = [], []
                for c in chunk:
                    if c == '':
                        if cur:
                            paras.append(' '.join(cur))
                            cur = []
                    else:
                        cur.append(c)
                if cur:
                    paras.append(' '.join(cur))
                meta[key] = '\n\n'.join(paras)
            else:
                meta[key] = '\n'.join(chunk)
        elif val == '':
            items = []
            while i < len(block) and (block[i].lstrip().startswith('- ') or
                                      (block[i].startswith(' ') and items and isinstance(items[-1], dict))):
                line = block[i].strip()
                i += 1
                if line.startswith('- '):
                    line = line[2:].strip()
                    km = _KEY_RE.match(line)
                    if km and not re.match(r'^https?:', line):
                        items.append({km.group(1): _unquote(km.group(2))})
                    else:
                        items.append(_unquote(line))
                else:
                    km = _KEY_RE.match(line)
                    if km:
                        items[-1][km.group(1)] = _unquote(km.group(2))
            meta[key] = items
        else:
            meta[key] = _unquote(val)
    return meta, '\n'.join(lines[end + 1:])


def split_tags(tags):
    if not tags:
        return []
    if isinstance(tags, list):
        return [str(t).strip() for t in tags if str(t).strip()]
    return [t.strip() for t in str(tags).split(',') if t.strip()]


TEMPLATE_RE = re.compile(r'<%[=-]?.*?%>|\{\{.*?\}\}', re.S)


def find_template_tokens(html):
    """`<%= ... %>` / `{{ ... }}` placeholders left in an example's html.

    The example html files in this repo use none (the layout template is
    applied by the upstream build); anything found is reported, not expanded.
    """
    return [m.group(0) for m in TEMPLATE_RE.finditer(html)]

# --------------------------------------------------------------------- imports


def strip_comments(src):
    src = re.sub(r'/\*.*?\*/', '', src, flags=re.S)
    return re.sub(r'(?m)^\s*//.*$', '', src)


_FROM_RE = re.compile(r"""(?:^|[;\s])(?:import|export)\s+([^'";]*?)\s*from\s*['"]([^'"]+)['"]""", re.S)
_SIDE_RE = re.compile(r"""(?:^|[;\s])import\s*['"]([^'"]+)['"]""")
_DYN_RE = re.compile(r"""\bimport\s*\(\s*['"]([^'"]+)['"]\s*\)""")


def _parse_clause(clause):
    clause = re.sub(r'^type\s+', '', clause.strip())
    default, names, namespace = False, [], False
    brace = re.search(r'\{(.*?)\}', clause, re.S)
    if brace:
        for part in brace.group(1).split(','):
            part = part.strip()
            if part:
                names.append(re.split(r'\s+as\s+', part)[0].strip())
        clause = clause[:brace.start()] + clause[brace.end():]
    if re.search(r'\*\s*(as\s+\w+)?', clause):
        namespace = True
        clause = re.sub(r'\*\s*(as\s+\w+)?', '', clause)
    if re.search(r'[A-Za-z_$]', clause):
        default = True
    return default, names, namespace


def extract_imports(src):
    """List of `{spec, default, names, namespace, dynamic}` for each import."""
    src = strip_comments(src)
    out = []
    for m in _FROM_RE.finditer(src):
        d, n, ns = _parse_clause(m.group(1))
        out.append({'spec': m.group(2), 'default': d, 'names': n, 'namespace': ns, 'dynamic': False})
    for m in _SIDE_RE.finditer(src):
        out.append({'spec': m.group(1), 'default': False, 'names': [], 'namespace': False, 'dynamic': False})
    for m in _DYN_RE.finditer(src):
        out.append({'spec': m.group(1), 'default': False, 'names': [], 'namespace': True, 'dynamic': True})
    return out


# Bare specifiers served by a file in alias/ (an import-map entry each).
BARE_ALIASES = {'proj4': 'alias/proj4.js'}

_OL_SPEC_RE = re.compile(r'^(?:\.{1,2}/src/)?(ol/.*)$')


def classify_specifier(spec):
    """`(kind, module)`; kind is ol | css | local | external.

    `../src/ol/Map.js` and `ol/Map.js` both give `('ol', 'ol/Map.js')`.
    """
    m = _OL_SPEC_RE.match(spec)
    if m:
        mod = m.group(1)
        return ('css' if mod.endswith('.css') else 'ol'), mod
    if spec.startswith('.') or spec.startswith('/'):
        return 'local', spec
    return 'external', spec


def rewrite_specifier(spec):
    """Specifier written into the built example (resolved by the import map)."""
    kind, mod = classify_specifier(spec)
    if kind == 'ol':
        return mod
    if kind == 'css':
        return 'ol/_empty.js'  # ol.css is linked by the page instead
    return spec


_REWRITE_RE = re.compile(
    r"""((?:^|[;\s])(?:import|export)\s+[^'";]*?\s*from\s*|(?:^|[;\s])import\s*|\bimport\s*\(\s*)(['"])([^'"]+)\2""",
    re.S)


def rewrite_source(src, rewrite=rewrite_specifier):
    """Replace only module specifiers of import/export-from/dynamic import."""
    return _REWRITE_RE.sub(lambda m: m.group(1) + m.group(2) + rewrite(m.group(3)) + m.group(2), src)


def find_problems(imports, modules):
    """Unresolved items for parsed imports: `ol/X.js`, `ol/X.js#name`,
    `ol/X.js#default` or an external package name."""
    problems = set()
    for imp in imports:
        kind, mod = classify_specifier(imp['spec'])
        if kind == 'external' and mod in BARE_ALIASES:
            continue
        if kind in ('external', 'local'):
            problems.add(mod)
        elif kind == 'ol':
            entry = modules.get(mod)
            if entry is None:
                problems.add(mod)
                continue
            if imp['default'] and 'default' not in entry:
                problems.add(mod + '#default')
            for n in imp['names']:
                if n not in entry:
                    problems.add(mod + '#' + n)
    return sorted(problems)


def ol_modules_used(imports):
    return sorted({classify_specifier(i['spec'])[1] for i in imports
                   if classify_specifier(i['spec'])[0] == 'ol'})


_RES_RE = re.compile(r"""['"`]((?:\./)?(?:data|resources)/[^'"`$\s]+)['"`]""")


def find_resource_refs(src):
    """Paths like `data/x.json` / `resources/y.png` in string literals."""
    return sorted({m.group(1)[2:] if m.group(1).startswith('./') else m.group(1)
                   for m in _RES_RE.finditer(src)})

# ---------------------------------------------------------------- export table


def load_exports(path=None):
    with open(path or os.path.join(SITE, 'exports.json'), encoding='utf-8') as f:
        return json.load(f)


def validate_exports(table):
    """Errors (list of str) for dangling `facade:`/`alias:` references."""
    errs = []
    facade = set(table['facade'])
    for mod, entry in table['modules'].items():
        for name, ref in entry.items():
            kind, _, rest = ref.partition(':')
            if kind == 'facade':
                if rest not in facade:
                    errs.append('%s %s -> unknown facade export %s' % (mod, name, rest))
            elif kind == 'alias':
                if not re.match(r'^[\w.-]+\.js:\w+$', rest):
                    errs.append('%s %s -> bad alias reference %s' % (mod, name, ref))
            else:
                errs.append('%s %s -> bad reference %s' % (mod, name, ref))
    return errs


def scan_facade_exports(src_dir):
    """Names exported by ol-wasm: capitalised `js_name`s, macro class names,
    `<module>_<name>` helper functions, `fromLonLat` and `defaults`."""
    names = set()
    for fn in os.listdir(src_dir):
        if not fn.endswith('.rs'):
            continue
        with open(os.path.join(src_dir, fn), encoding='utf-8') as f:
            t = f.read()
        names.update(re.findall(r'js_name = ([A-Z]\w*)\)\]', t))
        names.update(re.findall(r'(?:control|interaction|edit)_class!\(\s*\w+,\s*"([A-Z]\w*)"', t))
        names.update(re.findall(r'geometry_class!\(\s*\w+,\s*\w+,\s*"([A-Z]\w*)"', t))
        names.update(re.findall(r'tile_source_class!\(\s*\w+,\s*"([A-Z]\w*)"', t))
        names.update(re.findall(r'format_class!\(\s*\w+,\s*"([A-Z]\w*)"', t))
        # helper functions are exported as <module>_<name> (helpers.rs)
        names.update(re.findall(r'js_name = ((?:math|coordinate|extent|sphere|proj|easing|condition|events|tilegrid|color|transform|format_Polyline|proj4|style|view|polygon)_\w+)\)\]', t))
        if 'js_name = fromLonLat' in t:
            names.add('fromLonLat')
        if re.search(r'pub fn defaults\(', t):
            names.add('defaults')
    return names

# ----------------------------------------------------------------- generation


def shim_source(module, entry):
    """ES module text re-exporting the facade/alias bindings for `module`."""
    d = module.count('/') - 1  # 'ol/Map.js' -> 0, 'ol/layer/Tile.js' -> 1
    runtime = ('../' * d if d else './') + '_runtime.js'
    alias_dir = '../' * (d + 1) + 'alias/'
    lines = ['// Generated by gen_shims.py from exports.json. Do not edit.',
             'import * as R from "%s";' % runtime]
    alias_files = {}
    body = []
    for name in sorted(entry):
        kind, _, rest = entry[name].partition(':')
        if kind == 'facade':
            target = 'R.' + rest
        else:
            f, _, ex = rest.partition(':')
            if f not in alias_files:
                alias_files[f] = 'A%d' % len(alias_files)
            target = '%s.%s' % (alias_files[f], ex)
        if name == 'default':
            body.append('export default %s;' % target)
        else:
            body.append('export const %s = %s;' % (name, target))
    for f, v in alias_files.items():
        lines.append('import * as %s from "%s%s";' % (v, alias_dir, f))
    return '\n'.join(lines + body) + '\n'


def runtime_source(facade):
    """The shared module: one `await init()` for the wasm package."""
    return ('// Generated by gen_shims.py. Do not edit.\n'
            '// Single initialised wasm instance shared by every shim.\n'
            'import init from "../pkg/ol_wasm.js";\n'
            'if (typeof navigator !== "undefined" && !navigator.gpu) {\n'
            '  console.error("ol-rust: WebGPU is required (navigator.gpu is missing)");\n'
            '}\n'
            'await init();\n'
            'export {%s} from "../pkg/ol_wasm.js";\n') % ', '.join(sorted(set(facade)))


def build_importmap(modules, prefix='./'):
    """Import map resolving both `ol/X.js` and `../src/ol/X.js` to the shims.

    `prefix` is the path from the page to the site root (e.g. `../../`).
    """
    imports = {}
    for mod in sorted(list(modules) + ['ol/_empty.js']):
        imports[mod] = prefix + mod
        imports['../src/' + mod] = prefix + mod
    for spec, path in BARE_ALIASES.items():
        imports[spec] = prefix + path
    return {'imports': imports}


def filter_entries(entries, query):
    """Entries whose name/title/shortdesc/tags contain every word of `query`."""
    words = query.lower().split()
    out = []
    for e in entries:
        hay = ' '.join([e['name'], e.get('title', ''), e.get('shortdesc', ''), ' '.join(e.get('tags', []))]).lower()
        if all(w in hay for w in words):
            out.append(e)
    return out
