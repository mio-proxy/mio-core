import {
  Canvas,
  Text,
  View,
  createAnimatedValue,
  createMotion,
  effect,
  platform,
  reduceMotion,
  signal,
  type TextStyle,
  type ViewStyle,
} from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Progress, Select, Switch, type SelectItem } from "nsh/base";
import { isFrostedHudBackdrop, isWindowsAcrylic } from "../config";
import { MOTION_DURATION, POPUP_MOTION_PROPS, POPUP_TRANSITION_CLASS } from "../motion";
import { dismissToast, preferences, privilegeStatus, toasts } from "../store";
import { isDarkAppearance, useAccentPalette } from "../theme";
import type { ServiceStatus, ToastItem } from "../types";
import { CheckIcon, ChevronDownIcon, XIcon } from "./Icons";

export function isDark(): boolean {
  return isDarkAppearance();
}

export function isWinAcrylic(): boolean {
  return isWindowsAcrylic(preferences().windowBackdrop, privilegeStatus().platform);
}

export function isFrostedGlass(): boolean {
  return isFrostedHudBackdrop(preferences().windowBackdrop, privilegeStatus().platform);
}

export function cardSurfaceClass(): string {
  if (!platform.desktop) {
    return "bg-white dark:bg-[#1C1C1E]";
  }
  return isFrostedGlass()
    ? "bg-white/46 dark:bg-white/[0.08] border border-white/45 dark:border-white/[0.12] shadow-[0_1px_3px_rgba(0,0,0,0.06)] dark:shadow-[0_2px_10px_rgba(0,0,0,0.22)]"
    : "bg-white/84 dark:bg-[#2B2B2E]/78 border border-black/[0.06] dark:border-white/[0.09] shadow-[0_1px_3px_rgba(0,0,0,0.045)] dark:shadow-[0_2px_10px_rgba(0,0,0,0.24)]";
}

export function inputSurfaceClass(): string {
  if (!platform.desktop) {
    return "bg-[#E5E5EA]/75 dark:bg-[#1C1C1E]";
  }
  return isFrostedGlass()
    ? "bg-white/46 dark:bg-white/[0.08] border border-white/40 dark:border-white/[0.12]"
    : "bg-white/84 dark:bg-[#2B2B2E]/78 border border-black/[0.07] dark:border-white/[0.09]";
}

export function PageTransition(props: { keyId: () => string; children: JSX.Element }) {
  const motion = createMotion({
    initial: { opacity: 1, translateY: 0 },
  });
  let lastKey = "";

  effect(() => {
    const nextKey = props.keyId();
    if (!lastKey) {
      lastKey = nextKey;
      return;
    }
    if (nextKey === lastKey) return;
    lastKey = nextKey;
    if (reduceMotion()) {
      motion.reset();
      return;
    }
    void motion.play({
      keyframes: [
        { opacity: 0.15, translateY: 7 },
        { opacity: 1, translateY: 0 },
      ],
      duration: MOTION_DURATION.fast,
    });
  });

  return (
    <View class="flex-1 min-h-0 min-w-0" style={motion.style}>
      {props.children}
    </View>
  );
}

