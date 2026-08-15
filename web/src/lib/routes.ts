import { resolve } from "$app/paths";
import type { ResolvedPathname } from "$app/types";

// sveltekit types resolve() against the route ids it generated, so a path we assemble from
// dynamic segments — a handle, a repo name, a git ref — never matches one of them. these two
// name that conversion once, instead of asserting at every call site.

/** Resolve a pathname we built ourselves, so it still picks up the base path. */
export const routePath = (pathname: string): ResolvedPathname =>
	// SAFETY: callers build these from the app's own route shapes; the argument type only
	// exists to stop typos in static links, which a path like this cannot use.
	resolve(pathname as "/");

/**
 * An href sveltekit must not rewrite: a query-only link that keeps the current page, or a
 * url a knot handed us.
 */
export const rawHref = (url: string): ResolvedPathname =>
	// SAFETY: already a complete href. going through resolve() would prepend the base path
	// a second time, or mangle an absolute url.
	url as ResolvedPathname;
