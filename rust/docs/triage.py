#!/usr/bin/env python3
"""Triage of examples/*.html + examples/*.js for the Rust/wasm facade.

Usage (from the repository root):
    python3 rust/docs/triage.py            # writes rust/docs/examples-triage.json
    python3 rust/docs/triage.py --check    # exits 1 if the JSON is out of date

The classification is regex based (imports plus API usage), then manual
OVERRIDES below are applied. The facade capability model (what exists) is
GAPS/DETECT below; it was read from the PORT_STATUS.md files of the rust crates
at the time of writing. Output is deterministic.
"""
import json
import os
import re
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
EX = os.path.join(ROOT, 'examples')
OUT = os.path.join(HERE, 'examples-triage.json')
MD = os.path.join(HERE, 'EXAMPLES_PORT.md')

# --------------------------------------------------------------------------
# Missing-feature catalogue. size: small (days), medium, big (weeks),
# oos (out of scope per docs/RUST_PORT.md decisions or the architecture).
# Each: id -> (size, description)
# --------------------------------------------------------------------------
GAPS = {
    # sources / layers
    'osm-source': ('small', 'OSM source (XYZ preset with OSM url and attribution)'),
    'imagetile-source': ('small', 'ImageTile source (XYZ-like: url template, tileSize, attributions)'),
    'stadia-source': ('small', 'StadiaMaps source (XYZ preset)'),
    'xyz-options': ('small', 'XYZ tilePixelRatio (stored only: no hidpi tiles). tileSize, tileGrid, minZoom/maxZoom, wrapX are done'),
    'tilejson-source': ('small', 'TileJSON source: done (url fetch or inline tileJSON; see PORT_STATUS); UTFGrid grids and document bounds are ignored'),
    'tiledebug-source': ('small', 'TileDebug source'),
    'cartodb-source': ('small', 'CartoDB source (XYZ-like with map config request)'),
    'wms-tile-source': ('medium', 'TileWMS source (BBOX request, tile grid, projection)'),
    'wmts-source': ('big', 'WMTS source + WMTS tile grid (and capabilities parsing)'),
    'image-layer': ('big', 'Image layer and image sources (ImageWMS, ImageStatic, ...)'),
    'arcgis-source': ('medium', 'ArcGIS REST sources (tile and image)'),
    'ogc-api-sources': ('medium', 'OGC API sources (OGCMapTile, OGCVectorTile, OGCMap)'),
    'zoomify-source': ('medium', 'Zoomify/IIIF tile sources (custom tile grids)'),
    'utfgrid-source': ('medium', 'UTFGrid source'),
    'vectortile-layer': ('big', 'VectorTile layer + source (MVT render path)'),
    'heatmap-layer': ('big', 'Heatmap layer (deferred in RUST_PORT.md)'),
    'cluster-source': ('medium', 'Cluster source'),
    'graticule-layer': ('medium', 'Graticule layer'),
    'vectorimage-layer': ('small', 'VectorImage layer'),
    'layer-group': ('small', 'LayerGroup'),
    'custom-layer': ('big', 'Custom Layer with render function / custom canvas layer'),
    'multi-tile-layers': ('medium', 'More than one tile layer drawn at once (facade draws one)'),
    'raster-source': ('big', 'Raster source (per-pixel operations on tiles)'),
    'tile-load-fn': ('medium', 'tileLoadFunction / tileUrlFunction / imageLoadFunction'),
    'source-load-events': ('small', 'Source load events (tileloadstart/end/error, imageload*, loadstart/end)'),
    'layer-events': ('small', 'Layer/source events beyond the facade set (change:*, prerender on layers handled separately)'),
    'bbox-loader': ('medium', 'Vector loading strategies and async loader (bbox)'),
    # formats
    'geojson-format': ('small', 'GeoJSON format class (done in the facade; kept for reference)'),
    'wkt-format': ('small', 'WKT format class'),
    'mvt-format': ('small', 'MVT format class exposed to JS'),
    'kml-format': ('big', 'KML format (styles, icons, extended data)'),
    'gpx-format': ('medium', 'GPX format'),
    'topojson-format': ('medium', 'TopoJSON format'),
    'polyline-format': ('small', 'Polyline format'),
    'wkb-format': ('small', 'WKB format'),
    'gml-wfs-format': ('big', 'WFS/GML formats (XML, deferred)'),
    # styles / geometry
    'text-style': ('big', 'Text style (cosmic-text/glyph stack, placement, line labels)'),
    'icon-style': ('medium', 'Icon style (image load, anchor, scale, rotation, color)'),
    'declutter': ('big', 'Declutter (needs Text/Icon bounding boxes)'),
    'fill-pattern': ('medium', 'Fill/stroke CanvasPattern or CanvasGradient'),
    'style-geometry': ('small', 'Style geometry option / renderer function'),
    'circle-geom': ('small', 'Circle geometry'),
    'geomcollection': ('small', 'GeometryCollection / LinearRing in facade'),
    'geom-methods': ('small', 'Geometry methods in facade (getClosestPoint, getLength, transform, clone, simplify, ...)'),
    'view-fit-geometry': ('small', 'View.fit with a geometry argument'),
    # projections
    'view-projection': ('big', 'View projection other than EPSG:3857 (done: View projection option, grids, controls; see PORT_STATUS Phase 6 step 5); layers in another projection than the view are not reprojected'),
    'reprojection': ('medium', 'Tile/image sources whose projection differs from the view projection need reprojection, which is not supported (layer-add/render error); sources in the view projection work'),
    'proj4-register': ('small', 'ol/proj/proj4 fromProjectionCode() (EPSG lookup over the network) is not available; proj4.defs + register(proj4) work through the site alias shim (see PORT_STATUS)'),
    'projection-class': ('small', 'ol/proj/Projection constructor (custom projection objects with extent/units); use addProj4Definition or get()'),
    'use-geographic': ('medium', 'useGeographic / user projection (done at the facade boundary: see PORT_STATUS)'),
    'helper-modules': ('small', 'Helper modules still missing in the facade: ol/Collection, ol/color, ol/transform, ol/proj user-projection and getTransform helpers (proj, extent, coordinate, sphere, math, easing, events/condition, unByKey are done)'),
    'flat-style': ('small', 'Flat style keys the port ignores: fill-pattern/stroke-pattern, stroke-offset, circle/shape opacity/scale/displacement/rotation, text-justify/repeat/keep-upright, declutter-mode (see ol-wasm PORT_STATUS, flat styles)'),
    'layer-options': ('small', 'Layer options: background, minResolution/maxResolution, minZoom/maxZoom, extent, preload, className'),
    'easing-fn': ('small', 'animate easing as function / easing module'),
    # interactions
    'dragbox': ('medium', 'DragBox interaction'),
    'dragandrop': ('medium', 'DragAndDrop interaction (needs formats)'),
    'link-interaction': ('medium', 'Link interaction (URL state)'),
    'extent-interaction': ('medium', 'Extent interaction'),
    'dragrotatezoom': ('small', 'DragRotateAndZoom / DblClickDragZoom interactions'),
    'draw-options': ('small', 'Draw geometryFunction / trace / features option'),
    'map-events': ('small', 'Map events beyond the facade set (singleclick, dblclick, pointerdrag, rendercomplete)'),
    # controls
    'control-defaults': ('small', 'Control base class with a custom element (defaults()/extend are done)'),
    'zoomslider': ('small', 'ZoomSlider control'),
    'overviewmap': ('medium', 'OverviewMap control'),
    'zoomtoextent': ('small', 'ZoomToExtent control'),
    'geolocation': ('medium', 'Geolocation'),
    'overlay-extra': ('small', 'Overlay extras (getOverlayById, stopEvent, insertFirst) / map.getOverlays'),
    # rendering hooks
    'render-hooks': ('big', 'Canvas render hooks (layer prerender/postrender context, getVectorContext, toContext, getRenderPixel)'),
    'map-export': ('medium', 'Map canvas export (toDataURL / rendercomplete / print)'),
    # oos
    'subclassing': ('oos', 'JS subclassing of core classes (dropped, decision 2)'),
    'geotiff': ('oos', 'GeoTIFF/COG/DataTile/GeoZarr (dropped, decision 5)'),
    'webgl': ('oos', 'WebGL custom shaders, WebGLTile styles, WebGLVector/Points, Flow'),
    'niche-format': ('oos', 'IGC, OSMXML, EsriJSON, WMS/WMTS capabilities, WFS filters (dropped, decision 5)'),
    'style-integration': ('oos', 'ol-mapbox-style / ol-stac / pmtiles / style-integration packages (dropped, decision 5)'),
    'offscreen': ('oos', 'OffscreenCanvas / worker rendering (no Canvas2D)'),
    'external-geometry-lib': ('medium', 'jsts/turf/d3 geometry interop with facade geometry objects'),
    'google-source': ('oos', 'Google Maps tile API source (proprietary session API)'),
    'sentinel-source': ('oos', 'SentinelHub source (needs GeoTIFF/DataTile)'),
}