export function AppleCard(props: {
  title?: string;
  subtitle?: string;
  right?: JSX.Element;
  icon?: JSX.Element;
  class?: string;
  bodyClass?: string;
  style?: ViewStyle;
  children?: JSX.Element;
}) {
  const isMobile = !platform.desktop;
  if (isMobile) {
    return (
      <View class={`flex-col min-w-0 ${props.class ?? ""}`} style={props.style}>
        {(props.title || props.right) && (
          <View class="flex-row items-center justify-between gap-2 px-3 pb-2">
            <View class="flex-row items-center gap-1.5 min-w-0 flex-1">
              {props.icon}
              <View class="min-w-0 flex-1">
                {props.title && (
                  <Text class="text-[14px] font-medium text-[#636366] dark:text-[#AEAEB2] truncate">
                    {props.title}
                  </Text>
                )}
                {Boolean(props.subtitle) && (
                  <Text class="text-[13px] text-[#636366] dark:text-[#AEAEB2] truncate">
                    {props.subtitle}
                  </Text>
                )}
              </View>
            </View>
            {props.right && <View class="shrink-0 flex-row items-center gap-1.5">{props.right}</View>}
          </View>
        )}
        <View class={`rounded-[16px] bg-white dark:bg-[#1C1C1E] px-4 py-4 min-w-0 ${props.bodyClass ?? ""}`}>
          {props.children}
        </View>
      </View>
    );
  }
  return (
    <View
      class={`rounded-[14px] ${cardSurfaceClass()} min-w-0 ${props.class ?? ""}`}
      style={props.style}
    >
      {(props.title || props.right) && (
        <View class={`flex-row items-center justify-between gap-2 ${isMobile ? "px-4 pt-4 pb-2.5" : "px-4 pt-3.5 pb-2"}`}>
          <View class="flex-row items-center gap-2 min-w-0 flex-1">
            {props.icon}
            <View class="min-w-0 flex-1">
              {props.title && (
                <Text class={`${isMobile ? "text-[16px]" : "text-[13px]"} font-semibold tracking-[-0.01em] text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
                  {props.title}
                </Text>
              )}
              {Boolean(props.subtitle) && (
                <Text class={`${isMobile ? "text-[13px]" : "text-[11px]"} text-[#5C5C62] dark:text-[#98989D] truncate`}>
                  {props.subtitle}
                </Text>
              )}
            </View>
          </View>
          {props.right && <View class="shrink-0 flex-row items-center gap-1.5">{props.right}</View>}
        </View>
      )}
      <View class={`px-4 pb-4 ${props.title || props.right ? "pt-1" : "pt-4"} ${props.bodyClass ?? ""}`}>
        {props.children}
      </View>
    </View>
  );
}

function buildTooltipElement(text?: string): JSX.Element | undefined {
  if (!text) return undefined;
  return (
    <View class="px-2 py-1 rounded-[7px] bg-[#1D1D1F]/92 dark:bg-[#2C2C2E]/96 border border-white/10 shadow-[0_4px_12px_rgba(0,0,0,0.22)]">
      <Text class="text-[11px] font-medium text-white">{text}</Text>
    </View>
  );
}

export function AppleButton(props: {
  label?: string;
  icon?: JSX.Element;
  variant?: "primary" | "secondary" | "ghost" | "destructive";
  size?: "sm" | "md";
  disabled?: boolean;
  onPress?: () => void;
  class?: string;
  accessibilityLabel?: string;
  tooltip?: string;
}) {
  const isMobile = !platform.desktop;
  const variant = () => props.variant ?? "secondary";
  const size = () => props.size ?? "md";
  const accent = () => useAccentPalette();

  const baseCls = isMobile
    ? "flex-row items-center justify-center gap-1.5 rounded-[12px] transition-all duration-150 active:scale-[0.97] motion-reduce:active:scale-100 motion-reduce:transition-none disabled:opacity-45 shrink-0"
    : "flex-row items-center justify-center gap-1.5 rounded-[9px] transition-all duration-150 active:scale-[0.97] motion-reduce:active:scale-100 motion-reduce:transition-none disabled:opacity-45 shrink-0";
  const sizeCls = () =>
    isMobile
      ? size() === "sm"
        ? "h-[40px] px-4"
        : "h-[46px] px-5"
      : size() === "sm"
        ? "h-[28px] px-2.5"
        : "h-[33px] px-3.5";
  const variantCls = () => {
    if (isMobile) {
      switch (variant()) {
        case "primary":
          return "active:opacity-85";
        case "destructive":
          return "bg-[#FF3B30]/12 active:bg-[#FF3B30]/20 dark:bg-[#FF453A]/16 dark:active:bg-[#FF453A]/24";
        case "ghost":
          return "bg-transparent active:bg-black/[0.06] dark:active:bg-white/[0.10]";
        default:
          return "bg-black/[0.06] active:bg-black/[0.11] dark:bg-[#2C2C2E] dark:active:bg-[#3A3A3C]";
      }
    }
    switch (variant()) {
      case "primary":
        return "hover:opacity-92 active:opacity-85 border border-white/[0.18] shadow-[0_1px_2px_rgba(0,0,0,0.16)]";
      case "destructive":
        return "bg-white hover:bg-[#FF3B30]/[0.06] border border-[#FF3B30]/25 shadow-[0_1px_1.5px_rgba(0,0,0,0.04)] dark:bg-[#FF453A]/12 dark:hover:bg-[#FF453A]/18 dark:border-[#FF453A]/28";
      case "ghost":
        return "bg-transparent hover:bg-black/[0.05] dark:hover:bg-white/[0.08]";
      default:
        return isFrostedGlass()
          ? "bg-white/58 hover:bg-white/76 active:bg-white/48 border border-black/[0.09] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:active:bg-white/[0.07] dark:border-white/[0.13]"
          : "bg-white hover:bg-[#FAFAFC] active:bg-[#F2F2F5] border border-black/[0.12] shadow-[0_1px_1.5px_rgba(0,0,0,0.06)] dark:bg-white/[0.11] dark:hover:bg-white/[0.15] dark:active:bg-white/[0.08] dark:border-white/[0.13] dark:shadow-[0_1px_1.5px_rgba(0,0,0,0.28)]";
    }
  };
  const labelCls = () => {
    switch (variant()) {
      case "primary":
        return "text-white font-semibold";
      case "destructive":
        return "text-[#FF3B30] dark:text-[#FF453A] font-semibold";
      default:
        return "text-[#1D1D1F] dark:text-[#F5F5F7] font-medium";
    }
  };

  return (
    <View
      role="button"
      accessible
      accessibilityLabel={props.accessibilityLabel ?? props.label ?? "Button"}
      tooltip={buildTooltipElement(props.tooltip)}
      style={variant() === "primary" ? { backgroundColor: accent().solid } : undefined}
      onPress={() => {
        if (!props.disabled) props.onPress?.();
      }}
      class={`${baseCls} ${sizeCls()} ${variantCls()} ${props.class ?? ""}`}
    >
      {props.icon}
      {Boolean(props.label) && (
        <Text
          class={`${
            isMobile
              ? size() === "sm"
                ? "text-[15px]"
                : "text-[16px]"
              : size() === "sm"
                ? "text-[12px]"
                : "text-[13px]"
          } ${labelCls()} truncate`}
        >
          {props.label}
        </Text>
      )}
    </View>
  );
}

export function AppleIconButton(props: {
  icon: JSX.Element;
  onPress?: () => void;
  accessibilityLabel: string;
  tooltip?: string;
  variant?: "primary" | "secondary" | "ghost" | "destructive";
  size?: "xs" | "sm" | "md";
  active?: boolean;
  disabled?: boolean;
  class?: string;
}) {
  const isMobile = !platform.desktop;
  const accent = () => useAccentPalette();
  const effectiveVariant = () =>
    props.active && props.variant !== "destructive" ? "primary" : (props.variant ?? "secondary");
  const sizeCls = () => {
    if (isMobile) {
      switch (props.size ?? "sm") {
        case "xs":
          return "w-[34px] h-[34px] rounded-[9px]";
        case "md":
          return "w-[42px] h-[42px] rounded-[11px]";
        default:
          return "w-[38px] h-[38px] rounded-[10px]";
      }
    }
    switch (props.size ?? "sm") {
      case "xs":
        return "w-[26px] h-[26px] rounded-[7px]";
      case "md":
        return "w-[34px] h-[34px] rounded-[9px]";
      default:
        return "w-[28px] h-[28px] rounded-[8px]";
    }
  };
  const variantCls = () => {
    if (isMobile) {
      switch (effectiveVariant()) {
        case "primary":
          return "active:opacity-85";
        case "destructive":
          return "bg-[#FF3B30]/12 active:bg-[#FF3B30]/20 dark:bg-[#FF453A]/16 dark:active:bg-[#FF453A]/24";
        case "ghost":
          return "bg-transparent active:bg-black/[0.06] dark:active:bg-white/[0.10]";
        default:
          return "bg-black/[0.06] active:bg-black/[0.11] dark:bg-[#2C2C2E] dark:active:bg-[#3A3A3C]";
      }
    }
    switch (effectiveVariant()) {
      case "primary":
        return "hover:opacity-92 active:opacity-85 border border-white/[0.18] shadow-[0_1px_2px_rgba(0,0,0,0.16)]";
      case "destructive":
        return "bg-white hover:bg-[#FF3B30]/[0.06] border border-[#FF3B30]/25 shadow-[0_1px_1.5px_rgba(0,0,0,0.04)] dark:bg-[#FF453A]/12 dark:hover:bg-[#FF453A]/18 dark:border-[#FF453A]/28";
      case "ghost":
        return "bg-transparent hover:bg-black/[0.06] dark:hover:bg-white/[0.09]";
      default:
        return isFrostedGlass()
          ? "bg-white/58 hover:bg-white/76 active:bg-white/48 border border-black/[0.09] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:active:bg-white/[0.07] dark:border-white/[0.13]"
          : "bg-white hover:bg-[#FAFAFC] active:bg-[#F2F2F5] border border-black/[0.12] shadow-[0_1px_1.5px_rgba(0,0,0,0.06)] dark:bg-white/[0.11] dark:hover:bg-white/[0.15] dark:active:bg-white/[0.08] dark:border-white/[0.13] dark:shadow-[0_1px_1.5px_rgba(0,0,0,0.28)]";
    }
  };

  return (
    <View
      role="button"
      accessible
      accessibilityLabel={props.accessibilityLabel}
      tooltip={buildTooltipElement(props.tooltip ?? props.accessibilityLabel)}
      style={effectiveVariant() === "primary" ? { backgroundColor: accent().solid } : undefined}
      onPress={() => {
        if (!props.disabled) props.onPress?.();
      }}
      class={`items-center justify-center transition-all duration-150 active:scale-[0.95] motion-reduce:active:scale-100 motion-reduce:transition-none disabled:opacity-45 shrink-0 ${sizeCls()} ${variantCls()} ${props.disabled ? "opacity-45" : ""} ${props.class ?? ""}`}
    >
      {props.icon}
    </View>
  );
}

export function CircularIconButton(props: {
  icon: JSX.Element;
  onPress: () => void;
  accessibilityLabel: string;
  tooltip?: string;
  disabled?: boolean;
  active?: boolean;
}) {
  const isMobile = !platform.desktop;
  return (
    <View
      role="button"
      accessible
      accessibilityLabel={props.accessibilityLabel}
      tooltip={buildTooltipElement(props.tooltip ?? props.accessibilityLabel)}
      onPress={() => {
        if (!props.disabled) props.onPress();
      }}
      class={`${isMobile ? "w-[38px] h-[38px]" : "w-[30px] h-[30px]"} rounded-full items-center justify-center transition-all duration-150 active:scale-[0.93] motion-reduce:active:scale-100 motion-reduce:transition-none shrink-0 ${
        props.active
          ? "bg-black/[0.08] border border-black/[0.15] dark:bg-white/[0.18] dark:border-white/[0.22]"
          : isFrostedGlass()
            ? "bg-white/58 hover:bg-white/76 border border-black/[0.09] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:border-white/[0.12]"
            : "bg-white hover:bg-[#FAFAFC] border border-black/[0.11] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:border-white/[0.12]"
      } ${props.disabled ? "opacity-45" : ""}`}
    >
      {props.icon}
    </View>
  );
}

export function AppleSwitch(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  accessibilityLabel?: string;
}) {
  const isMobile = !platform.desktop;
  const accent = () => useAccentPalette();

  return (
    <Switch
      checked={props.checked}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel ?? "Toggle"}
      onChange={({ checked }) => props.onChange(checked)}
      trackClass={
        isMobile
          ? "w-[50px] h-[30px] rounded-full p-[2px] bg-black/[0.14] dark:bg-white/[0.18] transition-colors duration-200 motion-reduce:transition-none disabled:opacity-45"
          : "w-[42px] h-[24px] rounded-full p-[2px] bg-black/[0.14] dark:bg-white/[0.18] transition-colors duration-200 motion-reduce:transition-none disabled:opacity-45"
      }
      trackStyle={props.checked ? { backgroundColor: accent().solid } : undefined}
      thumbClass={
        isMobile
          ? "w-[26px] h-[26px] rounded-full bg-white shadow-[0_1px_3px_rgba(0,0,0,0.26)] checked:translate-x-[20px] origin-left checked:origin-right active:scale-x-125 transition-transform duration-200 motion-reduce:transition-none motion-reduce:active:scale-x-100"
          : "w-[20px] h-[20px] rounded-full bg-white shadow-[0_1px_3px_rgba(0,0,0,0.26)] checked:translate-x-[18px] origin-left checked:origin-right active:scale-x-125 transition-transform duration-200 motion-reduce:transition-none motion-reduce:active:scale-x-100"
      }
    />
  );
}

