import { reduceMotion, type Motion } from "nsh";
import type { NavTab } from "./types";

export const MOTION_DURATION = {
  instant: 120,
  fast: 180,
  base: 220,
  slow: 280,
} as const;

export const MOTION_SPRING = {
  selection: { stiffness: 420, damping: 32, mass: 0.78 },
  settle: { stiffness: 360, damping: 28, mass: 0.82 },
} as const;

export const POPUP_TRANSITION_CLASS = "transition-all duration-150 motion-reduce:transition-none";

export const POPUP_MOTION_PROPS = {
  popupStartingClass: "opacity-0 scale-[0.96] -translate-y-1",
  popupEndingClass: "opacity-0 scale-[0.97] -translate-y-0.5",
} as const;

/**
 * Play a single-shot SF-Symbols-inspired micro-animation for a newly selected sidebar icon.
 * Rests immediately at idle (0 FPS) once finished and respects `reduceMotion()`.
 */
export function playNavIconEffect(motion: Motion, tabId: NavTab): void {
  if (reduceMotion()) {
    motion.reset();
    return;
  }
  if (tabId === "settings") {
    void motion.play({
      keyframes: [
        { rotate: 0, scale: 1 },
        { rotate: 38, scale: 1.1, offset: 0.5 },
        { rotate: 0, scale: 1 },
      ],
      duration: MOTION_DURATION.slow,
    });
    return;
  }
  void motion.play({
    keyframes: [
      { scale: 1, translateY: 0 },
      { scale: 1.16, translateY: -1.5, offset: 0.42 },
      { scale: 0.96, translateY: 0.5, offset: 0.75 },
      { scale: 1, translateY: 0 },
    ],
    duration: 240,
  });
}

/**
 * Single-shot Down-up glyph swap matching Apple SF Symbols Replace semantics.
 */
export function playGlyphReplace(motion: Motion): void {
  if (reduceMotion()) {
    motion.reset();
    return;
  }
  void motion.play({
    keyframes: [
      { opacity: 0.2, scale: 0.72 },
      { opacity: 1, scale: 1.08, offset: 0.65 },
      { opacity: 1, scale: 1 },
    ],
    duration: 200,
  });
}

/**
 * Subtle single-shot acknowledgement bounce on a control wrapper when an action succeeds.
 */
export function playActionAck(motion: Motion): void {
  if (reduceMotion()) {
    return;
  }
  void motion.play({
    keyframes: [
      { scale: 1 },
      { scale: 1.035, offset: 0.45 },
      { scale: 1 },
    ],
    duration: 210,
  });
}
