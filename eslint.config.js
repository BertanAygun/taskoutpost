import js from "@eslint/js";
import tseslint from "typescript-eslint";
import globals from "globals";
import hooks from "eslint-plugin-react-hooks";

export default tseslint.config(
  {
    ignores: [
      "node_modules/**",
      "server/target/**",
      "web/dist/**",
      "web/src/api-schema.d.ts",
      "playwright-report/**",
      "test-results/**",
      "artifacts/**",
      "android/**/build/**",
      "android/.gradle/**",
      "android/.kotlin/**",
      "windows/**/bin/**",
      "windows/**/obj/**",
      "windows/**/TestResults/**",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    languageOptions: { globals: { ...globals.browser, ...globals.node } },
  },
  {
    files: ["web/src/**/*.{ts,tsx}"],
    plugins: { "react-hooks": hooks },
    rules: {
      "react-hooks/rules-of-hooks": "error",
      "react-hooks/exhaustive-deps": "error",
    },
  },
);
