import { colorScheme } from "nsh";
import { preferences } from "./store";
import type { AccentColor } from "./types";
import type { TranslationKey } from "./i18n";

export interface AccentPreset {
  id: AccentColor;
  labelKey: TranslationKey;
  swatchLight: string;
  swatchDark: string;
  solidLight: string;
  solidDark: string;
  iconLight: string;
  iconDark: string;
  softLight: string;
  softDark: string;
}

export const ACCENT_PRESETS: AccentPreset[] = [
  {
    id: "blue",
    labelKey: "accentBlue",
    swatchLight: "#007AFF",
    swatchDark: "#0A84FF",
    solidLight: "#007AFF",
    solidDark: "#0A84FF",
    iconLight: "#007AFF",
    iconDark: "#0A84FF",
    softLight: "rgba(0, 122, 255, 0.12)",
    softDark: "rgba(10, 132, 255, 0.18)",
  },
  {
    id: "graphite",
    labelKey: "accentGraphite",
    swatchLight: "#6E6E73",
    swatchDark: "#8E8E93",
    solidLight: "#636366",
    solidDark: "#7C7C82",
    iconLight: "#1D1D1F",
    iconDark: "#F5F5F7",
    softLight: "rgba(110, 110, 115, 0.14)",
    softDark: "rgba(142, 142, 147, 0.22)",
  },
  {
    id: "purple",
    labelKey: "accentPurple",
    swatchLight: "#8764B8",
    swatchDark: "#A183CB",
    solidLight: "#8764B8",
    solidDark: "#A183CB",
    iconLight: "#8764B8",
    iconDark: "#A183CB",
    softLight: "rgba(135, 100, 184, 0.14)",
    softDark: "rgba(161, 131, 203, 0.22)",
  },
  {
    id: "orange",
    labelKey: "accentOrange",
    swatchLight: "#FF9500",
    swatchDark: "#FF9F0A",
    solidLight: "#FF9500",
    solidDark: "#FF9F0A",
    iconLight: "#D97706",
    iconDark: "#FF9F0A",
    softLight: "rgba(255, 149, 0, 0.14)",
    softDark: "rgba(255, 159, 10, 0.18)",
  },
  {
    id: "green",
    labelKey: "accentGreen",
    swatchLight: "#28A745",
    swatchDark: "#30D158",
    solidLight: "#28A745",
    solidDark: "#30D158",
    iconLight: "#248A3D",
    iconDark: "#30D158",
    softLight: "rgba(40, 167, 69, 0.13)",
    softDark: "rgba(48, 209, 88, 0.18)",
  },
];

export function isDarkAppearance(): boolean {
  const pref = preferences().theme;
  return pref === "dark" || (pref === "system" && colorScheme() === "dark");
}

export function useAccentPalette() {
  const dark = isDarkAppearance();
  const id = preferences().accentColor ?? "blue";
  const preset = ACCENT_PRESETS.find((p) => p.id === id) ?? ACCENT_PRESETS[0]!;
  return {
    id: preset.id,
    dark,
    swatch: dark ? preset.swatchDark : preset.swatchLight,
    solid: dark ? preset.solidDark : preset.solidLight,
    icon: dark ? preset.iconDark : preset.iconLight,
    softBg: dark ? preset.softDark : preset.softLight,
  };
}
