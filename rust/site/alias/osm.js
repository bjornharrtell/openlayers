// ol/source/OSM.js: the facade has no OSM class; it is an XYZ source with the
// OpenStreetMap url and attribution. Returns a plain facade XYZ (so
// `instanceof OSM` is not supported).
import {XYZ} from '../ol/_runtime.js';

export const ATTRIBUTION =
  '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors';

export function OSM(options = {}) {
  return new XYZ({
    url: options.url ?? 'https://tile.openstreetmap.org/{z}/{x}/{y}.png',
    maxZoom: options.maxZoom ?? 19,
    attributions: options.attributions ?? ATTRIBUTION,
  });
}
