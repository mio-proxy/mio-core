import { Canvas, Path2D, colorScheme } from "nsh";
import { preferences } from "../store";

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
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M13 2L4 14h7l-1 8 10-12h-7Z" }]} />;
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

export function ChevronRightIcon(props: IconProps) {
  return <VectorIcon {...props} shapes={[{ kind: "path", d: "M9 6l6 6-6 6" }]} />;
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
