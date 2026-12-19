// ol/interaction/defaults.js: the facade `defaults` returns a plain array;
// OpenLayers returns a Collection, so `.extend([...])` is added here (it
// appends in place and returns the array, like Collection#extend).
import {defaults as facadeDefaults} from '../ol/_runtime.js';

export function defaults(options = {}) {
  const list = facadeDefaults(options);
  Object.defineProperty(list, 'extend', {
    value(items) {
      for (const item of items) {
        this.push(item);
      }
      return this;
    },
    enumerable: false,
  });
  return list;
}
