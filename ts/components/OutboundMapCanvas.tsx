import { Canvas, Easing, View, cleanup, createMotion, effect, reduceMotion, signal, type MotionFrame } from "nsh";
import { localizeCity } from "../i18n";
import { activeTab, preferences, windowFocused, windowVisible } from "../store";
import type { LanguageCode } from "../types";
import { isDark } from "./AppleUI";
import {
  REFERENCE_CITIES,
  US_STATE_LINES,
  WORLD_COUNTRIES,
  WORLD_LAKES,
} from "./worldMapData";

export interface OutboundMapCanvasProps {
  latitude: number | null;
  longitude: number | null;
  countryCode?: string;
  active?: boolean;
  loading?: boolean;
  accentColor?: string;
  label?: string;
  lang?: LanguageCode;
  focusX?: number;
  focusY?: number;
}

const DEG2RAD = Math.PI / 180;
const MAX_MERC_LAT = 78;

const COMPACT_COUNTRY_CODES = new Set([
  "SG", "HK", "MO", "TW", "NL", "BE", "CH", "LU", "KR", "GB", "IE", "DK", "AT", "CZ", "IL",
]);

function clampLat(lat: number): number {
  return Math.max(-MAX_MERC_LAT, Math.min(MAX_MERC_LAT, lat));
}

function latToMercY(latDeg: number): number {
  const rad = clampLat(latDeg) * DEG2RAD;
  return Math.log(Math.tan(Math.PI / 4 + rad / 2));
}

interface ProjectedRing {
  lons: Float32Array;
  mercs: Float32Array;
  minLon: number;
  maxLon: number;
  minMerc: number;
  maxMerc: number;
}

interface PrecomputedCountry {
  code: string;
  rings: ProjectedRing[];
}

function buildRing(flat: ReadonlyArray<number>): ProjectedRing {
  const count = flat.length >> 1;
  const lons = new Float32Array(count);
  const mercs = new Float32Array(count);
  let minLon = Infinity;
  let maxLon = -Infinity;
  let minMerc = Infinity;
  let maxMerc = -Infinity;
  for (let i = 0; i < count; i++) {
    const lon = flat[i * 2]! * 0.1;
    const merc = latToMercY(flat[i * 2 + 1]! * 0.1);
    lons[i] = lon;
    mercs[i] = merc;
    if (lon < minLon) minLon = lon;
    if (lon > maxLon) maxLon = lon;
    if (merc < minMerc) minMerc = merc;
    if (merc > maxMerc) maxMerc = merc;
  }
  return { lons, mercs, minLon, maxLon, minMerc, maxMerc };
}

const PRECOMPUTED_COUNTRIES: PrecomputedCountry[] = WORLD_COUNTRIES.map((entry) => ({
  code: entry.c,
  rings: entry.r.map(buildRing),
}));

const COUNTRY_BY_CODE = new Map<string, ProjectedRing[]>();
for (const c of PRECOMPUTED_COUNTRIES) {
  if (!c.code) continue;
  const existing = COUNTRY_BY_CODE.get(c.code);
  if (existing) existing.push(...c.rings);
  else COUNTRY_BY_CODE.set(c.code, [...c.rings]);
}

const PRECOMPUTED_LAKES: ProjectedRing[] = WORLD_LAKES.map(buildRing);
const PRECOMPUTED_STATES: ProjectedRing[] = US_STATE_LINES.map(buildRing);
const PRECOMPUTED_CITIES = REFERENCE_CITIES.map(([name, lon, lat]) => ({
  name,
  lon,
  merc: latToMercY(lat),
}));

function wrapDeltaLon(delta: number): number {
  let d = ((delta + 540) % 360) - 180;
  if (d < -180) d += 360;
  return d;
}

function hexToRgb(hex: string | undefined): [number, number, number] {
  if (!hex) return [0, 122, 255];
  const clean = hex.trim().replace(/^#/, "");
  if (clean.length === 3) {
    const r = parseInt(clean[0]! + clean[0]!, 16);
    const g = parseInt(clean[1]! + clean[1]!, 16);
    const b = parseInt(clean[2]! + clean[2]!, 16);
    if (Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b)) return [r, g, b];
  } else if (clean.length >= 6) {
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    if (Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b)) return [r, g, b];
  }
  return [0, 122, 255];
}

