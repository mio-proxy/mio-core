import { Canvas, Path2D, colorScheme, createAnimatedValue, effect, reduceMotion } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { preferences } from "../store";
import type { NavTab } from "../types";

export interface IconProps {
  size?: number;
  color?: string;
  strokeWidth?: number;
  class?: string;
}

type ShapeSpec =
  | { kind: "path"; d: string; fill?: boolean; strokeWidth?: number }
  | { kind: "circle"; cx: number; cy: number; r: number; fill?: boolean; strokeWidth?: number }
  | { kind: "rect"; x: number; y: number; w: number; h: number; rx?: number; fill?: boolean; strokeWidth?: number };

// Unified Apple SF Symbols optical weight on a 24x24 grid (matches 13pt SF Pro Medium)
const DEFAULT_STROKE = 1.95;

// Shared mathematically 6-fold symmetric Apple SF Symbols `gearshape` contour
const GEAR_PATH =
  "M10.1 5.37 L10.39 2.84 Q12.0 2.15 13.61 2.84 L13.9 5.37 Q15.38 6.15 16.79 7.04 L19.12 6.02 Q20.53 7.08 20.74 8.82 L18.7 10.33 Q18.75 12.0 18.7 13.67 L20.74 15.18 Q20.53 16.93 19.12 17.98 L16.79 16.96 Q15.38 17.85 13.9 18.63 L13.61 21.16 Q12.0 21.85 10.39 21.16 L10.1 18.63 Q8.63 17.85 7.21 16.96 L4.88 17.98 Q3.47 16.93 3.26 15.18 L5.3 13.67 Q5.25 12.0 5.3 10.33 L3.26 8.82 Q3.47 7.07 4.88 6.02 L7.21 7.04 Q8.62 6.15 10.1 5.37 Z";

export function useResolvedIconColor(explicit?: string): string {
  if (explicit) return explicit;
  const pref = preferences().theme;
  const dark = pref === "dark" || (pref === "system" && colorScheme() === "dark");
  return dark ? "#F5F5F7" : "#1D1D1F";
}

function setupIconCanvas(
  cx: Parameters<Parameters<typeof Canvas>[0]["draw"]>[0],
  dim: { width: number; height: number },
  color: string | undefined,
  strokeWidth: number,
  insetRatio = 0.04,
) {
  const col = useResolvedIconColor(color);
  const scaleFactor = 1 - insetRatio * 2;
  const s = (Math.min(dim.width, dim.height) / 24) * scaleFactor;
  cx.translate(dim.width * insetRatio, dim.height * insetRatio);
  cx.scale(s, s);
  cx.strokeStyle = col;
  cx.fillStyle = col;
  cx.lineWidth = strokeWidth;
  cx.lineCap = "round";
  cx.lineJoin = "round";
}

function VectorIcon(props: IconProps & { shapes: ShapeSpec[]; insetRatio?: number }) {
  const size = () => props.size ?? 16;
  const baseStroke = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, baseStroke(), props.insetRatio ?? 0.04);

        for (const item of props.shapes) {
          cx.lineWidth = item.strokeWidth ?? baseStroke();
          if (item.kind === "path") {
            const p = new Path2D(item.d);
            if (item.fill) cx.fill(p);
            else cx.stroke(p);
          } else if (item.kind === "circle") {
            cx.beginPath();
            cx.arc(item.cx, item.cy, item.r, 0, Math.PI * 2);
            if (item.fill) cx.fill();
            else cx.stroke();
          } else {
            cx.beginPath();
            cx.roundRect(item.x, item.y, item.w, item.h, item.rx ?? 2.4);
            if (item.fill) cx.fill();
            else cx.stroke();
          }
        }
      }}
    />
  );
}

// gauge.with.dots.needle.67percent
export function GaugeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4.2 17.6a9 9 0 1 1 15.6 0" },
        { kind: "path", d: "M12 14.5l4.2-4.3" },
        { kind: "circle", cx: 12, cy: 14.5, r: 1.7, fill: true },
      ]}
    />
  );
}

