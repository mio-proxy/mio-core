import { Canvas, cleanup, effect, reduceMotion, signal } from "nsh";
import { activeTab, windowVisible } from "../store";
import { isDark } from "./AppleUI";

export interface OutboundMapCanvasProps {
  latitude: number | null;
  longitude: number | null;
  active?: boolean;
  loading?: boolean;
  accentColor?: string;
  focusX?: number;
  focusY?: number;
}

type LonLat = readonly [number, number];

// Simplified vector world landmass polygons ([lonDeg, latDeg]) with recognizable coastlines.
const WORLD_POLYGONS: ReadonlyArray<ReadonlyArray<LonLat>> = [
  // North America (mainland)
  [
    [-168, 66], [-163, 70], [-145, 70], [-130, 70], [-112, 68], [-94, 68], [-82, 66],
    [-78, 61], [-64, 60], [-56, 53], [-60, 46], [-66, 44], [-70, 42], [-74, 40],
    [-76, 35], [-80, 32], [-81, 25], [-83, 27], [-84, 30], [-90, 29], [-96, 28],
    [-97, 22], [-94, 18], [-89, 21], [-87, 18], [-83, 15], [-83, 10], [-78, 8],
    [-82, 8], [-86, 12], [-92, 15], [-99, 17], [-105, 20], [-109, 24], [-112, 31],
    [-115, 28], [-110, 23], [-114, 29], [-117, 33], [-122, 37], [-124, 42], [-124, 48],
    [-130, 54], [-138, 59], [-148, 61], [-156, 58], [-164, 55], [-161, 60], [-166, 62],
  ],
  // Greenland
  [
    [-44, 60], [-36, 66], [-22, 70], [-18, 76], [-22, 82], [-42, 83], [-62, 80],
    [-72, 76], [-56, 72], [-53, 66],
  ],
  // Baffin / Arctic Islands (stylized)
  [[-80, 73], [-68, 72], [-64, 66], [-72, 63], [-82, 67]],
  // Cuba & Hispaniola
  [[-84, 22], [-78, 22], [-74, 20], [-78, 20], [-84, 21]],
  [[-74, 19], [-68, 19], [-69, 18], [-73, 18]],
  // South America
  [
    [-78, 9], [-71, 12], [-62, 10], [-52, 4], [-48, 0], [-39, -3], [-35, -6],
    [-38, -13], [-40, -21], [-44, -23], [-48, -26], [-51, -31], [-54, -35],
    [-58, -38], [-64, -41], [-66, -47], [-68, -53], [-71, -55], [-74, -50],
    [-73, -42], [-72, -33], [-70, -22], [-72, -16], [-77, -11], [-81, -5], [-79, 2],
  ],
  // UK
  [[-5.5, 50], [-1.5, 50.8], [1.6, 52.2], [-1.2, 55.6], [-2.0, 57.7], [-5.2, 58.5], [-5.6, 55.5], [-3.2, 53.5], [-5.0, 51.6]],
  // Ireland
  [[-9.8, 51.8], [-6.2, 52.2], [-5.8, 54.6], [-8.4, 55.2], [-10.0, 53.6]],
  // Iceland
  [[-24, 64], [-18, 63.5], [-13.5, 65], [-15, 66.3], [-23, 66]],
  // Eurasia (Europe + Scandinavia + Russia + Middle East + India + Indochina + China + Korea)
  [
    [-9, 37], [-9, 43], [-2, 43], [-4, 48], [2, 51], [5, 53], [9, 55],
    [10, 58], [5, 60], [6, 63], [14, 68], [24, 71], [32, 69], [40, 67],
    [45, 67], [56, 69], [68, 72], [84, 73], [104, 76], [122, 74], [142, 72],
    [164, 69], [178, 66], [170, 60], [161, 56], [156, 51], [162, 59], [142, 58],
    [136, 54], [141, 48], [135, 43], [130, 41], [129, 35], [126, 35], [126, 39],
    [122, 40], [118, 39], [122, 37], [120, 34], [122, 31], [120, 26], [117, 23],
    [114, 22], [109, 21], [106, 18], [109, 13], [106, 9], [101, 13], [100, 7],
    [103.8, 1.3], [101, 3], [98, 10], [96, 16], [92, 22], [88, 22], [83, 17],
    [79, 9], [76, 8], [73, 16], [72, 22], [67, 25], [59, 25], [56, 26],
    [50, 29], [52, 24], [59, 22], [53, 16], [44, 13], [39, 21], [34, 28],
    [35, 33], [36, 36], [30, 36], [26, 39], [28, 41], [29, 44], [38, 45],
    [40, 41], [29, 41], [24, 40], [22, 37], [19, 40], [14, 45], [18, 40],
    [15, 38], [12, 42], [8, 44], [3, 43], [0, 39], [-5, 36],
  ],
  // Sicily & Sardinia
  [[12.5, 38], [15.5, 38], [15.0, 36.8], [12.5, 37.5]],
  [[8.3, 41.2], [9.8, 41.0], [9.6, 39.0], [8.4, 39.2]],
  // Africa
  [
    [-17, 15], [-16, 21], [-10, 30], [-6, 35.8], [2, 36.8], [10, 37], [11, 33],
    [16, 32], [24, 32], [32, 31], [35, 26], [38, 20], [43, 12], [51, 12],
    [49, 5], [41, -1], [40, -10], [36, -18], [35, -25], [29, -31], [24, -34],
    [18, -34], [15, -26], [12, -17], [12, -6], [9, 3], [5, 5], [-4, 5],
    [-12, 7], [-16, 11],
  ],
  // Madagascar
  [[44, -25], [47, -25], [50, -16], [49, -12], [46, -16], [44, -20]],
  // Sri Lanka
  [[79.8, 9.7], [81.8, 7.6], [80.4, 5.9], [79.8, 7.6]],
  // Hainan
  [[108.6, 19.2], [110.9, 20.0], [111.0, 18.8], [109.4, 18.2]],
  // Taiwan
  [[120.1, 22.8], [120.6, 24.4], [121.3, 25.3], [121.9, 25.0], [121.6, 23.6], [121.3, 22.7], [120.8, 21.9]],
  // Japan: Honshu (with Tokyo Bay / Boso / Noto / Ise contour)
  [
    [130.9, 34.0], [131.9, 34.8], [133.1, 35.5], [135.2, 35.6], [136.4, 36.2],
    [136.9, 37.3], [137.4, 37.0], [138.8, 37.8], [139.6, 38.6], [140.0, 39.9],
    [140.4, 41.2], [141.3, 41.4], [141.9, 39.8], [141.6, 38.4], [140.9, 37.0],
    [140.8, 35.8], [140.1, 35.0], [139.8, 35.6], [139.4, 35.2], [138.6, 34.8],
    [137.2, 34.6], [135.7, 33.6], [134.9, 34.3], [133.2, 34.2], [131.5, 33.9],
  ],
  // Japan: Hokkaido
  [
    [140.1, 41.5], [140.0, 42.6], [141.3, 43.4], [141.7, 45.4], [143.1, 44.3],
    [145.4, 43.6], [144.8, 42.9], [143.2, 42.0], [141.4, 42.3], [140.7, 41.7],
  ],
  // Japan: Kyushu
  [[129.6, 33.3], [130.6, 33.9], [131.6, 33.6], [131.8, 32.1], [130.6, 31.1], [130.0, 31.9], [129.8, 32.7]],
  // Japan: Shikoku
  [[132.1, 33.2], [133.0, 34.0], [134.5, 34.2], [134.7, 33.6], [133.7, 33.0], [132.6, 32.9]],
  // Philippines: Luzon
  [[120.0, 18.4], [122.2, 18.3], [122.6, 15.2], [124.0, 13.0], [122.0, 12.8], [120.0, 14.5], [119.8, 16.4]],
  // Philippines: Mindanao
  [[122.2, 7.0], [125.6, 9.6], [126.5, 7.2], [125.0, 5.7], [123.3, 6.9]],
  // Sumatra
  [[95.3, 5.5], [99.2, 3.0], [103.5, 0.2], [105.8, -5.8], [103.0, -4.8], [98.5, -0.8], [95.6, 3.2]],
  // Java
  [[105.5, -6.2], [108.5, -6.4], [111.5, -6.9], [114.5, -8.3], [111.0, -8.2], [106.5, -7.2]],
  // Borneo
  [[109.2, 1.5], [115.2, 5.2], [118.8, 5.4], [118.6, 1.2], [116.2, -3.5], [111.2, -3.2], [109.8, -1.0]],
  // Sulawesi
  [[119.0, 0.8], [122.0, 1.2], [124.9, 1.5], [121.6, -2.6], [122.4, -4.6], [119.4, -5.2], [118.9, -2.2]],
  // New Guinea
  [[131, -1.2], [136, -1.8], [141, -2.6], [147, -6.0], [150.5, -10.2], [146, -9.2], [141, -8.6], [136, -5.2], [132, -3.2]],
  // Australia
  [
    [114, -22], [122, -18], [129, -15], [132, -12], [136, -13], [136, -16],
    [141, -16], [142, -11], [146, -17], [150, -22], [153.5, -27], [152.5, -33],
    [149, -37.5], [141, -38], [136, -34.5], [128, -32.2], [121, -33.8], [115, -34.2], [113.5, -26],
  ],
  // Tasmania
  [[144.8, -40.8], [148.3, -41.0], [147.6, -43.3], [145.6, -43.0]],
  // New Zealand (North & South)
  [[172.7, -34.6], [175.6, -36.5], [178.4, -37.8], [175.8, -41.2], [173.8, -39.2], [174.1, -36.6]],
  [[172.6, -40.8], [174.2, -41.8], [170.5, -45.9], [167.0, -45.8], [168.4, -43.5], [171.2, -41.6]],
];

