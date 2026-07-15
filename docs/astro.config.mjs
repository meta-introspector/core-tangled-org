// @ts-check
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import svelte from "@astrojs/svelte";
import tailwindcss from "@tailwindcss/vite";
import Icons from "unplugin-icons/vite";

// the ui components are shared with the web app, imported straight from its
// source rather than published as a package
const webLib = fileURLToPath(new URL("../web/src/lib", import.meta.url));

export default defineConfig({
  site: "https://docs.tangled.org",
  integrations: [
    starlight({
      title: "Tangled Docs",
      titleDelimiter: "·",
      description:
        "Documentation for Tangled — decentralized code collaboration built on the AT Protocol.",
      favicon: "/favicon.svg",
      head: [
        {
          tag: "link",
          attrs: { rel: "apple-touch-icon", href: "/apple-touch-icon.png" },
        },
      ],
      logo: {
        light: "./src/assets/logotype-light.svg",
        dark: "./src/assets/logotype-dark.svg",
        replacesTitle: true,
      },
      editLink: {
        baseUrl: "https://tangled.org/@tangled.org/core/blob/master/docs/",
      },
      customCss: [
        "./src/styles/global.css",
        "./src/styles/tangled.css",
        "./src/styles/custom.css",
        "./src/styles/diagrams.css",
      ],
      components: {
        Header: "./src/components/Header.astro",
        Hero: "./src/components/Hero.astro",
        MarkdownContent: "./src/components/MarkdownContent.astro",
        MobileMenuFooter: "./src/components/MobileMenuFooter.astro",
        Sidebar: "./src/components/Sidebar.astro",
        ThemeSelect: "./src/components/ThemeToggle.astro",
      },
      expressiveCode: {
        // same palettes as the web app's syntax tokens
        themes: ["catppuccin-macchiato", "catppuccin-latte"],
        // a plain bordered block like tangled.org's, no editor or terminal chrome
        defaultProps: { frame: "none" },
        styleOverrides: {
          borderRadius: "var(--radius-sm)",
          borderColor: "var(--color-border-default)",
          borderWidth: "1px",
          codeBackground: "var(--color-background-canvas)",
          codeFontFamily: "var(--font-mono)",
          codeFontSize: "0.8125rem",
          codeLineHeight: "1.5385",
          codePaddingBlock: "0.75rem",
          codePaddingInline: "0.75rem",
          frames: {
            shadowColor: "transparent",
            frameBoxShadowCssValue: "none",
          },
        },
      },
      sidebar: [
        {
          label: "Getting started",
          items: ["introduction", "quick-start", "coming-from-github", "why-atproto"],
        },
        {
          label: "Using Tangled",
          items: [
            "guides/repositories",
            "guides/issues",
            "guides/pull-requests",
            "guides/access",
            "guides/social",
            "guides/notifications",
            "guides/search",
            "guides/strings",
            "guides/organizations",
            "guides/signing-commits",
            "guides/importing",
            "sites",
            "guides/account",
            "troubleshooting",
          ],
        },
        {
          label: "CI",
          items: [
            "spindles",
            "spindles/writing-workflows",
            "spindles/workflows",
            "spindles/secrets",
            "spindles/runs",
            "spindles/webhooks",
          ],
        },
        {
          label: "Architecture",
          items: [
            "architecture/overview",
            "architecture/federation",
            "architecture/identity",
            "architecture/data-model",
            "architecture/data-flow",
            "architecture/security",
          ],
        },
        {
          label: "Components",
          items: [
            { label: "Knot", slug: "knots" },
            { label: "Spindle", slug: "spindles/architecture" },
            { label: "Bobbin", slug: "components/bobbin" },
            { label: "Gitmirror", slug: "components/gitmirror" },
            { label: "Other services", slug: "components/other-services" },
          ],
        },
        {
          label: "Self-hosting",
          items: [
            "self-hosting",
            {
              label: "Knots",
              items: [
                { label: "Running a knot", slug: "knots/self-hosting" },
                { label: "Migrating to knot 2", slug: "knots/migrating-to-knot-2" },
              ],
            },
            {
              label: "Spindles",
              items: [
                { label: "Running a spindle", slug: "spindles/self-hosting" },
                { label: "Secrets with OpenBao", slug: "spindles/openbao" },
              ],
            },
            "self-hosting/index-and-frontend",
            "self-hosting/backups",
            "self-hosting/network",
            "reference/migrations",
          ],
        },
        {
          label: "Reference",
          items: [
            "reference/glossary",
            "reference/records",
            "reference/xrpc",
            "reference/identifiers",
            "reference/knot-config",
            "reference/spindle-config",
            "reference/bobbin",
            "reference/webhooks",
          ],
        },
        {
          label: "Contributing",
          items: ["contributing/hacking", "contributing/guide", "status"],
        },
      ],
    }),
    svelte(),
  ],
  vite: {
    plugins: [tailwindcss(), Icons({ compiler: "svelte" })],
    resolve: {
      // same aliases the web app's components import through
      alias: {
        $lib: webLib,
        "$icon/": "~icons/lucide/",
      },
      // web/ has no node_modules in the nix build: resolve the components'
      // runtime deps (and svelte itself, which must be a single copy) from here
      dedupe: ["svelte", "tailwind-variants", "tailwind-merge"],
    },
    server: {
      fs: {
        allow: [
          fileURLToPath(new URL(".", import.meta.url)),
          fileURLToPath(new URL("../web/src", import.meta.url)),
        ],
      },
    },
  },
});
