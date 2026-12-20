import { memo, useEffect, useRef } from "react";
import L from "leaflet";
import type { OsmRoadSegment, RouteCue, RoutePoint } from "../types";
import { formatCueDistance, turnTypeLabel } from "../utils/routes";

interface Props {
  points: RoutePoint[];
  cues: RouteCue[];
  roads: OsmRoadSegment[];
  theme: "dark" | "light";
  accentHex: string;
  units: "km" | "mi";
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export const RoutePreviewMap = memo(function RoutePreviewMap({
  points,
  cues,
  roads,
  theme,
  accentHex,
  units,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<L.Map | null>(null);

  useEffect(() => {
    if (!containerRef.current) return;

    if (mapRef.current) {
      mapRef.current.remove();
      mapRef.current = null;
    }

    if (points.length === 0) return;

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

    // Draw cached OSM corridor roads underneath in subtle muted strokes.
    const roadBase = theme === "light" ? "#475569" : "#94a3b8";
    const waterColor = theme === "light" ? "#3b82f6" : "#38bdf8";
    for (const seg of roads) {
      if (seg.points.length < 2) continue;
      const isWater = seg.class === "waterway";
      L.polyline(seg.points, {
        color: isWater ? waterColor : roadBase,
        weight: seg.class === "major" ? 2.5 : seg.class === "minor" ? 1.8 : 1.2,
        opacity: isWater ? 0.5 : seg.class === "major" ? 0.55 : 0.35,
        dashArray: seg.class === "path" ? "4 4" : undefined,
      }).addTo(map);
    }

    // Draw planned route on top in bold accent color.
    const coords: [number, number][] = points.map((p) => [p.lat, p.lon]);
    const line = L.polyline(coords, {
      color: accentHex,
      weight: 4,
      opacity: 0.95,
    }).addTo(map);

    const ringColor = theme === "light" ? "#ffffff" : "#111317";

    // Draw turn cue markers with read-only popups.
    for (const cue of cues) {
      if (cue.turn_type === "finish") continue;
      const marker = L.circleMarker([cue.lat, cue.lon], {
        radius: 4.5,
        fillColor: cue.from_course_point ? "#f59e0b" : "#38bdf8",
        fillOpacity: 0.95,
        color: ringColor,
        weight: 1.5,
      }).addTo(map);
      const distStr = formatCueDistance(cue.dist_m, units);
      const label = escapeHtml(turnTypeLabel(cue.turn_type));
      const prompt = escapeHtml(cue.text);
      const source = cue.from_course_point ? "RunGo cue" : "Auto cue";
      marker.bindPopup(
        `<strong>${label}</strong> · ${distStr}<br/>${prompt}<br/><span style="opacity:.7">${source}</span>`
      );
    }

    // Start & Finish dots.
    L.circleMarker(coords[0], {
      radius: 5.5,
      fillColor: "#22c55e",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(map);

    L.circleMarker(coords[coords.length - 1], {
      radius: 5.5,
      fillColor: "#ef4444",
      fillOpacity: 1,
      color: ringColor,
      weight: 1.5,
    }).addTo(map);

    map.fitBounds(line.getBounds(), { padding: [24, 24] });
    mapRef.current = map;

    return () => {
      map.remove();
      mapRef.current = null;
    };
  }, [points, cues, roads, theme, accentHex, units]);

  return <div ref={containerRef} className="map-container" style={{ height: 300 }} />;
});
