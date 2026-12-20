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
  | { kind: "path"; d: string; fill?: boolean }
  | { kind: "circle"; cx: number; cy: number; r: number; fill?: boolean }
  | { kind: "rect"; x: number; y: number; w: number; h: number; rx?: number; fill?: boolean };

export function useResolvedIconColor(explicit?: string): string {
  if (explicit) return explicit;
  const pref = preferences().theme;
  const dark = pref === "dark" || (pref === "system" && colorScheme() === "dark");
  return dark ? "#F5F5F7" : "#1D1D1F";
}

function VectorIcon(props: IconProps & { shapes: ShapeSpec[] }) {
  const size = () => props.size ?? 16;
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        const col = useResolvedIconColor(props.color);
        const s = Math.min(dim.width, dim.height) / 24;
        cx.scale(s, s);
        cx.strokeStyle = col;
        cx.fillStyle = col;
        cx.lineWidth = strokeWidth();
        cx.lineCap = "round";
        cx.lineJoin = "round";

        for (const item of props.shapes) {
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
            cx.roundRect(item.x, item.y, item.w, item.h, item.rx ?? 2);
            if (item.fill) cx.fill();
            else cx.stroke();
          }
        }
      }}
    />
  );
}

export function GaugeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M12 14l4-4" },
        { kind: "path", d: "M3.34 19a10 10 0 1 1 17.32 0" },
        { kind: "circle", cx: 12, cy: 14, r: 1.5, fill: true },
      ]}
    />
  );
}

export function LayersIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M12 3l9 4.5-9 4.5-9-4.5Z" },
        { kind: "path", d: "M3 12l9 4.5 9-4.5" },
        { kind: "path", d: "M3 16.5L12 21l9-4.5" },
      ]}
    />
  );
}

export function FileCodeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z" },
        { kind: "path", d: "M14 2v6h6" },
        { kind: "path", d: "M10 13l-2 2 2 2" },
        { kind: "path", d: "M14 17l2-2-2-2" },
      ]}
    />
  );
}

export function ActivityIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M22 12h-4l-3 9L9 3l-3 9H2" }]}
    />
  );
}

export function TerminalSquareIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 3, y: 3, w: 18, h: 18, rx: 4 },
        { kind: "path", d: "M7 15l3-3-3-3" },
        { kind: "path", d: "M12 15h5" },
      ]}
    />
  );
}

export function SettingsIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 12, cy: 12, r: 3.2 },
        {
          kind: "path",
          d: "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.79 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z",
        },
      ]}
    />
  );
}

interface AnimatedIconProps extends IconProps {
  trigger: () => number;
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
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.stroke(new Path2D("M3.34 19a10 10 0 1 1 17.32 0"));

        cx.save();
        cx.translate(12, 14);
        cx.rotate(needleRad);
        cx.beginPath();
        cx.moveTo(0, 0);
        cx.lineTo(4, -4);
        cx.stroke();
        cx.restore();

        cx.beginPath();
        cx.arc(12, 14, 1.5, 0, Math.PI * 2);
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
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth(), 0.06);

        cx.save();
        cx.translate(0, spread.mul(-2.8));
        cx.stroke(new Path2D("M12 3l9 4.5-9 4.5-9-4.5Z"));
        cx.restore();

        cx.save();
        cx.translate(0, spread.mul(-0.35));
        cx.stroke(new Path2D("M3 12l9 4.5 9-4.5"));
        cx.restore();

        cx.save();
        cx.translate(0, spread.mul(2.5));
        cx.stroke(new Path2D("M3 16.5L12 21l9-4.5"));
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
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.stroke(new Path2D("M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"));
        cx.stroke(new Path2D("M14 2v6h6"));

        cx.save();
        cx.translate(spread.mul(-2.1), 0);
        cx.stroke(new Path2D("M10 13l-2 2 2 2"));
        cx.restore();

        cx.save();
        cx.translate(spread.mul(2.1), 0);
        cx.stroke(new Path2D("M14 17l2-2-2-2"));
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
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        const pulse = new Path2D("M2 12h4l3-9 6 18 3-9h4");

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
    void promptX.keyframes([0, { offset: 0.4, value: 2.2 }, { offset: 0.75, value: -0.3 }, 0], {
      duration: 340,
    });
    void cursorAlpha.keyframes(
      [1, { offset: 0.22, value: 0.08 }, { offset: 0.48, value: 1 }, { offset: 0.72, value: 0.08 }, 1],
      { duration: 560 },
    );
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? 1.8;

  return (
    <Canvas
      class={props.class}
      style={{ width: size(), height: size() }}
      draw={(cx, dim) => {
        setupIconCanvas(cx, dim, props.color, strokeWidth());
        cx.beginPath();
        cx.roundRect(3, 3, 18, 18, 4);
        cx.stroke();

        cx.save();
        cx.translate(promptX, 0);
        cx.stroke(new Path2D("M7 15l3-3-3-3"));
        cx.restore();

        cx.save();
        cx.globalAlpha = cursorAlpha;
        cx.stroke(new Path2D("M12 15h5"));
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
    void gearRad.timing(Math.PI / 2, { duration: 460 }).then(({ finished }) => {
      if (finished) gearRad.set(0);
    });
  });

  const size = () => props.size ?? 17;
  const strokeWidth = () => props.strokeWidth ?? 1.8;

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

        cx.beginPath();
        cx.arc(12, 12, 3.2, 0, Math.PI * 2);
        cx.stroke();
        cx.stroke(
          new Path2D(
            "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.79 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z",
          ),
        );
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

export function PlayIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M7 5.5v13l11-6.5Z", fill: true }]} />;
}

