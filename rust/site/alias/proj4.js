// Bare `proj4` import: a tiny stand-in for the proj4 library (no real proj4
// is loaded). Supported:
//   proj4.defs(code, def)             store a definition
//   proj4.defs(code)                  read it back (undefined if unknown)
//   proj4.defs([[code, def], ...])    store several
//   proj4(from, to, [x, y])           transform a coordinate
//   proj4(from, to).forward/.inverse  transformers
//   proj4(to, [x, y])                 from EPSG:4326, as in proj4
// Transforms use the facade `transform`, so codes must be registered
// (EPSG:4326/3857 built in; others after `register(proj4)`). Definitions
// are parsed by ol-proj (proj4rs) when registered, not here.
import {proj_transform} from '../ol/_runtime.js';

const definitions = new Map();
// Codes added through `defs` and not yet passed to `register`.
const pending = new Set();

function defs(code, def) {
  if (Array.isArray(code)) {
    for (const [c, d] of code) {
      defs(c, d);
    }
    return undefined;
  }
  if (def === undefined) {
    return definitions.get(code);
  }
  definitions.set(code, def);
  pending.add(code);
  return undefined;
}

function convert(from, to, coordinate) {
  const out = proj_transform(Array.from(coordinate), from, to);
  return Array.isArray(coordinate) ? out : Array.from(out);
}

function proj4(from, to, coordinate) {
  if (coordinate === undefined && (Array.isArray(to) || typeof to === 'object')) {
    // proj4(to, coord): source is WGS84.
    coordinate = to;
    to = from;
    from = 'EPSG:4326';
  }
  if (coordinate !== undefined) {
    return convert(from, to, coordinate);
  }
  return {
    forward: (c) => convert(from, to, c),
    inverse: (c) => convert(to, from, c),
  };
}

proj4.defs = defs;
// Internal: used by `register` in proj4-register.js.
proj4._definitions = definitions;
proj4._pending = pending;

export default proj4;
