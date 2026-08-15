import type { Handle } from "@sveltejs/kit";

export const handle: Handle = async ({ event, resolve }) => {
	// Keep bobbin off the public network. In Cloudflare, this is a Worker
	// service binding. The browser only sees the web origin.
	if (event.url.pathname === "/xrpc" || event.url.pathname.startsWith("/xrpc/")) {
		const bobbin = event.platform?.env?.BOBBIN;
		if (bobbin) {
			const upstream = new URL(event.request.url);
			upstream.hostname = "bobbin.internal";
			return bobbin.fetch(new Request(upstream, event.request));
		}
	}

	return resolve(event, {
		// sveltekit blocks the atcute fetch handler from reading response headers. it assumes
		// a backend API can return sensitive headers. this happens when a fetch during CSR is
		// the same request as one that ran during SSR. in this case, sveltekit tries to give
		// the CSR fetch the data from the SSR fetch. this filter lets these two headers
		// through, so atcute works correctly.
		filterSerializedResponseHeaders(name) {
			return name === "content-type" || name === "content-length";
		}
	});
};