// square.stack.3d.up
export function LayersIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      insetRatio={0.05}
      shapes={[
        {
          kind: "path",
          d: "M10.9 3.6Q12 3 13.1 3.6L19.6 7Q20.7 7.6 19.6 8.2L13.1 11.6Q12 12.2 10.9 11.6L4.4 8.2Q3.3 7.6 4.4 7Z",
        },
        { kind: "path", d: "M3.8 12.1L10.9 15.8Q12 16.4 13.1 15.8L20.2 12.1" },
        { kind: "path", d: "M3.8 16.5L10.9 20.2Q12 20.8 13.1 20.2L20.2 16.5" },
      ]}
    />
  );
}

// doc.text (code sheet)
export function FileCodeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        {
          kind: "path",
          d: "M14.5 2.8H7.2A2.4 2.4 0 0 0 4.8 5.2v13.6a2.4 2.4 0 0 0 2.4 2.4h9.6a2.4 2.4 0 0 0 2.4-2.4V7.5Z",
        },
        { kind: "path", d: "M14.5 2.8v3.5a1.2 1.2 0 0 0 1.2 1.2h3.5" },
        { kind: "path", d: "M10 12.2L8.2 14l1.8 1.8" },
        { kind: "path", d: "M14 12.2l1.8 1.8-1.8 1.8" },
      ]}
    />
  );
}

// waveform.path.ecg
export function ActivityIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M2.5 12h4l2.7-7.2 5.2 14.4 2.8-7.2h4.3" }]}
    />
  );
}

// apple.terminal
export function TerminalSquareIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 3, y: 3.5, w: 18, h: 17, rx: 4.2 },
        { kind: "path", d: "M7.5 9.2l3 2.8-3 2.8" },
        { kind: "path", d: "M12.2 14.8h4.5" },
      ]}
    />
  );
}

// gearshape (Apple 6-tooth smooth gear)
export function SettingsIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      insetRatio={0.05}
      shapes={[
        { kind: "path", d: GEAR_PATH },
        { kind: "circle", cx: 12, cy: 12, r: 3.1 },
      ]}
    />
  );
}

interface AnimatedIconProps extends IconProps {
  trigger: () => number;
}

function AnimatedGaugeIcon(props: AnimatedIconProps) {
  const needleRad = createAnimatedValue(0);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      needleRad.set(0);
      return;
    }
    void needleRad.keyframes(
      [0, { offset: 0.32, value: -1.55 }, { offset: 0.72, value: 0.48 }, { offset: 0.88, value: -0.14 }, 0],
      { duration: 520 },
    );
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.stroke(new Path2D("M4.2 17.6a9 9 0 1 1 15.6 0"));

        cx.save();
        cx.translate(12, 14.5);
        cx.rotate(needleRad);
        cx.beginPath();
        cx.moveTo(0, 0);
        cx.lineTo(4.2, -4.3);
        cx.stroke();
        cx.restore();

        cx.beginPath();
        cx.arc(12, 14.5, 1.7, 0, Math.PI * 2);
        cx.fill();
      }}
    />
  );
}

function AnimatedLayersIcon(props: AnimatedIconProps) {
  const spread = createAnimatedValue(0);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      spread.set(0);
      return;
    }
    void spread.keyframes([0, { offset: 0.42, value: 1 }, { offset: 0.76, value: -0.18 }, 0], {
      duration: 460,
    });
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth(), 0.06);

        cx.save();
        cx.translate(0, spread.mul(-2.6));
        cx.stroke(
          new Path2D(
            "M10.9 3.6Q12 3 13.1 3.6L19.6 7Q20.7 7.6 19.6 8.2L13.1 11.6Q12 12.2 10.9 11.6L4.4 8.2Q3.3 7.6 4.4 7Z",
          ),
        );
        cx.restore();

        cx.save();
        cx.translate(0, spread.mul(-0.3));
        cx.stroke(new Path2D("M3.8 12.1L10.9 15.8Q12 16.4 13.1 15.8L20.2 12.1"));
        cx.restore();

        cx.save();
        cx.translate(0, spread.mul(2.3));
        cx.stroke(new Path2D("M3.8 16.5L10.9 20.2Q12 20.8 13.1 20.2L20.2 16.5"));
        cx.restore();
      }}
    />
  );
}