function rgba(rgb: [number, number, number], alpha: number): string {
  return `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${Math.max(0, Math.min(1, alpha)).toFixed(3)})`;
}

function evalQuadBezier(
  ax: number,
  ay: number,
  cx: number,
  cy: number,
  bx: number,
  by: number,
  t: number,
): [number, number] {
  const mt = 1 - t;
  return [
    mt * mt * ax + 2 * mt * t * cx + t * t * bx,
    mt * mt * ay + 2 * mt * t * cy + t * t * by,
  ];
}

interface LabelBox {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

function boxesOverlap(a: LabelBox, b: LabelBox): boolean {
  return a.x0 < b.x1 && a.x1 > b.x0 && a.y0 < b.y1 && a.y1 > b.y0;
}

function targetLonSpan(countryCode: string | undefined, hasCoords: boolean): number {
  if (!hasCoords) return 155;
  const cc = (countryCode ?? "").trim().toUpperCase();
  if (cc && COMPACT_COUNTRY_CODES.has(cc)) return 46;
  return 62;
}

export function OutboundMapCanvas(props: OutboundMapCanvasProps) {
  const baseTick = signal(0);
  const settled = signal(false);
  const viewW = signal(0);
  const viewH = signal(0);
  let camLon = props.longitude ?? 116;
  let camMercY = latToMercY(props.latitude ?? 30);
  let camSpan = targetLonSpan(props.countryCode, props.latitude !== null && props.longitude !== null);
  let camSettled = false;
  let lastFrameMs = 0;
  let rafId = 0;

  const ring1Motion = createMotion({ initial: { opacity: 0, scale: 0.22 } });
  const ring2Motion = createMotion({ initial: { opacity: 0, scale: 0.22 } });
  const packetMotion = createMotion({ initial: { opacity: 0, translateX: -100, translateY: -100 } });

  const beaconRgb = (): [number, number, number] =>
    props.active
      ? isDark()
        ? [48, 209, 88]
        : [26, 127, 55]
      : hexToRgb(props.accentColor);

  const pinPos = () => ({
    x: viewW() * (props.focusX ?? 0.75),
    y: viewH() * (props.focusY ?? 0.54),
  });

  const showLiveOverlay = () =>
    windowVisible() &&
    windowFocused() &&
    activeTab() === "dashboard" &&
    settled() &&
    props.latitude !== null &&
    props.longitude !== null &&
    !reduceMotion() &&
    viewW() > 4 &&
    viewH() > 4;

  const computePinAndPill = (
    cx: { font: string; measureText(text: string): { width: number } },
    w: number,
    h: number,
    hasCoords: boolean,
    lon: number | null,
    lat: number | null,
    cityLabel: string,
    pinX: number,
    pxPerDeg: number,
    pxPerMerc: number,
  ) => {
    let tx = 0;
    let ty = 0;
    let pillBox: LabelBox | null = null;
    let pillW = 0;
    const pillH = 19;
    let pillX = 0;
    let pillY = 0;

    if (hasCoords && lon !== null && lat !== null) {
      tx = pinX + wrapDeltaLon(lon - camLon) * pxPerDeg;
      ty = (h * (props.focusY ?? 0.54)) - (latToMercY(lat) - camMercY) * pxPerMerc;
      if (cityLabel) {
        cx.font = "600 10.5px sans-serif";
        const measured = cx.measureText(cityLabel).width;
        pillW = Math.max(36, measured + 16);
        pillX = Math.max(w * 0.44, Math.min(w - pillW - 10, tx - pillW * 0.5));
        pillY = Math.max(38, Math.min(h - pillH - 8, ty + 14));
        pillBox = { x0: pillX - 4, y0: pillY - 4, x1: pillX + pillW + 4, y1: pillY + pillH + 4 };
      }
    }

    return { tx, ty, pillBox, pillW, pillH, pillX, pillY };
  };

  effect(() => {
    const visible = windowVisible();
    const focused = windowFocused();
    const onDashboard = activeTab() === "dashboard";
    const still = reduceMotion();
    const lat = props.latitude;
    const lon = props.longitude;
    const cc = props.countryCode;
    const loading = Boolean(props.loading);
    // Subscribe to visual props so base & overlay repaint immediately on theme/lang/label/accent changes
    void isDark();
    void (props.lang ?? preferences().language);
    void props.label;
    void props.active;
    void props.accentColor;

    const hasCoords = lat !== null && lon !== null;
    const desiredSpan = targetLonSpan(cc, hasCoords && !loading);
    let disposed = false;

    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }

    if (!visible || !onDashboard) {
      queueMicrotask(() => {
        if (!disposed) {
          settled.set(false);
        }
      });
      cleanup(() => {
        disposed = true;
      });
      return;
    }

    if (still || !focused) {
      if (hasCoords) {
        camLon = lon;
        camMercY = latToMercY(lat);
      } else if (!loading) {
        camLon = 116;
        camMercY = latToMercY(30);
      }
      camSpan = desiredSpan;
      camSettled = true;
      queueMicrotask(() => {
        if (!disposed) {
          settled.set(hasCoords && !loading);
          baseTick.update((n) => n + 1);
        }
      });
      cleanup(() => {
        disposed = true;
      });
      return;
    }

    // Stopped / masked / no coords and not loading: static world view, 0 RAF
    if (!hasCoords && !loading) {
      camLon = 116;
      camMercY = latToMercY(30);
      camSpan = 155;
      camSettled = true;
      queueMicrotask(() => {
        if (!disposed) {
          settled.set(false);
          baseTick.update((n) => n + 1);
        }
      });
      cleanup(() => {
        disposed = true;
      });
      return;
    }

    if (hasCoords && !loading) {
      const targetMerc = latToMercY(lat);
      const dLon = wrapDeltaLon(lon - camLon);
      const dMerc = targetMerc - camMercY;
      const dSpan = desiredSpan - camSpan;
      if (Math.abs(dLon) <= 0.002 && Math.abs(dMerc) <= 0.0002 && Math.abs(dSpan) <= 0.02) {
        camLon = lon;
        camMercY = targetMerc;
        camSpan = desiredSpan;
        camSettled = true;
        queueMicrotask(() => {
          if (!disposed) {
            settled.set(true);
            baseTick.update((n) => n + 1);
          }
        });
        cleanup(() => {
          disposed = true;
        });
        return;
      }
    }

    camSettled = false;
    queueMicrotask(() => {
      if (!disposed) {
        settled.set(false);
        baseTick.update((n) => n + 1);
      }
    });

    lastFrameMs = Date.now();
    const frameIntervalMs = hasCoords && !loading ? 40 : 50;
    const step = () => {
      if (disposed) return;
      const now = Date.now();
      const elapsed = now - lastFrameMs;
      if (elapsed >= frameIntervalMs) {
        const dt = Math.min(0.1, elapsed / 1000);
        lastFrameMs = now;

        if (hasCoords && !loading) {
          const targetMerc = latToMercY(lat);
          const dLon = wrapDeltaLon(lon - camLon);
          const dMerc = targetMerc - camMercY;
          const dSpan = desiredSpan - camSpan;
          if (Math.abs(dLon) > 0.002 || Math.abs(dMerc) > 0.0002 || Math.abs(dSpan) > 0.02) {
            const damp = 1 - Math.exp(-dt * 4.5);
            camLon += dLon * damp;
            camMercY += dMerc * damp;
            camSpan += dSpan * damp;
            camSettled = false;
            baseTick.update((n) => n + 1);
          } else {
            camLon = lon;
            camMercY = targetMerc;
            camSpan = desiredSpan;
            camSettled = true;
            rafId = 0;
            baseTick.update((n) => n + 1);
            settled.set(true);
            return;
          }
        } else {
          camLon = wrapDeltaLon(camLon + dt * 11);
          const damp = 1 - Math.exp(-dt * 2.5);
          camMercY += (latToMercY(26) - camMercY) * damp;
          camSpan += (155 - camSpan) * damp;
          camSettled = false;
          baseTick.update((n) => n + 1);
        }
      }
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);

    cleanup(() => {
      disposed = true;
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    });
  });