export interface SegmentedOption<T extends string | number> {
  value: T;
  label: string;
  badgeDot?: boolean;
  badgeLabel?: string;
  badgeTestId?: string;
}

export function AppleSegmented<T extends string | number>(props: {
  options: SegmentedOption<T>[];
  value: T;
  onChange: (value: T) => void;
  size?: "sm" | "md";
  disabled?: boolean;
  class?: string;
}) {
  const isMobile = !platform.desktop;
  const trackWidth = signal(0);
  const pillX = createAnimatedValue(0);
  const padding = 3;

  const pillWidth = () => {
    const count = Math.max(1, props.options.length);
    const w = trackWidth();
    if (w <= padding * 2) return 0;
    return (w - padding * 2) / count;
  };

  effect(() => {
    const idx = Math.max(
      0,
      props.options.findIndex((o) => o.value === props.value),
    );
    const pw = pillWidth();
    if (pw > 0) {
      if (reduceMotion()) {
        pillX.set(idx * pw);
      } else {
        void pillX.spring(idx * pw, { stiffness: 380, damping: 30, mass: 0.8 });
      }
    }
  });

  const heightCls = () =>
    isMobile
      ? props.size === "sm"
        ? "h-[42px]"
        : "h-[46px]"
      : props.size === "sm"
        ? "h-[30px]"
        : "h-[34px]";

  return (
    <View
      onLayout={({ bounds }) => {
        if (Math.abs(bounds.size.width - trackWidth()) > 0.5) {
          trackWidth.set(bounds.size.width);
          const idx = Math.max(
            0,
            props.options.findIndex((o) => o.value === props.value),
          );
          const pw = (bounds.size.width - padding * 2) / Math.max(1, props.options.length);
          pillX.set(idx * pw);
        }
      }}
      class={
        isMobile
          ? `relative flex-row items-center rounded-[10px] p-[2px] bg-black/[0.07] dark:bg-[#2C2C2E] ${heightCls()} ${
              props.disabled ? "opacity-55" : ""
            } ${props.class ?? ""}`
          : `relative flex-row items-center rounded-[10px] p-[3px] bg-black/[0.06] dark:bg-black/[0.28] border border-black/[0.04] dark:border-white/[0.07] ${heightCls()} ${
              props.disabled ? "opacity-55" : ""
            } ${props.class ?? ""}`
      }
    >
      {pillWidth() > 0 && (
        <View
          class={
            isMobile
              ? "absolute top-[2px] bottom-[2px] left-[2px] rounded-[8px] shadow-[0_1px_3px_rgba(0,0,0,0.14)] bg-white dark:bg-[#636366]"
              : `absolute top-[3px] bottom-[3px] left-[3px] rounded-[7px] shadow-[0_1px_3px_rgba(0,0,0,0.12)] dark:shadow-[0_1px_4px_rgba(0,0,0,0.38)] border border-black/[0.05] dark:border-white/[0.13] ${
                  isFrostedGlass() ? "bg-white/72 dark:bg-white/[0.18]" : "bg-white dark:bg-[#48484C]"
                }`
          }
          style={{
            width: pillWidth(),
            transform: [{ translateX: pillX }],
          }}
        />
      )}
      {props.options.map((opt) => {
        const active = () => props.value === opt.value;
        return (
          <View
            role="tab"
            accessible
            accessibilityLabel={isMobile ? opt.label : undefined}
            onPress={() => {
              if (!props.disabled) props.onChange(opt.value);
            }}
            class={`flex-1 h-full items-center justify-center rounded-[7px] px-2 transition-opacity duration-150 ${
              pillWidth() <= 0 && active()
                ? isFrostedGlass()
                  ? "bg-white/72 dark:bg-white/[0.18]"
                  : "bg-white dark:bg-[#3A3A3D]"
                : ""
            }`}
          >
            <View class="flex-row items-center justify-center gap-1.5 max-w-full">
              <Text
                class={`${
                  isMobile
                    ? props.size === "sm"
                      ? "text-[15px]"
                      : "text-[16px]"
                    : props.size === "sm"
                      ? "text-[12px]"
                      : "text-[13px]"
                } truncate ${
                  active()
                    ? "font-semibold text-[#1D1D1F] dark:text-[#F5F5F7]"
                    : isMobile
                      ? "font-medium text-[#515156] dark:text-[#AEAEB2]"
                      : "font-medium text-[#515156] dark:text-[#98989D] hover:text-[#1D1D1F] dark:hover:text-[#F5F5F7]"
                }`}
              >
                {opt.label}
              </Text>
              {opt.badgeDot && (
                <View
                  testID={opt.badgeTestId}
                  accessible={Boolean(opt.badgeLabel)}
                  accessibilityLabel={opt.badgeLabel}
                  class="w-[6px] h-[6px] rounded-full bg-[#FF3B30] shrink-0"
                />
              )}
            </View>
          </View>
        );
      })}
    </View>
  );
}

