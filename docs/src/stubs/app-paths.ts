// the docs render the web app's components outside sveltekit, so its routing
// virtual module is stubbed here (see the alias in astro.config.mjs). only
// `resolve` is used, and only for hrefs, so returning the path is enough.
export const base = "";
export const assets = "";
export const resolve = (path: string): string => path;
export const asset = (path: string): string => path;