  // Pure native Core Animation GPU overlay loops (0 QuickJS frames, 0 CABackingStore redraws)
  effect(() => {
    const visible = windowVisible();
    const focused = windowFocused();
    const onDashboard = activeTab() === "dashboard";
    const still = reduceMotion();
    const isSettled = settled();
    const hasCoords = props.latitude !== null && props.longitude !== null;
    const w = viewW();
    const h = viewH();
    const fx = props.focusX ?? 0.75;
    const fy = props.focusY ?? 0.54;

    if (!visible || !focused || !onDashboard || still || !isSettled || !hasCoords || w <= 4 || h <= 4) {
      ring1Motion.reset();
      ring2Motion.reset();
      packetMotion.reset();
      return;
    }

    const px = w * fx;
    const py = h * fy;
    const startX = w * 0.36;
    const startY = h * 0.92;
    const ctrlX = (startX + px) * 0.5 - w * 0.03;
    const ctrlY = Math.min(startY, py) - h * 0.24;

    const steps = 20;
    const packetFrames: MotionFrame[] = [];
    for (let i = 0; i <= steps; i++) {
      const t = i / steps;
      const [bx, by] = evalQuadBezier(startX, startY, ctrlX, ctrlY, px, py, t);
      const opacity = i === 0 || i === steps ? 0 : i === 1 ? 0.65 : i === steps - 1 ? 0.8 : 1;
      packetFrames.push({
        offset: t,
        translateX: bx - 8,
        translateY: by - 8,
        opacity,
      });
    }

    void ring1Motion.play({
      keyframes: { scale: [0.22, 1.0], opacity: [isDark() ? 0.72 : 0.58, 0] },
      duration: 2400,
      easing: Easing.out(Easing.quad),
      iterations: "infinite",
      frameRate: 24,
    });
    void ring2Motion.play({
      keyframes: { scale: [0.22, 1.0], opacity: [isDark() ? 0.72 : 0.58, 0] },
      duration: 2400,
      delay: 1200,
      easing: Easing.out(Easing.quad),
      iterations: "infinite",
      frameRate: 24,
    });
    void packetMotion.play({
      keyframes: packetFrames,
      duration: 2800,
      easing: Easing.linear,
      iterations: "infinite",
      frameRate: 24,
    });

    cleanup(() => {
      ring1Motion.stop();
      ring2Motion.stop();
      packetMotion.stop();
    });
  });