function AnimatedFileCodeIcon(props: AnimatedIconProps) {
  const spread = createAnimatedValue(0);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      spread.set(0);
      return;
    }
    void spread.keyframes(
      [0, { offset: 0.38, value: 1 }, { offset: 0.72, value: -0.22 }, { offset: 0.88, value: 0.25 }, 0],
      { duration: 460 },
    );
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.stroke(
          new Path2D(
            "M14.5 2.8H7.2A2.4 2.4 0 0 0 4.8 5.2v13.6a2.4 2.4 0 0 0 2.4 2.4h9.6a2.4 2.4 0 0 0 2.4-2.4V7.5Z",
          ),
        );
        cx.stroke(new Path2D("M14.5 2.8v3.5a1.2 1.2 0 0 0 1.2 1.2h3.5"));

        cx.save();
        cx.translate(spread.mul(-1.9), 0);
        cx.stroke(new Path2D("M10 12.2L8.2 14l1.8 1.8"));
        cx.restore();

        cx.save();
        cx.translate(spread.mul(1.9), 0);
        cx.stroke(new Path2D("M14 12.2l1.8 1.8-1.8 1.8"));
        cx.restore();
      }}
    />
  );
}

function AnimatedActivityIcon(props: AnimatedIconProps) {
  const dashOffset = createAnimatedValue(0);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      dashOffset.set(0);
      return;
    }
    dashOffset.set(48);
    void dashOffset.timing(0, { duration: 560 });
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        const pulse = new Path2D("M2.5 12h4l2.7-7.2 5.2 14.4 2.8-7.2h4.3");

        cx.save();
        cx.globalAlpha = 0.22;
        cx.stroke(pulse);
        cx.restore();

        cx.save();
        cx.setLineDash([48, 48]);
        cx.lineDashOffset = dashOffset;
        cx.stroke(pulse);
        cx.restore();
      }}
    />
  );
}

function AnimatedTerminalIcon(props: AnimatedIconProps) {
  const promptX = createAnimatedValue(0);
  const cursorAlpha = createAnimatedValue(1);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      promptX.set(0);
      cursorAlpha.set(1);
      return;
    }
    void promptX.keyframes([0, { offset: 0.4, value: 2.0 }, { offset: 0.75, value: -0.3 }, 0], {
      duration: 340,
    });
    void cursorAlpha.keyframes(
      [1, { offset: 0.22, value: 0.08 }, { offset: 0.48, value: 1 }, { offset: 0.72, value: 0.08 }, 1],
      { duration: 560 },
    );
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.beginPath();
        cx.roundRect(3, 3.5, 18, 17, 4.2);
        cx.stroke();

        cx.save();
        cx.translate(promptX, 0);
        cx.stroke(new Path2D("M7.5 9.2l3 2.8-3 2.8"));
        cx.restore();

        cx.save();
        cx.globalAlpha = cursorAlpha;
        cx.stroke(new Path2D("M12.2 14.8h4.5"));
        cx.restore();
      }}
    />
  );
}

function AnimatedSettingsIcon(props: AnimatedIconProps) {
  const gearRad = createAnimatedValue(0);
  let lastTrigger = 0;

  effect(() => {
    const n = props.trigger();
    if (n <= 0 || n === lastTrigger) return;
    lastTrigger = n;
    if (reduceMotion()) {
      gearRad.set(0);
      return;
    }
    gearRad.set(0);
    void gearRad.timing(Math.PI / 3, { duration: 460 }).then(({ finished }) => {
      if (finished) gearRad.set(0);
    });
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? DEFAULT_STROKE;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth(), 0.06);
        cx.save();
        cx.translate(12, 12);
        cx.rotate(gearRad);
        cx.translate(-12, -12);

        cx.stroke(new Path2D(GEAR_PATH));
        cx.beginPath();
        cx.arc(12, 12, 3.1, 0, Math.PI * 2);
        cx.stroke();
        cx.restore();
      }}
    />
  );
}

