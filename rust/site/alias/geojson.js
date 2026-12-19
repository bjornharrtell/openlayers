// ol/format/GeoJSON.js: the facade parses GeoJSON itself. This object only
// carries the projections (`VectorSource({url, format})` reads
// dataProjection/featureProjection from `format`). No readFeatures/writeFeature.
export class GeoJSON {
  constructor(options = {}) {
    if (options.dataProjection !== undefined) {
      this.dataProjection = options.dataProjection;
    }
    if (options.featureProjection !== undefined) {
      this.featureProjection = options.featureProjection;
    }
  }
}
