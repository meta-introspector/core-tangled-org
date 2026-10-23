// sveltekit's environment module, stubbed like app-paths.ts for the web
// components the docs render. only `browser` is read
export const browser = typeof window !== "undefined";
export const dev = import.meta.env.DEV;
export const building = false;
export const version = "";