export function AnimatedNavIcon(props: {
  tab: NavTab;
  size?: number;
  color?: string;
  strokeWidth?: number;
  class?: string;
  trigger: () => number;
}): JSX.Element {
  switch (props.tab) {
    case "dashboard":
      return <AnimatedGaugeIcon {...props} />;
    case "groups":
      return <AnimatedLayersIcon {...props} />;
    case "profiles":
      return <AnimatedFileCodeIcon {...props} />;
    case "connections":
      return <AnimatedActivityIcon {...props} />;
    case "logs":
      return <AnimatedTerminalIcon {...props} />;
    case "settings":
      return <AnimatedSettingsIcon {...props} />;
  }
}

// play.fill
export function PlayIcon(props: IconProps) {
  const d = "M8 5.6L18.4 12 8 18.4Z";
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d, fill: true },
        { kind: "path", d, strokeWidth: 1.8 },
      ]}
    />
  );
}

// pause.fill
export function PauseIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 6.2, y: 5, w: 4.2, h: 14, rx: 2.1, fill: true },
        { kind: "rect", x: 13.6, y: 5, w: 4.2, h: 14, rx: 2.1, fill: true },
      ]}
    />
  );
}

// stop.fill
export function StopSquareIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "rect", x: 5.5, y: 5.5, w: 13, h: 13, rx: 2.6, fill: true }]}
    />
  );
}

// globe
export function GlobeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 12, cy: 12, r: 8.8 },
        { kind: "path", d: "M12 3.2c2.8 2.4 4.2 5.4 4.2 8.8s-1.4 6.4-4.2 8.8", strokeWidth: 1.55 },
        { kind: "path", d: "M12 3.2c-2.8 2.4-4.2 5.4-4.2 8.8s1.4 6.4 4.2 8.8", strokeWidth: 1.55 },
        { kind: "path", d: "M3.4 12h17.2", strokeWidth: 1.55 },
        { kind: "path", d: "M5.2 7.8h13.6", strokeWidth: 1.4 },
        { kind: "path", d: "M5.2 16.2h13.6", strokeWidth: 1.4 },
      ]}
    />
  );
}

// chevron.right + _
export function TerminalIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4.5 16.5l5.5-5-5.5-5" },
        { kind: "path", d: "M12 17.5h7.5" },
      ]}
    />
  );
}

// arrow.counterclockwise
export function RotateCcwIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4.95 10.71 A7.3 7.3 0 1 0 9.50 5.74" },
        { kind: "path", d: "M11.58 2.09 L9.50 5.74 L13.44 7.20" },
      ]}
    />
  );
}

// bolt.fill
export function ZapIcon(props: IconProps) {
  const d = "M13.4 2.4L5.8 13h5.6l-.8 8.6L18.2 11h-5.6Z";
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d, fill: true },
        { kind: "path", d, strokeWidth: props.strokeWidth ?? 1.1 },
      ]}
    />
  );
}

// plus
export function PlusIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M12 4.8v14.4M4.8 12h14.4" }]}
    />
  );
}

// arrow.clockwise
export function RefreshCwIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M19.05 10.71 A7.3 7.3 0 1 1 14.50 5.74" },
        { kind: "path", d: "M12.42 2.09 L14.50 5.74 L10.56 7.20" },
      ]}
    />
  );
}

// square.and.pencil
export function EditIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        {
          kind: "path",
          d: "M11.5 4.5H6.5A2 2 0 0 0 4.5 6.5v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-5",
        },
        {
          kind: "path",
          d: "M18.6 3.5l1.9 1.9-7.9 7.9-3 .9.9-3Z",
          strokeWidth: 1.85,
        },
      ]}
    />
  );
}