export function AppleSelect(props: {
  items: SelectItem[];
  value: string;
  onChange: (value: string) => void;
  accessibilityLabel?: string;
  disabled?: boolean;
  class?: string;
}) {
  const isMobile = !platform.desktop;
  const selectedTitle = () => props.items.find((i) => i.value === props.value)?.title ?? props.value;

  return (
    <Select
      items={props.items}
      value={props.value}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel ?? "Select"}
      onChange={({ value }) => {
        if (value !== null) props.onChange(value);
      }}
      popupClass={`rounded-[11px] bg-white/95 dark:bg-[#2C2C2E]/95 border border-black/[0.09] dark:border-white/[0.12] shadow-[0_10px_28px_rgba(0,0,0,0.16)] p-1 min-w-[130px] ${POPUP_TRANSITION_CLASS}`}
      {...POPUP_MOTION_PROPS}
      itemClass={`${isMobile ? "rounded-[8px] px-3.5 py-3 text-[16px]" : "rounded-[7px] px-2.5 py-1.5 text-[12.5px]"} text-[#1D1D1F] dark:text-[#F5F5F7] focus:bg-black/[0.08] dark:focus:bg-white/[0.14] selected:font-semibold flex-row items-center justify-between`}
      trigger={
        <View
          class={`${
            isMobile
              ? "h-[42px] px-3.5 rounded-[10px] bg-[#F2F2F7] dark:bg-[#2C2C2E]"
              : `h-[30px] px-2.5 rounded-[8px] ${
                  isFrostedGlass()
                    ? "bg-white/58 hover:bg-white/76 border border-black/[0.09] shadow-[0_1px_1.5px_rgba(0,0,0,0.05)] dark:bg-white/[0.10] dark:hover:bg-white/[0.15] dark:border-white/[0.13]"
                    : "bg-white hover:bg-[#FAFAFC] border border-black/[0.12] shadow-[0_1px_1.5px_rgba(0,0,0,0.06)] dark:bg-white/[0.11] dark:hover:bg-white/[0.15] dark:border-white/[0.13]"
                }`
          } flex-row items-center justify-between gap-2 ${props.disabled ? "opacity-55" : ""} ${props.class ?? ""}`}
        >
          <Text class={`flex-1 min-w-0 ${isMobile ? "text-[16px]" : "text-[12.5px]"} font-medium text-[#1D1D1F] dark:text-[#F5F5F7] truncate`}>
            {selectedTitle()}
          </Text>
          <View class="shrink-0">
            <ChevronDownIcon size={isMobile ? 16 : 13} color={isDark() ? "#AEAEB2" : "#515156"} />
          </View>
        </View>
      }
      renderItem={(item) => (
        <View class="flex-row items-center justify-between gap-3 w-full">
          <Text class={`flex-1 min-w-0 ${isMobile ? "text-[16px]" : "text-[12.5px]"}`}>{item.title}</Text>
          {item.value === props.value && (
            <View class="shrink-0">
              <CheckIcon size={isMobile ? 16 : 13} color={useAccentPalette().icon} />
            </View>
          )}
        </View>
      )}
    />
  );
}

