import { memo, useEffect, useRef } from "react";
import L from "leaflet";
import type { TrackPoint } from "../types";

interface Props {
  points: TrackPoint[];
  theme: "dark" | "light";
  accentHex: string;
  hoverIndex?: number | null;
  highlightRange?: [number, number] | null;
}

function findNearestCoord(points: TrackPoint[], index: number): [number, number] | null {
  if (points.length === 0) return null;
  const clamped = Math.max(0, Math.min(points.length - 1, index));
  const p = points[clamped];
  if (p.lat !== null && p.lon !== null) return [p.lat, p.lon];
  for (let delta = 1; delta < points.length; delta++) {
    const left = clamped - delta;
    if (left >= 0 && points[left].lat !== null && points[left].lon !== null) {
      return [points[left].lat as number, points[left].lon as number];
    }
    const right = clamped + delta;
    if (right < points.length && points[right].lat !== null && points[right].lon !== null) {
      return [points[right].lat as number, points[right].lon as number];
    }
  }
  return null;
}

export const RouteMap = memo(function RouteMap({
  points,
  theme,
  accentHex,
  hoverIndex = null,
  highlightRange = null,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<L.Map | null>(null);
  const baseLineRef = useRef<L.Polyline | null>(null);
  const highlightLayerRef = useRef<L.LayerGroup | null>(null);
  const hoverMarkerRef = useRef<L.CircleMarker | null>(null);

  useEffect(() => {
    if (!containerRef.current) return;
    const coords: [number, number][] = points
      .filter((p) => p.lat !== null && p.lon !== null)
      .map((p) => [p.lat as number, p.lon as number]);

    if (mapRef.current) {
      mapRef.current.remove();
      mapRef.current = null;
    }
    baseLineRef.current = null;
    highlightLayerRef.current = null;
    hoverMarkerRef.current = null;

    if (coords.length === 0) return;

    const map = L.map(containerRef.current, {
      zoomControl: true,
      attributionControl: false,
    });

    if (theme === "light") {
      L.tileLayer(
        "https://server.arcgisonline.com/ArcGIS/rest/services/World_Topo_Map/MapServer/tile/{z}/{y}/{x}",
        { maxNativeZoom: 18, maxZoom: 19 }
      ).addTo(map);
    } else {
      L.tileLayer(
        "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer/tile/{z}/{y}/{x}",
        { maxNativeZoom: 16, maxZoom: 19 }
      ).addTo(map);
      L.tileLayer(
        "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}",
        { maxNativeZoom: 16, maxZoom: 19 }
      ).addTo(map);
    }

    const line = L.polyline(coords, {
      color: accentHex,
      weight: 3.5,
      opacity: 0.95,
    }).addTo(map);
    baseLineRef.current = line;

    const ringColor = theme === "light" ? "#ffffff" : "#111317";
    L.circleMarker(coords[0], {
      radius: 5,
      fillColor: "#22c55e",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(map);

    L.circleMarker(coords[coords.length - 1], {
      radius: 5,
      fillColor: "#ef4444",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(map);

    highlightLayerRef.current = L.layerGroup().addTo(map);

    map.fitBounds(line.getBounds(), { padding: [20, 20] });
    mapRef.current = map;

    return () => {
      map.remove();
      mapRef.current = null;
      baseLineRef.current = null;
      highlightLayerRef.current = null;
      hoverMarkerRef.current = null;
    };
  }, [points, theme, accentHex]);

  // Lightweight interval slice highlight (no map reload).
  useEffect(() => {
    const layer = highlightLayerRef.current;
    const baseLine = baseLineRef.current;
    if (!layer || !baseLine) return;

    layer.clearLayers();
    if (!highlightRange) {
      baseLine.setStyle({ opacity: 0.95 });
      return;
    }

    const [rawA, rawB] = highlightRange;
    const lo = Math.max(0, Math.min(points.length - 1, Math.min(rawA, rawB)));
    const hi = Math.max(0, Math.min(points.length - 1, Math.max(rawA, rawB)));
    const sliceCoords: [number, number][] = [];
    for (let i = lo; i <= hi; i++) {
      const p = points[i];
      if (p.lat !== null && p.lon !== null) {
        sliceCoords.push([p.lat, p.lon]);
      }
    }

    if (sliceCoords.length < 2) {
      baseLine.setStyle({ opacity: 0.95 });
      return;
    }

    baseLine.setStyle({ opacity: 0.35 });
    const ringColor = theme === "light" ? "#ffffff" : "#111317";
    L.polyline(sliceCoords, {
      color: "#f59e0b",
      weight: 5,
      opacity: 1,
    }).addTo(layer);

    L.circleMarker(sliceCoords[0], {
      radius: 4.5,
      fillColor: "#f59e0b",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(layer);

    L.circleMarker(sliceCoords[sliceCoords.length - 1], {
      radius: 4.5,
      fillColor: "#f59e0b",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(layer);
  }, [points, highlightRange, theme]);

  // Lightweight live hover dot (no map reload).
  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;

    if (hoverIndex === null || hoverIndex === undefined) {
      if (hoverMarkerRef.current) {
        hoverMarkerRef.current.remove();
        hoverMarkerRef.current = null;
      }
      return;
    }

    const pos = findNearestCoord(points, hoverIndex);
    if (!pos) return;

    const ringColor = theme === "light" ? "#ffffff" : "#111317";
    if (!hoverMarkerRef.current) {
      hoverMarkerRef.current = L.circleMarker(pos, {
        radius: 6.5,
        fillColor: "#38bdf8",
        fillOpacity: 1,
        color: ringColor,
        weight: 2.5,
        interactive: false,
      }).addTo(map);
    } else {
      hoverMarkerRef.current.setLatLng(pos);
      hoverMarkerRef.current.setStyle({ color: ringColor });
    }
    hoverMarkerRef.current.bringToFront();
  }, [points, hoverIndex, theme]);

  return <div ref={containerRef} className="map-container" />;
});
