// Replacement for test/browser/vitest.setup.js (which imports ol/console.js and
// ol/interaction/defaults.js, not provided by the facade). Registers the
// helper globals that the candidate specs use.
(function (global) {
  global.createMapDiv = function (width, height) {
    const target = document.createElement('div');
    const style = target.style;
    style.position = 'absolute';
    style.left = '-1000px';
    style.top = '-1000px';
    style.width = width + 'px';
    style.height = height + 'px';
    document.body.appendChild(target);
    return target;
  };
  global.disposeMap = function (map, target) {
    if (map && map.setTarget) map.setTarget(null);
    if (map && map.dispose) map.dispose();
    if (target && target.parentNode) target.parentNode.removeChild(target);
  };
  global.where = function () {
    return {describe: global.describe, it: global.it};
  };
  global.afterLoadText = function (path, next) {
    fetch(path).then((r) => r.text()).then(next);
  };
  global.afterLoadJson = function (path, next) {
    fetch(path).then((r) => r.json()).then(next);
  };
})(globalThis);
