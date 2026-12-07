/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        // macOS / iOS 中性色阶
        chrome: {
          50: "#FFFFFF",
          100: "#F5F5F7",
          200: "#EBEBF0",
          300: "#DCDCE1",
          400: "#C6C6CC",
          500: "#AEAEB6",
        },
        ink: {
          900: "#1D1D1F",
          700: "#3A3A3C",
          500: "#6E6E73",
          400: "#8E8E93",
          300: "#AEAEB2",
        },
        // Apple System Blue
        brand: {
          50: "#EAF3FF",
          100: "#D6E7FF",
          500: "#0A84FF",
          600: "#007AFF",
          700: "#0062CC",
        },
        system: {
          green: "#34C759",
          amber: "#FF9F0A",
          red: "#FF3B30",
        },
      },
      fontFamily: {
        sans: [
          "-apple-system",
          "BlinkMacSystemFont",
          "SF Pro Text",
          "Segoe UI Variable Text",
          "Segoe UI",
          "Microsoft YaHei UI",
          "PingFang SC",
          "system-ui",
          "sans-serif",
        ],
        mono: [
          "SF Mono",
          "Cascadia Mono",
          "JetBrains Mono",
          "Consolas",
          "monospace",
        ],
      },
      fontSize: {
        // [size, { lineHeight, letterSpacing }] —— 字距随字号动态反向变化
        display: ["28px", { lineHeight: "1.12", letterSpacing: "-0.028em" }],
        title: ["22px", { lineHeight: "1.18", letterSpacing: "-0.02em" }],
        heading: ["17px", { lineHeight: "1.29", letterSpacing: "-0.014em" }],
        body: ["13px", { lineHeight: "1.38", letterSpacing: "0" }],
        caption: ["11px", { lineHeight: "1.36", letterSpacing: "0.01em" }],
      },
      borderRadius: {
        group: "10px",
        control: "7px",
        pill: "9999px",
      },
      boxShadow: {
        // 层级：越大越厚的表面阴影越深
        control: "0 0.5px 1px rgba(0,0,0,0.12), 0 1px 2px rgba(0,0,0,0.08)",
        card: "0 0.5px 1px rgba(0,0,0,0.06), 0 2px 8px rgba(0,0,0,0.05)",
        floating: "0 2px 6px rgba(0,0,0,0.08), 0 12px 32px rgba(0,0,0,0.14)",
        sheet: "0 4px 12px rgba(0,0,0,0.10), 0 28px 70px rgba(0,0,0,0.24)",
      },
      transitionTimingFunction: {
        // 弹簧的 CSS 近似（仅用于不可被打断的纯色/透明度变化）
        spring: "cubic-bezier(0.32, 0.72, 0, 1)",
      },
    },
  },
  plugins: [],
};