const NETWORK_HUBS: ReadonlyArray<LonLat> = [
  [139.69, 35.68], // Tokyo
  [114.17, 22.32], // Hong Kong
  [103.82, 1.35],  // Singapore
  [121.57, 25.03], // Taipei
  [126.98, 37.57], // Seoul
  [151.21, -33.87], // Sydney
  [-121.89, 37.33], // San Jose
  [-118.24, 34.05], // Los Angeles
  [-74.0, 40.71],  // New York
  [-0.13, 51.51],  // London
  [8.68, 50.11],   // Frankfurt
  [4.9, 52.37],    // Amsterdam
  [2.35, 48.86],   // Paris
  [72.88, 19.08],  // Mumbai
  [-46.63, -23.55], // Sao Paulo
  [28.05, -26.2],  // Johannesburg
];

const DEG2RAD = Math.PI / 180;
const MAX_MERC_LAT = 78;

function clampLat(lat: number): number {
  return Math.max(-MAX_MERC_LAT, Math.min(MAX_MERC_LAT, lat));
}

function latToMercY(latDeg: number): number {
  const rad = clampLat(latDeg) * DEG2RAD;
  return Math.log(Math.tan(Math.PI / 4 + rad / 2));
}

interface ProjectedPoly {
  pts: ReadonlyArray<readonly [number, number]>; // [lonDeg, mercY]
}

