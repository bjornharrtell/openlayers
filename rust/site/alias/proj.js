// ol/proj.js: toLonLat/transform for EPSG:4326 <-> EPSG:3857 only (spherical
// Mercator, same constants as OpenLayers). Other projections throw.
const R = 6378137;
const MERC = ['EPSG:3857', 'EPSG:900913'];

export function toLonLat(c) {
  return [
    (c[0] * 180) / (Math.PI * R),
    (360 * Math.atan(Math.exp(c[1] / R))) / Math.PI - 90,
  ];
}

function fromLonLat(c) {
  const lat = Math.max(-85.0511287798, Math.min(85.0511287798, c[1]));
  return [
    (c[0] * Math.PI * R) / 180,
    R * Math.log(Math.tan((Math.PI * (lat + 90)) / 360)),
  ];
}

export function transform(coordinate, source, destination) {
  const s = String(source?.getCode?.() ?? source);
  const d = String(destination?.getCode?.() ?? destination);
  if (s === d) {
    return coordinate.slice();
  }
  if (s === 'EPSG:4326' && MERC.includes(d)) {
    return fromLonLat(coordinate);
  }
  if (MERC.includes(s) && d === 'EPSG:4326') {
    return toLonLat(coordinate);
  }
  throw new Error(`ol-rust shim: transform ${s} -> ${d} is not supported`);
}