# --------------------------------------------------------------------------
# Detectors: (category, label, regex over the .js source, gap id or None)
# gap None = the facade has it (or it is plain JS/DOM).
# --------------------------------------------------------------------------
def imp(path):
    return r"from '\.\./src/ol/" + path + r"\.js'"

DETECT = [
    # layers
    ('layer', 'TileLayer', imp('layer/Tile'), None),
    ('layer', 'VectorLayer', imp('layer/Vector'), None),
    ('layer', 'WebGLTileLayer', imp('layer/WebGLTile'), None),  # refined below
    ('layer', 'ImageLayer', imp('layer/Image'), None),
    ('layer', 'VectorTileLayer', imp('layer/VectorTile'), None),
    ('layer', 'HeatmapLayer', imp('layer/Heatmap'), 'heatmap-layer'),
    ('layer', 'Graticule', imp('layer/Graticule'), 'graticule-layer'),
    ('layer', 'VectorImageLayer', imp('layer/VectorImage'), 'vectorimage-layer'),
    ('layer', 'LayerGroup', imp('layer/Group'), 'layer-group'),
    ('layer', 'Layer (custom)', imp('layer/Layer'), 'custom-layer'),
    ('layer', 'WebGLVectorLayer', imp('layer/WebGLVector'), 'webgl'),
    ('layer', 'WebGLVectorTileLayer', imp('layer/WebGLVectorTile'), 'webgl'),
    ('layer', 'FlowLayer', imp('layer/Flow'), 'webgl'),
    # sources
    ('source', 'OSM', imp('source/OSM'), None),
    ('source', 'XYZ', imp('source/XYZ'), None),
    ('source', 'ImageTile', imp('source/ImageTile'), None),
    ('source', 'StadiaMaps', imp('source/StadiaMaps'), None),
    ('source', 'VectorSource', imp('source/Vector'), None),
    ('source', 'TileWMS', imp('source/TileWMS'), None),
    ('source', 'WMTS', imp('source/WMTS'), 'wmts-source'),
    ('source', 'TileJSON', imp('source/TileJSON'), None),
    ('source', 'TileDebug', imp('source/TileDebug'), 'tiledebug-source'),
    ('source', 'CartoDB', imp('source/CartoDB'), 'cartodb-source'),
    ('source', 'VectorTileSource', imp('source/VectorTile'), None),
    ('source', 'Cluster', imp('source/Cluster'), 'cluster-source'),
    ('source', 'Raster', imp('source/Raster'), 'raster-source'),
    ('source', 'ImageWMS/ImageStatic', r"from '\.\./src/ol/source/(ImageWMS|ImageStatic)\.js'", None),
    ('source', 'ImageArcGIS/ImageMapGuide/Image base',
     r"from '\.\./src/ol/source/(ImageArcGISRest|ImageMapGuide|Image)\.js'", 'arcgis-source'),
    ('source', 'TileArcGISRest', imp('source/TileArcGISRest'), 'arcgis-source'),
    ('source', 'OGC API', r"from '\.\./src/ol/source/(OGCMapTile|OGCVectorTile|OGCMap)\.js'", 'ogc-api-sources'),
    ('source', 'Zoomify/IIIF', r"from '\.\./src/ol/source/(Zoomify|IIIF)\.js'", 'zoomify-source'),
    ('source', 'UTFGrid', imp('source/UTFGrid'), 'utfgrid-source'),
    ('source', 'GeoTIFF/DataTile/GeoZarr', r"from '\.\./src/ol/source/(GeoTIFF|DataTile|GeoZarr)\.js'", 'geotiff'),
    ('source', 'SentinelHub', imp('source/SentinelHub'), 'sentinel-source'),
    ('source', 'Google', imp('source/Google'), 'google-source'),
    ('source', 'TileImage/mapserver/wms helper', r"from '\.\./src/ol/source/(TileImage|mapserver|wms)\.js'", 'xyz-options'),
    ('source', 'TileWMS helper source/wms', imp('source/wms'), None),
    # formats
    ('format', 'GeoJSON', imp('format/GeoJSON'), None),
    ('format', 'KML', imp('format/KML'), None),
    ('format', 'GPX', imp('format/GPX'), None),
    ('format', 'TopoJSON', imp('format/TopoJSON'), None),
    ('format', 'WKT', imp('format/WKT'), None),
    ('format', 'WKB', imp('format/WKB'), None),
    ('format', 'Polyline', imp('format/Polyline'), None),
    ('format', 'MVT', imp('format/MVT'), None),
    ('format', 'IGC/OSMXML/EsriJSON', r"from '\.\./src/ol/format/(IGC|OSMXML|EsriJSON)\.js'", 'niche-format'),
    ('format', 'WFS/filter', r"from '\.\./src/ol/format/(WFS|filter)\.js'", 'niche-format'),
    ('format', 'Capabilities/GetFeatureInfo/IIIFInfo', r"from '\.\./src/ol/format/(WMTSCapabilities|WMSCapabilities|WMSGetFeatureInfo|IIIFInfo)\.js'", 'niche-format'),
    ('format', 'loadingstrategy', imp('loadingstrategy'), 'bbox-loader'),
    # styles / geometry
    ('style', 'Style', imp('style/Style'), None),
    ('style', 'Fill', imp('style/Fill'), None),
    ('style', 'Stroke', imp('style/Stroke'), None),
    ('style', 'Circle', imp('style/Circle'), None),
    ('style', 'RegularShape', imp('style/RegularShape'), None),
    ('style', 'Text', imp('style/Text'), None),
    ('style', 'Icon', imp('style/Icon'), None),
    ('style', 'flat style objects', r"['\"](fill-pattern|stroke-pattern|stroke-offset|circle-(opacity|scale|displacement|rotation|rotate-with-view)|shape-(opacity|scale|displacement|rotate-with-view)|text-(justify|repeat|keep-upright)|[a-z]+-declutter-mode)[a-z-]*['\"]\s*:", 'flat-style'),
    ('layer', 'layer options', r"\b(background|minResolution|maxResolution|preload)\s*:|new \w*Layer\(\{[^}]*\b(minZoom|maxZoom|extent)\s*:", 'layer-options'),
    ('style', 'declutter', r"\bdeclutter\b", 'declutter'),
    ('style', 'canvas pattern/gradient', r"createPattern|createLinearGradient|createRadialGradient|CanvasGradient", 'fill-pattern'),
    ('style', 'style geometry/renderer option', r"new Style\(\{[^}]*(geometry|renderer)\s*:", 'style-geometry'),
    ('geometry', 'Point', imp('geom/Point'), None),
    ('geometry', 'LineString', imp('geom/LineString'), None),
    ('geometry', 'Polygon', imp('geom/Polygon'), None),
    ('geometry', 'MultiPoint', imp('geom/MultiPoint'), None),
    ('geometry', 'MultiLineString', imp('geom/MultiLineString'), None),
    ('geometry', 'MultiPolygon', imp('geom/MultiPolygon'), None),
    ('geometry', 'Circle geometry', imp('geom/Circle'), None),
    ('geometry', 'GeometryCollection/LinearRing', r"from '\.\./src/ol/geom/(GeometryCollection|LinearRing)\.js'", 'geomcollection'),
    ('geometry', 'geometry methods', r"\.(getCoordinateAt|containsXY|containsCoordinate|getInteriorPoint|appendCoordinate|getFlatCoordinates|getLinearRing|getPolygons|getLineString)\(", 'geom-methods'),
    ('view', 'fit(geometry)', r"\.fit\(\s*[\w.]*(Geometry|geometry|polygon|line|point|circle|feature)\b", 'view-fit-geometry'),
    ('view', 'View options extent/resolutions/enableRotation',
     r"new View\(\{(?:(?!\}\)).)*?\b(extent|resolutions|enableRotation|showFullExtent|smoothExtentConstraint|constrainRotation|multiWorld)\s*:", None),
    ('view', 'easing', imp('easing') + r"|easing\s*:", None),
    # projections
    ('projection', 'proj4 register', r"from 'proj4'|proj/proj4\.js", None),
    ('projection', 'fromProjectionCode', r"fromProjectionCode", 'proj4-register'),
    ('projection', 'Projection class', imp('proj/Projection'), 'projection-class'),
    ('projection', 'View projection option', r"new View\(\{(?:(?!\}\)).)*?\bprojection\s*:", None),
    ('projection', 'useGeographic', r"useGeographic", None),
    ('projection', 'layer source projection (needs reprojection unless equal to the view)',
     r"new (?:XYZ|TileImage|TileWMS|WMTS|TileArcGISRest|OSM)\(\{[^}]*\bprojection\s*:", 'reprojection'),
    ('projection', 'proj helpers',
     r"import \{[^}]*\b(getTransform|getUserProjection|toUserCoordinate|fromUserCoordinate|toUserExtent|fromUserExtent|clearAllProjections|addCoordinateTransforms|createProjection)\b[^}]*\} from '\.\./src/ol/proj\.js'", 'helper-modules'),
    ('projection', 'fromLonLat', r"\bfromLonLat\b", None),
    ('misc', 'extent helpers', imp('extent'), None),
    ('misc', 'coordinate/sphere/math/color/transform helpers',
     r"from '\.\./src/ol/(color|transform)\.js'", 'helper-modules'),
    ('misc', 'Collection/Observable', r"from '\.\./src/ol/Collection\.js'", 'helper-modules'),
    # interactions
    ('interaction', 'Select', imp('interaction/Select'), None),
    ('interaction', 'Draw', imp('interaction/Draw'), None),
    ('interaction', 'Modify', imp('interaction/Modify'), None),
    ('interaction', 'Snap', imp('interaction/Snap'), None),
    ('interaction', 'Translate', imp('interaction/Translate'), None),
    ('interaction', 'defaults', imp('interaction/defaults'), None),
    ('interaction', 'DragPan/MouseWheelZoom', r"from '\.\./src/ol/interaction/(DragPan|MouseWheelZoom)\.js'", None),
    ('interaction', 'DragBox', imp('interaction/DragBox'), 'dragbox'),
    ('interaction', 'DragAndDrop', imp('interaction/DragAndDrop'), 'dragandrop'),
    ('interaction', 'Link', imp('interaction/Link'), 'link-interaction'),
    ('interaction', 'Extent', imp('interaction/Extent'), 'extent-interaction'),
    ('interaction', 'DragRotateAndZoom/DblClickDragZoom', r"from '\.\./src/ol/interaction/(DragRotateAndZoom|DblClickDragZoom)\.js'", 'dragrotatezoom'),
    ('interaction', 'conditions', imp('events/condition'), None),
    ('interaction', 'Draw geometryFunction/trace/features', r"\b(geometryFunction|trace|segmenters)\s*:|\.(getTraceTarget|setTrace)", 'draw-options'),
    ('event', 'map events beyond facade set',
     r"\.(on|once)\(\s*'(change:size|change:center|change:resolution|change:view|change:layergroup)'", 'map-events'),
    ('event', 'source load events (tile/image: done; features*: not)', r"'(featuresloadend|featuresloadstart|featuresloaderror)'", 'source-load-events'),
    ('event', 'tileLoadFunction etc (tileUrlFunction exists for WMS and vector tiles only)', r"\b(tileLoadFunction|imageLoadFunction|setTileLoadFunction)\b", 'tile-load-fn'),
    # controls
    ('control', 'control defaults', imp('control/defaults'), None),
    ('control', 'Control base', imp('control/Control'), 'control-defaults'),
    ('control', 'ScaleLine', imp('control/ScaleLine'), None),
    ('control', 'MousePosition', imp('control/MousePosition'), None),
    ('control', 'FullScreen', imp('control/FullScreen'), None),
    ('control', 'Attribution', imp('control/Attribution'), None),
    ('control', 'ZoomSlider', imp('control/ZoomSlider'), 'zoomslider'),
    ('control', 'OverviewMap', imp('control/OverviewMap'), 'overviewmap'),
    ('control', 'ZoomToExtent', imp('control/ZoomToExtent'), None),
    ('control', 'Overlay', imp('Overlay'), None),
    ('control', 'Overlay extras', r"getOverlayById|stopEvent|insertFirst", 'overlay-extra'),
    ('misc', 'Geolocation', imp('Geolocation'), 'geolocation'),
    # rendering hooks
    ('render', 'ol/render hooks', imp('render'), 'render-hooks'),
    ('render', 'layer prerender/postrender canvas', r"event\.context|getRenderPixel|getVectorContext|\.on\(\s*'(pre|post)render'[^)]*\)\s*(?=[\s\S]{0,0})", None),
    ('render', 'map export', r"toDataURL|toBlob|html2canvas|jspdf|jsPDF", 'map-export'),
    ('render', 'offscreen/worker', r"OffscreenCanvas|new Worker", 'offscreen'),
    ('webgl', 'WebGL API', r"webgl|WebGL", None),  # refined in code
    ('external', 'ol-mapbox-style', r"from 'ol-mapbox-style'", 'style-integration'),
    ('external', 'ol-stac', r"from 'ol-stac'", 'style-integration'),
    ('external', 'pmtiles', r"from 'pmtiles'", 'style-integration'),
    ('external', 'geotiff', r"from 'geotiff'|from '@planet/ol-numpytiles'|from 'colormap'", 'geotiff'),
    ('external', 'geojson-vt', r"from 'geojson-vt'", 'tile-load-fn'),
    ('external', 'jsts', r"from 'jsts/", 'external-geometry-lib'),
    ('external', 'turf', r"from '@turf/", None),
    ('external', 'd3', r"from 'd3[-'][^']*'|from 'd3'", None),
    ('external', 'topojson-client', r"from 'topojson-client'", None),
    ('external', 'proj4', r"from 'proj4'", None),
    ('external', 'other (jspdf, fflate, codemirror, chroma, ...)', r"from '(jspdf|html2canvas|fflate|codemirror|@codemirror/[^']+|chroma-js|monotone-chain-convex-hull|chaikin-smooth)'", None),
]

