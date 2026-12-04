/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        chrome: {
          50: "#FAFCFF",
          100: "#F4F6F9",
          200: "#EAEEF4",
          300: "#DDE4EE",
          400: "#C5D0DF",
        },
        ink: {
          900: "#1A2233",
          700: "#3B475C",
          500: "#647084",
          400: "#8A96A8",
        },
        brand: {
          50: "#EFF6FF",
          100: "#DBEAFE",
          500: "#2F7CF6",
          600: "#2563EB",
          700: "#1D4ED8",
        },
      },
      fontFamily: {
        sans: [
          "Segoe UI Variable Display",
          "Segoe UI Variable",
          "Segoe UI",
          "Microsoft YaHei UI",
          "PingFang SC",
          "system-ui",
          "sans-serif",
        ],
        mono: [
          "Cascadia Code",
          "JetBrains Mono",
          "Consolas",
          "monospace",
        ],
      },
      boxShadow: {
        card: "0 4px 20px rgba(26, 34, 51, 0.05)",
        hero: "0 8px 28px rgba(37, 99, 235, 0.10)",
        popover: "0 10px 30px rgba(26, 34, 51, 0.12)",
      },
    },
  },
  plugins: [],
};
