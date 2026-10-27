// sveltekit's environment module, stubbed like app-paths.ts for the web
// components the blog renders. only `browser` is read ($lib/avatar)
export const browser = typeof window !== "undefined";
export const dev = import.meta.env.DEV;
export const building = false;
export const version = "";
