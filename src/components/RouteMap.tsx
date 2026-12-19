import { useEffect, useRef } from "react";
import L from "leaflet";
import type { TrackPoint } from "../types";

interface Props {
  points: TrackPoint[];
  theme: "dark" | "light";
  accentHex: string;
}

export function RouteMap({ points, theme, accentHex }: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<L.Map | null>(null);

  useEffect(() => {
    if (!containerRef.current) return;
    const coords: [number, number][] = points
      .filter((p) => p.lat !== null && p.lon !== null)
      .map((p) => [p.lat as number, p.lon as number]);

    if (mapRef.current) {
      mapRef.current.remove();
      mapRef.current = null;
    }

    if (coords.length === 0) return;

    const map = L.map(containerRef.current, {
      zoomControl: true,
      attributionControl: false,
    });

    const tileUrl =
      theme === "light"
        ? "https://{s}.basemaps.cartocdn.com/light_all/{z}/{x}/{y}{r}.png"
        : "https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png";

    L.tileLayer(tileUrl, { maxZoom: 19 }).addTo(map);

    const line = L.polyline(coords, {
      color: accentHex,
      weight: 3.5,
      opacity: 0.95,
    }).addTo(map);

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

    map.fitBounds(line.getBounds(), { padding: [20, 20] });
    mapRef.current = map;

    return () => {
      map.remove();
      mapRef.current = null;
    };
  }, [points, theme, accentHex]);

  return <div ref={containerRef} className="map-container" />;
}
