import type { Transition } from "motion/react";

/**
 * Apple 的设计师友好参数 → Motion 弹簧：
 *   damping ratio 1.0 = 临界阻尼无过冲 → bounce: 0
 *   response 0.35s   ≈ duration: 0.35
 *
 * 默认所有 UI 用无过冲弹簧；仅在「手势本身带惯性」时（拖拽/甩动释放）才允许轻微过冲。
 */

/** 默认 UI 弹簧：临界阻尼，无过冲 */
export const SPRING: Transition = { type: "spring", bounce: 0, duration: 0.35 };

/** 更利落的控件弹簧（分段滑块、开关） */
export const SPRING_SNAPPY: Transition = { type: "spring", bounce: 0, duration: 0.28 };

/** 抽屉 / Sheet：Apple 用 damping 0.8 / response 0.3 —— 手势驱动的表面 */
export const SPRING_SHEET: Transition = { type: "spring", bounce: 0.12, duration: 0.32 };

/** 减少动态效果时的替代：短促交叉淡入，不带位移 */
export const FADE: Transition = { duration: 0.16, ease: "easeOut" };

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || !window.matchMedia) return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** 按需返回弹簧或淡入，保证三路无障碍适配中的「减少动态效果」始终生效 */
export function motionTransition(preset: Transition = SPRING): Transition {
  return prefersReducedMotion() ? FADE : preset;
}