SUBCLASS = re.compile(r"class\s+\w+\s+extends\s+(Control|Interaction|PointerInteraction|Pointer|Layer|Source|VectorSource|Overlay|Polygon|Point|LineString|Image|Tile|TileLayer|VectorLayer|ImageLayer|Observable)\b")
DOM = [
    ('fetch', r"\bfetch\("), ('XMLHttpRequest', r"XMLHttpRequest"),
    ('FileReader/File API', r"FileReader|\.files\b"), ('canvas 2d', r"getContext\(|createElement\('canvas'\)"),
    ('Image()', r"new Image\("), ('requestAnimationFrame', r"requestAnimationFrame"),
    ('setTimeout/Interval', r"setTimeout|setInterval"), ('Worker', r"new Worker"),
    ('location/history', r"window\.location|history\.|URLSearchParams|location\.hash"),
    ('geolocation/navigator', r"navigator\."), ('localStorage', r"localStorage|sessionStorage"),
    ('DOM events', r"addEventListener|\.onclick|\.onchange|\.oninput|\.onkeydown|\.onmouse|\.onpointer"),
    ('DOM elements', r"getElementById|querySelector|createElement"),
    ('Blob/URL', r"new Blob|URL\.createObjectURL|new URL\("), ('Promise/async', r"\basync\b|\.then\(|await "),
    ('fullscreen', r"requestFullscreen|fullscreen"),
]

