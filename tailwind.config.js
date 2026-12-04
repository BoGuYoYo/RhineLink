/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        obsidian: {
          950: "#090b0f",
          900: "#0e1117",
          850: "#141922",
          800: "#1b2230",
          700: "#263044",
          600: "#37445f",
        },
        rhine: {
          amber: "#d4a44a",
          gold: "#eab95e",
          cyan: "#38bdf8",
          emerald: "#34d399",
          rose: "#fb7185",
        },
      },
      fontFamily: {
        sans: [
          "Inter",
          "Segoe UI Variable",
          "Microsoft YaHei UI",
          "system-ui",
          "sans-serif",
        ],
        mono: [
          "JetBrains Mono",
          "Cascadia Code",
          "Consolas",
          "monospace",
        ],
      },
    },
  },
  plugins: [],
};