const PRECOMPUTED_POLYGONS: ReadonlyArray<ProjectedPoly> = WORLD_POLYGONS.map((poly) => ({
  pts: poly.map(([lon, lat]) => [lon, latToMercY(lat)] as const),
}));

const PRECOMPUTED_HUBS: ReadonlyArray<readonly [number, number]> = NETWORK_HUBS.map(
  ([lon, lat]) => [lon, latToMercY(lat)] as const,
);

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

export function OutboundMapCanvas(props: OutboundMapCanvasProps) {
  const tick = signal(0);
  let camLon = props.longitude ?? 116;
  let camMercY = latToMercY(props.latitude ?? 30);
  let camSpan = props.latitude !== null && props.longitude !== null ? 104 : 165;
  let pulsePhase = 0;
  let arcPhase = 0.56;
  let lastFrameMs = 0;
  let rafId = 0;

  effect(() => {
    const visible = windowVisible();
    const onDashboard = activeTab() === "dashboard";
    const still = reduceMotion();
    const lat = props.latitude;
    const lon = props.longitude;
    const loading = Boolean(props.loading);

    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }

    if (still) {
      if (lat !== null && lon !== null) {
        camLon = lon;
        camMercY = latToMercY(lat);
        camSpan = 104;
      } else {
        camSpan = 165;
      }
      tick.update((n) => n + 1);
      return;
    }

    if (!visible || !onDashboard) {
      return;
    }

    lastFrameMs = Date.now();
    const step = () => {
      const now = Date.now();
      const elapsed = now - lastFrameMs;
      if (elapsed >= 32) {
        const dt = Math.min(0.1, elapsed / 1000);
        lastFrameMs = now;
        pulsePhase = (pulsePhase + dt * 0.58) % 1;
        arcPhase = (arcPhase + dt * 0.42) % 1;

        if (lat !== null && lon !== null && !loading) {
          const damp = 1 - Math.exp(-dt * 4.2);
          camLon += wrapDeltaLon(lon - camLon) * damp;
          camMercY += (latToMercY(lat) - camMercY) * damp;
          camSpan += (104 - camSpan) * damp;
        } else {
          const driftSpeed = loading ? 12 : 4.5;
          camLon = wrapDeltaLon(camLon + dt * driftSpeed);
          const damp = 1 - Math.exp(-dt * 2.5);
          camMercY += (latToMercY(26) - camMercY) * damp;
          camSpan += (165 - camSpan) * damp;
        }

        tick.update((n) => n + 1);
      }
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);

    cleanup(() => {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    });
  });

  return (
    <Canvas
      class="w-full h-full"
      draw={(cx, dim) => {
        tick();
        const w = dim.width;
        const h = dim.height;
        if (w <= 4 || h <= 4) return;

        const dark = isDark();
        const accent = hexToRgb(props.accentColor);
        const focusX = props.focusX ?? 0.75;
        const focusY = props.focusY ?? 0.54;
        const pinX = w * focusX;
        const pinY = h * focusY;
        const pxPerDeg = w / camSpan;
        const pxPerMerc = pxPerDeg * (180 / Math.PI);

        const toX = (lonDeg: number, wrapOffset: number) =>
          pinX + (lonDeg + wrapOffset - camLon) * pxPerDeg;
        const toY = (mercY: number) => pinY - (mercY - camMercY) * pxPerMerc;

        // 1. Ocean backdrop gradient
        const ocean = cx.createLinearGradient(0, 0, w, h);
        if (dark) {
          ocean.addColorStop(0, "#192436");
          ocean.addColorStop(0.55, "#121C2C");
          ocean.addColorStop(1, "#0D1522");
        } else {
          ocean.addColorStop(0, "#E1ECF9");
          ocean.addColorStop(0.55, "#CCE0F6");
          ocean.addColorStop(1, "#BAD3F2");
        }
        cx.fillStyle = ocean;
        cx.fillRect(0, 0, w, h);

        // 2. Hairline graticule grid (15° spacing)
        cx.strokeStyle = dark ? "rgba(255,255,255,0.045)" : "rgba(32,68,128,0.065)";
        cx.lineWidth = 0.7;
        const startLon = Math.floor((camLon - camSpan * 0.9) / 15) * 15;
        const endLon = Math.ceil((camLon + camSpan * 0.9) / 15) * 15;
        for (let lon = startLon; lon <= endLon; lon += 15) {
          const x = pinX + (lon - camLon) * pxPerDeg;
          if (x < -2 || x > w + 2) continue;
          cx.beginPath();
          cx.moveTo(x, 0);
          cx.lineTo(x, h);
          cx.stroke();
        }
        for (let lat = -60; lat <= 75; lat += 15) {
          const y = toY(latToMercY(lat));
          if (y < -2 || y > h + 2) continue;
          cx.beginPath();
          cx.moveTo(0, y);
          cx.lineTo(w, y);
          cx.stroke();
        }

        // 3. Smooth vector landmass polygons with seamless 360° wrap
        const landFill = dark ? "#263852" : "#FFFFFF";
        const landStroke = dark ? "rgba(135,188,255,0.34)" : "rgba(46,96,172,0.34)";
        cx.fillStyle = landFill;
        cx.strokeStyle = landStroke;
        cx.lineWidth = 1.05;
        cx.lineJoin = "round";

        for (const wrapOffset of [-360, 0, 360]) {
          for (let i = 0; i < PRECOMPUTED_POLYGONS.length; i++) {
            const poly = PRECOMPUTED_POLYGONS[i]!.pts;
            const n = poly.length;
            if (n < 3) continue;
            let minX = Infinity;
            let maxX = -Infinity;
            let minY = Infinity;
            let maxY = -Infinity;
            for (let j = 0; j < n; j++) {
              const x = toX(poly[j]![0], wrapOffset);
              const y = toY(poly[j]![1]);
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
            if (maxX < -6 || minX > w + 6 || maxY < -6 || minY > h + 6) continue;

            // Closed quadratic midpoint spline eliminates low-poly angular corners
            const lastX = toX(poly[n - 1]![0], wrapOffset);
            const lastY = toY(poly[n - 1]![1]);
            const firstX = toX(poly[0]![0], wrapOffset);
            const firstY = toY(poly[0]![1]);
            cx.beginPath();
            cx.moveTo((lastX + firstX) * 0.5, (lastY + firstY) * 0.5);
            for (let j = 0; j < n; j++) {
              const currX = toX(poly[j]![0], wrapOffset);
              const currY = toY(poly[j]![1]);
              const next = poly[(j + 1) % n]!;
              const nextX = toX(next[0], wrapOffset);
              const nextY = toY(next[1]);
              cx.quadraticCurveTo(currX, currY, (currX + nextX) * 0.5, (currY + nextY) * 0.5);
            }
            cx.closePath();
            cx.fill();
            cx.stroke();
          }
        }

        // 4. Subtle global IX hub dots
        cx.fillStyle = dark ? "rgba(175,212,255,0.44)" : "rgba(42,88,162,0.38)";
        for (const wrapOffset of [-360, 0, 360]) {
          for (let i = 0; i < PRECOMPUTED_HUBS.length; i++) {
            const [lon, mercY] = PRECOMPUTED_HUBS[i]!;
            const x = toX(lon, wrapOffset);
            const y = toY(mercY);
            if (x < -4 || x > w + 4 || y < -4 || y > h + 4) continue;
            cx.beginPath();
            cx.arc(x, y, 2.0, 0, Math.PI * 2);
            cx.fill();
          }
        }

        // 5. Curved route arc + traveling glow packet + pulsing beacon pin
        if (props.latitude !== null && props.longitude !== null) {
          const targetDelta = wrapDeltaLon(props.longitude - camLon);
          const tx = pinX + targetDelta * pxPerDeg;
          const ty = toY(latToMercY(props.latitude));
          const beaconRgb: [number, number, number] = props.active
            ? dark
              ? [48, 209, 88]
              : [26, 127, 55]
            : accent;

          const startX = w * 0.34;
          const startY = h * 0.92;
          const ctrlX = (startX + tx) * 0.5 - w * 0.03;
          const ctrlY = Math.min(startY, ty) - h * 0.24;

          const arcGrad = cx.createLinearGradient(startX, startY, tx, ty);
          arcGrad.addColorStop(0, rgba(beaconRgb, 0.04));
          arcGrad.addColorStop(0.5, rgba(beaconRgb, dark ? 0.42 : 0.34));
          arcGrad.addColorStop(1, rgba(beaconRgb, dark ? 0.9 : 0.78));

          cx.beginPath();
          cx.moveTo(startX, startY);
          cx.quadraticCurveTo(ctrlX, ctrlY, tx, ty);
          cx.strokeStyle = arcGrad;
          cx.lineWidth = 1.8;
          cx.lineCap = "round";
          cx.stroke();

          // Traveling packet glow along the route arc
          if (!reduceMotion()) {
            const [px, py] = evalQuadBezier(startX, startY, ctrlX, ctrlY, tx, ty, arcPhase);
            const packetGlow = cx.createRadialGradient(px, py, 0, px, py, 11);
            packetGlow.addColorStop(0, rgba(beaconRgb, 0.95));
            packetGlow.addColorStop(0.5, rgba(beaconRgb, 0.35));
            packetGlow.addColorStop(1, rgba(beaconRgb, 0));
            cx.beginPath();
            cx.arc(px, py, 11, 0, Math.PI * 2);
            cx.fillStyle = packetGlow;
            cx.fill();
            cx.beginPath();
            cx.arc(px, py, 2.8, 0, Math.PI * 2);
            cx.fillStyle = "#FFFFFF";
            cx.fill();
          }

          // Ambient radial beacon halo
          const halo = cx.createRadialGradient(tx, ty, 2, tx, ty, 34);
          halo.addColorStop(0, rgba(beaconRgb, dark ? 0.48 : 0.36));
          halo.addColorStop(0.5, rgba(beaconRgb, dark ? 0.16 : 0.11));
          halo.addColorStop(1, rgba(beaconRgb, 0));
          cx.beginPath();
          cx.arc(tx, ty, 34, 0, Math.PI * 2);
          cx.fillStyle = halo;
          cx.fill();

          // Two staggered radar ripple rings
          for (const offset of [0, 0.5]) {
            const p = (pulsePhase + offset) % 1;
            const ringR = 6 + p * 26;
            cx.beginPath();
            cx.arc(tx, ty, ringR, 0, Math.PI * 2);
            cx.strokeStyle = rgba(beaconRgb, (1 - p) * (dark ? 0.65 : 0.52));
            cx.lineWidth = 1.25;
            cx.stroke();
          }

          // Subtle precision crosshair ticks
          cx.strokeStyle = rgba(beaconRgb, dark ? 0.38 : 0.3);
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
        }

        // 6. Seamless left-to-right scrim behind left-side typography
        const scrim = cx.createLinearGradient(0, 0, w * 0.68, 0);
        if (dark) {
          scrim.addColorStop(0, "rgba(43,43,46,0.96)");
          scrim.addColorStop(0.42, "rgba(43,43,46,0.88)");
          scrim.addColorStop(0.68, "rgba(43,43,46,0.44)");
          scrim.addColorStop(1, "rgba(43,43,46,0)");
        } else {
          scrim.addColorStop(0, "rgba(255,255,255,0.96)");
          scrim.addColorStop(0.42, "rgba(255,255,255,0.88)");
          scrim.addColorStop(0.68, "rgba(255,255,255,0.42)");
          scrim.addColorStop(1, "rgba(255,255,255,0)");
        }
        cx.fillStyle = scrim;
        cx.fillRect(0, 0, w * 0.72, h);
      }}
    />
  );
}
