// ol/events/condition.js: predicates on the facade event objects (`{type,
// originalEvent: {shiftKey, ...}}`), evaluated natively by condition_eval.
// Each function carries `_condName`, so Select/Draw/Modify/Translate use the
// native condition instead of calling back into JS.
import {condition_eval} from '../ol/_runtime.js';

function make(name) {
  const f = (event) => condition_eval(name, event);
  Object.defineProperty(f, '_condName', {value: name});
  Object.defineProperty(f, 'name', {value: name});
  return f;
}

export const always = make('always');
export const never = make('never');
export const click = make('click');
export const singleClick = make('singleClick');
export const doubleClick = make('doubleClick');
export const pointerMove = make('pointerMove');
export const noModifierKeys = make('noModifierKeys');
export const altKeyOnly = make('altKeyOnly');
export const altShiftKeysOnly = make('altShiftKeysOnly');
export const shiftKeyOnly = make('shiftKeyOnly');
export const platformModifierKeyOnly = make('platformModifierKeyOnly');
export const platformModifierKey = make('platformModifierKey');
export const mouseOnly = make('mouseOnly');
export const touchOnly = make('touchOnly');
export const penOnly = make('penOnly');
export const primaryAction = make('primaryAction');
export const mouseActionButton = make('mouseActionButton');
export const targetNotEditable = make('targetNotEditable');

// `all(...conditions)`: true when every condition is true.
export function all(...conditions) {
  return (event) => conditions.every((cond) => cond(event));
}