export function PauseIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 6, y: 5, w: 4, h: 14, rx: 1.5, fill: true },
        { kind: "rect", x: 14, y: 5, w: 4, h: 14, rx: 1.5, fill: true },
      ]}
    />
  );
}

export function GlobeIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 12, cy: 12, r: 9 },
        { kind: "path", d: "M3.6 9h16.8M3.6 15h16.8" },
        { kind: "path", d: "M12 3a13 13 0 0 1 0 18M12 3a13 13 0 0 0 0 18" },
      ]}
    />
  );
}

export function TerminalIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M4 17l6-6-6-6" },
        { kind: "path", d: "M12 19h8" },
      ]}
    />
  );
}

export function RotateCcwIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M3 12a9 9 0 1 0 3-6.7L3 8" },
        { kind: "path", d: "M3 3v5h5" },
      ]}
    />
  );
}

export function ZapIcon(props: IconProps) {
  const d = "M13.4 2.4L5.8 13h5.6l-.8 8.6L18.2 11h-5.6Z";
  return (
    <VectorIcon
      {...props}
      strokeWidth={props.strokeWidth ?? 1.1}
      shapes={[
        { kind: "path", d, fill: true },
        { kind: "path", d },
      ]}
    />
  );
}

export function PlusIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M12 5v14M5 12h14" }]} />;
}

export function RefreshCwIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M21 12a9 9 0 0 0-15.5-6.3L3 8" },
        { kind: "path", d: "M3 3v5h5" },
        { kind: "path", d: "M3 12a9 9 0 0 0 15.5 6.3L21 16" },
        { kind: "path", d: "M21 21v-5h-5" },
      ]}
    />
  );
}

export function EditIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M12 20h9" },
        { kind: "path", d: "M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" },
      ]}
    />
  );
}

export function TrashIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M3 6h18" },
        { kind: "path", d: "M8 6V4h8v2" },
        { kind: "path", d: "M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6" },
      ]}
    />
  );
}

export function SearchIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "circle", cx: 11, cy: 11, r: 7 },
        { kind: "path", d: "M20 20l-4.2-4.2" },
      ]}
    />
  );
}

export function ChevronDownIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M6 9l6 6 6-6" }]} />;
}

export function ChevronLeftIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M15 18l-6-6 6-6" }]} />;
}

export function ChevronRightIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M9 6l6 6-6 6" }]} />;
}

export function ChevronUpIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M18 15l-6-6-6 6" }]} />;
}

export function ChevronsUpDownIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M7 15l5 5 5-5" },
        { kind: "path", d: "M7 9l5-5 5 5" },
      ]}
    />
  );
}

export function ChevronsDownUpIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M7 20l5-5 5 5" },
        { kind: "path", d: "M7 4l5 5 5-5" },
      ]}
    />
  );
}

export function ArrowUpDownIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M7 16V4M7 4L3 8M7 4l4 4" },
        { kind: "path", d: "M17 8v12M17 20l4-4M17 20l-4-4" },
      ]}
    />
  );
}

export function UnlinkIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M15 7h2a4.5 4.5 0 0 1 0 9h-2" },
        { kind: "path", d: "M9 16H7a4.5 4.5 0 0 1 0-9h2" },
        { kind: "path", d: "M4 4l16 16" },
      ]}
    />
  );
}

export function CheckIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M20 6L9 17l-5-5" }]} />;
}

export function CopyIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "rect", x: 9, y: 9, w: 12, h: 12, rx: 2 },
        { kind: "path", d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" },
      ]}
    />
  );
}

export function XIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M18 6L6 18M6 6l12 12" }]} />;
}

export function UploadIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M12 17V5M7 10l5-5 5 5" },
        { kind: "path", d: "M5 20h14" },
      ]}
    />
  );
}

export function DownloadIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M12 5v12M7 12l5 5 5-5" },
        { kind: "path", d: "M5 20h14" },
      ]}
    />
  );
}

export function ExternalLinkIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[
        { kind: "path", d: "M15 3h6v6M10 14L21 3" },
        { kind: "path", d: "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" },
      ]}
    />
  );
}

export function ShieldIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z" }]}
    />
  );
}

export function SlidersIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M2 14h4M10 8h4M18 16h4" }]}
    />
  );
}

export function FolderIcon(props: IconProps) {
  return (
    <VectorIcon
      {...props}
      shapes={[{ kind: "path", d: "M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" }]}
    />
  );
}
