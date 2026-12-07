import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

/**
 * 扩展 tailwind-merge 以识别 tailwind.config.js 中自定义的字号/圆角/阴影 Token，
 * 避免 text-body / text-caption 被误判为颜色类而吞掉 text-white 等前景色。
 */
const customTwMerge = extendTailwindMerge({
  extend: {
    classGroups: {
      "font-size": [
        { text: ["display", "title", "heading", "body", "caption"] },
      ],
      rounded: [{ rounded: ["group", "control", "pill"] }],
      shadow: [{ shadow: ["control", "card", "floating", "sheet"] }],
    },
  },
});

export function cn(...inputs: ClassValue[]): string {
  return customTwMerge(clsx(inputs));
}