// trash
export function TrashIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M3.8 6.6h16.4" },
        { kind: "path", d: "M9.2 6.6V4.8a1.4 1.4 0 0 1 1.4-1.4h2.8a1.4 1.4 0 0 1 1.4 1.4v1.8" },
        { kind: "path", d: "M5.4 6.6l1.1 12.2a2 2 0 0 0 2 1.8h7a2 2 0 0 0 2-1.8l1.1-12.2" },
        { kind: "path", d: "M10.3 10.6v5.9M13.7 10.6v5.9", strokeWidth: 1.55 },
      ]}
    />
  );
}

// eye
export function EyeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M2.4 12s3.7-6.2 9.6-6.2S21.6 12 21.6 12s-3.7 6.2-9.6 6.2S2.4 12 2.4 12Z" },
        { kind: "circle", cx: 12, cy: 12, r: 2.7 },
      ]}
    />
  );
}

// eye.slash
export function EyeOffIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4.0 4.0 L20.0 20.0" },
        { kind: "path", d: "M9.9 6.1A9.8 9.8 0 0 1 12 5.8c5.9 0 9.6 6.2 9.6 6.2a16.8 16.8 0 0 1-3.1 3.7" },
        { kind: "path", d: "M6.2 8.2A16.5 16.5 0 0 0 2.4 12s3.7 6.2 9.6 6.2a9.8 9.8 0 0 0 4.2-.9" },
        { kind: "path", d: "M10.2 10.2a2.7 2.7 0 0 0 3.6 3.6" },
      ]}
    />
  );
}

// macwindow
export function AppWindowIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 3.2, y: 4.6, w: 17.6, h: 14.8, rx: 3.0 },
        { kind: "path", d: "M3.2 8.8h17.6" },
        { kind: "circle", cx: 6.4, cy: 6.7, r: 0.75, fill: true },
        { kind: "circle", cx: 8.8, cy: 6.7, r: 0.75, fill: true },
      ]}
    />
  );
}

// magnifyingglass
export function SearchIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 10.6, cy: 10.6, r: 6.6 },
        { kind: "path", d: "M15.4 15.4L20 20" },
      ]}
    />
  );
}

// chevron.down
export function ChevronDownIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M6.5 9.2L12 14.8l5.5-5.6" }]} />;
}

// chevron.left
export function ChevronLeftIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M14.8 6.5L9.2 12l5.6 5.5" }]} />;
}

// chevron.right
export function ChevronRightIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M9.2 6.5L14.8 12l-5.6 5.5" }]} />;
}

// chevron.up
export function ChevronUpIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M6.5 14.8L12 9.2l5.5 5.6" }]} />;
}

// chevron.up.chevron.down
export function ChevronsUpDownIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M7.5 9.2L12 4.8l4.5 4.4" },
        { kind: "path", d: "M7.5 14.8L12 19.2l4.5-4.4" },
      ]}
    />
  );
}

// collapse chevrons inward
export function ChevronsDownUpIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M7.5 4.8L12 9.2l4.5-4.4" },
        { kind: "path", d: "M7.5 19.2L12 14.8l4.5-4.4" },
      ]}
    />
  );
}

// arrow.up.arrow.down
export function ArrowUpDownIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M8 18.8V5.2M4.5 8.7L8 5.2l3.5 3.5" },
        { kind: "path", d: "M16 5.2v13.6M12.5 15.3L16 18.8l3.5-3.5" },
      ]}
    />
  );
}

// link with diagonal slash and clean negative-space gap
export function UnlinkIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4 4l16 16" },
        { kind: "path", d: "M10 15.8H7.2a3.8 3.8 0 0 1-3.29-5.7" },
        { kind: "path", d: "M14 8.2h2.8a3.8 3.8 0 0 1 3.29 5.7" },
      ]}
    />
  );
}

// checkmark
export function CheckIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M5.2 12.6l4.4 4.5L18.8 7.2" }]} />;
}

// doc.on.doc
export function CopyIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 8.8, y: 8.2, w: 11, h: 12.6, rx: 2.5 },
        {
          kind: "path",
          d: "M6.2 15.8h-.5a2.3 2.3 0 0 1-2.3-2.3V5.6a2.3 2.3 0 0 1 2.3-2.3h6.8a2.3 2.3 0 0 1 2.3 2.3v.5",
        },
      ]}
    />
  );
}