# Manual overrides after reading examples. name -> dict(status=..., add=[gap ids],
# remove=[gap ids], note=str). Applied after the automatic result.
OVERRIDES = {
    'webgl-tiles': dict(note='Uses WebGLTile layer with a plain ImageTile source and no style: treated as a normal tile layer. Check: the page title says WebGL, so the rendering parity test is meaningless; port as a plain tile example or drop.'),
    'index': dict(note='The examples index page, not an example. Uses jugl templates; not portable as is, rebuild with the site step.', effort=2),
    'modify-test': dict(note='320 lines test page with many view options; verify which Modify options it uses before porting.', effort=3),
    'wind-arrows': dict(note='Uses RegularShape with rotation per feature and a fetch; confirm RegularShape rotation in style function is applied (facade lists rotation).'),
}

CORE_NOTE = ('Runtime caveat: nothing in the facade has been run in a browser '
             '(see ol-wasm/PORT_STATUS.md); `ready` means features exist on paper.')


def read(p):
    with open(p, encoding='utf-8') as f:
        return f.read()


def front(html):
    m = re.match(r'---\n(.*?)\n---', html, re.S)
    fm = m.group(1) if m else ''
    def g(k):
        mm = re.search(r'^' + k + r':\s*(.*)$', fm, re.M)
        return mm.group(1).strip().strip('"') if mm else ''
    return g('title'), g('shortdesc'), [t.strip() for t in g('tags').split(',') if t.strip()]