export function StatusDot(props: { status: ServiceStatus }) {
  const colorCls = () => {
    switch (props.status) {
      case "running":
        return "bg-[#34C759] dark:bg-[#30D158]";
      case "starting":
      case "restarting":
      case "stopping":
        return "bg-[#FF9500] dark:bg-[#FF9F0A]";
      default:
        return "bg-[#AEAEB2] dark:bg-[#636366]";
    }
  };

  return (
    <View class="relative w-3 h-3 items-center justify-center shrink-0">
      {props.status === "running" && (
        <View class="absolute w-3 h-3 rounded-full bg-[#34C759]/25 dark:bg-[#30D158]/25" />
      )}
      <View
        class={`w-2 h-2 rounded-full ${colorCls()} ${
          props.status === "starting" || props.status === "restarting" || props.status === "stopping"
            ? "animate-pulse"
            : ""
        }`}
      />
    </View>
  );
}

export function AppleProgressBar(props: {
  value?: number;
  indeterminate?: boolean;
  accessibilityLabel?: string;
}) {
  const accent = useAccentPalette();
  const clamped = () => Math.max(0, Math.min(100, props.value ?? 0));

  return (
    <Progress
      value={props.indeterminate ? undefined : clamped()}
      indeterminate={props.indeterminate}
      accessibilityLabel={props.accessibilityLabel}
      class="w-full"
      trackClass="w-full h-[5px] rounded-full overflow-hidden bg-black/[0.08] dark:bg-white/[0.12]"
      indicatorClass={
        props.indeterminate
          ? "w-full h-full rounded-full animate-pulse"
          : "h-full rounded-full transition-all duration-150"
      }
      indicatorStyle={{
        backgroundColor: accent.icon,
        ...(props.indeterminate ? { opacity: 0.72 } : {}),
      }}
    />
  );
}

