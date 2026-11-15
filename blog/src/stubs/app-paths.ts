// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

// the blog renders the web app's components outside sveltekit, so its routing
// virtual module is stubbed here (see the alias in astro.config.mjs). the
// components only use `resolve`, for hrefs into the app, which lives on
// tangled.org rather than on the blog's own origin
export const base = "";
export const assets = "";
export const resolve = (path: string): string => new URL(path, "https://tangled.org").href;
export const asset = (path: string): string => path;