def strip_comments(s):
    s = re.sub(r'/\*.*?\*/', '', s, flags=re.S)
    return re.sub(r'(?m)^\s*//.*$', '', s)


def classify(name):
    js = strip_comments(read(os.path.join(EX, name + '.js')))
    html = read(os.path.join(EX, name + '.html'))
    title, desc, tags = front(html)
    loc = len([l for l in js.split('\n') if l.strip()])
    feats = defaultdict(list)
    gaps = {}
    def add_gap(g, why):
        gaps.setdefault(g, [])
        if why not in gaps[g]:
            gaps[g].append(why)
    for cat, label, rx, gap in DETECT:
        if label in ('WebGLTileLayer', 'WebGL API', 'layer prerender/postrender canvas'):
            continue
        if re.search(rx, js, re.S):
            feats[cat].append(label)
            if gap:
                add_gap(gap, label)
    # WebGL tile layer: plain tile layer unless styled
    if re.search(imp('layer/WebGLTile'), js):
        styled = re.search(r"\bstyle\s*:|variables|setStyle\(|\['(band|array|interpolate|case|color|palette|\*|\+|-|/|==|>|<)'", js)
        if styled or 'GeoTIFF' in js or 'DataTile' in js:
            feats['layer'].append('WebGLTileLayer (styled/expressions)')
            add_gap('webgl', 'WebGLTileLayer with style/variables')
        else:
            feats['layer'].append('WebGLTileLayer (used as plain tile layer)')
    if re.search(r"WebGLPoints|webgl/|ol/webgl|WebGLVector|WebGLRenderTarget|\bgl\.", js):
        feats['webgl'].append('WebGL API/shaders')
        add_gap('webgl', 'WebGL API/shaders')
    # canvas render hooks on layers
    if re.search(r"event\.context|getRenderPixel|getVectorContext|toContext", js) or \
            re.search(r"(layer|Layer|vector|osm|imagery|base|\w+)\.on\(\s*'(prerender|postrender|precompose|postcompose)'", js) and \
            re.search(r"\.on\(\s*'(prerender|postrender)'[\s\S]{0,200}(context|ctx)", js):
        feats['render'].append('canvas prerender/postrender hook')
        add_gap('render-hooks', 'canvas prerender/postrender hook')
    # subclassing
    m = SUBCLASS.search(js)
    if m:
        feats['misc'].append('subclasses ' + m.group(1))
        add_gap('subclassing', 'extends ' + m.group(1))
    # d3 custom layer / external geometry
    # multiple tile layers
    names = set()
    for m in re.finditer(r"import (\w+) from '\.\./src/ol/layer/(Tile|WebGLTile)\.js'", js):
        names.add(m.group(1))
    ntile = sum(len(re.findall(r"new " + n + r"\(", js)) for n in names)
    if ntile >= 2 or (names and re.search(r"\.map\([^)]*=>\s*(\{[\s\S]{0,200})?new (" + '|'.join(names) + r")\(", js)):
        # Multiple tile layers are drawn since phase 6 step 4 (ol-web per-layer
        # tile model); recorded as a feature, no longer a gap.
        feats['layer'].append('multiple tile layers (%d `new` sites)' % ntile)
    # XYZ-ish options: tileSize, tileGrid, minZoom/maxZoom and wrapX are done;
    # tilePixelRatio is stored only (hidpi tiles are drawn at grid size).
    if re.search(r"\btilePixelRatio\s*:", js) and \
            re.search(r"new (XYZ|OSM|ImageTile|TileImage|StadiaMaps)\(", js):
        add_gap('xyz-options', 'tilePixelRatio (stored only, no hidpi tiles)')
        feats['source'].append('tile source options')
    dom = [label for label, rx in DOM if re.search(rx, js)]
    return dict(name=name, title=title, shortdesc=desc, tags=tags, loc=loc,
                features={k: sorted(set(v)) for k, v in feats.items()},
                dom_apis=dom, _gaps=gaps)