export function TrafficChart(props: {
  data: number[];
  lineColor: string;
  fillTopColor: string;
  fillBottomColor: string;
  secondaryData?: number[];
  secondaryLineColor?: string;
  secondaryFillTopColor?: string;
  secondaryFillBottomColor?: string;
  peakLabel?: string;
  height?: number;
}) {
  const height = () => props.height ?? 70;

  return (
    <Canvas
      class="w-full"
      style={{ height: height() }}
      draw={(cx, size) => {
        const w = size.width;
        const h = size.height;
        if (w <= 4 || h <= 4) return;

        const dark = isDark();
        const padTop = 6;
        const padBottom = 4;
        const plotH = Math.max(10, h - padTop - padBottom);
        const vals = props.data.length >= 2 ? props.data : [0, 0];
        const vals2 = props.secondaryData && props.secondaryData.length >= 2 ? props.secondaryData : null;
        const peak = Math.max(1024, ...vals, ...(vals2 ?? []));

        cx.strokeStyle = dark ? "rgba(255,255,255,0.06)" : "rgba(0,0,0,0.05)";
        cx.lineWidth = 1;
        cx.setLineDash([3, 3]);
        for (const ratio of [0.25, 0.62]) {
          const gy = padTop + plotH * ratio;
          cx.beginPath();
          cx.moveTo(0, gy);
          cx.lineTo(w, gy);
          cx.stroke();
        }
        cx.setLineDash([]);

        const drawSeries = (series: number[], lineColor: string, fillTop: string, fillBottom: string) => {
          const n = series.length;
          const stepX = w / Math.max(1, n - 1);
          const pts = series.map((v, i) => ({
            x: i * stepX,
            y: padTop + plotH * (1 - Math.min(1, Math.max(0, v) / peak)),
          }));

          const grad = cx.createLinearGradient(0, padTop, 0, h);
          grad.addColorStop(0, fillTop);
          grad.addColorStop(1, fillBottom);

          cx.beginPath();
          cx.moveTo(pts[0]!.x, h);
          cx.lineTo(pts[0]!.x, pts[0]!.y);
          for (let i = 1; i < pts.length; i++) {
            const prev = pts[i - 1]!;
            const curr = pts[i]!;
            const midX = (prev.x + curr.x) / 2;
            cx.bezierCurveTo(midX, prev.y, midX, curr.y, curr.x, curr.y);
          }
          cx.lineTo(pts[pts.length - 1]!.x, h);
          cx.closePath();
          cx.fillStyle = grad;
          cx.fill();

          cx.beginPath();
          cx.moveTo(pts[0]!.x, pts[0]!.y);
          for (let i = 1; i < pts.length; i++) {
            const prev = pts[i - 1]!;
            const curr = pts[i]!;
            const midX = (prev.x + curr.x) / 2;
            cx.bezierCurveTo(midX, prev.y, midX, curr.y, curr.x, curr.y);
          }
          cx.strokeStyle = lineColor;
          cx.lineWidth = 2;
          cx.lineCap = "round";
          cx.lineJoin = "round";
          cx.stroke();
        };

        if (vals2 && props.secondaryLineColor) {
          drawSeries(
            vals2,
            props.secondaryLineColor,
            props.secondaryFillTopColor ?? "rgba(255,159,10,0.18)",
            props.secondaryFillBottomColor ?? "rgba(255,159,10,0.0)",
          );
        }
        drawSeries(vals, props.lineColor, props.fillTopColor, props.fillBottomColor);
      }}
    />
  );
}