// xmark
export function XIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M6.2 6.2l11.6 11.6M17.8 6.2L6.2 17.8" }]}
    />
  );
}

// square.and.arrow.up
export function UploadIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M5 12v5.5A2.5 2.5 0 0 0 7.5 20h9a2.5 2.5 0 0 0 2.5-2.5V12" },
        { kind: "path", d: "M12 14.5V4M8 8l4-4 4 4" },
      ]}
    />
  );
}

// square.and.arrow.down
export function DownloadIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M5 12v5.5A2.5 2.5 0 0 0 7.5 20h9a2.5 2.5 0 0 0 2.5-2.5V12" },
        { kind: "path", d: "M12 4v10.5M8 10.5l4 4 4-4" },
      ]}
    />
  );
}

// arrow.up.right.square
export function ExternalLinkIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M14.5 4h5.5v5.5M11.5 12.5L19.8 4.2" },
        {
          kind: "path",
          d: "M19 13.5v4a2.5 2.5 0 0 1-2.5 2.5h-10A2.5 2.5 0 0 1 4 17.5v-10A2.5 2.5 0 0 1 6.5 5h4",
        },
      ]}
    />
  );
}

// shield
export function ShieldIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        {
          kind: "path",
          d: "M12 2.8c2.6 1.7 5.2 2.5 7.6 2.8v6.1c0 4.6-3.1 7.8-7.6 9.5-4.5-1.7-7.6-4.9-7.6-9.5V5.6c2.4-.3 5-1.1 7.6-2.8Z",
        },
      ]}
    />
  );
}

// slider.horizontal.3
export function SlidersIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M3.8 5.5h3.25M10.95 5.5h9.25" },
        { kind: "circle", cx: 9, cy: 5.5, r: 1.95 },
        { kind: "path", d: "M3.8 12h9.45M17.15 12h3.05" },
        { kind: "circle", cx: 15.2, cy: 12, r: 1.95 },
        { kind: "path", d: "M3.8 18.5h4.75M12.45 18.5h7.75" },
        { kind: "circle", cx: 10.5, cy: 18.5, r: 1.95 },
      ]}
    />
  );
}

// folder
export function FolderIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        {
          kind: "path",
          d: "M3.5 6.8A2.3 2.3 0 0 1 5.8 4.5h3.9a2 2 0 0 1 1.5.7l1.2 1.4a1.5 1.5 0 0 0 1.1.5h4.7a2.3 2.3 0 0 1 2.3 2.3v8.2a2.3 2.3 0 0 1-2.3 2.3H5.8a2.3 2.3 0 0 1-2.3-2.3Z",
        },
      ]}
    />
  );
}

// ellipsis (more horizontal)
export function MoreHorizontalIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 5.5, cy: 12, r: 1.5 },
        { kind: "circle", cx: 12, cy: 12, r: 1.5 },
        { kind: "circle", cx: 18.5, cy: 12, r: 1.5 },
      ]}
    />
  );
}

// Carton-style GitHub Octocat mark (16x16 grid)
const GITHUB_OCTOCAT_PATH =
  "M8 0 C3.58 0 0 3.58 0 8 C0 11.54 2.29 14.53 5.47 15.59 C5.87 15.66 6.02 15.42 6.02 15.21 C6.02 15.02 6.01 14.39 6.01 13.72 C4 14.09 3.48 13.23 3.32 12.78 C3.23 12.55 2.84 11.84 2.5 11.65 C2.22 11.5 1.82 11.13 2.49 11.12 C3.12 11.11 3.57 11.7 3.72 11.94 C4.44 13.15 5.59 12.81 6.05 12.6 C6.12 12.08 6.33 11.73 6.56 11.53 C4.78 11.33 2.92 10.64 2.92 7.58 C2.92 6.71 3.23 5.99 3.74 5.43 C3.66 5.23 3.38 4.41 3.82 3.31 C3.82 3.31 4.49 3.1 6.02 4.13 C6.66 3.95 7.34 3.86 8.02 3.86 C8.7 3.86 9.38 3.95 10.02 4.13 C11.55 3.09 12.22 3.31 12.22 3.31 C12.66 4.41 12.38 5.23 12.3 5.43 C12.81 5.99 13.12 6.7 13.12 7.58 C13.12 10.65 11.25 11.33 9.47 11.53 C9.76 11.78 10.01 12.26 10.01 13.01 C10.01 14.08 10 14.94 10 15.21 C10 15.42 10.15 15.67 10.55 15.59 C13.71 14.53 16 11.53 16 8 C16 3.58 12.42 0 8 0 Z";