def decide(ex):
    gaps = ex['_gaps']
    ids = sorted(gaps)
    oos = [g for g in ids if GAPS[g][0] == 'oos']
    big = [g for g in ids if GAPS[g][0] in ('medium', 'big')]
    small = [g for g in ids if GAPS[g][0] == 'small']
    if oos:
        status = 'out-of-scope'
    elif big:
        status = 'blocked-feature'
    elif len(small) > 2:
        status = 'blocked-feature'  # accumulated small gaps (3+)
    elif small:
        status = 'small-gap'
    else:
        status = 'ready'
    return status


def effort(ex, status):
    n = len(ex['_gaps'])
    if status == 'ready':
        return 1 if ex['loc'] <= 80 else 2
    if status == 'small-gap':
        return 1 if ex['loc'] <= 60 else 2
    if status == 'out-of-scope':
        return 3
    sizes = [GAPS[g][0] for g in ex['_gaps']]
    if 'big' in sizes or n >= 3:
        return 3
    return 2


DROP_REASONS = {'geotiff', 'sentinel-source', 'google-source', 'offscreen', 'style-integration', 'webgl'}


def render_md(data):
    exs = data['examples']
    byname = {e['name']: e for e in exs}
    L = []
    w = L.append
    w('# Examples port triage (Phase 6, step 2)')
    w('')
    w('Generated by `rust/docs/triage.py` (script plus manual overrides reproduce `examples-triage.json`; this file is also generated: run `python3 rust/docs/triage.py` from the repository root). Facade surface read from the `PORT_STATUS.md` files under `rust/crates` and `docs/RUST_PORT.md` at the time of writing.')
    w('')
    w('## Method and confidence')
    w('')
    w('- Each `examples/*.html` + `.js` pair (286 pages; 2 extra worker `.js` files have no page) is scanned by regex for imports and API usage (see `DETECT` in the script). Every detected feature that the facade lacks is a named gap with a size (small, medium, big, oos).')
    w('- Status rule: any out-of-scope gap gives `out-of-scope`; otherwise any medium/big gap or 3+ small gaps gives `blocked-feature`; 1-2 small gaps give `small-gap`; none gives `ready`.')
    w('- Effort 1-3 is a heuristic from status, gap sizes and non-comment line count (1 simple, 3 large or risky).')
    w('- Only a few examples were read by hand (the batch candidates and a sample of the rest); overrides are listed in the script. Regexes can over-report (a word in a string) and under-report (API reached through a variable). Treat counts as estimates, +-10%.')
    w('- Nothing in the facade has run in a browser (see `ol-wasm/PORT_STATUS.md`), so `ready` means the features exist on paper, not that the page renders correctly.')
    w('- Examples need a network (tile servers) and some need API keys; the port keeps URLs unchanged.')
    w('- Multi-tile-layer: the facade currently draws only ONE tile layer (ol-wasm gaps). Any example with 2+ tile layers is blocked on that (gap `multi-tile-layers`). This is detected by counting `new TileLayer(` sites, so it includes cases where one layer is conditional.')
    w('- Not detected, check per example: map `view.fit` on geometries beyond extent, `feature.getGeometry()` methods used through a variable, `Collection` events, HTML `docs:` that reference APIs. Unknown: how well facade `VectorSource` handles >10k features (synthetic-lines uses 10000).')
    w('')
    w('## Summary counts')
    w('')
    w('| Status | Count |')
    w('|---|---|')
    for k in ('ready', 'small-gap', 'blocked-feature', 'out-of-scope'):
        w('| %s | %d |' % (k, data['status_counts'].get(k, 0)))
    w('| total | %d |' % data['total'])
    w('')
    w('## Missing features ranked by number of examples using them')
    w('')
    w('Columns: examples that need it (non-out-of-scope examples are what matters; out-of-scope examples are included in the raw count), examples where it is the only gap (`sole`).')
    w('')
    w('| # | Gap | Size | Examples | Sole gap | Description |')
    w('|---|---|---|---|---|---|')
    for i, r in enumerate(data['ranking_by_examples_using'], 1):
        w('| %d | `%s` | %s | %d | %d | %s |' % (i, r['id'], r['size'], r['examples_using'], r['sole_blocker'], r['name']))
    w('')
    w('### Suggested order (greedy: most examples completed next)')
    w('')
    w('Out-of-scope examples are excluded. `completed` = examples that have no remaining gaps once this item and the earlier ones are done. Ties are broken by raw usage, then by size. This is a guide; dependencies (e.g. Text before declutter) are not modelled.')
    w('')
    w('| Step | Gap | Size | Completes | Used by |')
    w('|---|---|---|---|---|')
    for i, r in enumerate(data['roadmap_greedy'][:40], 1):
        w('| %d | `%s` | %s | %d | %d |' % (i, r['id'], r['size'], r['newly_completed'], r['examples_using']))
    w('')
    w('Cumulative effect of the first 10 steps: ' + str(sum(r['newly_completed'] for r in data['roadmap_greedy'][:10])) + ' non-out-of-scope examples reach zero gaps (the remaining items to the full list are in the JSON `roadmap_greedy`).')
    w('')
    w('## Recommended first batch (25 examples)')
    w('')
    w('Chosen from `ready` then `small-gap`, fewest gaps, lowest effort, shortest first. Most need only the `osm-source` / `imagetile-source` preset (an XYZ alias), which is the single cheapest unlock.')
    w('')
    w('| # | Example | Status | Missing | LOC | Title |')
    w('|---|---|---|---|---|---|')
    for i, n in enumerate(data['first_batch'], 1):
        e = byname[n]
        w('| %d | `%s` | %s | %s | %d | %s |' % (i, n, e['status'], ', '.join('`%s`' % m['id'] for m in e['missing']) or '-', e['loc'], e['title']))
    w('')
    w('Notes: `index` (examples listing page) and `webgl-tiles` (a WebGL demo with no WebGL feature in use) are excluded from the batch. `fractal` and `wind-arrows` are marked on regex only: they use `geometry.clone()`/`setGeometry` and RegularShape rotation; check those in the facade before starting. Examples that show a `Draw`/`Modify` toolbar rely on runtime behaviour that is unverified in a browser.')
    w('')
    w('## Recommended drops')
    w('')
    drops = [e for e in exs if e['status'] == 'out-of-scope' and all(m['id'] in DROP_REASONS for m in e['missing'] if m['size'] == 'oos')]
    deferred = [e for e in exs if e['status'] == 'out-of-scope' and e not in drops]
    w('Drop (%d): every blocker is a dropped area (GeoTIFF/COG/DataTile/GeoZarr, WebGL custom shaders/styles/points, Sentinel Hub, Google, OffscreenCanvas, mapbox-style/stac/pmtiles integrations).' % len(drops))
    w('')
    for e in drops:
        w('- `%s` (%s)' % (e['name'], ', '.join(sorted(m['id'] for m in e['missing'] if m['size'] == 'oos'))))
    w('')
    w('Out of scope for now but not strictly dropped (%d): JS subclassing (decision 2, re-evaluate after pre-release) and deferred niche formats (IGC, OSMXML, EsriJSON, WFS, capabilities). Possible rewrite as facade-only examples:' % len(deferred))
    w('')
    for e in deferred:
        w('- `%s` (%s)' % (e['name'], ', '.join(sorted(m['id'] for m in e['missing'] if m['size'] == 'oos'))))
    w('')
    w('Also consider dropping as redundant once their base example exists: `webgl-tiles`, `wms-time-webgl`, `layer-swipe` vs `webgl-layer-swipe`, and the several `*-dimensions`/`*-groups` style variations.')
    w('')
    w('## Full table')
    w('')
    w('| Example | Status | Effort | Missing (ids) | LOC |')
    w('|---|---|---|---|---|')
    for e in exs:
        w('| `%s` | %s | %d | %s | %d |' % (e['name'], e['status'], e['effort'], ', '.join(m['id'] for m in e['missing']) or '-', e['loc']))
    w('')
    w('Per-example detail (layers, sources, formats, styles, interactions, controls, projections, render hooks, external deps, DOM APIs) is in `examples-triage.json` under `examples[].features` and `examples[].dom_apis`.')
    return '\n'.join(L) + '\n'