function ToastItemCard(props: { item: ToastItem }) {
  let closing = false;
  const toastMotion = createMotion({
    enter: {
      keyframes: [
        { opacity: 0, translateX: 14, scale: 0.96 },
        { opacity: 1, translateX: 0, scale: 1 },
      ],
      duration: 200,
    },
  });

  const handleDismiss = () => {
    if (closing) return;
    closing = true;
    if (reduceMotion()) {
      dismissToast(props.item.id);
      return;
    }
    void toastMotion
      .play({
        keyframes: [
          { opacity: 1, translateX: 0, scale: 1 },
          { opacity: 0, translateX: 12, scale: 0.97 },
        ],
        duration: 130,
      })
      .finally(() => {
        dismissToast(props.item.id);
      });
  };

  const accentBorder = () =>
    props.item.kind === "error"
      ? "border-[#FF3B30]/35"
      : props.item.kind === "warning"
        ? "border-[#FF9500]/35"
        : props.item.kind === "success"
          ? "border-[#34C759]/35"
          : "border-black/[0.08] dark:border-white/[0.12]";

  const dotBg = () =>
    props.item.kind === "error"
      ? "bg-[#FF3B30]"
      : props.item.kind === "warning"
        ? "bg-[#FF9500]"
        : props.item.kind === "success"
          ? "bg-[#34C759]"
          : "bg-[#1D1D1F] dark:bg-[#F5F5F7]";

  return (
    <View
      style={toastMotion.style}
      class={`pointer-events-auto rounded-[12px] px-3.5 py-2.5 bg-white/95 dark:bg-[#28282B]/95 border ${accentBorder()} shadow-[0_8px_24px_rgba(0,0,0,0.16)] flex-row items-start gap-2.5`}
    >
      <View class={`w-2 h-2 rounded-full mt-1.5 shrink-0 ${dotBg()}`} />
      <View class="flex-1 min-w-0">
        <Text class="text-[12.5px] font-semibold text-[#1D1D1F] dark:text-[#F5F5F7] truncate">
          {props.item.title}
        </Text>
        {Boolean(props.item.message) && (
          <Text class="text-[11.5px] text-[#515156] dark:text-[#98989D] mt-0.5 line-clamp-2">
            {props.item.message}
          </Text>
        )}
        {props.item.actionLabel && props.item.onAction && (
          <View class="flex-row mt-1.5">
            <View
              role="button"
              accessible
              accessibilityLabel={props.item.actionLabel}
              onPress={() => {
                props.item.onAction?.();
                handleDismiss();
              }}
              class="px-2.5 py-1 rounded-full transition-opacity duration-150 hover:opacity-85 active:opacity-70"
              style={{ backgroundColor: useAccentPalette().softBg }}
            >
              <Text class="text-[11.5px] font-semibold" style={{ color: useAccentPalette().icon }}>
                {props.item.actionLabel}
              </Text>
            </View>
          </View>
        )}
      </View>
      <View
        role="button"
        onPress={handleDismiss}
        class="p-1 rounded-[6px] hover:bg-black/[0.06] dark:hover:bg-white/[0.08] shrink-0"
      >
        <XIcon size={12} color={isDark() ? "#98989D" : "#5C5C62"} />
      </View>
    </View>
  );
}

export function ToastStack() {
  if (!platform.desktop) {
    return (
      <View class="absolute inset-x-4 bottom-[86px] flex-col items-center gap-2 pointer-events-none">
        {toasts().map((item) => (
          <View class="w-full max-w-[360px]">
            <ToastItemCard item={item} />
          </View>
        ))}
      </View>
    );
  }
  return (
    <View class="absolute left-4 bottom-4 flex-col gap-2 max-w-[320px] pointer-events-none">
      {toasts().map((item) => (
        <ToastItemCard item={item} />
      ))}
    </View>
  );
}

export const TABULAR_NUMS_STYLE: TextStyle = {
  fontVariant: ["tabular-nums"],
};