  return (
    <View
      class="relative w-full h-full overflow-hidden"
      onLayout={({ bounds }) => {
        const w = bounds.size.width;
        const h = bounds.size.height;
        if (w > 4 && h > 4 && (Math.abs(w - viewW()) > 0.5 || Math.abs(h - viewH()) > 0.5)) {
          viewW.set(w);
          viewH.set(h);
        }
      }}
    >
      {/* Single static Natural Earth cartography + route + pin canvas (0 redraws/sec once camera settles) */}
      <Canvas
        class="absolute inset-0 w-full h-full"
        draw={(cx, dim) => {
          baseTick();
          const w = dim.width;
          const h = dim.height;
          if (w <= 4 || h <= 4) return;

          const dark = isDark();
          const lang: LanguageCode = props.lang ?? preferences().language;
          const accent = hexToRgb(props.accentColor);
          const activeCc = (props.countryCode ?? "").trim().toUpperCase();
          const hasCoords = props.latitude !== null && props.longitude !== null;
          const focusX = props.focusX ?? 0.75;
          const focusY = props.focusY ?? 0.54;
          const pinX = w * focusX;
          const pinY = h * focusY;
          const pxPerDeg = w / camSpan;
          const pxPerMerc = pxPerDeg * (180 / Math.PI);

          const toX = (lonDeg: number, wrapOffset: number) =>
            pinX + (lonDeg + wrapOffset - camLon) * pxPerDeg;
          const toY = (mercY: number) => pinY - (mercY - camMercY) * pxPerMerc;

          const visMinLon = camLon - (pinX + 10) / pxPerDeg;
          const visMaxLon = camLon + (w - pinX + 10) / pxPerDeg;
          const visMaxMerc = camMercY + (pinY + 10) / pxPerMerc;
          const visMinMerc = camMercY - (h - pinY + 10) / pxPerMerc;

          const traceRing = (ring: ProjectedRing, wrapOffset: number, closed: boolean): boolean => {
            if (
              ring.maxLon + wrapOffset < visMinLon ||
              ring.minLon + wrapOffset > visMaxLon ||
              ring.maxMerc < visMinMerc ||
              ring.minMerc > visMaxMerc
            ) {
              return false;
            }
            const n = ring.lons.length;
            cx.moveTo(toX(ring.lons[0]!, wrapOffset), toY(ring.mercs[0]!));
            for (let j = 1; j < n; j++) {
              cx.lineTo(toX(ring.lons[j]!, wrapOffset), toY(ring.mercs[j]!));
            }
            if (closed) cx.closePath();
            return true;
          };

          const beaconRgb: [number, number, number] = props.active
            ? dark
              ? [48, 209, 88]
              : [26, 127, 55]
            : accent;

          // 1. Ocean backdrop gradient
          const oceanColorLight = "#CCE0F6";
          const oceanColorDark = "#121C2C";
          const ocean = cx.createLinearGradient(0, 0, w, h);
          if (dark) {
            ocean.addColorStop(0, "#151F2F");
            ocean.addColorStop(0.55, oceanColorDark);
            ocean.addColorStop(1, "#0C1320");
          } else {
            ocean.addColorStop(0, "#DFECFA");
            ocean.addColorStop(0.55, oceanColorLight);
            ocean.addColorStop(1, "#C6DDF5");
          }
          cx.fillStyle = ocean;
          cx.fillRect(0, 0, w, h);

          // 2. Subtle graticule grid
          const gridStep = camSpan < 70 ? 10 : 15;
          cx.strokeStyle = dark ? "rgba(255,255,255,0.045)" : "rgba(32,68,128,0.055)";
          cx.lineWidth = 0.6;
          const startLon = Math.floor(visMinLon / gridStep) * gridStep;
          const endLon = Math.ceil(visMaxLon / gridStep) * gridStep;
          for (let lon = startLon; lon <= endLon; lon += gridStep) {
            const x = pinX + (lon - camLon) * pxPerDeg;
            cx.beginPath();
            cx.moveTo(x, 0);
            cx.lineTo(x, h);
            cx.stroke();
          }
          for (let lat = -60; lat <= 75; lat += gridStep) {
            const y = toY(latToMercY(lat));
            if (y < -2 || y > h + 2) continue;
            cx.beginPath();
            cx.moveTo(0, y);
            cx.lineTo(w, y);
            cx.stroke();
          }

          // 3. Real Natural Earth countries (land fill + shared crisp borders)
          cx.beginPath();
          for (const wrapOffset of [-360, 0, 360]) {
            for (let i = 0; i < PRECOMPUTED_COUNTRIES.length; i++) {
              const rings = PRECOMPUTED_COUNTRIES[i]!.rings;
              for (let k = 0; k < rings.length; k++) {
                traceRing(rings[k]!, wrapOffset, true);
              }
            }
          }
          cx.fillStyle = dark ? "#222F44" : "#F8FAFD";
          cx.fill();
          cx.strokeStyle = dark ? "rgba(130,178,245,0.26)" : "rgba(70,110,170,0.28)";
          cx.lineWidth = 0.85;
          cx.lineJoin = "round";
          cx.stroke();

          // 4. US state borders (subtle inner hairline grid)
          cx.beginPath();
          for (const wrapOffset of [-360, 0, 360]) {
            for (let i = 0; i < PRECOMPUTED_STATES.length; i++) {
              traceRing(PRECOMPUTED_STATES[i]!, wrapOffset, false);
            }
          }
          cx.strokeStyle = dark ? "rgba(140,185,250,0.16)" : "rgba(70,110,170,0.18)";
          cx.lineWidth = 0.6;
          cx.stroke();

          // 5. Active country highlight tint + crisp border
          if (activeCc) {
            const activeRings = COUNTRY_BY_CODE.get(activeCc);
            if (activeRings && activeRings.length > 0) {
              cx.beginPath();
              let drewAny = false;
              for (const wrapOffset of [-360, 0, 360]) {
                for (let k = 0; k < activeRings.length; k++) {
                  if (traceRing(activeRings[k]!, wrapOffset, true)) drewAny = true;
                }
              }
              if (drewAny) {
                cx.fillStyle = rgba(beaconRgb, dark ? 0.14 : 0.10);
                cx.fill();
                cx.strokeStyle = rgba(beaconRgb, dark ? 0.54 : 0.44);
                cx.lineWidth = 1.25;
                cx.stroke();
              }
            }
          }

          // 6. Real Natural Earth inland lakes & seas (Great Lakes, Caspian, Baikal, etc.)
          cx.beginPath();
          for (const wrapOffset of [-360, 0, 360]) {
            for (let i = 0; i < PRECOMPUTED_LAKES.length; i++) {
              traceRing(PRECOMPUTED_LAKES[i]!, wrapOffset, true);
            }
          }
          cx.fillStyle = dark ? oceanColorDark : oceanColorLight;
          cx.fill();
          cx.strokeStyle = dark ? "rgba(130,178,245,0.28)" : "rgba(70,110,170,0.28)";
          cx.lineWidth = 0.8;
          cx.stroke();

          // Compute active target pin & pill bounds ahead so reference labels cull cleanly
          const cityLabel = props.label?.trim() ?? "";
          const { tx, ty, pillBox, pillW, pillH, pillX, pillY } = computePinAndPill(
            cx,
            w,
            h,
            hasCoords,
            props.longitude,
            props.latitude,
            cityLabel,
            pinX,
            pxPerDeg,
            pxPerMerc,
          );

          // 7. Collision-culled reference city labels
          const placedBoxes: LabelBox[] = [
            // Keep top-right frosted refresh button clear of any city label text
            { x0: w - 60, y0: 0, x1: w, y1: 52 },
          ];
          if (pillBox) placedBoxes.push(pillBox);
          if (hasCoords) {
            placedBoxes.push({ x0: tx - 22, y0: ty - 22, x1: tx + 22, y1: ty + 22 });
          }
          const activeLabelLower = cityLabel.toLowerCase();
          cx.font = "500 9.5px sans-serif";
          cx.textAlign = "left";
          cx.textBaseline = "middle";
          const refDotColor = dark ? "rgba(186,210,242,0.52)" : "rgba(52,78,120,0.48)";
          const refTextColor = dark ? "rgba(196,216,244,0.62)" : "rgba(44,66,104,0.64)";

          for (const wrapOffset of [-360, 0, 360]) {
            for (let i = 0; i < PRECOMPUTED_CITIES.length; i++) {
              const c = PRECOMPUTED_CITIES[i]!;
              const displayName = localizeCity(lang, c.name);
              if (
                activeLabelLower &&
                (c.name.toLowerCase() === activeLabelLower ||
                  displayName.toLowerCase() === activeLabelLower)
              ) {
                continue;
              }
              const x = toX(c.lon, wrapOffset);
              const y = toY(c.merc);
              if (x < w * 0.46 || x > w - 26 || y < 20 || y > h - 18) continue;
              if (hasCoords && Math.hypot(x - tx, y - ty) < 28) continue;

              const tw = cx.measureText(displayName).width;
              const candidate: LabelBox = { x0: x - 3, y0: y - 7, x1: x + 10 + tw, y1: y + 7 };
              if (candidate.x1 > w - 10) continue;
              if (placedBoxes.some((b) => boxesOverlap(candidate, b))) continue;
              placedBoxes.push(candidate);

              cx.beginPath();
              cx.arc(x, y, 1.5, 0, Math.PI * 2);
              cx.fillStyle = refDotColor;
              cx.fill();
              cx.fillStyle = refTextColor;
              cx.fillText(displayName, x + 4.5, y + 0.5);
            }
          }

          // 8. Seamless left-to-right scrim behind left-side typography
          const scrim = cx.createLinearGradient(0, 0, w * 0.66, 0);
          if (dark) {
            scrim.addColorStop(0, "rgba(43,43,46,0.96)");
            scrim.addColorStop(0.42, "rgba(43,43,46,0.88)");
            scrim.addColorStop(0.68, "rgba(43,43,46,0.42)");
            scrim.addColorStop(1, "rgba(43,43,46,0)");
          } else {
            scrim.addColorStop(0, "rgba(255,255,255,0.96)");
            scrim.addColorStop(0.42, "rgba(255,255,255,0.88)");
            scrim.addColorStop(0.68, "rgba(255,255,255,0.40)");
            scrim.addColorStop(1, "rgba(255,255,255,0)");
          }
          cx.fillStyle = scrim;
          cx.fillRect(0, 0, w * 0.7, h);

          // 9. Static curved route arc, ambient halo, crosshair ticks, pin & city pill
          if (hasCoords) {
            const startX = w * 0.36;
            const startY = h * 0.92;
            const ctrlX = (startX + tx) * 0.5 - w * 0.03;
            const ctrlY = Math.min(startY, ty) - h * 0.24;

            const arcGrad = cx.createLinearGradient(startX, startY, tx, ty);
            arcGrad.addColorStop(0, rgba(beaconRgb, 0.04));
            arcGrad.addColorStop(0.5, rgba(beaconRgb, dark ? 0.44 : 0.36));
            arcGrad.addColorStop(1, rgba(beaconRgb, dark ? 0.9 : 0.8));

            cx.beginPath();
            cx.moveTo(startX, startY);
            cx.quadraticCurveTo(ctrlX, ctrlY, tx, ty);
            cx.strokeStyle = arcGrad;
            cx.lineWidth = 1.8;
            cx.lineCap = "round";
            cx.stroke();

            // Ambient radial beacon halo
            const halo = cx.createRadialGradient(tx, ty, 2, tx, ty, 32);
            halo.addColorStop(0, rgba(beaconRgb, dark ? 0.48 : 0.34));
            halo.addColorStop(0.5, rgba(beaconRgb, dark ? 0.15 : 0.1));
            halo.addColorStop(1, rgba(beaconRgb, 0));
            cx.beginPath();
            cx.arc(tx, ty, 32, 0, Math.PI * 2);
            cx.fillStyle = halo;
            cx.fill();

            // Subtle precision crosshair ticks
            cx.strokeStyle = rgba(beaconRgb, dark ? 0.36 : 0.28);
            cx.lineWidth = 0.9;
            for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]] as const) {
              cx.beginPath();
              cx.moveTo(tx + dx * 9.5, ty + dy * 9.5);
              cx.lineTo(tx + dx * 15, ty + dy * 15);
              cx.stroke();
            }

            // Crisp white-ringed Apple Find My style pin
            cx.beginPath();
            cx.arc(tx, ty, 6.2, 0, Math.PI * 2);
            cx.fillStyle = "#FFFFFF";
            cx.fill();

            cx.beginPath();
            cx.arc(tx, ty, 4.4, 0, Math.PI * 2);
            cx.fillStyle = rgba(beaconRgb, 1);
            cx.fill();

            // Floating frosted city pill
            if (cityLabel && pillBox) {
              cx.beginPath();
              cx.roundRect(pillX, pillY, pillW, pillH, pillH * 0.5);
              cx.fillStyle = dark ? "rgba(22,26,34,0.88)" : "rgba(255,255,255,0.92)";
              cx.fill();
              cx.strokeStyle = dark ? "rgba(255,255,255,0.18)" : "rgba(0,0,0,0.10)";
              cx.lineWidth = 0.9;
              cx.stroke();

              cx.font = "600 10.5px sans-serif";
              cx.fillStyle = dark ? "#F5F5F7" : "#1D1D1F";
              cx.textAlign = "center";
              cx.textBaseline = "middle";
              cx.fillText(cityLabel, pillX + pillW * 0.5, pillY + pillH * 0.5 + 0.5);
            }
          }
        }}
      />

      {/* Native GPU-composited radar ripple rings & traveling glow packet */}
      <If when={showLiveOverlay()}>
        <View
          class="pointer-events-none absolute"
          style={{
            ...ring1Motion.style,
            left: pinPos().x - 32,
            top: pinPos().y - 32,
            width: 64,
            height: 64,
            borderRadius: 32,
            borderWidth: 1.5,
            borderColor: rgba(beaconRgb(), 1),
          }}
        />
        <View
          class="pointer-events-none absolute"
          style={{
            ...ring2Motion.style,
            left: pinPos().x - 32,
            top: pinPos().y - 32,
            width: 64,
            height: 64,
            borderRadius: 32,
            borderWidth: 1.5,
            borderColor: rgba(beaconRgb(), 1),
          }}
        />
        <View
          class="pointer-events-none absolute items-center justify-center"
          style={{
            ...packetMotion.style,
            left: 0,
            top: 0,
            width: 16,
            height: 16,
            borderRadius: 8,
            backgroundColor: rgba(beaconRgb(), isDark() ? 0.40 : 0.32),
          }}
        >
          <View class="w-[6px] h-[6px] rounded-full bg-white" />
        </View>
      </If>
    </View>
  );
}