def main():
    names = sorted(os.path.splitext(f)[0] for f in os.listdir(EX) if f.endswith('.html'))
    exs = []
    for n in names:
        ex = classify(n)
        ov = OVERRIDES.get(n, {})
        for g in ov.get('remove', []):
            ex['_gaps'].pop(g, None)
        for g in ov.get('add', []):
            ex['_gaps'].setdefault(g, []).append('manual')
        status = ov.get('status') or decide(ex)
        ex['status'] = status
        ex['effort'] = ov.get('effort') or effort(ex, status)
        ex['missing'] = [dict(id=g, size=GAPS[g][0], name=GAPS[g][1], seen=ex['_gaps'][g])
                         for g in sorted(ex['_gaps'])]
        ex['manual_override'] = bool(ov)
        ex['note'] = ov.get('note', '')
        del ex['_gaps']
        exs.append(ex)
    # ranking: how many examples each gap appears in, and sole-blocker counts
    counts = defaultdict(int)
    sole = defaultdict(int)
    for e in exs:
        ids = [m['id'] for m in e['missing']]
        for g in ids:
            counts[g] += 1
        if len(ids) == 1:
            sole[ids[0]] += 1
    # greedy: pick the non-oos gap that completes the most examples next
    live = [e for e in exs if e['status'] != 'out-of-scope']
    todo = {e['name']: set(m['id'] for m in e['missing']) for e in live}
    done, order = set(), []
    remaining = {g for g in counts if GAPS[g][0] != 'oos'}
    while remaining:
        def gain(g):
            return sum(1 for n, s in todo.items()
                       if s and g in s and s - done - {g} == set())
        best = max(sorted(remaining), key=lambda g: (gain(g), counts[g],
                   -['small', 'medium', 'big'].index(GAPS[g][0])))
        order.append(dict(id=best, name=GAPS[best][1], size=GAPS[best][0],
                          examples_using=counts[best], sole_blocker=sole[best],
                          newly_completed=gain(best)))
        done.add(best)
        remaining.discard(best)
    status_counts = defaultdict(int)
    for e in exs:
        status_counts[e['status']] += 1
    # first batch: 25 ready/small-gap, simplest first
    cand = [e for e in exs if e['status'] in ('ready', 'small-gap') and e['name'] not in ('index', 'webgl-tiles')]
    cand.sort(key=lambda e: (e['status'] != 'ready', len(e['missing']), e['effort'], e['loc'], e['name']))
    batch = [e['name'] for e in cand[:25]]
    data = dict(
        generated_by='rust/docs/triage.py',
        note=CORE_NOTE,
        total=len(exs),
        status_counts=dict(sorted(status_counts.items())),
        gap_catalogue={k: dict(size=v[0], name=v[1]) for k, v in sorted(GAPS.items())},
        ranking_by_examples_using=sorted(
            [dict(id=g, name=GAPS[g][1], size=GAPS[g][0], examples_using=c, sole_blocker=sole[g])
             for g, c in counts.items()], key=lambda r: (-r['examples_using'], r['id'])),
        roadmap_greedy=order,
        first_batch=batch,
        examples=exs,
    )
    mdtext = render_md(data)
    text = json.dumps(data, indent=1, ensure_ascii=False, sort_keys=False) + '\n'
    if '--check' in sys.argv:
        sys.exit(0 if os.path.exists(OUT) and read(OUT) == text and read(MD) == mdtext else 1)
    with open(OUT, 'w', encoding='utf-8') as f:
        f.write(text)
    with open(MD, 'w', encoding='utf-8') as f:
        f.write(mdtext)
    print(dict(status_counts))


if __name__ == '__main__':
    main()
