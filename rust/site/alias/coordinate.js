// ol/coordinate.js createStringXY: pure JS closure over the facade function.
import {coordinate_toStringXY} from '../ol/_runtime.js';

export function createStringXY(fractionDigits) {
  return function (coordinate) {
    return coordinate_toStringXY(coordinate, fractionDigits);
  };
}
