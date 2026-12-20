// ol/proj/proj4.js `register(proj4)`: registers every definition added with
// `proj4.defs` since the last call, through the facade
// `addProj4Definition` (ol-proj / proj4rs). Extents are not part of the
// definition: examples set them afterwards with `get(code).setExtent(...)`.
// Definitions that proj4rs cannot parse (e.g. WKT) are logged and skipped.
import {proj_addProj4Definition} from '../ol/_runtime.js';

export function register(proj4) {
  const pending = proj4._pending;
  const definitions = proj4._definitions;
  if (!pending || !definitions) {
    throw new Error('register() expects the proj4 object from the "proj4" import');
  }
  for (const code of Array.from(pending)) {
    pending.delete(code);
    try {
      proj_addProj4Definition(code, definitions.get(code), {});
    } catch (e) {
      console.error('register: cannot add projection ' + code + ':', e);
    }
  }
}
