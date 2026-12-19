// ol/control/defaults.js: the default control set (facade classes).
import {Attribution, Rotate, Zoom} from '../ol/_runtime.js';

export function defaults(options = {}) {
  const controls = [];
  if (options.zoom !== false) {
    controls.push(new Zoom(options.zoomOptions));
  }
  if (options.rotate !== false) {
    controls.push(new Rotate(options.rotateOptions));
  }
  if (options.attribution !== false) {
    controls.push(new Attribution(options.attributionOptions));
  }
  return controls;
}