export function GitHubIcon(props: IconProps) {
  const size = () => props.size ?? 16;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        const col = useResolvedIconColor(props.color);
        const s = Math.min(dim.width, dim.height) / 16;
        const offsetX = (dim.width - 16 * s) / 2;
        const offsetY = (dim.height - 16 * s) / 2;
        cx.translate(offsetX, offsetY);
        cx.scale(s, s);
        cx.fillStyle = col;
        cx.fill(new Path2D(GITHUB_OCTOCAT_PATH));
      }}
    />
  );
}

// Carton-style Telegram badge (240x240 grid, multi-color gradient + paper plane)
const TELEGRAM_SHADOW_PATH =
  "M81.229 128.772l14.237 39.406s1.78 3.687 3.686 3.687 30.255-29.492 30.255-29.492l31.525-60.89L81.737 118.6Z";
const TELEGRAM_FOLD_PATH =
  "M100.106 138.878l-2.733 29.046s-1.144 8.9 7.754 0 17.415-15.763 17.415-15.763";
const TELEGRAM_PLANE_PATH =
  "M81.486 130.178L52.2 120.636s-3.5-1.42-2.373-4.64c.232-.664.7-1.229 2.1-2.2 6.489-4.523 120.106-45.36 120.106-45.36s3.208-1.081 5.1-.362a2.766 2.766 0 0 1 1.885 2.055 9.357 9.357 0 0 1 .254 2.585c-.009.752-.1 1.449-.169 2.542-.692 11.165-21.4 94.493-21.4 94.493s-1.239 4.876-5.678 5.043A8.13 8.13 0 0 1 146.1 172.5c-8.711-7.493-38.819-27.727-45.472-32.177a1.27 1.27 0 0 1-.546-.9c-.093-.469.417-1.05.417-1.05s52.426-46.6 53.821-51.492c.108-.379-.3-.566-.848-.4-3.482 1.281-63.844 39.4-70.506 43.607a3.21 3.21 0 0 1-1.48.09Z";

export function TelegramIcon(props: IconProps) {
  const size = () => props.size ?? 16;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        const s = Math.min(dim.width, dim.height) / 240;
        const offsetX = (dim.width - 240 * s) / 2;
        const offsetY = (dim.height - 240 * s) / 2;
        cx.translate(offsetX, offsetY);
        cx.scale(s, s);

        const grad = cx.createLinearGradient(120, 240, 120, 0);
        grad.addColorStop(0, "#1D93D2");
        grad.addColorStop(1, "#38B0E3");
        cx.beginPath();
        cx.arc(120, 120, 120, 0, Math.PI * 2);
        cx.fillStyle = grad;
        cx.fill();

        cx.fillStyle = "#C8DAEA";
        cx.fill(new Path2D(TELEGRAM_SHADOW_PATH));

        cx.fillStyle = "#A9C6D8";
        cx.fill(new Path2D(TELEGRAM_FOLD_PATH));

        cx.fillStyle = "#FFFFFF";
        cx.fill(new Path2D(TELEGRAM_PLANE_PATH));
      }}
    />
  );
}

export function QrCodeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4z" },
        { kind: "path", d: "M14 14h3v3h-3zM18 14h2v2M14 19h2v1M19 18h1v2h-2" },
      ]}
    />
  );
}

export function BarChartIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4 20h16" },
        { kind: "path", d: "M7 20v-7M12 20V6M17 20v-10" },
      ]}
    />
  );
}
