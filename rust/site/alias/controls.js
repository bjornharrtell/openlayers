// ol/control/defaults.js: the default control set (facade classes). The
// result is an array with a Collection-like `extend`. Every `*Options`
// object is passed to the control constructor, as in OpenLayers.
import {Attribution, Rotate, Zoom} from '../ol/_runtime.js';

export function defaults(options = {}) {
  const controls = [];
  Object.defineProperty(controls, 'extend', {
    value(items) {
      for (const item of items) {
        this.push(item);
      }
      return this;
    },
    enumerable: false,
  });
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
